//! The eframe / egui window and the tray icon (Windows only). This module
//! only draws what [`crate::model::ViewModel`] says; all decisions live
//! there and are unit-tested.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Id, Layout, Margin,
    RichText, Stroke, StrokeKind, Vec2, ViewportCommand,
};
use tray_icon::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use nextfo_service::protocol::{ExitInfo, SecretUrl, StatusReport};

use crate::backend::{
    run_worker, Backend, DataCall, DataReply, ExitsReply, Job, PipeBackend, Ticketed, Update,
    POLL_INTERVAL,
};
use crate::copy::{Key, Lang};
use crate::elevate::{
    cli_looks_valid, install_guard, start_install_worker, InstallError, ShellRunas,
};
use crate::first_run::{self, Accel, Action, Busy, FirstRun, Step};
use crate::fonts;
use crate::icons;
use crate::meta::{self, Meta};
use crate::model::{
    palette, ButtonStyle, Command, FrontsView, MainAction, Outcome, OverlayButton, Rgb,
    SecondaryAction, Shape, TrayEffect, TrayEntry, TrayId, View, ViewModel,
};

/// Fixed client area in logical points. eframe applies the monitor's DPI.
pub const WINDOW_SIZE: [f32; 2] = [420.0, 640.0];
const DIALOG_WIDTH: f32 = 324.;
#[path = "dashboard.rs"]
mod dashboard;
use dashboard::{
    action_button, border, draw_glyph, overlay_frame, panel_footer, scale_changed, setup_style,
    thin_stroke, Glyph,
};

/// Which backend the UI talks to.
pub enum BackendChoice {
    /// Installer-managed shortcut, after interactive sign-in.
    SignIn,
    /// The real service pipe.
    Pipe,
    /// No service at all (every call fails as unreachable); for a local
    /// smoke check of the window without touching the service.
    None,
}

struct NoService;

fn guard_registration() -> first_run::Registration {
    use nextfo_service::windows::scm::{query, InstalledState};
    match query() {
        Ok(InstalledState::NotInstalled) => first_run::Registration::Missing,
        Ok(InstalledState::Installed(_)) => first_run::Registration::Present,
        Err(_) => first_run::Registration::Unknown,
    }
}

impl Backend for NoService {
    fn call(
        &mut self,
        _request: nextfo_service::protocol::Request,
    ) -> Result<nextfo_service::protocol::Response, crate::model::Failure> {
        Err(crate::model::Failure::Unreachable)
    }
}

fn c(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

/// Runs the UI until the tray「退出」 (or the window, when no tray could be
/// created) closes it.
pub fn run(backend: BackendChoice, force_first_run: bool) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: window_viewport(),
        ..Default::default()
    };
    eframe::run_native(
        "nextfo-ui",
        options,
        Box::new(move |cc| Ok(Box::new(NextfoApp::new(cc, backend, force_first_run)))),
    )
}

fn window_viewport() -> egui::ViewportBuilder {
    let icon = egui::IconData {
        rgba: icons::BRAND.to_vec(),
        width: icons::BRAND_SIZE,
        height: icons::BRAND_SIZE,
    };
    egui::ViewportBuilder::default()
        .with_title("跨步 Nextfo Guard")
        .with_inner_size(WINDOW_SIZE)
        .with_min_inner_size(WINDOW_SIZE)
        .with_max_inner_size(WINDOW_SIZE)
        .with_resizable(false)
        .with_maximize_button(false)
        .with_icon(Arc::new(icon))
}

fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    // The embedded subset first: all fixed UI text renders even with no
    // CJK system font. A system font, when one loads, is second, so
    // glyphs outside the subset (file and node names) still render.
    let embedded = FontData::from_blob(Arc::new(fonts::EMBEDDED_CJK.to_vec()), 0);
    defs.font_data
        .insert(fonts::EMBEDDED_CJK_NAME.into(), Arc::new(embedded));
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        defs.families
            .entry(family)
            .or_default()
            .insert(0, fonts::EMBEDDED_CJK_NAME.into());
    }
    let dir = fonts::windows_font_dir();
    let read = |p: &std::path::Path| -> std::io::Result<Vec<u8>> {
        fonts::read_bounded(std::fs::File::open(p)?)
    };
    if let Some(font) = fonts::load_first(&dir, &read) {
        let data = FontData::from_blob(Arc::new(font.bytes), font.candidate.index);
        defs.font_data.insert("system-cjk".into(), Arc::new(data));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            defs.families
                .entry(family)
                .or_default()
                .insert(1, "system-cjk".into());
        }
    }
    // With no system font at all the embedded subset still covers every
    // fixed string; egui draws placeholder boxes only for glyphs outside
    // both. It does not fail.
    ctx.set_fonts(defs);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayImage {
    Badged(Shape),
    Brand,
}

#[derive(Default)]
struct TrayImageState {
    attempted: Option<Shape>,
    applied: Option<TrayImage>,
}

impl TrayImageState {
    // Repaint events can be frequent. A failed update retries only on a
    // fresh status poll or a change to the requested shape.
    fn sync<T>(
        &mut self,
        shape: Shape,
        polled: bool,
        mut make: impl FnMut(TrayImage) -> Option<T>,
        mut install: impl FnMut(T) -> bool,
    ) {
        let desired = TrayImage::Badged(shape);
        if self.attempted.replace(shape) == Some(shape) && !polled {
            return;
        }
        for image in [desired, TrayImage::Brand] {
            if self.applied == Some(image) {
                return;
            }
            if make(image).is_some_and(&mut install) {
                self.applied = Some(image);
                return;
            }
        }
    }
}

struct Tray {
    // A missing native handle is retryable and must never hide the window.
    icon: Option<TrayIcon>,
    image: TrayImageState,
    entries: Vec<TrayEntry>,
    lang: Lang,
    tooltip: Option<String>,
}

impl Tray {
    fn new(vm: &ViewModel) -> Self {
        let mut tray = Self {
            icon: None,
            image: TrayImageState::default(),
            entries: Vec::new(),
            lang: vm.lang,
            tooltip: None,
        };
        tray.sync(vm, false);
        tray
    }

    fn sync(&mut self, vm: &ViewModel, polled: bool) {
        let entries = vm.tray_entries();
        let tip = tooltip(vm);
        self.image.sync(vm.tray_shape(), polled, tray_icon, |icon| {
            if let Some(native) = &self.icon {
                return native.set_icon(Some(icon)).is_ok();
            }
            let Ok(native) = TrayIconBuilder::new()
                .with_menu(Box::new(tray_menu(&entries, vm.lang)))
                .with_tooltip(&tip)
                .with_icon(icon)
                .build()
            else {
                return false;
            };
            self.icon = Some(native);
            self.entries = entries.clone();
            self.lang = vm.lang;
            self.tooltip = Some(tip.clone());
            true
        });

        let Some(native) = &self.icon else { return };
        if entries != self.entries || self.lang != vm.lang {
            native.set_menu(Some(Box::new(tray_menu(&entries, vm.lang))));
            self.entries = entries;
            self.lang = vm.lang;
        }
        if self.tooltip.as_ref() != Some(&tip) && (self.tooltip.is_some() || polled) {
            self.tooltip = native.set_tooltip(Some(&tip)).ok().map(|()| tip);
        }
    }
}

fn tray_menu(entries: &[TrayEntry], lang: Lang) -> Menu {
    let menu = Menu::new();
    let mut items: Vec<Box<dyn IsMenuItem>> = Vec::new();
    for e in entries {
        match *e {
            TrayEntry::Item { id, label, enabled } => {
                items.push(Box::new(MenuItem::with_id(
                    id.as_str(),
                    label.text(lang),
                    enabled,
                    None,
                )));
            }
            TrayEntry::Subtitle(k) => {
                items.push(Box::new(MenuItem::new(
                    format!("    {}", k.text(lang)),
                    false,
                    None,
                )));
            }
            TrayEntry::Separator => items.push(Box::new(PredefinedMenuItem::separator())),
        }
    }
    let refs: Vec<&dyn IsMenuItem> = items.iter().map(|b| b.as_ref()).collect();
    let _ = menu.append_items(&refs);
    menu
}

fn tray_icon(image: TrayImage) -> Option<Icon> {
    let (pixels, size) = match image {
        TrayImage::Badged(shape) => (icons::tray_icon(shape), icons::TRAY_SIZE),
        TrayImage::Brand => (icons::BRAND.to_vec(), icons::BRAND_SIZE),
    };
    Icon::from_rgba(pixels, size, size).ok()
}

fn tooltip(vm: &ViewModel) -> String {
    format!(
        "{} {} · {}",
        Key::TitleMain.text(vm.lang),
        Key::TitleSmall.text(vm.lang),
        vm.state_word().text(vm.lang)
    )
}

/// Events forwarded from the tray callbacks.
enum TrayMsg {
    Menu(String),
    DoubleClick,
}

/// Results of first-run work that runs on its own thread (the elevated
/// install waits for the UAC prompt and the CLI; the file dialog is modal).
enum SideMsg {
    Installed(Result<(), InstallError>),
    Picked { ticket: u64, path: Option<PathBuf> },
}

/// The system file-open dialog for an exit file (`.yaml` / `.yml` /
/// `.json`). `None` when cancelled.
fn pick_local_file(lang: Lang, subscription: bool) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };
    let filter: Vec<u16> = if subscription {
        format!(
            "{} (*.yaml; *.yml; *.json; *.txt)\0*.yaml;*.yml;*.json;*.txt\0\0",
            Key::FrStepAccel.text(lang)
        )
    } else {
        format!(
            "{} (*.yaml; *.yml; *.json)\0*.yaml;*.yml;*.json\0\0",
            Key::FrStepExit.text(lang)
        )
    }
    .encode_utf16()
    .collect();
    let mut buf = vec![0u16; 32 * 1024];
    // SAFETY: OPENFILENAMEW is a plain C struct; all-zero is "unset".
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    // SAFETY: `ofn` and the buffers it points to outlive the call.
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(PathBuf::from(OsString::from_wide(&buf[..len])))
}

/// Unix seconds now.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `YYYY-MM-DD HH:MM` in the computer's local time zone.
fn local_time(unix: u64) -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
    let (y, mo, d, h, mi) = meta::civil_utc(unix);
    let utc = SYSTEMTIME {
        wYear: y.clamp(1601, 30827) as u16,
        wMonth: mo as u16,
        wDayOfWeek: 0,
        wDay: d as u16,
        wHour: h as u16,
        wMinute: mi as u16,
        wSecond: 0,
        wMilliseconds: 0,
    };
    // SAFETY: plain C structs; a null zone means the current one.
    let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
    if unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) } == 0 {
        return format!("{} UTC", meta::format_civil(y, mo, d, h, mi));
    }
    meta::format_civil(
        i64::from(local.wYear),
        u32::from(local.wMonth),
        u32::from(local.wDay),
        u32::from(local.wHour),
        u32::from(local.wMinute),
    )
}

fn load_meta(path: Option<&Path>) -> Meta {
    path.and_then(|p| std::fs::File::open(p).ok())
        .map(Meta::read_bounded)
        .unwrap_or_default()
}

/// Best effort; the meta rows only lose detail when this fails.
/// Written to a sibling temporary file and renamed over the target
/// (U-12), so a crash or a second instance can never leave a torn
/// meta file behind: readers see the old text or the new text.
fn save_meta(path: Option<&Path>, meta: &Meta) -> bool {
    let Some(p) = path else { return false };
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = p.with_extension(format!("tmp-{}", std::process::id()));
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        use std::io::Write;
        f.write_all(meta.to_text().as_bytes())?;
        f.sync_all()
    });
    if written.is_ok() && std::fs::rename(&tmp, p).is_ok() {
        return true;
    }
    let _ = std::fs::remove_file(&tmp);
    false
}

/// Remembers that first run was completed (best effort: without the file,
/// first run simply shows again next time).
fn write_marker(marker: &Path) {
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(marker, b"");
}

/// How long a command may wait before the main button offers to stop
/// waiting for it (the command itself keeps running).
const STALE_WAIT_BUDGET: std::time::Duration = std::time::Duration::from_secs(30);

// Err means the starter did not invoke work. No restart or recovery is attempted.
fn start_backend_worker<W, E>(start: impl FnOnce(W) -> Result<(), E>, work: W) -> bool
where
    W: FnOnce() + Send + 'static,
{
    start(work).is_ok()
}

fn apply_backend_start(
    backend_started: bool,
    vm: &mut ViewModel,
    first_run: &mut Option<FirstRun>,
) {
    if !backend_started {
        vm.apply_poll(Err(crate::model::Failure::WorkerNotStarted));
        if let Some(fr) = first_run {
            fr.backend_not_started();
        }
    }
}

// The initial read has no panel owner; it only validates the saved front.
fn queue_initial_fronts(backend_started: bool, jobs: &Sender<Ticketed<Job>>, vm: &mut ViewModel) {
    if backend_started
        && jobs
            .send(Ticketed {
                ticket: 0,
                value: Job::Data(DataCall::ListFronts),
            })
            .is_err()
    {
        let _ = vm.apply_fronts(Err(crate::model::Failure::Unconfirmed));
    }
}

#[path = "exit_picker.rs"]
mod exit_picker;
#[path = "front_check.rs"]
mod front_check;
#[path = "front_watch.rs"]
mod front_watch;
#[path = "observation_filter.rs"]
mod observation_filter;
#[path = "routes.rs"]
mod routes;
#[path = "saved_exit.rs"]
mod saved_exit;
#[path = "sign_in.rs"]
mod sign_in;

struct NextfoApp {
    live: Option<LiveControl>,
    accepted: Option<(u64, u64)>,
    landing: saved_exit::SavedExit,
    exits: exit_picker::ExitPicker,
    filter: observation_filter::Filter,
    login: sign_in::Login,
    watch: front_watch::Watch,
    backend_started: bool,
    vm: ViewModel,
    jobs: Sender<Ticketed<Job>>,
    updates: Receiver<Ticketed<Update>>,
    tray_rx: Receiver<TrayMsg>,
    tray: Option<Tray>,
    exiting: bool,
    first_run: Option<FirstRun>,
    marker: Option<PathBuf>,
    side_tx: Sender<SideMsg>,
    side_rx: Receiver<SideMsg>,
    /// Step 4 / accel-panel subscription link while it is typed (masked on
    /// screen, cleared once sent).
    sub_input: String,
    /// When the current in-flight command started waiting, for the
    /// stale-wait budget (see `STALE_WAIT_BUDGET`).
    pending_since: Option<std::time::Instant>,
    meta_path: Option<PathBuf>,
    saved_meta: Meta,
    #[cfg(test)]
    fixture_effects: Option<std::cell::RefCell<std::collections::BTreeMap<&'static str, usize>>>,
}

/// A watcher outage is itself a reason to verify status. A restarted service
/// can reuse its last sequence, so the first reply after loss also counts.
#[derive(Default)]
struct ChangeCursor {
    last: Option<u64>,
}

impl ChangeCursor {
    fn observe(&mut self, next: Option<u64>) -> bool {
        std::mem::replace(&mut self.last, next) != next
    }
}

#[cfg(test)]
#[test]
fn change_cursor_coalesces_repeats_and_rechecks_after_loss() {
    let mut cursor = ChangeCursor::default();
    assert!(cursor.observe(Some(1)));
    assert!(!cursor.observe(Some(1)));
    assert!(cursor.observe(Some(2)));
    assert!(cursor.observe(None));
    assert!(!cursor.observe(None));
    assert!(cursor.observe(Some(2)));
}

/// A notification is only a hint to re-read. Never apply it as status.
/// A one-slot channel bounds wakeups while the UI is hidden or busy.
struct LiveControl {
    changes: Receiver<()>,
    updates: Sender<Ticketed<Update>>,
    ctx: egui::Context,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
impl Drop for LiveControl {
    fn drop(&mut self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Release);
    }
}
impl LiveControl {
    fn start(ctx: egui::Context, updates: Sender<Ticketed<Update>>) -> Self {
        let (tx, changes) = mpsc::sync_channel(1);
        let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let running = alive.clone();
        let wake = ctx.clone();
        // Read-only fallback polling remains active if notifications are unavailable.
        let _watcher = std::thread::Builder::new()
            .name("nextfo-change".into())
            .spawn(move || {
                use nextfo_service::protocol::{Request, Response};
                let mut cursor = ChangeCursor::default();
                #[cfg(windows)]
                let mut retry = None;
                while running.load(std::sync::atomic::Ordering::Acquire) {
                    #[cfg(windows)]
                    if retry.is_none_or(|at| std::time::Instant::now() >= at) {
                        if crate::backend::shared_display::watch(&running, || {
                            let _ = tx.try_send(());
                            wake.request_repaint();
                        }) {
                            return;
                        }
                        retry = Some(std::time::Instant::now() + std::time::Duration::from_secs(5));
                    }
                    let reply = nextfo_service::client::call_pipe(
                        Request::WaitChange {
                            after: cursor.last.unwrap_or(0),
                        },
                        &crate::backend::client_name(),
                    );
                    let sequence = match &reply {
                        Ok(Response::Change { sequence }) => Some(*sequence),
                        _ => None,
                    };
                    let changed = cursor.observe(sequence);
                    if changed && tx.try_send(()).is_ok() {
                        wake.request_repaint();
                    }
                    if matches!(reply, Err(nextfo_service::client::ClientError::Rejected(_))) {
                        std::thread::sleep(std::time::Duration::from_secs(5));
                        continue;
                    }
                    if sequence.is_none() {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                    } else if changed {
                        // Bound bursts on the watcher only. WaitChange will see
                        // the latest sequence when rearmed. Commands never wait.
                        std::thread::sleep(std::time::Duration::from_millis(250));
                    }
                }
            });
        Self {
            changes,
            updates,
            ctx,
            alive,
        }
    }
    fn release(&self, ticket: u64) -> bool {
        let tx = self.updates.clone();
        let ctx = self.ctx.clone();
        std::thread::Builder::new()
            .name("nextfo-emergency".into())
            .spawn(move || {
                let outcome = crate::backend::release_once(&mut PipeBackend);
                let _ = tx.send(Ticketed {
                    ticket,
                    value: Update::Outcome(outcome),
                });
                let _ = tx.send(Ticketed {
                    ticket,
                    value: Update::Status(crate::backend::poll_status(&mut PipeBackend)),
                });
                ctx.request_repaint();
            })
            .is_ok()
    }
}
impl NextfoApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        backend: BackendChoice,
        force_first_run: bool,
    ) -> Self {
        let ctx = cc.egui_ctx.clone();
        install_fonts(&ctx);
        setup_style(&ctx);

        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        let wake_ctx = ctx.clone();
        let live_tx = up_tx.clone();
        let sign_in = matches!(&backend, BackendChoice::SignIn);
        let real_backend = !matches!(&backend, BackendChoice::None);
        let backend_started = start_backend_worker(
            |work| {
                std::thread::Builder::new()
                    .name("nextfo-ui-worker".into())
                    .spawn(work)
                    .map(|_| ())
            },
            move || {
                let mut pipe = PipeBackend;
                let mut none = NoService;
                let backend: &mut dyn Backend = match backend {
                    BackendChoice::Pipe | BackendChoice::SignIn => &mut pipe,
                    BackendChoice::None => &mut none,
                };
                run_worker(
                    backend,
                    &job_rx,
                    &up_tx,
                    &|| wake_ctx.request_repaint(),
                    POLL_INTERVAL,
                );
            },
        );

        // Tray callbacks run on the UI thread's message loop; forward them
        // and wake `logic`, which also runs while the window is hidden.
        let (tray_tx, tray_rx) = mpsc::channel();
        let menu_tx = tray_tx.clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let _ = menu_tx.send(TrayMsg::Menu(e.id.0));
            menu_ctx.request_repaint();
        })));
        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if matches!(e, TrayIconEvent::DoubleClick { .. }) {
                let _ = tray_tx.send(TrayMsg::DoubleClick);
                click_ctx.request_repaint();
            }
        }));

        let meta_path = meta::meta_path(std::env::var_os("LOCALAPPDATA").as_deref());
        let saved_meta = load_meta(meta_path.as_deref());
        let mut vm = ViewModel::with_meta(saved_meta.clone());
        let marker = first_run::marker_path(std::env::var_os("LOCALAPPDATA").as_deref());
        let mut first_run = FirstRun::startup(
            first_run::needs_first_run(marker.as_deref(), force_first_run, &|p| p.exists()),
            real_backend,
            backend_started,
            guard_registration,
        );
        // No SetFront here: the saved id may be stale (the stored
        // subscription may have changed while the UI was closed), and
        // the worker must not connect through an id that was never
        // validated against the list it just read. The worker starts
        // with no front (straight to the VPS); only a front validated
        // by a Fronts reply is ever sent, via set_front. The list read
        // below is what validates the saved choice.
        // A missing service cannot validate saved choices until repair.
        let login = sign_in::Login::new(
            sign_in && backend_started && first_run.is_none(),
            &saved_meta,
        );
        if !login.waiting() && !first_run.as_ref().is_some_and(FirstRun::is_guard_repair) {
            queue_initial_fronts(backend_started, &job_tx, &mut vm);
        }
        let tray = Some(Tray::new(&vm));
        apply_backend_start(backend_started, &mut vm, &mut first_run);
        let (side_tx, side_rx) = mpsc::channel();

        Self {
            login,
            landing: Default::default(),
            exits: Default::default(),
            filter: Default::default(),
            watch: Default::default(),
            backend_started,
            vm,
            jobs: job_tx,
            live: (real_backend && backend_started)
                .then(|| LiveControl::start(ctx.clone(), live_tx)),
            accepted: None,
            updates: up_rx,
            tray_rx,
            tray,
            exiting: false,
            first_run,
            marker,
            side_tx,
            side_rx,
            sub_input: String::new(),
            pending_since: None,
            meta_path,
            saved_meta,
            #[cfg(test)]
            fixture_effects: None,
        }
    }

    fn persist_meta(&mut self) {
        #[cfg(test)]
        if self.suppress_fixture_effect("metadata") {
            return;
        }
        if self.vm.meta != self.saved_meta || self.login.save_failed {
            self.login.save_failed = !save_meta(self.meta_path.as_deref(), &self.vm.meta);
            self.saved_meta = self.vm.meta.clone();
        }
    }

    fn set_front(&self, front: Option<String>) {
        let _ = self.queue(Job::SetFront(front));
    }

    fn list_fronts(&mut self) {
        if !self.backend_started || self.first_run.is_some() {
            return;
        }
        // U-11: a list read is already in flight; coalesce instead of
        // queueing another serial read behind a long command. The
        // in-flight reply refreshes the same list.
        if self.vm.panel_busy() == Some(crate::model::PanelBusy::List) {
            self.vm.start_list();
            return;
        }
        // Only a newly acquired List busy belongs to this submission.
        // A rejected extra read cannot settle an existing owner.
        let owns_list = self.vm.panel_busy().is_none();
        let ticket = self.vm.ticket();
        let pending = self.vm.pending();
        self.vm.start_list();
        if self.queue(Job::Data(DataCall::ListFronts)).is_err()
            && owns_list
            && self.vm.accepts_ticket(ticket)
            && self.vm.panel_busy() == Some(crate::model::PanelBusy::List)
            && self.vm.pending() == pending
        {
            let _ = self
                .vm
                .apply_fronts(Err(crate::model::Failure::Unconfirmed));
        }
    }

    fn submit_panel_subscription(&mut self, _ctx: &egui::Context) {
        if !self.backend_started
            || self.first_run.is_some()
            || self.vm.view() != View::AccelPanel
            || self.vm.panel_busy().is_some()
            || self.vm.pending().is_some()
        {
            return;
        }
        let ticket = self.vm.ticket();
        let input = std::mem::take(&mut self.sub_input);
        // Some proves this submission just acquired Subscribe busy.
        if let Some(url) = self.vm.panel_subscribe(&input) {
            self.stop_watch();
            #[cfg(all(test, feature = "subscription-input-harness"))]
            subscription_input_harness::submitted(_ctx, &input);
            if self.queue(Job::Data(DataCall::Subscribe(url))).is_err() {
                self.vm.panel_subscription_not_queued(ticket);
            }
        }
    }

    fn pick_file(&mut self, ctx: &egui::Context) {
        self.pick_file_with(ctx, Self::spawn_picker);
    }

    fn pick_file_with<E>(
        &mut self,
        ctx: &egui::Context,
        start: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), E>,
    ) {
        if self.try_pick_file_with(ctx, start).is_err() {
            self.vm.panel_picker_start_failed();
        }
    }

    fn spawn_picker(work: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
        std::thread::Builder::new()
            .name("nextfo-ui-pick".into())
            .spawn(work)
            .map(|_| ())
    }

    fn try_pick_file(&self, ctx: &egui::Context) -> Result<(), ()> {
        self.try_pick_file_with(ctx, Self::spawn_picker)
    }

    fn try_pick_file_with<E>(
        &self,
        ctx: &egui::Context,
        start: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), E>,
    ) -> Result<(), ()> {
        #[cfg(test)]
        if self.suppress_fixture_effect("file_dialog") {
            return Ok(());
        }
        let tx = self.side_tx.clone();
        let wake = ctx.clone();
        let lang = self.vm.lang;
        let ticket = self.vm.ticket();
        let subscription = self
            .first_run
            .as_ref()
            .map_or(self.vm.view() == View::AccelPanel, |f| {
                f.step() == Step::Accel
            });
        first_run::start_picker_worker(
            start,
            Box::new(move || {
                let _ = tx.send(SideMsg::Picked {
                    ticket,
                    path: pick_local_file(lang, subscription),
                });
                wake.request_repaint();
            }) as Box<dyn FnOnce() + Send>,
        )
    }

    /// Performs what first run asked for.
    fn perform(&mut self, ctx: &egui::Context, action: Action) {
        #[cfg(test)]
        if self.suppress_fixture_effect("first_run_action") {
            return;
        }
        if !self.backend_started && !matches!(action, Action::Install | Action::PickExitFile) {
            if matches!(action, Action::Subscribe(_)) {
                self.sub_input.clear();
            }
            if let Some(fr) = &mut self.first_run {
                fr.backend_not_started();
            }
            return;
        }
        match action {
            Action::Install => {
                let tx = self.side_tx.clone();
                let wake = ctx.clone();
                let started = start_install_worker(
                    |work| {
                        std::thread::Builder::new()
                            .name("nextfo-ui-install".into())
                            .spawn(work)
                            .map(|_| ())
                    },
                    move || {
                        let result = match std::env::current_exe() {
                            Ok(exe) => install_guard(&ShellRunas, &exe, &cli_looks_valid),
                            Err(_) => Err(InstallError::CliMissing),
                        };
                        let _ = tx.send(SideMsg::Installed(result));
                        wake.request_repaint();
                    },
                );
                if let Err(error) = started {
                    self.handle_side(ctx, SideMsg::Installed(Err(error)));
                }
            }
            Action::PickExitFile | Action::PickSubscription => {
                if self.try_pick_file(ctx).is_err() {
                    if let Some(fr) = &mut self.first_run {
                        fr.picker_start_failed();
                    }
                }
            }
            Action::Import(path) => {
                self.landing.note_import_path(&path);
                if self
                    .queue(Job::Data(DataCall::Import(
                        path.to_string_lossy().into_owned(),
                    )))
                    .is_err()
                {
                    if let Some(fr) = &mut self.first_run {
                        fr.import_finished(Err(crate::model::Failure::Unconfirmed));
                    }
                }
            }
            Action::ImportSubscription(path) => {
                if self
                    .queue(Job::Data(DataCall::ImportSubscription(
                        path.to_string_lossy().into_owned(),
                    )))
                    .is_err()
                {
                    if let Some(fr) = &mut self.first_run {
                        let _ = fr.subscribe_finished(Err(crate::model::Failure::Unconfirmed));
                    }
                }
            }
            Action::Subscribe(url) => {
                self.sub_input.clear();
                if self
                    .queue(Job::Data(DataCall::Subscribe(Some(SecretUrl(url)))))
                    .is_err()
                {
                    if let Some(fr) = &mut self.first_run {
                        let _ = fr.subscribe_finished(Err(crate::model::Failure::Unconfirmed));
                    }
                }
            }
            Action::ListFronts => {
                if self.queue(Job::Data(DataCall::ListFronts)).is_err() {
                    if let Some(fr) = &mut self.first_run {
                        fr.fronts_finished(Err(crate::model::Failure::Unconfirmed));
                    }
                }
            }
            Action::Connect(front) => {
                // Experimental two-hop only when a node was chosen; the
                // default is straight to the VPS.
                self.vm.meta.front_ref = front.clone();
                self.persist_meta();
                self.set_front(front);
                self.send(Command::Connect);
                // First run completes in handle_outcome, only when the
                // connect outcome arrives: the marker is written there.
            }
        }
    }

    fn handle_side(&mut self, ctx: &egui::Context, msg: SideMsg) {
        if matches!(&msg, SideMsg::Picked { ticket, .. } if !self.vm.accepts_ticket(*ticket)) {
            return;
        }
        let Some(fr) = &mut self.first_run else {
            // The exit panel's 「重新导入文件」.
            if let SideMsg::Picked { ticket, path } = msg {
                // Settle only the independent picker; no import is submitted.
                if !self.backend_started {
                    self.vm.panel_picked(None);
                    return;
                }
                let pending = self.vm.pending();
                // Some proves this result just acquired Import from Pick.
                if let Some(path) = self.vm.panel_picked(path) {
                    self.stop_watch();
                    if self.vm.view() == View::AccelPanel {
                        if self
                            .queue(Job::Data(DataCall::ImportSubscription(
                                path.to_string_lossy().into_owned(),
                            )))
                            .is_err()
                        {
                            self.vm.panel_subscription_not_queued(ticket);
                        }
                        return;
                    }
                    self.landing.note_import_path(&path);
                    if self
                        .queue(Job::Data(DataCall::Import(
                            path.to_string_lossy().into_owned(),
                        )))
                        .is_err()
                        && self.vm.accepts_ticket(ticket)
                        && self.vm.panel_busy() == Some(crate::model::PanelBusy::Import)
                        && self.vm.pending() == pending
                    {
                        self.vm
                            .panel_imported(Err(crate::model::Failure::Unconfirmed), now());
                    }
                }
            }
            return;
        };
        let action = match msg {
            SideMsg::Installed(result) => {
                let ok = result.is_ok();
                fr.install_finished(result);
                if ok {
                    let _ = self.queue(Job::StartupRefresh(std::time::Instant::now()));
                }
                None
            }
            SideMsg::Picked { path, .. } => fr.file_picked(path),
        };
        if let Some(a) = action {
            self.perform(ctx, a);
        }
    }

    fn handle_data_reply(&mut self, ctx: &egui::Context, reply: DataReply) {
        // Do not let an old observation snapshot follow a replaced store.
        self.filter = Default::default();
        let t = now();
        if let DataReply::Imported(result) = &reply {
            if !self.first_run.as_ref().map_or(
                self.vm.panel_busy() == Some(crate::model::PanelBusy::Import),
                |fr| fr.busy() == Some(Busy::Import),
            ) {
                return;
            }
            self.landing.imported(result);
        }
        if let Some(fr) = &mut self.first_run {
            let mut action = None;
            match reply {
                DataReply::Imported(r) => {
                    fr.import_finished(r.clone());
                    if let (Ok(summary), Some(e)) = (&r, fr.exit()) {
                        self.vm.record_import(Some(e.file_name.clone()), summary, t);
                    }
                }
                DataReply::Subscribed(r) => {
                    self.vm.record_subscription(&r, t);
                    action = fr.subscribe_finished(r);
                }
                DataReply::Fronts(r) => {
                    fr.fronts_finished(r.clone());
                    if let Some(f) = self.vm.apply_fronts(r) {
                        self.set_front(f);
                    }
                }
            }
            if let Some(a) = action {
                self.perform(ctx, a);
            }
        } else {
            match reply {
                DataReply::Imported(r) => {
                    if r.is_ok() {
                        self.exits.shown = None;
                        self.vm.meta.route_exit = None;
                        self.vm.meta.route_saved = None;
                    }
                    self.vm.panel_imported(r, t)
                }
                DataReply::Subscribed(r) => {
                    #[cfg(all(test, feature = "subscription-input-harness"))]
                    subscription_input_harness::completed(ctx, r.is_ok());
                    if self.vm.panel_subscribed(r, t) {
                        self.exits.routes.after_import =
                            self.vm.view() == View::AccelPanel && !self.exits.routes.details;
                        self.list_fronts();
                    }
                }
                DataReply::Fronts(r) => {
                    if let Some(f) = self.vm.apply_fronts(r) {
                        self.set_front(f);
                    }
                    self.routes_loaded();
                }
            }
        }
        self.persist_meta();
    }

    fn queue(&self, value: Job) -> Result<(), std::sync::mpsc::SendError<Ticketed<Job>>> {
        if !self.backend_started {
            return Err(std::sync::mpsc::SendError(Ticketed {
                ticket: self.vm.ticket(),
                value,
            }));
        }
        #[cfg(test)]
        if self.suppress_fixture_effect("job") {
            return Ok(());
        }
        self.jobs.send(Ticketed {
            ticket: self.vm.ticket(),
            value,
        })
    }
    /// Queues a command for the worker. Returns true only when the
    /// job actually entered the local channel; a rejected command is
    /// settled here and never reaches the service.
    fn send(&mut self, cmd: Command) -> bool {
        self.login.cancel();
        if !matches!(cmd, Command::Check | Command::OpenLogDir) || self.watch.pending {
            self.stop_watch();
        }
        if !self.backend_started {
            return false;
        }
        let Some(ticket) = self.vm.start_with_first_run(cmd, self.first_run.as_mut()) else {
            return false;
        };
        if self.queue(Job::Run(cmd)).is_ok() {
            return true;
        }
        if self.first_run.is_none() {
            self.vm.command_not_queued(ticket, cmd);
        } else if cmd == Command::Connect
            && self.vm.accepts_ticket(ticket)
            && self.vm.pending() == Some(Command::Connect)
        {
            if let Some(fr) = self
                .first_run
                .as_mut()
                .filter(|fr| fr.step() == Step::Ready && fr.busy() == Some(Busy::Connect))
            {
                self.vm.command_not_queued(ticket, cmd);
                let _ = fr.connect_finished(&Outcome::Failed(
                    Command::Connect,
                    crate::model::Failure::Unconfirmed,
                ));
            }
        }
        false
    }

    /// A fresh entry into the protected state runs one egress check
    /// automatically, once, when nothing else is in flight. First
    /// run owns the connect flow until it finishes; the check is
    /// still owed and fires once the main window takes over. If the
    /// local job channel rejects the check before queueing, the debt
    /// is restored for a later tick instead of being lost (U-7); a
    /// rejected manual check never arms this debt.
    fn fire_auto_check(&mut self) {
        if self.backend_started
            && self.first_run.is_none()
            && self.vm.take_auto_check()
            && !self.send(Command::Check)
        {
            self.vm.rearm_auto_check();
        }
    }

    fn release_action(&self) -> Option<Key> {
        // A queued UI click is not admission. Only interrupt a command after
        // the service has acknowledged it on this ticket.
        if self.live.is_some()
            && self.backend_started
            && !self.exiting
            && self.first_run.is_none()
            && self.vm.view() == View::Main
            && self.vm.overlay().is_none()
            && self
                .accepted
                .is_some_and(|(ticket, id)| id != 0 && self.vm.accepts_ticket(ticket))
            && matches!(
                self.vm.pending(),
                Some(Command::Connect | Command::Retry | Command::Disconnect)
            )
        {
            return Some(Key::CancelAndRelease);
        }
        use crate::model::{BlockKind, Resident};
        if !self.backend_started
            || self.exiting
            || self.first_run.is_some()
            || self.vm.view() != View::Main
            || !self.vm.unlock_available()
            || !self.vm.first_run_connect_enabled()
            || self.watch.pending
        {
            return None;
        }
        match self.vm.resident() {
            Some(Resident::Protected) => Some(Key::ReleaseNow),
            Some(Resident::Blocked(kind)) if kind != BlockKind::GuardUnreadable => {
                Some(Key::ReleaseBlocked)
            }
            _ => None,
        }
    }
    fn release_now(&mut self) {
        if self.release_action().is_none() {
            return;
        }
        self.login.cancel();
        self.stop_watch();
        if let Some(ticket) = self.vm.start_ticketed(Command::Unlock) {
            self.accepted = None;
            let started = match &self.live {
                Some(live) => live.release(ticket),
                None => self.queue(Job::ReleaseProtection).is_ok(),
            };
            if !started {
                self.vm.command_not_queued(ticket, Command::Unlock);
            }
        }
    }

    fn submit_unlock(&mut self) {
        if !self.backend_started {
            return;
        }
        let Some(cmd) = self.vm.confirm_unlock() else {
            return;
        };
        if self.first_run.is_none() {
            self.send(cmd);
            return;
        }
        if let Some(ticket) = self.vm.start_with_first_run(cmd, self.first_run.as_mut()) {
            if self.queue(Job::Run(cmd)).is_err() {
                self.unlock_not_queued(ticket);
            }
        }
    }

    /// Only the newly owned, confirmed FirstRun unlock rejected locally is settled.
    /// This is not an unlock outcome or evidence about an earlier service request.
    fn unlock_not_queued(&mut self, ticket: u64) {
        if self.first_run.is_some()
            && self.vm.accepts_ticket(ticket)
            && self.vm.pending() == Some(Command::Unlock)
            && self
                .vm
                .overlay()
                .is_some_and(|overlay| overlay.confirm_enabled())
        {
            self.vm.command_not_queued(ticket, Command::Unlock);
        }
    }

    fn submit_cleanup(&mut self) {
        if !self.backend_started {
            return;
        }
        if let Some(ticket) = self.vm.confirm_cleanup(self.first_run.as_mut()) {
            self.stop_watch();
            if self.queue(Job::Cleanup).is_err()
                && self.vm.accepts_ticket(ticket)
                && self.vm.pending() == Some(Command::Disconnect)
            {
                self.vm.command_not_queued(ticket, Command::Disconnect);
            }
        }
    }

    fn refresh(&self) {
        if !self.backend_started {
            return;
        }
        let _ = self.queue(Job::Refresh);
    }

    fn show_window(ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn exit_ui(&mut self, ctx: &egui::Context) {
        self.stop_watch();
        // Closes only the UI process. The block is the service's business
        // and stays after shutdown, restart or a crash.
        self.exiting = true;
        let _ = self.queue(Job::Stop);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn handle_status(&mut self, status: Result<StatusReport, crate::model::Failure>) {
        if let Some(fr) = &mut self.first_run {
            use nextfo_service::startup_trace::{mark, Stage};
            let waiting = fr.step() == Step::Guard;
            fr.on_service(status.as_ref().ok());
            if waiting {
                let advanced = fr.step() == Step::Promise;
                mark(Stage::StatusAccepted, advanced);
                if advanced {
                    mark(Stage::UiAdvanced, true);
                }
            }
            // Only the existing guard readiness check can advance to Promise.
            // A returning user already completed the remaining steps.
            if fr.is_guard_repair() && fr.step() == Step::Promise {
                self.first_run = None;
                self.list_fronts();
            }
        }
        if self.vm.apply_poll(status) {
            self.filter.manual = None;
        }
    }

    fn handle_outcome(&mut self, outcome: Outcome) {
        if matches!(outcome, Outcome::Failed(_, crate::model::Failure::Unknown)) {
            self.stop_watch();
        }
        if let Outcome::LogDir(path) = &outcome {
            #[cfg(test)]
            if self.suppress_fixture_effect("explorer") {
                return;
            }
            let p = std::path::Path::new(path);
            if p.is_absolute() && p.is_dir() {
                let _ = std::process::Command::new("explorer.exe").arg(p).spawn();
            }
        }
        let finished_first_run = match &mut self.first_run {
            Some(fr) => fr.connect_finished(&outcome),
            None => false,
        };
        if self.vm.apply_outcome(outcome, now()) {
            // A tray update stored a new copy: the opaque ids changed.
            self.list_fronts();
        }
        if finished_first_run {
            // The wizard already verified a landing. Do not add another
            // startup read between Connect and its protected check.
            self.landing.finish_wizard();
            if let Some(m) = &self.marker {
                write_marker(m);
            }
            self.first_run = None;
        }
        self.persist_meta();
    }

    fn run_main_action(&mut self, action: MainAction) {
        match action {
            MainAction::Send(cmd) => {
                self.send(cmd);
            }
            MainAction::Refresh => self.refresh(),
            MainAction::AbandonWait => {
                self.vm.abandon_wait();
                self.refresh();
            }
        }
    }

    fn failure_line(&self, ui: &mut egui::Ui) {
        // A failed front-list read is shown here too when no command
        // failure takes precedence.
        if let Some(f) = self.vm.dashboard_failure() {
            let lang = self.vm.lang;
            let text = match f.code() {
                Some(code) => format!("{} ({code})", f.key().text(lang)),
                None => f.key().text(lang).to_string(),
            };
            ui.label(RichText::new(text).size(12.0).color(c(palette::OCHRE_RED)));
        }
    }

    fn panel_header(&mut self, ui: &mut egui::Ui, title: Key) {
        let lang = self.vm.lang;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(title.text(lang))
                    .size(24.)
                    .strong()
                    .color(c(palette::INK)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let back = egui::Button::new(Key::PanelBack.text(lang));
                if ui
                    .add_enabled(self.vm.panel_busy().is_none(), back)
                    .clicked()
                {
                    if self.exits.routes.details {
                        self.exits.routes.details = false;
                        self.vm.show(View::AccelPanel);
                    } else {
                        self.vm.show(View::Main);
                    }
                }
            });
        });
        ui.add_space(10.);
    }
    fn panel_status(&self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        if self.vm.panel_busy().is_some() {
            ui.label(
                RichText::new(Key::FrBusy.text(lang))
                    .size(12.0)
                    .color(c(palette::MUTED)),
            );
        }
        if let Some(p) = self.vm.panel_problem() {
            let text = match p.code() {
                Some(code) => format!("{} ({code})", p.key().text(lang)),
                None => p.key().text(lang).to_string(),
            };
            ui.label(RichText::new(text).size(12.0).color(c(palette::OCHRE_RED)));
        } else if let Some(f) = self.vm.list_failure() {
            // The same failure the main window shows; the panel only
            // repeats it when it has no problem of its own.
            let text = match f.code() {
                Some(code) => format!("{} ({code})", f.key().text(lang)),
                None => f.key().text(lang).to_string(),
            };
            ui.label(RichText::new(text).size(12.0).color(c(palette::OCHRE_RED)));
        }
    }

    /// 「落地（出口）」: file name, protocol, import time, 「重新导入文件」, the
    /// subscription import, caller's exit list and VPS-operator line.
    fn exit_panel(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        self.panel_header(ui, Key::ExitPanelTitle);
        let m = self.vm.meta.clone();
        let present = m.landing_file.is_some() || m.landing_protocol.is_some();
        let label = if present {
            Key::FrChooseAgain
        } else {
            Key::FrChooseFile
        };
        let idle = self.landing_idle() && !self.landing.waiting();
        let check = self.secondary_action(SecondaryAction::Send(Command::Check));
        let mut choose = false;
        let mut reload = false;
        let mut test = false;
        panel_footer(
            ui,
            |ui| {
                self.exits_ui(ui, lang);
                ui.separator();
                let dash = t(Key::RowEmpty);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(t(Key::LandingFile)).strong().size(16.));
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.), egui::Sense::hover());
                    let color = if present {
                        c(palette::TEAL)
                    } else {
                        c(palette::STONE)
                    };
                    ui.painter().circle_filled(r.center(), 3.5, color);
                });
                card(ui, |ui| {
                    kv_row(
                        ui,
                        t(Key::FrFileName),
                        m.landing_file.as_deref().unwrap_or(t(if present {
                            Key::LandingStored
                        } else {
                            Key::MetaNoFile
                        })),
                    );
                    kv_row(
                        ui,
                        t(Key::FrProtocol),
                        m.landing_protocol.as_deref().unwrap_or(dash),
                    );
                    kv_row(
                        ui,
                        t(Key::ImportTime),
                        m.landing_imported_at
                            .map(local_time)
                            .as_deref()
                            .unwrap_or(dash),
                    );
                });
                ui.label(
                    RichText::new(format!(
                        "{}  {}",
                        t(Key::ExitPanelBody),
                        t(Key::ExitPanelNext)
                    ))
                    .size(12.)
                    .color(c(palette::MUTED)),
                );
                card(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(32.), egui::Sense::hover());
                        draw_glyph(
                            ui.painter(),
                            r.center(),
                            26.,
                            Glyph::Server,
                            c(palette::TEAL),
                        );
                        ui.label(RichText::new(t(Key::CardExit)).strong().size(17.));
                        if let Some(exit) = self.vm.exit_card() {
                            let mut reply = t(exit.result).to_owned();
                            if let Some(cc) = exit.country {
                                reply.push_str(" · ");
                                reply.push_str(cc.as_str());
                            }
                            ui.label(RichText::new(reply).color(c(palette::MUTED)));
                        } else {
                            ui.label(t(Key::CardUnchecked));
                        }
                    });
                    ui.add_space(4.);
                    ui.label(
                        RichText::new(t(Key::FooterProtected))
                            .size(13.)
                            .color(c(palette::MUTED)),
                    );
                });
                ui.add_space(14.);
                self.landing.feedback(ui, lang);
                self.panel_status(ui);
            },
            |ui| {
                ui.horizontal(|ui| {
                    let size = Vec2::new(
                        (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.,
                        42.,
                    );
                    choose = ui
                        .add_enabled(idle, action_button(t(label), size, true))
                        .clicked();
                    reload = ui
                        .add_enabled(idle, action_button(t(Key::LandingReload), size, false))
                        .clicked();
                    test = ui
                        .add_enabled(
                            idle && check.enabled,
                            action_button(t(Key::TestExit), size, false),
                        )
                        .clicked();
                });
            },
        );
        if choose && self.vm.panel_pick() {
            self.pick_file(ui.ctx());
        }
        if reload {
            self.read_landing();
        }
        if test && check.enabled {
            self.send(Command::Check);
        }
    }

    fn accel_panel(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        self.panel_header(ui, Key::AccelPanelTitle);
        let m = self.vm.meta.clone();
        let idle = self.backend_started
            && self.vm.panel_busy().is_none()
            && self.vm.pending().is_none()
            && !self.front_waiting();
        #[cfg(all(test, feature = "subscription-input-harness"))]
        subscription_input_harness::prefill(ui.ctx(), idle, &mut self.sub_input);
        let mut update = false;
        let mut import = false;
        panel_footer(
            ui,
            |ui| {
                card(ui, |ui| {
                    let saved = if m.has_subscription() {
                        t(Key::FrontSaved)
                    } else {
                        t(Key::MetaNoSub)
                    };
                    let dash = t(Key::RowEmpty);
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(26.), egui::Sense::hover());
                        let color = if m.sub_failed {
                            c(palette::OCHRE_RED)
                        } else if m.has_subscription() {
                            c(palette::TEAL)
                        } else {
                            c(palette::STONE)
                        };
                        draw_glyph(ui.painter(), r.center(), 21., Glyph::Clock, color);
                        ui.label(RichText::new(t(Key::ActAccel)).size(16.).strong());
                        ui.label(RichText::new(saved).size(13.).color(color));
                    });
                    ui.separator();
                    kv_row(
                        ui,
                        t(Key::AccelNodes),
                        m.sub_usable
                            .map(|n| n.to_string())
                            .as_deref()
                            .unwrap_or(dash),
                    );
                    kv_row(
                        ui,
                        t(Key::AccelUpdated),
                        m.sub_updated_at.map(local_time).as_deref().unwrap_or(dash),
                    );
                });
                if m.sub_failed {
                    ui.label(
                        RichText::new(t(Key::SubFailed))
                            .size(13.)
                            .color(c(palette::OCHRE_TEXT)),
                    );
                }
                ui.add_space(5.);
                ui.label(
                    RichText::new(t(Key::AccelInputHint))
                        .size(12.)
                        .color(c(palette::MUTED)),
                );
                ui.add_enabled(
                    idle,
                    egui::TextEdit::singleline(&mut self.sub_input)
                        .password(true)
                        .hint_text("https://…")
                        .desired_width(ui.available_width())
                        .margin(Margin::symmetric(10, 8)),
                );
                self.panel_status(ui);
                self.watch_controls(ui, idle);
                ui.add_space(5.);
                let chosen = m.front_ref.as_deref();
                if self.vm.fronts().is_some_and(|list| !list.fronts.is_empty()) {
                    self.observation_controls(ui, idle);
                    self.front_check_controls(ui, idle);
                }
                if let Some(pick) =
                    front_radios(ui, lang, self.vm.fronts(), chosen, idle, &self.filter)
                {
                    if self.vm.select_front(pick) {
                        self.filter.manual = None;
                        self.stop_watch();
                        self.set_front(self.vm.meta.front_ref.clone());
                        self.persist_meta();
                    }
                }
            },
            |ui| {
                ui.horizontal(|ui| {
                    let size = Vec2::new(
                        (ui.available_width() - ui.spacing().item_spacing.x) / 2.,
                        42.,
                    );
                    let b = ui.add_enabled(idle, action_button(t(Key::FrUpdateSub), size, true));
                    #[cfg(all(test, feature = "subscription-input-harness"))]
                    subscription_input_harness::update_rect(ui.ctx(), b.rect);
                    update = b.clicked();
                    import = ui
                        .add_enabled(idle, action_button(t(Key::ImportSubscription), size, false))
                        .clicked();
                });
            },
        );
        if import && self.vm.panel_pick_subscription() {
            self.pick_file(ui.ctx());
        }
        if update {
            self.submit_panel_subscription(ui.ctx());
        }
    }

    fn unlock_overlay(&mut self, ctx: &egui::Context) {
        if self.vm.overlay().is_none() {
            return;
        }
        let lang = self.vm.lang;
        let failure = self.vm.last_failure();
        let waiting = self.vm.unlock_waiting();
        let cancel_key = self.vm.unlock_cancel_key();
        let mut cancel = false;
        let mut confirm = false;
        let modal = egui::Modal::new(Id::unique("nextfo-unlock"))
            .backdrop_color(Color32::from_black_alpha(184))
            .frame(overlay_frame())
            .show(ctx, |ui| {
                ui.set_width(DIALOG_WIDTH);
                ui.spacing_mut().item_spacing.y = 10.;
                let Some(overlay) = self.vm.overlay_mut() else {
                    return;
                };
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(34.), egui::Sense::hover());
                    draw_glyph(ui.painter(), r.center(), 26., Glyph::Lock, c(palette::TEAL));
                    ui.label(
                        RichText::new(Key::UnlockTitle.text(lang))
                            .size(18.0)
                            .strong(),
                    );
                });
                ui.label(Key::UnlockBody.text(lang));
                ui.add_space(6.0);
                let ack_response = ui.add_enabled_ui(!waiting, |ui| {
                    ui.checkbox(overlay.acknowledged_mut(), Key::UnlockAck.text(lang))
                });
                #[cfg(test)]
                ui_submit_integration_tests::record_hit(
                    ui,
                    ui_submit_integration_tests::Control::Ack,
                    &ack_response.inner,
                );
                let _ = ack_response;
                ui.add_space(6.0);
                let enabled = !waiting && overlay.confirm_enabled();
                ui.horizontal(|ui| {
                    let size = Vec2::new(
                        (ui.available_width() - ui.spacing().item_spacing.x) / 2.,
                        40.,
                    );
                    let cancel_btn = action_button(cancel_key.text(lang), size, false);
                    let cancel_resp = ui.add_enabled(!waiting, cancel_btn);
                    if overlay.take_initial_focus()
                        && overlay.default_focus() == OverlayButton::Cancel
                    {
                        cancel_resp.request_focus();
                    }
                    if cancel_resp.has_focus() {
                        ui.painter().rect_stroke(
                            cancel_resp.rect.expand(2.0),
                            CornerRadius::same(5),
                            Stroke::new(2.0, c(palette::FOCUS_BLUE)),
                            StrokeKind::Outside,
                        );
                    }
                    if cancel_resp.clicked() {
                        cancel = true;
                    }
                    let confirm_btn = action_button(Key::UnlockConfirm.text(lang), size, true);
                    let response = ui.add_enabled(enabled, confirm_btn);
                    #[cfg(test)]
                    ui_submit_integration_tests::record_hit(
                        ui,
                        ui_submit_integration_tests::Control::Submit,
                        &response,
                    );
                    if response.clicked() {
                        confirm = true;
                    }
                });
                if let Some(hint) = if waiting {
                    Some(Key::UnlockWaiting)
                } else {
                    overlay.hint()
                } {
                    ui.label(
                        RichText::new(hint.text(lang))
                            .size(11.0)
                            .color(c(palette::MUTED)),
                    );
                }
                if let Some(f) = failure {
                    ui.label(
                        RichText::new(f.key().text(lang))
                            .size(12.0)
                            .color(c(palette::OCHRE_RED)),
                    );
                }
            });
        if cancel || modal.should_close() {
            self.vm.cancel_unlock();
        } else if confirm && self.backend_started {
            self.submit_unlock();
        }
    }
    fn cleanup_overlay(&mut self, ctx: &egui::Context) {
        if self.vm.cleanup_confirmation().is_none() {
            return;
        }
        let lang = self.vm.lang;
        let eligible = self.vm.cleanup_ready();
        let mut cancel = false;
        let mut confirm = false;
        let modal = egui::Modal::new(Id::unique("nextfo-cleanup-confirmation"))
            .backdrop_color(Color32::from_black_alpha(184))
            .frame(overlay_frame())
            .show(ctx, |ui| {
                ui.set_width(DIALOG_WIDTH);
                ui.spacing_mut().item_spacing.y = 10.;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(34.), egui::Sense::hover());
                    draw_glyph(
                        ui.painter(),
                        r.center(),
                        26.,
                        Glyph::Folder,
                        c(palette::TEAL),
                    );
                    ui.heading(Key::DiagCleanupTitle.text(lang));
                });
                ui.label(Key::DiagPolicy.text(lang));
                let Some(consent) = self.vm.cleanup_confirmation_mut() else {
                    return;
                };
                ui.checkbox(
                    consent.acknowledged_mut(),
                    Key::DiagCleanupConsent.text(lang),
                );
                ui.horizontal(|ui| {
                    let size = Vec2::new(
                        (ui.available_width() - ui.spacing().item_spacing.x) / 2.,
                        40.,
                    );
                    let response = ui.add(action_button(
                        Key::DiagCleanupCancel.text(lang),
                        size,
                        false,
                    ));
                    if consent.take_initial_focus() {
                        response.request_focus();
                    }
                    if response.has_focus() {
                        ui.painter().rect_stroke(
                            response.rect.expand(2.0),
                            CornerRadius::same(5),
                            Stroke::new(2.0, c(palette::FOCUS_BLUE)),
                            StrokeKind::Outside,
                        );
                    }
                    cancel = response.clicked();
                    confirm = ui
                        .add_enabled(
                            eligible && consent.confirm_enabled(),
                            action_button(Key::DiagCleanup.text(lang), size, true),
                        )
                        .clicked();
                });
            });
        if cancel || modal.should_close() {
            self.vm.cancel_cleanup();
        } else if confirm {
            self.submit_cleanup();
        }
    }
}

#[cfg(test)]
#[path = "native_layout_fixture.rs"]
mod native_layout_fixture;

#[derive(Clone, Copy)]
enum DiagnosticAction {
    Copy,
    Refresh,
    Cleanup,
}
type DiagnosticGeometry = (egui::Rect, egui::Rect, Vec<egui::Rect>, bool);
#[path = "dashboard_diagnostics.rs"]
mod dashboard_diagnostics;
#[cfg(test)]
use dashboard_diagnostics::draw_diagnostic_content;

/// A full-width button; returns true when clicked.
fn wide_button(ui: &mut egui::Ui, text: &str, fill: Rgb, enabled: bool) -> bool {
    let width = ui.available_width();
    let button = egui::Button::new(
        RichText::new(text)
            .size(15.0)
            .strong()
            .color(Color32::WHITE),
    )
    .fill(c(fill))
    .stroke(thin_stroke(1.0, c(fill)))
    .corner_radius(CornerRadius::same(22))
    .min_size(Vec2::new(width, 44.0));
    ui.vertical_centered(|ui| ui.add_enabled(enabled, button))
        .inner
        .clicked()
}

/// A full-width outline button; returns true when clicked.
fn outline_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    let width = ui.available_width();
    let button = egui::Button::new(RichText::new(text).size(14.0).color(c(palette::INK)))
        .fill(Color32::WHITE)
        .stroke(border())
        .corner_radius(CornerRadius::same(20))
        .min_size(Vec2::new(width, 40.0));
    ui.vertical_centered(|ui| ui.add_enabled(enabled, button))
        .inner
        .clicked()
}

fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(c(palette::CARD))
        .stroke(border())
        .shadow(egui::epaint::Shadow {
            offset: [0, 2],
            blur: 6,
            spread: 0,
            color: Color32::from_black_alpha(40),
        })
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// The node radio list with 「不使用加速（直连 VPS）」 first and the 「实验」
/// label. Returns the clicked choice (`Some(None)` = no acceleration).
fn front_radios(
    ui: &mut egui::Ui,
    lang: Lang,
    fronts: Option<&FrontsView>,
    chosen: Option<&str>,
    enabled: bool,
    filter: &observation_filter::Filter,
) -> Option<Option<String>> {
    let t = |k: Key| k.text(lang);
    let mut pick = None;
    ui.horizontal(|ui| {
        ui.label(RichText::new(t(Key::FrPickFront)).strong());
        ui.label(
            RichText::new(format!("[{}]", t(Key::AccelExperimental)))
                .size(11.0)
                .color(c(palette::OCHRE_TEXT)),
        );
    });
    ui.label(
        RichText::new(t(Key::AccelChoiceNote))
            .size(11.0)
            .color(c(palette::MUTED)),
    );
    // Both panels scroll above a pinned footer. Reserve several rows even
    // when the fields above the list consume most of the outer viewport.
    const LIST_HEIGHT: f32 = 180.;
    egui::ScrollArea::vertical()
        .min_scrolled_height(LIST_HEIGHT)
        .max_height(LIST_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                if ui.radio(chosen.is_none(), t(Key::AccelNone)).clicked() {
                    pick = Some(None);
                }
                match fronts {
                    Some(list) => {
                        let rows = filter.rows(list, chosen, std::time::Instant::now());
                        if filter.empty(&rows) {
                            ui.label(t(Key::FilterEmpty));
                        }
                        for (f, band) in rows {
                            let mut text = format!("{} · {}", f.name, f.protocol);
                            if let Some(label) = filter.label(band) {
                                text.push_str(" · ");
                                text.push_str(t(label));
                            }
                            if ui.radio(chosen == Some(f.id.as_str()), text).clicked() {
                                pick = Some(Some(f.id.clone()));
                            }
                        }
                        if list.unlisted > 0 {
                            ui.label(
                                RichText::new(format!(
                                    "+{} {}",
                                    list.unlisted,
                                    t(Key::AccelUnlisted)
                                ))
                                .size(11.0)
                                .color(c(palette::MUTED)),
                            );
                        }
                    }
                    None => {
                        ui.label(
                            RichText::new(t(Key::AccelNoList))
                                .size(11.0)
                                .color(c(palette::MUTED)),
                        );
                    }
                }
            });
        });
    pick
}

fn kv_row(ui: &mut egui::Ui, key: &str, value: &str) {
    let width = ui.available_width();
    let key_width = 100.0;
    let value_width = (width - key_width - ui.spacing().item_spacing.x).max(0.0);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(key_width, 0.0),
            Layout::top_down(Align::Min),
            |ui| {
                ui.add(egui::Label::new(RichText::new(key).color(c(palette::MUTED))).wrap());
            },
        );
        ui.allocate_ui_with_layout(
            Vec2::new(value_width, 0.0),
            Layout::top_down(Align::Max),
            |ui| {
                ui.add(egui::Label::new(RichText::new(value).color(c(palette::INK))).wrap());
            },
        );
    });
}

/// The list owns its experimental label once it is actually visible.
/// Before that, keep the same warning in the existing optional badge.
fn first_run_heading_badge(step: Step, lang: Lang, front_choices_visible: bool) -> Option<String> {
    step.badge().map(|key| {
        if step == Step::Accel && !front_choices_visible {
            format!(
                "[{} · {}]",
                key.text(lang),
                Key::AccelExperimental.text(lang)
            )
        } else {
            format!("[{}]", key.text(lang))
        }
    })
}

/// Keep long translated headings inside the first-run content width.
/// A separate badge row cannot increase the title's horizontal minimum size.
fn draw_first_run_heading(
    ui: &mut egui::Ui,
    lang: Lang,
    step: Step,
    front_choices_visible: bool,
) -> (egui::Rect, Option<egui::Rect>) {
    let title = ui
        .add(
            egui::Label::new(
                RichText::new(step.title().text(lang))
                    .size(17.0)
                    .strong()
                    .color(c(palette::INK)),
            )
            .wrap(),
        )
        .rect;
    let badge = first_run_heading_badge(step, lang, front_choices_visible).map(|text| {
        let color = if step == Step::Guard {
            palette::OCHRE_RED
        } else {
            palette::MUTED
        };
        ui.add(egui::Label::new(RichText::new(text).size(12.0).color(c(color))).wrap())
            .rect
    });
    (title, badge)
}

/// Side-effect-free Guard content, shared with the fixed-window geometry regression.
fn draw_first_run_guard(
    ui: &mut egui::Ui,
    lang: Lang,
    guard_line: Option<Key>,
    idle: bool,
) -> (bool, [egui::Rect; 3]) {
    let gate = egui::Frame::new()
        .fill(c(palette::CARD))
        .stroke(border())
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    RichText::new(Key::FrGuardGate.text(lang))
                        .strong()
                        .color(c(palette::INK)),
                )
                .wrap(),
            );
        })
        .response
        .rect;
    ui.add_space(8.0);
    let body = ui
        .add(
            egui::Label::new(RichText::new(Key::FrGuardBody.text(lang)).color(c(palette::INK)))
                .wrap(),
        )
        .rect;
    ui.add_space(12.0);
    if let Some(line) = guard_line {
        ui.add(
            egui::Label::new(RichText::new(line.text(lang)).color(c(palette::STEEL_BLUE))).wrap(),
        );
        ui.add_space(6.0);
    }
    let button = ui.scope(|ui| wide_button(ui, Key::FrInstall.text(lang), palette::TEAL, idle));
    (button.inner, [gate, body, button.response.rect])
}

fn first_run_feedback(ui: &mut egui::Ui, fr: &FirstRun, lang: Lang) {
    let t = |key: Key| key.text(lang);
    if matches!(
        fr.busy(),
        Some(Busy::Import | Busy::Subscribe | Busy::Pick | Busy::List)
    ) {
        ui.add_space(6.0);
        ui.label(
            RichText::new(t(Key::FrBusy))
                .size(12.0)
                .color(c(palette::MUTED)),
        );
    }
    if let Some(p) = fr.problem() {
        ui.add_space(6.0);
        let text = match p.code() {
            Some(code) => format!("{} ({code})", t(p.key())),
            None => t(p.key()).to_string(),
        };
        ui.label(RichText::new(text).size(12.0).color(c(palette::OCHRE_RED)));
    }
}

impl NextfoApp {
    /// The five first-run steps (spec §3). Only the current step's buttons
    /// are drawn; there is no way back and no skip except step 4's.
    fn first_run_ui(&mut self, ui: &mut egui::Ui) {
        let Some(fr) = self.first_run.clone() else {
            return;
        };
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        let idle = fr.busy().is_none() && !self.front_waiting() && !self.landing.waiting();
        let mut action: Option<Action> = None;
        let mut edit: Option<fn(&mut FirstRun)> = None;

        if !fr.is_guard_repair() {
            ui.columns(5, |cols| {
                for (i, step) in Step::ORDER.iter().enumerate() {
                    let color = if *step <= fr.step() {
                        c(palette::TEAL)
                    } else {
                        c(palette::MUTED)
                    };
                    cols[i].vertical_centered(|ui| {
                        let (r, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 3.),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(
                            r,
                            2,
                            if *step <= fr.step() {
                                color
                            } else {
                                border().color
                            },
                        );
                        ui.label(RichText::new(t(step.label())).size(11.).color(color));
                    });
                }
            });
            ui.add_space(14.);
        }
        if fr.step() == Step::Exit && fr.exit().is_none() {
            let size = 72.;
            ui.add_space(24.);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
                draw_glyph(
                    ui.painter(),
                    r.center(),
                    size,
                    Glyph::Shield,
                    c(palette::STONE),
                );
                ui.add_space(6.);
                let heading = if self.vm.resident() == Some(crate::model::Resident::Unprotected) {
                    Key::NoLandingYet
                } else {
                    Key::FrExitTitle
                };
                ui.label(RichText::new(t(heading)).strong().size(28.));
                ui.label(RichText::new(t(Key::ImportToStart)).color(c(palette::MUTED)));
                ui.add_space(14.);
                if ui
                    .add_enabled(
                        idle,
                        action_button(t(Key::FrChooseFile), Vec2::new(348., 46.), true),
                    )
                    .clicked()
                {
                    action = self.first_run.as_mut().and_then(FirstRun::pick_exit_file);
                }
                if ui
                    .add_enabled(
                        idle && self.landing_idle(),
                        action_button(t(Key::LandingReload), Vec2::new(348., 36.), false),
                    )
                    .clicked()
                {
                    self.read_landing();
                }
                self.landing.feedback(ui, lang);
                ui.add_space(5.);
                ui.label(
                    RichText::new(t(Key::FrExitBody))
                        .size(12.)
                        .color(c(palette::MUTED)),
                );
                first_run_feedback(ui, &fr, lang);
            });
            if let Some(a) = action {
                self.perform(ui.ctx(), a);
            }
            return;
        }
        if matches!(fr.step(), Step::Guard | Step::Ready) {
            ui.add_space(12.);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(58.), egui::Sense::hover());
                draw_glyph(
                    ui.painter(),
                    r.center(),
                    56.,
                    if fr.step() == Step::Guard {
                        Glyph::Lock
                    } else {
                        Glyph::Shield
                    },
                    c(palette::TEAL),
                );
                ui.add_space(6.);
            });
        }
        let front_choices_visible =
            matches!(fr.accel(), Accel::Subscribed { .. }) && fr.busy() != Some(Busy::List);
        draw_first_run_heading(ui, lang, fr.step(), front_choices_visible);
        ui.add_space(8.0);

        match fr.step() {
            Step::Guard => {
                if draw_first_run_guard(ui, lang, fr.guard_line(), fr.can_install()).0 {
                    action = self
                        .first_run
                        .as_mut()
                        .and_then(|fr| fr.request_install(guard_registration));
                }
            }
            Step::Promise => {
                card(ui, |ui| {
                    ui.label(RichText::new(t(Key::FrPromiseDo)).strong());
                    for k in [Key::FrPromise1, Key::FrPromise2, Key::FrPromise3] {
                        ui.label(format!("· {}", t(k)));
                    }
                });
                ui.add_space(6.0);
                card(ui, |ui| {
                    ui.label(RichText::new(t(Key::FrPromiseDont)).strong());
                    for k in [Key::FrNot1, Key::FrNot2] {
                        ui.label(format!("· {}", t(k)));
                    }
                });
                ui.add_space(12.0);
                if wide_button(ui, t(Key::FrUnderstood), palette::TEAL, true) {
                    edit = Some(FirstRun::understood);
                }
            }
            Step::Exit => {
                ui.label(RichText::new(t(Key::FrExitBody)).color(c(palette::INK)));
                ui.add_space(8.0);
                if let Some(e) = fr.exit() {
                    card(ui, |ui| {
                        kv_row(ui, t(Key::FrFileName), saved_exit::exit_name(e, lang));
                        kv_row(ui, t(Key::FrProtocol), &e.protocol);
                        let result = if e.connect_ready {
                            Key::FrParseOk
                        } else {
                            Key::FrParseNotReady
                        };
                        kv_row(ui, t(Key::FrParseResult), t(result));
                    });
                    ui.add_space(8.0);
                }
                let pick = if fr.exit().is_some() {
                    Key::FrChooseAgain
                } else {
                    Key::FrChooseFile
                };
                self.landing.feedback(ui, lang);
                ui.columns(2, |cols| {
                    if outline_button(&mut cols[0], t(pick), idle) {
                        action = self.first_run.as_mut().and_then(FirstRun::pick_exit_file);
                    }
                    if outline_button(
                        &mut cols[1],
                        t(Key::LandingReload),
                        idle && self.landing_idle(),
                    ) {
                        self.read_landing();
                    }
                });
                ui.add_space(6.0);
                if wide_button(
                    ui,
                    t(Key::FrContinue),
                    palette::TEAL,
                    idle && fr.exit_can_continue() && !self.landing.waiting(),
                ) {
                    edit = Some(FirstRun::exit_continue);
                }
            }
            Step::Accel => {
                // The optional step owns a scrollable body; its actions must
                // remain reachable even when the list/header grows in English.
                let subscribed = matches!(fr.accel(), Accel::Subscribed { .. });
                // Same 40/36-point buttons as below, including normal item
                // spacing after the body and each button (not just glyphs).
                let footer_height = if subscribed { 40.0 + 6.0 + 36.0 } else { 36.0 }
                    + ui.spacing().item_spacing.y * if subscribed { 3.0 } else { 2.0 };
                let body_height = (ui.available_height() - footer_height - 6.0).max(0.0);
                egui::ScrollArea::vertical()
                    .id_salt("first-run-accel-body")
                    .max_height(body_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.label(RichText::new(t(Key::FrAccelBody)).color(c(palette::INK)));
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(t(Key::FrSubUrlHint))
                                .size(12.0)
                                .color(c(palette::MUTED)),
                        );
                        let width = ui.available_width();
                        ui.add_enabled(
                            idle,
                            egui::TextEdit::singleline(&mut self.sub_input)
                                .password(true)
                                .desired_width(width),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    idle && !self.sub_input.trim().is_empty(),
                                    egui::Button::new(t(Key::FrUpdateSub))
                                        .min_size(Vec2::new(0., 32.)),
                                )
                                .clicked()
                            {
                                action = self
                                    .first_run
                                    .as_mut()
                                    .and_then(|f| f.subscribe(&self.sub_input));
                            }
                            if ui
                                .add_enabled(
                                    idle,
                                    egui::Button::new(t(Key::ImportSubscription))
                                        .min_size(Vec2::new(0., 32.)),
                                )
                                .clicked()
                            {
                                action = self
                                    .first_run
                                    .as_mut()
                                    .and_then(FirstRun::pick_subscription);
                            }
                        });
                        if let Accel::Subscribed { usable, skipped } = fr.accel() {
                            ui.add_space(6.0);
                            card(ui, |ui| {
                                kv_row(ui, t(Key::FrSubUsable), &usable.to_string());
                                kv_row(ui, t(Key::FrSubSkipped), &skipped.to_string());
                                ui.label(
                                    RichText::new(t(Key::FrSubSaved))
                                        .size(12.0)
                                        .color(c(palette::MUTED)),
                                );
                            });
                            ui.add_space(4.0);
                            if front_choices_visible {
                                self.observation_controls(ui, idle);
                                self.front_check_controls(ui, idle);
                                if let Some(pick) = front_radios(
                                    ui,
                                    lang,
                                    fr.fronts(),
                                    fr.chosen(),
                                    idle,
                                    &self.filter,
                                ) {
                                    if let Some(f) = self.first_run.as_mut() {
                                        self.filter.manual = None;
                                        f.choose_front(pick);
                                    }
                                }
                            }
                        }
                        first_run_feedback(ui, &fr, lang);
                    });
                ui.add_space(6.0);
                if subscribed {
                    if wide_button(ui, t(Key::FrContinue), palette::TEAL, idle) {
                        edit = Some(FirstRun::accel_continue);
                    }
                    ui.add_space(6.0);
                }
                if outline_button(ui, t(Key::FrSkipAccel), idle) {
                    edit = Some(FirstRun::skip_accel);
                }
            }
            Step::Ready => {
                card(ui, |ui| {
                    let landing = fr
                        .exit()
                        .map(|e| format!("{} · {}", saved_exit::exit_name(e, lang), e.protocol))
                        .unwrap_or_else(|| t(Key::RowEmpty).to_string());
                    kv_row(ui, t(Key::RowLanding), &landing);
                    let accel = match (fr.accel(), fr.chosen_name()) {
                        (Accel::Subscribed { .. }, Some(name)) => {
                            format!("{name} [{}]", t(Key::AccelExperimental))
                        }
                        (Accel::Subscribed { .. }, None) => t(Key::FrAccelSavedShort).to_string(),
                        (Accel::Skipped | Accel::Undecided, _) => t(Key::FrAccelNone).to_string(),
                    };
                    kv_row(ui, t(Key::RowAccel), &accel);
                });
                ui.add_space(12.0);
                if wide_button(
                    ui,
                    t(Key::BtnEnableConnect),
                    palette::TEAL,
                    idle && self.vm.first_run_connect_enabled(),
                ) {
                    action = self.first_run.as_mut().and_then(FirstRun::connect);
                }
                if self.vm.cleanup_may_be_pending() {
                    ui.label(t(Key::DiagPendingHint));
                    if outline_button(ui, t(Key::ActDiagnostics), true) {
                        self.vm.show(View::Diagnostics);
                        self.refresh();
                    }
                }
            }
        }

        if fr.step() != Step::Accel {
            first_run_feedback(ui, &fr, lang);
        }

        if let (Some(f), Some(fr)) = (edit, self.first_run.as_mut()) {
            f(fr);
        }
        if let Some(a) = action {
            let ctx = ui.ctx().clone();
            self.perform(&ctx, a);
        }
    }
}

impl eframe::App for NextfoApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut polled = false;
        if self
            .live
            .as_ref()
            .is_some_and(|live| live.changes.try_recv().is_ok())
            && !self.exiting
        {
            let _ = self.queue(Job::Refresh);
        }
        while let Ok(Ticketed {
            ticket,
            value: update,
        }) = self.updates.try_recv()
        {
            if !self.vm.accepts_ticket(ticket) {
                continue;
            }
            #[cfg(test)]
            ui_submit_integration_tests::record_update(ctx, ticket, &update);
            #[cfg(test)]
            ui_reconnect_integration_tests::record_update(ctx, ticket, &update);
            match update {
                Update::SavedLanding(start, result) => self.landing_read(start, result),
                Update::Exits(start, changed, result) => self.exits_reply(start, changed, result),
                Update::Tested(start, id, result) => self.route_tested(start, id, result),
                Update::FrontChecked(start, result) => self.front_checked(start, result),
                Update::Observations(start, result) => self.filter.accept(start, result),
                Update::Diagnostic(read) => self.vm.apply_diagnostic(ticket, read),
                Update::Watched(reply) => self.watch_finished(reply),
                Update::Status(s) => {
                    self.handle_status(s);
                    polled = true;
                }
                Update::RecoveryFinished => {
                    self.vm.recovery_finished();
                    if let Some(fr) = &mut self.first_run {
                        fr.recovery_finished();
                    }
                }
                Update::Accepted(id) => self.accepted = Some((ticket, id)),
                Update::Outcome(o) => {
                    self.accepted = None;
                    // The normal worker already polls after each job. Only the
                    // separate emergency thread needs to advance its ticket.
                    let emergency = self.vm.pending() == Some(Command::Unlock);
                    self.handle_outcome(o);
                    if emergency && self.live.is_some() && self.vm.pending().is_none() {
                        let _ = self.queue(Job::Refresh);
                    }
                }
                Update::Data(r) => self.handle_data_reply(ctx, r),
            }
        }
        while let Ok(msg) = self.side_rx.try_recv() {
            self.handle_side(ctx, msg);
        }
        while let Ok(msg) = self.tray_rx.try_recv() {
            self.login.cancel();
            let effect = match msg {
                TrayMsg::DoubleClick => TrayEffect::ShowWindow,
                TrayMsg::Menu(id) => match TrayId::parse(&id) {
                    Some(id) => self.vm.on_tray(id),
                    None => TrayEffect::None,
                },
            };
            // During first run the steps are the only way to connect; the
            // tray still opens the window, unlocks and exits.
            let effect = match effect {
                TrayEffect::Send(_) | TrayEffect::Refresh if self.first_run.is_some() => {
                    TrayEffect::ShowWindow
                }
                other => other,
            };
            match effect {
                TrayEffect::None => {}
                TrayEffect::Send(cmd) => {
                    self.send(cmd);
                }
                TrayEffect::Refresh => self.refresh(),
                TrayEffect::AbandonWait => self.vm.abandon_wait(),
                TrayEffect::ShowWindow | TrayEffect::ShowUnlock => Self::show_window(ctx),
                TrayEffect::ExitUi => self.exit_ui(ctx),
            }
        }
        self.discard_stale_check();
        if polled {
            self.tick_login(std::time::Instant::now());
        }
        self.fire_auto_check();
        if polled {
            self.tick_watch(std::time::Instant::now());
        }
        self.sync_landing();
        self.sync_exits();
        self.tick_routes(ctx);
        // A command that waits past the budget offers "stop waiting".
        // A slow command may keep the worker occupied past the idle interval.
        if self.vm.pending().is_some() {
            let since = *self
                .pending_since
                .get_or_insert_with(std::time::Instant::now);
            let remaining = STALE_WAIT_BUDGET.saturating_sub(since.elapsed());
            if remaining.is_zero() {
                self.vm.mark_pending_stale();
            } else {
                ctx.request_repaint_after(remaining);
            }
        } else {
            self.pending_since = None;
        }
        // Closing the window only hides it to the tray (when there is one).
        if ctx.input(|i| i.viewport().close_requested())
            && !self.exiting
            && self.tray.as_ref().is_some_and(|tray| tray.icon.is_some())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        if let Some(tray) = self.tray.as_mut().filter(|_| !self.exiting) {
            tray.sync(&self.vm, polled);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Moving between monitors changes pixels_per_point; re-snap the
        // thin border widths in the visuals to whole physical pixels.
        if scale_changed(ui.ctx()) {
            setup_style(ui.ctx());
        }
        self.draw_ui(ui);
    }
}

impl NextfoApp {
    /// Per-page floating buttons, clear of the big button and nav bar.
    fn page_fabs(&mut self, ctx: &egui::Context) {
        let lang = self.vm.lang;
        match self.vm.view() {
            View::Main => {}
            View::ExitPanel => {
                let idle = self.landing_idle() && !self.landing.waiting();
                if Self::fab(
                    ctx,
                    "fab-exit-import",
                    196.,
                    dashboard::Glyph::File,
                    true,
                    Key::ActImportExit.text(lang),
                    idle,
                ) && self.vm.panel_pick()
                {
                    self.pick_file(ctx);
                }
            }
            View::AccelPanel => {
                let idle = self.backend_started
                    && self.vm.panel_busy().is_none()
                    && self.vm.pending().is_none();
                if Self::fab(
                    ctx,
                    "fab-accel-import",
                    196.,
                    dashboard::Glyph::Speed,
                    true,
                    Key::ImportSubscription.text(lang),
                    idle,
                ) && self.vm.panel_pick_subscription()
                {
                    self.pick_file(ctx);
                }
            }
            View::Settings | View::Diagnostics => {}
        }
    }

    fn draw_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Frame::new()
            .fill(c(palette::PAPER))
            .inner_margin(Margin::symmetric(18, 12))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                ui.spacing_mut().item_spacing = Vec2::new(8., 5.);
                self.header(ui);
                if self.vm.view() == View::Diagnostics {
                    ui.add_space(10.0);
                    // Reserve the bottom strip for the navigation bar,
                    // same as the other pages.
                    let full = ui.available_rect_before_wrap();
                    let page = egui::Rect::from_min_max(
                        full.min,
                        egui::pos2(full.right(), full.bottom() - 86.),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| {
                        ui.shrink_clip_rect(page);
                        self.failure_line(ui);
                        self.diagnostic_panel(ui);
                    });
                    return;
                }
                if let Some(fr) = &self.first_run {
                    ui.add_space(10.0);
                    // The acceleration step scrolls its own list above a fixed footer.
                    if fr.step() == Step::Accel {
                        self.first_run_ui(ui);
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt(("wizard", fr.step() as u8))
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.first_run_ui(ui));
                    }
                    return;
                }
                // Reserve the bottom strip for the navigation bar; page
                // content and footers stay above it.
                let full = ui.available_rect_before_wrap();
                let page = egui::Rect::from_min_max(
                    full.min,
                    egui::pos2(full.right(), full.bottom() - 86.),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(page), |ui| {
                    ui.shrink_clip_rect(page);
                    match self.vm.view() {
                        View::Diagnostics => {
                            unreachable!("diagnostics precedes first-run view")
                        }
                        View::ExitPanel | View::AccelPanel if !self.exits.routes.details => {
                            self.routes_panel(ui)
                        }
                        View::ExitPanel => {
                            ui.add_space(10.0);
                            self.exit_panel(ui);
                        }
                        View::AccelPanel => {
                            ui.add_space(10.0);
                            self.accel_panel(ui);
                        }
                        View::Settings => {
                            ui.add_space(10.0);
                            self.settings_panel(ui);
                        }
                        View::Main => self.dashboard(ui),
                    }
                });
            });
        if self.first_run.is_none() {
            if self.exits.routes.details && self.vm.view() != View::Diagnostics {
                self.page_fabs(&ctx);
            }
            self.bottom_nav(&ctx);
        }
        self.unlock_overlay(&ctx);
        self.cleanup_overlay(&ctx);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.vm.overlay().is_some() {
            self.vm.cancel_unlock();
        }
        #[cfg(all(test, feature = "subscription-input-harness"))]
        subscription_input_harness::on_window_close(&ctx, self);
    }
}

#[cfg(test)]
mod diagnostic_layout_tests {
    use super::*;
    #[test]
    fn acceleration_is_marked_experimental_before_choices_without_repeating_the_list_label() {
        for lang in [Lang::Zh, Lang::En] {
            let warning = Key::AccelExperimental.text(lang);
            let before_choices = first_run_heading_badge(Step::Accel, lang, false).unwrap();
            let with_choices = first_run_heading_badge(Step::Accel, lang, true).unwrap();
            assert_eq!(before_choices.matches(warning).count(), 1);
            assert!(before_choices.contains(Key::FrOptional.text(lang)));
            assert!(!with_choices.contains(warning));
            assert_eq!(with_choices, format!("[{}]", Key::FrOptional.text(lang)));
            assert_eq!(
                first_run_heading_badge(Step::Guard, lang, false),
                first_run_heading_badge(Step::Guard, lang, true)
            );
            assert!(first_run_heading_badge(Step::Exit, lang, false).is_none());

            let ctx = egui::Context::default();
            install_fonts(&ctx);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(380.0, 520.0));
            let mut badges = Vec::new();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            for visible in [false, true] {
                                let (title, badge) =
                                    draw_first_run_heading(ui, lang, Step::Accel, visible);
                                let badge = badge.unwrap();
                                assert!(screen.contains_rect(title) && screen.contains_rect(badge));
                                assert!(badge.right() <= 364.5);
                                badges.push(badge);
                            }
                        });
                },
            );
            output.textures_delta.clear();
            // Both labels occupy the existing single badge row, not extra vertical chrome.
            assert!((badges[0].height() - badges[1].height()).abs() <= 0.5);
        }
    }

    #[test]
    fn first_run_guard_translations_wrap_without_expanding_fixed_window() {
        for lang in [Lang::Zh, Lang::En] {
            let ctx = egui::Context::default();
            install_fonts(&ctx);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(380.0, 520.0));
            let mut measured = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            let content_width = ui.available_width();
                            // Existing header + progress chrome; no native service or action.
                            ui.add_space(100.0);
                            let heading = draw_first_run_heading(ui, lang, Step::Guard, false);
                            ui.add_space(8.0);
                            let (clicked, content) = draw_first_run_guard(ui, lang, None, true);
                            assert!(!clicked);
                            measured = Some((content_width, heading, content, ui.min_rect()));
                        });
                },
            );
            output.textures_delta.clear();
            let (width, (title, badge), content, allocated) = measured.unwrap();
            let content_right = 380.0 - 16.0;
            for rect in [Some(title), badge].into_iter().flatten().chain(content) {
                assert!(
                    screen.contains_rect(rect),
                    "first-run geometry outside fixed screen"
                );
                assert!(rect.right() <= content_right + 0.5);
                assert!(rect.width() <= width + 0.5);
            }
            assert!(allocated.right() <= content_right + 0.5);
            assert!(badge.unwrap().top() >= title.bottom());
            if lang == Lang::En {
                assert!(
                    title.height() > 25.0,
                    "English heading must wrap at this width"
                );
            }
            assert!(content[2].bottom() <= screen.bottom() - 16.0);
        }
    }

    #[test]
    fn offline_380_by_520_diagnostic_body_scrolls_and_actions_stay_inside() {
        for lang in [Lang::Zh, Lang::En] {
            let ctx = egui::Context::default();
            install_fonts(&ctx); // existing bounded system-font loader, never bundled fonts
            let mut geometry = None;
            let mut rows = crate::diagnostics::rows(
                Some(&crate::model::tests::pending_diagnostic(true)),
                lang,
            );
            rows.push((
                Key::DiagFailure,
                Key::ErrStateUnconfirmed.text(lang).repeat(32),
            ));
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(380.0, 520.0));
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ui| {
                    egui::Frame::new()
                        .inner_margin(Margin::same(16))
                        .show(ui, |ui| {
                            // Reserve existing application and panel chrome. Test the
                            // exact production content function, with no native window.
                            ui.add_space(68.0);
                            geometry =
                                Some(draw_diagnostic_content(ui, lang, &rows, true, true, true).1);
                        });
                },
            );
            // Layout-only fixture has no GPU renderer; explicitly discard the
            // font texture updates as required by egui 0.37's ownership API.
            output.textures_delta.clear();
            let (body, footer, buttons, scrolling) = geometry.unwrap();
            assert!(screen.contains_rect(body) && screen.contains_rect(footer));
            assert!(body.bottom() <= footer.top());
            assert!(scrolling);
            assert_eq!(buttons.len(), 3);
            for button in buttons {
                assert!(footer.contains_rect(button));
                assert!(screen.contains_rect(button));
            }
        }
    }
}

#[cfg(test)]
#[path = "tray_icon_tests.rs"]
mod tray_icon_tests;

#[cfg(test)]
fn create_capture_dir(directory: &std::path::Path) -> std::io::Result<()> {
    // Only the shared parent may be reused. Never merge evidence from two runs.
    let parent = directory.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    std::fs::create_dir(directory)
}

#[cfg(test)]
#[path = "ui_submit_integration_tests.rs"]
mod ui_submit_integration_tests;

#[cfg(test)]
#[path = "ui_reconnect_integration_tests.rs"]
mod ui_reconnect_integration_tests;

#[cfg(test)]
#[path = "first_run_skip_dispatch_tests.rs"]
mod first_run_skip_dispatch_tests;

#[cfg(all(test, feature = "subscription-input-harness"))]
#[path = "subscription_input_harness.rs"]
mod subscription_input_harness;

#[cfg(test)]
#[path = "backend_worker_start_tests.rs"]
mod backend_worker_start_tests;
#[cfg(test)]
mod panel_picker_start_tests {
    use super::*;
    use crate::model::{PanelBusy, PanelProblem, View};
    use std::cell::Cell;

    fn panel_app() -> (NextfoApp, mpsc::Receiver<Ticketed<Job>>) {
        let (jobs, rx) = mpsc::channel();
        let (_updates, updates) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        app.vm.apply_status(Some(first_run::blocking_status()));
        app.vm.meta.landing_file = Some("synthetic.yaml".into());
        app.vm.meta.front_ref = Some("synthetic-front".into());
        app.saved_meta = app.vm.meta.clone();
        app.vm.show(View::ExitPanel);
        assert!(
            app.first_run.is_none()
                && app.marker.is_none()
                && app.meta_path.is_none()
                && app.tray.is_none()
        );
        (app, rx)
    }

    #[test]
    fn panel_picker_start_rejection_settles_and_only_explicit_click_retries() {
        let (mut app, jobs) = panel_app();
        let ctx = egui::Context::default();
        let before_meta = app.vm.meta.clone();
        let before_saved = app.saved_meta.clone();
        let ticket = app.vm.ticket();
        let calls = Cell::new(0);
        assert!(app.vm.panel_pick());
        // The fake starter drops the work without calling it: no thread/dialog.
        app.pick_file_with(&ctx, |_work| {
            calls.set(calls.get() + 1);
            Err::<(), _>(())
        });
        assert_eq!(calls.get(), 1);
        assert_eq!(app.vm.panel_busy(), None);
        assert_eq!(app.vm.panel_problem(), Some(PanelProblem::PickerNotStarted));
        let key = app.vm.panel_problem().unwrap().key();
        assert_eq!(key, Key::FrPickerNotStarted);
        assert_eq!(key.text(Lang::Zh), "文件选择未启动，请重试");
        assert_eq!(
            key.text(Lang::En),
            "File selection did not start. Please try again"
        );
        assert_eq!(app.vm.meta, before_meta);
        assert_eq!(app.saved_meta, before_saved);
        assert_eq!(app.vm.ticket(), ticket);
        assert!(app.vm.pending().is_none());
        assert!(jobs.try_recv().is_err() && app.side_rx.try_recv().is_err());
        // An unsolicited completion after a rejected start cannot import.
        app.handle_side(
            &ctx,
            SideMsg::Picked {
                ticket,
                path: Some(PathBuf::from(r"Z:\synthetic.yaml")),
            },
        );
        assert!(jobs.try_recv().is_err());
        assert_eq!(app.vm.panel_problem(), Some(PanelProblem::PickerNotStarted));
        assert_eq!(calls.get(), 1, "no automatic retry");
        assert!(app.vm.panel_pick());
        app.pick_file_with(&ctx, |_work| {
            calls.set(calls.get() + 1);
            Ok::<(), ()>(())
        });
        assert_eq!(calls.get(), 2);
        assert_eq!(app.vm.panel_busy(), Some(PanelBusy::Pick));
        assert_eq!(app.vm.panel_problem(), None);
        assert!(jobs.try_recv().is_err());
        app.handle_side(&ctx, SideMsg::Picked { ticket, path: None });
        assert_eq!(app.vm.panel_busy(), None);
        assert!(jobs.try_recv().is_err());
        assert_eq!(app.vm.meta, before_meta);
        assert_eq!(app.saved_meta, before_saved);
    }

    #[test]
    fn panel_picker_start_success_preserves_cancel_and_import_dispatch() {
        for selected in [false, true] {
            let (mut app, jobs) = panel_app();
            let ctx = egui::Context::default();
            let before_meta = app.vm.meta.clone();
            assert!(app.vm.panel_pick());
            app.pick_file_with(&ctx, |_work| Ok::<(), ()>(()));
            assert_eq!(app.vm.panel_busy(), Some(PanelBusy::Pick));
            assert!(app.vm.panel_problem().is_none());
            assert!(jobs.try_recv().is_err() && app.side_rx.try_recv().is_err());
            let path = PathBuf::from(r"Z:\synthetic.yaml");
            app.handle_side(
                &ctx,
                SideMsg::Picked {
                    ticket: app.vm.ticket(),
                    path: selected.then(|| path.clone()),
                },
            );
            if selected {
                assert_eq!(app.vm.panel_busy(), Some(PanelBusy::Import));
                let job = jobs.try_recv().unwrap();
                assert!(
                    matches!(job.value, Job::Data(DataCall::Import(ref p)) if p == &path.to_string_lossy())
                );
                assert_eq!(job.ticket, app.vm.ticket());
            } else {
                assert_eq!(app.vm.panel_busy(), None);
            }
            assert!(jobs.try_recv().is_err());
            assert_eq!(app.vm.meta, before_meta);
        }
    }

    #[test]
    fn panel_picker_start_old_ticket_cannot_import_or_settle_new_owner() {
        let (mut app, jobs) = panel_app();
        let ctx = egui::Context::default();
        let before_meta = app.vm.meta.clone();
        assert!(app.vm.panel_pick());
        app.pick_file_with(&ctx, |_work| Ok::<(), ()>(()));
        let old = app.vm.ticket();
        let current = app.vm.start_ticketed(Command::Check).unwrap();
        assert!(current > old);
        let problem = app.vm.panel_problem();
        app.handle_side(
            &ctx,
            SideMsg::Picked {
                ticket: old,
                path: Some(PathBuf::from(r"Z:\synthetic.yaml")),
            },
        );
        assert_eq!(app.vm.ticket(), current);
        assert_eq!(app.vm.pending(), Some(Command::Check));
        assert_eq!(app.vm.panel_problem(), problem);
        assert_eq!(app.vm.meta, before_meta);
        assert!(jobs.try_recv().is_err());
    }
}

#[cfg(test)]
mod command_queue_tests {
    use super::*;
    use crate::model::Failure;
    use nextfo_service::protocol::UiState;

    const COMMANDS: [Command; 7] = [
        Command::Connect,
        Command::Retry,
        Command::Disconnect,
        Command::Unlock,
        Command::Check,
        Command::UpdateSubscription,
        Command::OpenLogDir,
    ];

    fn app(jobs: Sender<Ticketed<Job>>) -> NextfoApp {
        let (_updates, updates) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        app.vm.apply_status(Some(first_run::blocking_status()));
        app.vm.meta.landing_file = Some("synthetic.yaml".into());
        app.vm.meta.sub_updated_at = Some(17);
        app.saved_meta = app.vm.meta.clone();
        assert!(app.backend_started && app.first_run.is_none());
        assert!(app.marker.is_none() && app.meta_path.is_none() && app.tray.is_none());
        app
    }

    #[test]
    fn command_queue_closed_receiver_settles_without_service_or_metadata_outcome() {
        for cmd in COMMANDS {
            let (jobs, receiver) = mpsc::channel();
            drop(receiver); // A real SendError, with no worker/thread/process.
            let mut app = app(jobs);
            let meta = app.vm.meta.clone();
            let saved = app.saved_meta.clone();
            let resident = app.vm.resident();
            let cleanup = app.vm.cleanup_may_be_pending();
            let before = app.vm.ticket();
            app.send(cmd);
            assert_eq!(app.vm.ticket(), before + 1);
            assert_eq!(app.vm.pending(), None);
            assert!(!app.vm.pending_stale());
            assert_eq!(app.vm.last_failure(), Some(Failure::Unconfirmed));
            assert_eq!(Failure::Unconfirmed.key(), Key::ErrUnconfirmed);
            assert_eq!(Failure::Unconfirmed.code(), None);
            for lang in [Lang::Zh, Lang::En] {
                assert!(!app.vm.last_failure().unwrap().key().text(lang).is_empty());
            }
            assert_eq!(app.vm.meta, meta);
            assert_eq!(app.saved_meta, saved);
            assert_eq!(app.vm.resident(), resident);
            assert_eq!(app.vm.cleanup_may_be_pending(), cleanup);
            assert!(app.side_rx.try_recv().is_err());
            assert!(app.first_run.is_none() && app.marker.is_none() && !app.exiting);
        }
    }

    #[test]
    fn command_queue_open_receiver_keeps_pending_until_existing_outcome_path() {
        for cmd in COMMANDS {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs);
            let mut expected = app.vm.clone();
            let ticket = expected.start_with_first_run(cmd, None).unwrap();
            app.send(cmd);
            assert_eq!(app.vm, expected);
            assert_eq!(app.vm.pending(), Some(cmd));
            let queued = receiver.try_recv().unwrap();
            assert_eq!(queued.ticket, ticket);
            assert!(matches!(queued.value, Job::Run(actual) if actual == cmd));
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn automatic_check_queue_rejection_keeps_the_debt_for_the_next_tick() {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver); // The local job channel rejects every send.
        let mut app = app(jobs);
        app.vm
            .apply_status(Some(crate::model::tests::status(UiState::Protected, 2)));
        let before = app.vm.ticket();
        app.fire_auto_check();
        assert_eq!(app.vm.ticket(), before + 1, "the check was attempted");
        assert_eq!(app.vm.pending(), None);
        assert_eq!(app.vm.last_failure(), Some(Failure::Unconfirmed));
        // The debt survives the rejection: the next tick attempts the
        // check again instead of the connection going unchecked (U-7).
        app.fire_auto_check();
        assert_eq!(app.vm.ticket(), before + 2, "still owed, refired");
        assert_eq!(app.vm.pending(), None);
    }

    #[test]
    fn manual_check_queue_rejection_creates_no_automatic_debt() {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver);
        let mut app = app(jobs);
        app.vm
            .apply_status(Some(crate::model::tests::status(UiState::Protected, 2)));
        assert!(!app.send(Command::Check), "rejected by the closed channel");
        let before = app.vm.ticket();
        app.fire_auto_check();
        assert_eq!(app.vm.ticket(), before, "no automatic debt was created");
    }

    #[test]
    fn command_queue_rejection_leaves_first_run_behavior_unchanged() {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver);
        let mut app = app(jobs);
        app.first_run = Some(FirstRun::new());
        let mut expected = app.vm.clone();
        let mut first_run = app.first_run.clone();
        expected.start_with_first_run(Command::Connect, first_run.as_mut());
        app.send(Command::Connect);
        assert_eq!(app.vm, expected);
        assert_eq!(app.first_run, first_run);
        assert_eq!(app.vm.pending(), Some(Command::Connect));
        assert_eq!(app.vm.last_failure(), None);
    }
}

#[cfg(test)]
mod first_run_data_queue_tests {
    use super::*;
    use crate::model::Failure;
    use nextfo_service::protocol::{FrontEntry, LandingSummary};

    #[derive(Clone, Copy)]
    enum Case {
        Import,
        Subscribe,
        List,
    }

    const CASES: [Case; 3] = [Case::Import, Case::Subscribe, Case::List];
    const URL: &str = "https://example.com/synthetic";

    fn fronts() -> FrontsView {
        FrontsView {
            fronts: vec![FrontEntry {
                id: "synthetic-front".into(),
                name: "synthetic".into(),
                protocol: "trojan".into(),
            }],
            skipped: 0,
            unlisted: 0,
        }
    }

    fn fixture(case: Case, jobs: Sender<Ticketed<Job>>) -> (NextfoApp, Action, DataCall) {
        let (_updates, updates) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        app.vm.apply_status(Some(first_run::blocking_status()));
        app.vm.meta.landing_file = Some("previous.yaml".into());
        app.vm.meta.sub_updated_at = Some(17);
        app.vm.meta.sub_usable = Some(2);
        app.vm.meta.front_ref = Some("synthetic-front".into());
        app.saved_meta = app.vm.meta.clone();
        app.sub_input = URL.into();
        let mut fr = FirstRun::new();
        fr.on_service(Some(&first_run::blocking_status()));
        fr.understood();
        fr.pick_exit_file().unwrap();
        fr.file_picked(Some(PathBuf::from(r"Z:\previous.yaml")))
            .unwrap();
        fr.import_finished(Ok(LandingSummary {
            check_url_present: None,
            check_url_plaintext_http: false,
            protocol: "vless-reality".into(),
            connect_ready: true,
        }));
        let (action, call) = match case {
            Case::Import => {
                fr.pick_exit_file().unwrap();
                let path = PathBuf::from(r"Z:\synthetic.yaml");
                (
                    fr.file_picked(Some(path.clone())).unwrap(),
                    DataCall::Import(path.to_string_lossy().into_owned()),
                )
            }
            Case::Subscribe | Case::List => {
                fr.exit_continue();
                fr.subscribe(URL).unwrap();
                fr.subscribe_finished(Ok((2, 0))).unwrap();
                fr.fronts_finished(Ok(fronts()));
                fr.choose_front(Some("synthetic-front".into()));
                let subscribe = fr.subscribe(URL).unwrap();
                if matches!(case, Case::Subscribe) {
                    (subscribe, DataCall::Subscribe(Some(SecretUrl(URL.into()))))
                } else {
                    (
                        fr.subscribe_finished(Ok((3, 1))).unwrap(),
                        DataCall::ListFronts,
                    )
                }
            }
        };
        app.first_run = Some(fr);
        assert!(app.backend_started);
        assert!(app.meta_path.is_none() && app.marker.is_none() && app.tray.is_none());
        (app, action, call)
    }

    fn rejected(case: Case) {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver); // Real SendError; no thread, worker, service or native call.
        let (mut app, action, _) = fixture(case, jobs);
        let vm = app.vm.clone();
        let saved = app.saved_meta.clone();
        let fr = app.first_run.clone().unwrap();
        app.perform(&egui::Context::default(), action);
        let after = app.first_run.as_ref().unwrap();
        assert_eq!(after.busy(), None);
        assert_eq!(after.step(), fr.step());
        assert_eq!(after.exit(), fr.exit());
        assert_eq!(after.accel(), fr.accel());
        assert_eq!(after.fronts(), fr.fronts());
        assert_eq!(after.chosen(), fr.chosen());
        let problem = after.problem().unwrap();
        assert_eq!(problem, first_run::Problem::Service(Failure::Unconfirmed));
        assert_eq!(problem.key(), Key::ErrUnconfirmed);
        assert_eq!(problem.code(), None);
        for lang in [Lang::Zh, Lang::En] {
            assert!(!problem.key().text(lang).is_empty());
        }
        assert_eq!(
            app.vm, vm,
            "no synthetic backend reply or service/meta change"
        );
        assert_eq!(app.saved_meta, saved);
        assert_eq!(
            app.sub_input,
            if matches!(case, Case::Subscribe) {
                ""
            } else {
                URL
            }
        );
        assert!(app.side_rx.try_recv().is_err());
        assert!(app.meta_path.is_none() && app.marker.is_none() && !app.exiting);
    }

    #[test]
    fn first_run_data_queue_import_rejection_preserves_previous_exit_and_metadata() {
        rejected(Case::Import);
    }

    #[test]
    fn first_run_data_queue_subscribe_rejection_preserves_selection_without_followup() {
        rejected(Case::Subscribe);
    }

    #[test]
    fn first_run_data_queue_list_rejection_preserves_confirmed_subscription() {
        rejected(Case::List);
    }

    #[test]
    fn first_run_data_queue_successful_enqueue_does_not_settle_before_reply() {
        for case in CASES {
            let (jobs, receiver) = mpsc::channel();
            let (mut app, action, call) = fixture(case, jobs);
            let before = app.first_run.clone();
            let vm = app.vm.clone();
            let saved = app.saved_meta.clone();
            app.perform(&egui::Context::default(), action);
            let job = receiver.try_recv().unwrap();
            assert_eq!(job.ticket, app.vm.ticket());
            assert_eq!(job.value, Job::Data(call));
            assert_eq!(app.first_run, before);
            assert_eq!(app.vm, vm);
            assert_eq!(app.saved_meta, saved);
            assert_eq!(
                app.sub_input,
                if matches!(case, Case::Subscribe) {
                    ""
                } else {
                    URL
                }
            );
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn first_run_data_queue_existing_success_and_error_reply_paths_are_preserved() {
        for case in CASES {
            for success in [false, true] {
                let (jobs, receiver) = mpsc::channel();
                let (mut app, action, _) = fixture(case, jobs);
                let previous = app.first_run.clone().unwrap();
                let ctx = egui::Context::default();
                app.perform(&ctx, action);
                receiver.try_recv().unwrap();
                let reply = match case {
                    Case::Import => DataReply::Imported(if success {
                        Ok(LandingSummary {
                            check_url_present: None,
                            check_url_plaintext_http: false,
                            protocol: "vless-reality".into(),
                            connect_ready: true,
                        })
                    } else {
                        Err(Failure::Unreachable)
                    }),
                    Case::Subscribe => DataReply::Subscribed(if success {
                        Ok((4, 1))
                    } else {
                        Err(Failure::Unreachable)
                    }),
                    Case::List => DataReply::Fronts(if success {
                        Ok(fronts())
                    } else {
                        Err(Failure::Unreachable)
                    }),
                };
                app.handle_data_reply(&ctx, reply);
                let after = app.first_run.as_ref().unwrap();
                assert_eq!(after.step(), previous.step());
                if !success {
                    assert_eq!(after.busy(), None);
                    assert_eq!(
                        after.problem(),
                        Some(first_run::Problem::Service(Failure::Unreachable))
                    );
                    assert!(receiver.try_recv().is_err());
                } else {
                    match case {
                        Case::Import => {
                            assert_eq!(after.busy(), None);
                            assert_eq!(after.exit().unwrap().file_name, "synthetic.yaml");
                            assert_eq!(app.vm.meta.landing_file.as_deref(), Some("synthetic.yaml"));
                            assert!(receiver.try_recv().is_err());
                        }
                        Case::Subscribe => {
                            assert_eq!(after.busy(), Some(Busy::List));
                            assert_eq!(
                                after.accel(),
                                Accel::Subscribed {
                                    usable: 4,
                                    skipped: 1
                                }
                            );
                            assert_eq!(app.vm.meta.sub_usable, Some(4));
                            assert!(!app.vm.meta.sub_failed);
                            assert_eq!(
                                receiver.try_recv().unwrap().value,
                                Job::Data(DataCall::ListFronts)
                            );
                            assert!(receiver.try_recv().is_err());
                        }
                        Case::List => {
                            assert_eq!(after.busy(), None);
                            assert_eq!(after.fronts(), Some(&fronts()));
                            assert_eq!(
                                receiver.try_recv().unwrap().value,
                                Job::SetFront(Some("synthetic-front".into()))
                            );
                            assert!(receiver.try_recv().is_err());
                        }
                    }
                }
                assert!(app.meta_path.is_none() && app.marker.is_none() && !app.exiting);
            }
        }
    }
}

#[cfg(test)]
mod ordinary_list_queue_tests {
    use super::*;
    use crate::model::{Failure, PanelBusy, PanelProblem};
    use nextfo_service::protocol::FrontEntry;

    fn fronts() -> FrontsView {
        FrontsView {
            fronts: vec![FrontEntry {
                id: "synthetic-front".into(),
                name: "synthetic".into(),
                protocol: "trojan".into(),
            }],
            skipped: 0,
            unlisted: 0,
        }
    }

    fn app(jobs: Sender<Ticketed<Job>>, view: View) -> NextfoApp {
        let (_updates, updates) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        app.vm.apply_status(Some(first_run::blocking_status()));
        app.vm.meta.front_ref = Some("synthetic-front".into());
        let _ = app.vm.apply_fronts(Ok(fronts()));
        app.vm.meta.sub_updated_at = Some(17);
        app.saved_meta = app.vm.meta.clone();
        app.vm.show(view);
        assert!(app.first_run.is_none() && app.backend_started);
        assert!(app.meta_path.is_none() && app.marker.is_none() && app.tray.is_none());
        app
    }

    #[test]
    fn save_meta_replaces_atomically_and_leaves_no_temporary() {
        // U-12: readers see the old text or the new text, never a torn
        // file, and no temporary is left behind.
        let dir = std::env::temp_dir().join(format!("nextfo-meta-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("meta.txt");
        let mut meta = Meta::default();
        save_meta(Some(&path), &meta);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), meta.to_text());
        meta.check_url_present = Some(false);
        save_meta(Some(&path), &meta);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), meta.to_text());
        let names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["meta.txt".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ordinary_list_queue_rejection_settles_only_new_list_and_preserves_state() {
        for view in [View::Main, View::AccelPanel] {
            let (jobs, receiver) = mpsc::channel();
            drop(receiver); // Real SendError, no worker/thread/native call.
            let mut app = app(jobs, view);
            let before = app.vm.clone();
            let saved = app.saved_meta.clone();
            let mut expected = before.clone();
            expected.start_list();
            assert_eq!(expected.apply_fronts(Err(Failure::Unconfirmed)), None);
            app.list_fronts();
            assert_eq!(app.vm, expected);
            assert_eq!(app.vm.panel_busy(), None);
            assert_eq!(app.vm.list_failure(), Some(Failure::Unconfirmed));
            assert_eq!(app.vm.meta, before.meta);
            assert_eq!(app.vm.fronts(), before.fronts());
            assert_eq!(app.vm.resident(), before.resident());
            assert_eq!(app.vm.pending(), before.pending());
            assert_eq!(app.vm.ticket(), before.ticket());
            assert_eq!(app.saved_meta, saved);
            if view == View::AccelPanel {
                assert_eq!(
                    app.vm.panel_problem(),
                    Some(PanelProblem::Service(Failure::Unconfirmed))
                );
            } else {
                assert_eq!(app.vm.panel_problem(), None);
            }
            // Existing failure_line reads list_failure outside the panel too.
            let failure = app.vm.last_failure().or(app.vm.list_failure()).unwrap();
            assert_eq!(failure.key(), Key::ErrUnconfirmed);
            assert_eq!(failure.code(), None);
            assert!(app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn ordinary_list_queue_rejected_extra_read_does_not_settle_existing_owner() {
        for busy in [
            PanelBusy::Pick,
            PanelBusy::Import,
            PanelBusy::Subscribe,
            PanelBusy::List,
        ] {
            let (jobs, receiver) = mpsc::channel();
            drop(receiver);
            let mut app = app(jobs, View::Main);
            match busy {
                PanelBusy::Pick | PanelBusy::Import => {
                    app.vm.show(View::ExitPanel);
                    assert!(app.vm.panel_pick());
                    if busy == PanelBusy::Import {
                        app.vm
                            .panel_picked(Some(PathBuf::from(r"Z:\synthetic.yaml")))
                            .unwrap();
                    }
                }
                PanelBusy::Subscribe => {
                    app.vm.show(View::AccelPanel);
                    app.vm
                        .panel_subscribe("https://example.com/synthetic")
                        .unwrap();
                }
                PanelBusy::List => {
                    // Retain both an old List and an independent pending command.
                    app.vm.start_ticketed(Command::Check).unwrap();
                    app.vm.start_list();
                }
            }
            assert_eq!(app.vm.panel_busy(), Some(busy));
            let pending = app.vm.pending();
            let saved = app.saved_meta.clone();
            // start_list already clears list_failure even with another owner;
            // this stage preserves that historical baseline, not its policy.
            let mut expected = app.vm.clone();
            expected.start_list();
            app.list_fronts();
            assert_eq!(app.vm, expected);
            assert_eq!(app.vm.panel_busy(), Some(busy));
            assert_eq!(app.vm.pending(), pending);
            assert_eq!(app.saved_meta, saved);
            assert_ne!(app.vm.list_failure(), Some(Failure::Unconfirmed));
        }
    }

    #[test]
    fn list_fronts_coalesces_while_a_list_read_is_in_flight() {
        // U-11: repeated panel opens during a long command queue one
        // list read, not a serial pile of them.
        let (jobs, receiver) = mpsc::channel();
        let mut app = app(jobs, View::AccelPanel);
        app.list_fronts();
        app.list_fronts();
        app.list_fronts();
        assert_eq!(app.vm.panel_busy(), Some(PanelBusy::List));
        assert!(receiver.try_recv().is_ok(), "the first read is queued");
        assert!(receiver.try_recv().is_err(), "no extra reads are queued");
    }

    #[test]
    fn ordinary_list_queue_new_list_rejection_preserves_pending_command() {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver);
        let mut app = app(jobs, View::Main);
        let ticket = app.vm.start_ticketed(Command::Check).unwrap();
        app.vm.mark_pending_stale();
        app.list_fronts();
        assert_eq!(app.vm.panel_busy(), None);
        assert_eq!(app.vm.pending(), Some(Command::Check));
        assert!(app.vm.pending_stale());
        assert_eq!(app.vm.ticket(), ticket);
        assert_eq!(app.vm.last_failure(), None);
        assert_eq!(app.vm.list_failure(), Some(Failure::Unconfirmed));
    }

    #[test]
    fn ordinary_list_queue_first_run_and_constructor_failure_return_without_effects() {
        for first_run in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs, View::AccelPanel);
            if first_run {
                app.first_run = Some(FirstRun::new());
            } else {
                app.backend_started = false;
            }
            let vm = app.vm.clone();
            let fr = app.first_run.clone();
            let saved = app.saved_meta.clone();
            app.list_fronts();
            assert_eq!(app.vm, vm);
            assert_eq!(app.first_run, fr);
            assert_eq!(app.saved_meta, saved);
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn ordinary_list_queue_open_receiver_retains_busy_until_existing_reply() {
        for success in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs, View::AccelPanel);
            let mut expected = app.vm.clone();
            expected.start_list();
            app.list_fronts();
            assert_eq!(app.vm, expected);
            let job = receiver.try_recv().unwrap();
            assert_eq!(job.ticket, app.vm.ticket());
            assert_eq!(job.value, Job::Data(DataCall::ListFronts));
            assert!(receiver.try_recv().is_err());
            app.handle_data_reply(
                &egui::Context::default(),
                DataReply::Fronts(if success {
                    Ok(fronts())
                } else {
                    Err(Failure::Unreachable)
                }),
            );
            assert_eq!(app.vm.panel_busy(), None);
            if success {
                assert_eq!(app.vm.list_failure(), None);
                assert_eq!(
                    receiver.try_recv().unwrap().value,
                    Job::SetFront(Some("synthetic-front".into()))
                );
            } else {
                assert_eq!(app.vm.list_failure(), Some(Failure::Unreachable));
            }
            assert!(receiver.try_recv().is_err());
        }
    }

    #[test]
    fn ordinary_list_queue_failure_after_subscription_reply_keeps_confirmed_success() {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver);
        let mut app = app(jobs, View::AccelPanel);
        app.vm
            .panel_subscribe("https://example.com/synthetic")
            .unwrap();
        app.handle_data_reply(&egui::Context::default(), DataReply::Subscribed(Ok((4, 1))));
        assert_eq!(app.vm.panel_busy(), None);
        assert_eq!(app.vm.list_failure(), Some(Failure::Unconfirmed));
        assert_eq!(app.vm.meta.sub_usable, Some(4));
        assert!(app.vm.meta.sub_updated_at.is_some());
        assert!(!app.vm.meta.sub_failed);
        assert_eq!(app.saved_meta, app.vm.meta);
        assert_eq!(app.vm.meta.front_ref.as_deref(), Some("synthetic-front"));
    }

    #[test]
    fn ordinary_list_queue_failure_after_tray_update_keeps_confirmed_success() {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver);
        let mut app = app(jobs, View::Main);
        let meta = app.vm.meta.clone();
        app.vm.start_ticketed(Command::UpdateSubscription).unwrap();
        app.handle_outcome(Outcome::Done(Command::UpdateSubscription));
        assert_eq!(app.vm.pending(), None);
        assert_eq!(app.vm.last_failure(), None);
        assert_eq!(app.vm.panel_busy(), None);
        assert_eq!(app.vm.list_failure(), Some(Failure::Unconfirmed));
        assert_eq!(app.vm.meta.sub_usable, meta.sub_usable);
        assert!(app.vm.meta.sub_updated_at.is_some());
        assert!(!app.vm.meta.sub_failed);
        assert_eq!(app.vm.meta.front_ref, meta.front_ref);
        assert_eq!(app.saved_meta, app.vm.meta);
    }
}

#[cfg(test)]
mod panel_import_queue_tests {
    use super::*;
    use crate::model::{Failure, PanelBusy, PanelProblem};
    use nextfo_service::protocol::LandingSummary;

    fn app(jobs: Sender<Ticketed<Job>>) -> NextfoApp {
        let (_updates, updates) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        app.vm.apply_status(Some(first_run::blocking_status()));
        app.vm.meta.landing_file = Some("previous.yaml".into());
        app.vm.meta.landing_protocol = Some("previous".into());
        app.vm.meta.landing_imported_at = Some(17);
        app.vm.meta.check_url_present = Some(true);
        app.vm.meta.front_ref = Some("synthetic-front".into());
        app.saved_meta = app.vm.meta.clone();
        app.vm.show(View::ExitPanel);
        assert!(app.backend_started && app.first_run.is_none());
        assert!(app.meta_path.is_none() && app.marker.is_none() && app.tray.is_none());
        app
    }

    fn picked(ticket: u64, path: Option<PathBuf>) -> SideMsg {
        SideMsg::Picked { ticket, path }
    }

    fn path() -> PathBuf {
        PathBuf::from(r"Z:\synthetic.yaml")
    }

    #[test]
    fn panel_import_queue_rejection_settles_only_new_import_without_metadata_change() {
        let (jobs, receiver) = mpsc::channel();
        drop(receiver); // Real SendError, no worker/thread/dialog/service.
        let mut app = app(jobs);
        assert!(app.vm.panel_pick());
        let before = app.vm.clone();
        let saved = app.saved_meta.clone();
        let ticket = app.vm.ticket();
        let mut expected = before.clone();
        expected.panel_picked(Some(path())).unwrap();
        expected.panel_imported(Err(Failure::Unconfirmed), 0); // Err never records time.
        app.handle_side(&egui::Context::default(), picked(ticket, Some(path())));
        assert_eq!(app.vm, expected);
        assert_eq!(app.vm.panel_busy(), None);
        assert_eq!(
            app.vm.panel_problem(),
            Some(PanelProblem::Service(Failure::Unconfirmed))
        );
        let problem = app.vm.panel_problem().unwrap();
        assert_eq!(problem.key(), Key::ErrUnconfirmed);
        assert_eq!(problem.code(), None);
        assert_eq!(app.vm.meta, before.meta);
        assert_eq!(app.vm.resident(), before.resident());
        assert_eq!(app.vm.pending(), before.pending());
        assert_eq!(app.vm.ticket(), ticket);
        assert_eq!(app.saved_meta, saved);
        assert!(app.side_rx.try_recv().is_err());
        // An extra picker completion cannot settle/import without a new Pick.
        app.handle_side(&egui::Context::default(), picked(ticket, Some(path())));
        assert_eq!(app.vm, expected);
        assert!(
            app.vm.panel_pick(),
            "only a later explicit click acquires another Pick"
        );
    }

    #[test]
    fn panel_import_queue_success_waits_for_existing_success_or_error_reply() {
        for success in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs);
            let meta = app.vm.meta.clone();
            let saved = app.saved_meta.clone();
            assert!(app.vm.panel_pick());
            let ticket = app.vm.ticket();
            let ctx = egui::Context::default();
            app.handle_side(&ctx, picked(ticket, Some(path())));
            assert_eq!(app.vm.panel_busy(), Some(PanelBusy::Import));
            assert_eq!(app.vm.panel_problem(), None);
            assert_eq!(app.vm.meta, meta);
            assert_eq!(app.saved_meta, saved);
            let job = receiver.try_recv().unwrap();
            assert_eq!(job.ticket, ticket);
            assert_eq!(
                job.value,
                Job::Data(DataCall::Import(path().to_string_lossy().into_owned()))
            );
            assert!(receiver.try_recv().is_err());
            app.handle_data_reply(
                &ctx,
                DataReply::Imported(if success {
                    Ok(LandingSummary {
                        check_url_present: None,
                        check_url_plaintext_http: false,
                        protocol: "vless-reality".into(),
                        connect_ready: true,
                    })
                } else {
                    Err(Failure::Unreachable)
                }),
            );
            assert_eq!(app.vm.panel_busy(), None);
            if success {
                assert_eq!(app.vm.panel_problem(), None);
                assert_eq!(app.vm.meta.landing_file.as_deref(), Some("synthetic.yaml"));
                assert_eq!(
                    app.vm.meta.landing_protocol.as_deref(),
                    Some("vless-reality")
                );
                assert!(app.vm.meta.landing_imported_at.is_some());
                assert_eq!(app.vm.meta.check_url_present, None);
            } else {
                assert_eq!(
                    app.vm.panel_problem(),
                    Some(PanelProblem::Service(Failure::Unreachable))
                );
                assert_eq!(app.vm.meta, meta);
            }
            assert_eq!(app.saved_meta, app.vm.meta); // Memory only: no persistence path.
            assert!(receiver.try_recv().is_err());
            assert!(app.marker.is_none() && app.meta_path.is_none() && !app.exiting);
        }
    }

    #[test]
    fn panel_import_queue_cancel_and_bad_paths_do_not_submit_or_invent_queue_failure() {
        for selected in [
            None,
            Some(PathBuf::from(r"Z:\synthetic.txt")),
            Some(PathBuf::from("relative.yaml")),
        ] {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs);
            assert!(app.vm.panel_pick());
            let mut expected = app.vm.clone();
            assert!(expected.panel_picked(selected.clone()).is_none());
            let ticket = app.vm.ticket();
            app.handle_side(&egui::Context::default(), picked(ticket, selected));
            assert_eq!(app.vm, expected);
            assert_eq!(app.vm.panel_busy(), None);
            assert_ne!(
                app.vm.panel_problem(),
                Some(PanelProblem::Service(Failure::Unconfirmed))
            );
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn panel_import_queue_old_ticket_cannot_submit_or_settle_new_owner() {
        let (jobs, receiver) = mpsc::channel();
        let mut app = app(jobs);
        assert!(app.vm.panel_pick());
        let old = app.vm.ticket();
        let current = app.vm.start_ticketed(Command::Check).unwrap();
        let before = app.vm.clone();
        let saved = app.saved_meta.clone();
        app.handle_side(&egui::Context::default(), picked(old, Some(path())));
        assert_eq!(app.vm, before);
        assert_eq!(app.vm.pending(), Some(Command::Check));
        assert_eq!(app.vm.ticket(), current);
        assert_eq!(app.saved_meta, saved);
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn panel_import_queue_extra_picker_result_does_not_settle_other_owners() {
        for busy in [
            None,
            Some(PanelBusy::Import),
            Some(PanelBusy::Subscribe),
            Some(PanelBusy::List),
        ] {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs);
            match busy {
                Some(PanelBusy::Import) => {
                    assert!(app.vm.panel_pick());
                    app.vm.panel_picked(Some(path())).unwrap();
                }
                Some(PanelBusy::Subscribe) => {
                    app.vm.show(View::AccelPanel);
                    app.vm
                        .panel_subscribe("https://example.com/synthetic")
                        .unwrap();
                }
                Some(PanelBusy::List) => app.vm.start_list(),
                None => {}
                _ => unreachable!(),
            }
            let before = app.vm.clone();
            let saved = app.saved_meta.clone();
            let ticket = app.vm.ticket();
            app.handle_side(&egui::Context::default(), picked(ticket, Some(path())));
            assert_eq!(app.vm, before);
            assert_eq!(app.saved_meta, saved);
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn panel_import_queue_first_run_retains_its_existing_independent_path() {
        for open in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let receiver = open.then_some(receiver);
            let mut app = app(jobs);
            let mut fr = FirstRun::new();
            fr.on_service(Some(&first_run::blocking_status()));
            fr.understood();
            fr.pick_exit_file().unwrap();
            app.first_run = Some(fr);
            let vm = app.vm.clone();
            let saved = app.saved_meta.clone();
            let ticket = app.vm.ticket();
            app.handle_side(&egui::Context::default(), picked(ticket, Some(path())));
            assert_eq!(app.vm, vm);
            assert_eq!(app.saved_meta, saved);
            let after = app.first_run.as_ref().unwrap();
            assert_eq!(after.step(), Step::Exit);
            if let Some(receiver) = receiver {
                assert_eq!(after.busy(), Some(Busy::Import));
                assert!(matches!(
                    receiver.try_recv().unwrap().value,
                    Job::Data(DataCall::Import(_))
                ));
                assert!(receiver.try_recv().is_err());
            } else {
                // Existing #253 behavior, not the ordinary panel finisher.
                assert_eq!(after.busy(), None);
                assert_eq!(
                    after.problem(),
                    Some(first_run::Problem::Service(Failure::Unconfirmed))
                );
            }
            assert_eq!(app.vm.panel_problem(), None);
        }
    }

    #[test]
    fn panel_import_queue_constructor_start_failure_keeps_picker_only_settlement() {
        let (jobs, receiver) = mpsc::channel();
        let mut app = app(jobs);
        assert!(app.vm.panel_pick());
        app.backend_started = false;
        apply_backend_start(false, &mut app.vm, &mut app.first_run);
        let mut expected = app.vm.clone();
        expected.panel_picked(None);
        let ticket = app.vm.ticket();
        app.handle_side(&egui::Context::default(), picked(ticket, Some(path())));
        assert_eq!(app.vm, expected);
        assert_eq!(app.vm.panel_busy(), None);
        assert_eq!(app.vm.last_failure(), Some(Failure::WorkerNotStarted));
        assert!(receiver.try_recv().is_err());
    }
}

#[cfg(test)]
mod panel_subscribe_queue_tests {
    use super::*;
    use crate::model::{Failure, PanelBusy, PanelProblem};
    use nextfo_service::protocol::FrontEntry;

    const URL: &str = "https://example.com/synthetic?token=fixture-only-marker";

    fn app(jobs: Sender<Ticketed<Job>>, stored: bool, failed: bool) -> NextfoApp {
        let (_updates, updates) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        app.vm.apply_status(Some(first_run::blocking_status()));
        app.vm.meta.landing_file = Some("synthetic.yaml".into());
        if stored {
            app.vm.meta.front_ref = Some("synthetic-front".into());
            let _ = app.vm.apply_fronts(Ok(FrontsView {
                fronts: vec![FrontEntry {
                    id: "synthetic-front".into(),
                    name: "synthetic".into(),
                    protocol: "trojan".into(),
                }],
                skipped: 0,
                unlisted: 1,
            }));
            app.vm.meta.sub_updated_at = Some(17);
        }
        app.vm.meta.sub_failed = failed;
        app.saved_meta = app.vm.meta.clone();
        app.vm.show(View::AccelPanel);
        assert_eq!(app.vm.meta.has_subscription(), stored);
        assert!(app.backend_started && app.first_run.is_none());
        assert!(app.meta_path.is_none() && app.marker.is_none() && app.tray.is_none());
        app
    }

    fn assert_masked(text: &str) {
        for private_part in ["example.com", "synthetic?", "fixture-only-marker"] {
            assert!(!text.contains(private_part));
        }
    }

    #[test]
    fn panel_subscribe_queue_rejection_preserves_all_metadata_for_both_failed_values() {
        for stored in [false, true] {
            for failed in [false, true] {
                for new_url in [false, true] {
                    if !stored && !new_url {
                        continue;
                    }
                    let (jobs, receiver) = mpsc::channel();
                    drop(receiver); // Real SendError; no worker or network operation.
                    let mut app = app(jobs, stored, failed);
                    app.sub_input = if new_url { URL } else { "  " }.into();
                    let before = app.vm.clone();
                    let saved = app.saved_meta.clone();
                    let ticket = app.vm.ticket();
                    let mut expected = before.clone();
                    expected.panel_subscribe(&app.sub_input).unwrap();
                    expected.panel_subscription_not_queued(ticket);
                    app.submit_panel_subscription(&egui::Context::default());
                    assert_eq!(app.vm, expected);
                    assert_eq!(app.vm.panel_busy(), None);
                    assert_eq!(
                        app.vm.panel_problem(),
                        Some(PanelProblem::Service(Failure::Unconfirmed))
                    );
                    assert_eq!(app.vm.meta, before.meta);
                    assert_eq!(app.vm.meta.sub_failed, failed);
                    assert_eq!(app.vm.meta.sub_updated_at, before.meta.sub_updated_at);
                    assert_eq!(app.vm.fronts(), before.fronts());
                    assert_eq!(app.saved_meta, saved);
                    assert_eq!(app.vm.pending(), before.pending());
                    assert_eq!(app.vm.ticket(), ticket);
                    assert!(app.sub_input.is_empty());
                    let problem = app.vm.panel_problem().unwrap();
                    assert_eq!(problem.key(), Key::ErrUnconfirmed);
                    assert_eq!(problem.code(), None);
                    for lang in [Lang::Zh, Lang::En] {
                        assert_masked(problem.key().text(lang));
                    }
                    assert_masked(&format!("{:?}", app.vm));
                    assert!(app.side_rx.try_recv().is_err());
                }
            }
        }
    }

    #[test]
    fn panel_subscribe_queue_open_receiver_keeps_busy_and_masks_new_or_stored_argument() {
        for new_url in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs, true, false);
            app.sub_input = if new_url {
                format!("  {URL}  ")
            } else {
                " ".into()
            };
            let mut expected = app.vm.clone();
            expected.panel_subscribe(&app.sub_input).unwrap();
            let saved = app.saved_meta.clone();
            app.submit_panel_subscription(&egui::Context::default());
            assert_eq!(app.vm, expected);
            assert_eq!(app.vm.panel_busy(), Some(PanelBusy::Subscribe));
            assert_eq!(app.saved_meta, saved);
            assert!(app.sub_input.is_empty());
            let job = receiver.try_recv().unwrap();
            assert_eq!(job.ticket, app.vm.ticket());
            assert_masked(&format!("{:?}", job));
            match job.value {
                Job::Data(DataCall::Subscribe(url)) => {
                    if new_url {
                        let url = url.unwrap();
                        assert_eq!(url.expose(), URL);
                        assert_eq!(format!("{:?}", url), "https://***");
                    } else {
                        assert_eq!(url, None);
                    }
                }
                _ => panic!("only a Subscribe job is allowed"),
            }
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn panel_subscribe_queue_missing_or_bad_url_keeps_existing_validation_and_input_clear() {
        for stored in [false, true] {
            for input in [
                "",
                " ",
                "http://example.com/synthetic",
                "https://",
                "https://example.com/has space",
            ] {
                if stored && input.trim().is_empty() {
                    continue;
                }
                let (jobs, receiver) = mpsc::channel();
                let mut app = app(jobs, stored, false);
                app.sub_input = input.into();
                let mut expected = app.vm.clone();
                assert!(expected.panel_subscribe(input).is_none());
                let saved = app.saved_meta.clone();
                app.submit_panel_subscription(&egui::Context::default());
                assert_eq!(app.vm, expected);
                assert_eq!(app.vm.panel_busy(), None);
                assert_eq!(app.vm.panel_problem(), Some(PanelProblem::BadUrl));
                assert_eq!(app.saved_meta, saved);
                assert!(app.sub_input.is_empty());
                assert!(receiver.try_recv().is_err());
            }
        }
    }

    #[test]
    fn panel_subscribe_queue_disabled_or_existing_owner_never_submits_or_settles() {
        for case in 0..8 {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs, true, true);
            app.sub_input = URL.into();
            match case {
                0 => {
                    app.vm.panel_subscribe(URL).unwrap();
                }
                1 => app.vm.start_list(),
                2 | 3 => {
                    app.vm.show(View::ExitPanel);
                    assert!(app.vm.panel_pick());
                    if case == 3 {
                        app.vm
                            .panel_picked(Some(PathBuf::from(r"Z:\synthetic.yaml")))
                            .unwrap();
                    }
                }
                4 => {
                    app.vm.start_ticketed(Command::Check).unwrap();
                }
                5 => app.vm.show(View::Main),
                6 => app.first_run = Some(FirstRun::new()),
                _ => {
                    app.backend_started = false;
                    apply_backend_start(false, &mut app.vm, &mut app.first_run);
                }
            }
            let before = app.vm.clone();
            let fr = app.first_run.clone();
            let saved = app.saved_meta.clone();
            app.submit_panel_subscription(&egui::Context::default());
            assert_eq!(app.vm, before);
            assert_eq!(app.first_run, fr);
            assert_eq!(app.saved_meta, saved);
            assert_eq!(app.sub_input, URL, "disabled button does not consume input");
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn panel_subscribe_queue_submitted_success_and_error_keep_existing_reply_semantics() {
        for failed in [false, true] {
            for success in [false, true] {
                let (jobs, receiver) = mpsc::channel();
                let mut app = app(jobs, true, failed);
                app.sub_input = URL.into();
                let before = app.vm.meta.clone();
                let ctx = egui::Context::default();
                app.submit_panel_subscription(&ctx);
                assert!(matches!(
                    receiver.try_recv().unwrap().value,
                    Job::Data(DataCall::Subscribe(Some(_)))
                ));
                assert_eq!(app.vm.meta, before, "enqueue is not a backend reply");
                app.handle_data_reply(
                    &ctx,
                    DataReply::Subscribed(if success {
                        Ok((4, 1))
                    } else {
                        Err(Failure::Unreachable)
                    }),
                );
                if success {
                    assert_eq!(app.vm.panel_busy(), Some(PanelBusy::List));
                    assert_eq!(app.vm.meta.sub_usable, Some(4));
                    assert!(app.vm.meta.sub_updated_at.is_some());
                    assert!(!app.vm.meta.sub_failed);
                    assert_eq!(
                        receiver.try_recv().unwrap().value,
                        Job::Data(DataCall::ListFronts)
                    );
                } else {
                    assert_eq!(app.vm.panel_busy(), None);
                    assert_eq!(
                        app.vm.panel_problem(),
                        Some(PanelProblem::Service(Failure::Unreachable))
                    );
                    assert!(
                        app.vm.meta.sub_failed,
                        "only an actual submitted reply takes this path"
                    );
                    assert_eq!(app.vm.meta.sub_updated_at, before.sub_updated_at);
                    assert_eq!(app.vm.meta.sub_usable, before.sub_usable);
                }
                assert_eq!(app.vm.meta.front_ref, before.front_ref);
                assert_eq!(app.saved_meta, app.vm.meta); // Memory only; no persistence path.
                assert!(app.sub_input.is_empty() && receiver.try_recv().is_err());
                assert!(app.meta_path.is_none() && app.marker.is_none());
            }
        }
    }
}

#[cfg(test)]
mod first_run_connect_queue_tests {
    use super::*;
    use crate::model::Failure;
    use eframe::App as _;
    use nextfo_service::protocol::{ErrorCode, FrontEntry, LandingSummary};

    fn ready(chosen: bool) -> FirstRun {
        let mut fr = FirstRun::new();
        fr.on_service(Some(&first_run::blocking_status()));
        fr.understood();
        fr.pick_exit_file().unwrap();
        fr.file_picked(Some(PathBuf::from(r"Z:\synthetic.yaml")))
            .unwrap();
        fr.import_finished(Ok(LandingSummary {
            check_url_present: None,
            check_url_plaintext_http: false,
            protocol: "vless-reality".into(),
            connect_ready: true,
        }));
        fr.exit_continue();
        if chosen {
            fr.subscribe("https://example.com/synthetic").unwrap();
            fr.subscribe_finished(Ok((1, 0))).unwrap();
            fr.fronts_finished(Ok(FrontsView {
                fronts: vec![FrontEntry {
                    id: "synthetic-front".into(),
                    name: "synthetic".into(),
                    protocol: "trojan".into(),
                }],
                skipped: 0,
                unlisted: 0,
            }));
            fr.choose_front(Some("synthetic-front".into()));
            fr.accel_continue();
        } else {
            fr.skip_accel();
        }
        assert_eq!(fr.step(), Step::Ready);
        fr
    }

    fn app(
        jobs: Sender<Ticketed<Job>>,
        updates: Receiver<Ticketed<Update>>,
        chosen: bool,
    ) -> NextfoApp {
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        app.vm.apply_status(Some(first_run::blocking_status()));
        app.vm.meta.landing_file = Some("synthetic.yaml".into());
        app.vm.meta.sub_updated_at = Some(17);
        app.vm.meta.sub_usable = Some(1);
        app.vm.meta.front_ref = Some("stale-synthetic-front".into());
        app.saved_meta = app.vm.meta.clone();
        app.first_run = Some(ready(chosen));
        assert!(app.meta_path.is_none() && app.marker.is_none() && app.tray.is_none());
        app
    }

    fn perform_connect(app: &mut NextfoApp, ctx: &egui::Context) {
        let action = app.first_run.as_mut().unwrap().connect().unwrap();
        assert!(matches!(action, Action::Connect(_)));
        app.perform(ctx, action); // Actual production SetFront -> send wiring.
    }

    #[test]
    fn first_run_connect_queue_closed_receiver_settles_without_result_or_intent_rollback() {
        for chosen in [false, true] {
            let ctx = egui::Context::default();
            let (open_jobs, open_receiver) = mpsc::channel();
            let (_open_updates, open_up) = mpsc::channel();
            let mut open = app(open_jobs, open_up, chosen);
            perform_connect(&mut open, &ctx);
            assert_eq!(open_receiver.try_iter().count(), 2);
            let (closed_jobs, closed_receiver) = mpsc::channel();
            drop(closed_receiver); // Both sends may be rejected; no intermediate-close claim.
            let (_closed_updates, closed_up) = mpsc::channel();
            let mut closed = app(closed_jobs, closed_up, chosen);
            perform_connect(&mut closed, &ctx);
            let ticket = open.vm.ticket();
            let mut expected_vm = open.vm.clone();
            expected_vm.command_not_queued(ticket, Command::Connect);
            let mut expected_fr = open.first_run.clone().unwrap();
            assert!(!expected_fr
                .connect_finished(&Outcome::Failed(Command::Connect, Failure::Unconfirmed)));
            assert_eq!(
                closed.vm, expected_vm,
                "only existing local pending settlement"
            );
            assert_eq!(closed.first_run.as_ref(), Some(&expected_fr));
            assert_eq!(closed.vm.pending(), None);
            assert_eq!(closed.vm.last_failure(), Some(Failure::Unconfirmed));
            let fr = closed.first_run.as_ref().unwrap();
            assert_eq!(fr.step(), Step::Ready);
            assert_eq!(fr.busy(), None);
            assert_eq!(
                fr.problem(),
                Some(first_run::Problem::Service(Failure::Unconfirmed))
            );
            assert_eq!(fr.problem().unwrap().key(), Key::ErrUnconfirmed);
            assert_eq!(fr.problem().unwrap().code(), None);
            assert_eq!(closed.vm.meta, open.vm.meta);
            assert_eq!(closed.saved_meta, open.saved_meta);
            assert_eq!(
                closed.vm.meta.front_ref.as_deref(),
                chosen.then_some("synthetic-front")
            );
            assert_eq!(closed.vm.meta.sub_updated_at, Some(17));
            assert_eq!(closed.vm.meta.sub_usable, Some(1));
            assert!(closed.updates.try_recv().is_err() && closed.side_rx.try_recv().is_err());
            assert!(closed.marker.is_none() && closed.meta_path.is_none() && !closed.exiting);
            // Only a later explicit action could try again; completion was not set.
            assert!(expected_fr.connect().is_some());
        }
    }

    #[test]
    fn first_run_connect_queue_open_receiver_keeps_order_tickets_and_matching_outcome_contract() {
        for chosen in [false, true] {
            for outcome in [
                Outcome::Done(Command::Connect),
                Outcome::Failed(
                    Command::Connect,
                    Failure::Rejected(ErrorCode::AlreadyConnected),
                ),
                Outcome::Failed(Command::Connect, Failure::Unreachable),
            ] {
                let success = !matches!(outcome, Outcome::Failed(_, Failure::Unreachable));
                let (jobs, receiver) = mpsc::channel();
                let (updates, up) = mpsc::channel();
                let mut app = app(jobs, up, chosen);
                let before = app.vm.ticket();
                let ctx = egui::Context::default();
                perform_connect(&mut app, &ctx);
                let set_front = receiver.try_recv().unwrap();
                let run = receiver.try_recv().unwrap();
                assert_eq!(set_front.ticket, before);
                assert_eq!(
                    set_front.value,
                    Job::SetFront(chosen.then(|| "synthetic-front".into()))
                );
                assert_eq!(run.ticket, before + 1);
                assert_eq!(run.value, Job::Run(Command::Connect));
                assert_eq!(app.vm.pending(), Some(Command::Connect));
                assert_eq!(app.first_run.as_ref().unwrap().busy(), Some(Busy::Connect));
                assert!(receiver.try_recv().is_err());
                let mut frame = eframe::Frame::_new_kittest();
                updates
                    .send(Ticketed {
                        ticket: before,
                        value: Update::Outcome(Outcome::Done(Command::Connect)),
                    })
                    .unwrap();
                app.logic(&ctx, &mut frame);
                assert_eq!(app.vm.pending(), Some(Command::Connect));
                assert_eq!(app.first_run.as_ref().unwrap().busy(), Some(Busy::Connect));
                updates
                    .send(Ticketed {
                        ticket: run.ticket,
                        value: Update::Outcome(outcome),
                    })
                    .unwrap();
                app.logic(&ctx, &mut frame);
                assert_eq!(app.vm.pending(), None);
                if success {
                    assert!(app.first_run.is_none());
                } else {
                    let fr = app.first_run.as_ref().unwrap();
                    assert_eq!(fr.step(), Step::Ready);
                    assert_eq!(fr.busy(), None);
                    assert_eq!(
                        fr.problem(),
                        Some(first_run::Problem::Service(Failure::Unreachable))
                    );
                }
                assert!(receiver.try_recv().is_err());
                assert!(app.marker.is_none() && app.meta_path.is_none());
            }
        }
    }

    #[test]
    fn first_run_connect_queue_nonmatching_step_busy_or_command_keeps_legacy_path() {
        for case in 0..4 {
            let (jobs, receiver) = mpsc::channel();
            drop(receiver);
            let (_updates, up) = mpsc::channel();
            let mut app = app(jobs, up, false);
            let cmd = if case == 2 {
                Command::Unlock
            } else {
                Command::Connect
            };
            match case {
                0 => app.first_run = Some(FirstRun::new()), // Guard, not Ready.
                1 => {}                                     // Ready, no Connect busy acquired.
                2 => {
                    app.first_run.as_mut().unwrap().connect().unwrap();
                }
                _ => {
                    let mut fr = FirstRun::new();
                    fr.install().unwrap(); // Model action only, no installer.
                    app.first_run = Some(fr);
                }
            }
            let mut expected_vm = app.vm.clone();
            let mut expected_fr = app.first_run.clone();
            expected_vm
                .start_with_first_run(cmd, expected_fr.as_mut())
                .unwrap();
            app.send(cmd);
            assert_eq!(app.vm, expected_vm);
            assert_eq!(app.first_run, expected_fr);
            assert_eq!(app.vm.pending(), Some(cmd));
            assert!(app.updates.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }
}

#[cfg(test)]
mod cleanup_queue_tests {
    use super::*;
    use crate::model::Failure;
    use eframe::App as _;
    use nextfo_service::diagnostic_client::{Compatibility, DiagnosticRead, ReadFailure};
    use nextfo_service::diagnostics::{DiagnosticSession, Freshness};
    use nextfo_service::protocol::{BlockReason, ErrorCode, LandingSummary, UiState};

    fn app(jobs: Sender<Ticketed<Job>>, identity: bool) -> NextfoApp {
        let (_updates, updates) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        let mut status = first_run::blocking_status();
        status.ui = UiState::Unprotected;
        let guard = status.guard.as_mut().unwrap();
        guard.provider_present = false;
        guard.sublayer_present = false;
        guard.permit_filters = 0;
        guard.block_filters = 0;
        app.vm.apply_status(Some(status));
        app.vm.meta.landing_file = Some("synthetic.yaml".into());
        app.vm.meta.sub_updated_at = Some(17);
        app.vm.meta.sub_failed = true;
        app.vm.meta.front_ref = Some("synthetic-front".into());
        app.saved_meta = app.vm.meta.clone();
        app.vm.show(View::Diagnostics);
        app.vm.apply_diagnostic(
            app.vm.ticket(),
            crate::model::tests::pending_diagnostic(identity),
        );
        assert!(app.vm.cleanup_may_be_pending() && app.vm.cleanup_ready());
        app.vm.open_cleanup_confirmation();
        *app.vm
            .cleanup_confirmation_mut()
            .unwrap()
            .acknowledged_mut() = true;
        assert!(app.meta_path.is_none() && app.marker.is_none() && app.tray.is_none());
        app
    }

    #[test]
    fn cleanup_queue_closed_receiver_preserves_pending_truth_and_consumed_evidence() {
        for identity in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            drop(receiver); // Real SendError; no cleanup worker/native action.
            let mut app = app(jobs, identity);
            let before = app.vm.clone();
            let saved = app.saved_meta.clone();
            let mut expected = before.clone();
            // Exact existing post-confirmation / pre-queue baseline.
            let ticket = expected.confirm_cleanup(None).unwrap();
            assert_eq!(expected.pending(), Some(Command::Disconnect));
            expected.command_not_queued(ticket, Command::Disconnect);
            app.submit_cleanup();
            assert_eq!(app.vm, expected);
            assert_eq!(app.vm.ticket(), ticket);
            assert_eq!(app.vm.pending(), None);
            assert!(!app.vm.pending_stale());
            assert_eq!(app.vm.last_failure(), Some(Failure::Unconfirmed));
            assert_eq!(app.vm.last_failure().unwrap().key(), Key::ErrUnconfirmed);
            assert_eq!(app.vm.last_failure().unwrap().code(), None);
            assert!(app.vm.cleanup_may_be_pending());
            assert!(!app.vm.cleanup_ready() && !app.vm.diagnostic_current());
            assert!(app.vm.diagnostic().is_none() && app.vm.cleanup_confirmation().is_none());
            assert!(!app.vm.first_run_connect_enabled());
            assert_eq!(app.vm.main_button().action, MainAction::Refresh);
            assert_eq!(app.vm.resident(), before.resident());
            assert_eq!(app.vm.meta, before.meta);
            assert_eq!(app.saved_meta, saved);
            assert!(app.updates.try_recv().is_err() && app.side_rx.try_recv().is_err());
            // Consumed consent/evidence cannot be reused as an automatic retry.
            let settled = app.vm.clone();
            app.submit_cleanup();
            assert_eq!(app.vm, settled);
        }
    }

    #[test]
    fn cleanup_queue_open_receiver_and_no_reply_keep_the_new_owner_pending() {
        for identity in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs, identity);
            let mut expected = app.vm.clone();
            let ticket = expected.confirm_cleanup(None).unwrap();
            app.submit_cleanup();
            assert_eq!(app.vm, expected);
            let job = receiver.try_recv().unwrap();
            assert_eq!(job.ticket, ticket);
            assert_eq!(job.value, Job::Cleanup, "never substitute Run(Disconnect)");
            assert!(receiver.try_recv().is_err());
            drop(receiver); // After successful enqueue, loss/no reply is not SendError.
            app.logic(
                &egui::Context::default(),
                &mut eframe::Frame::_new_kittest(),
            );
            assert_eq!(app.vm, expected);
            assert_eq!(app.vm.pending(), Some(Command::Disconnect));
            assert!(app.vm.cleanup_may_be_pending());
            assert_eq!(app.vm.last_failure(), None);
        }
    }

    #[test]
    fn cleanup_queue_denied_confirmation_never_submits_or_changes_an_existing_owner() {
        for case in 0..10 {
            let (jobs, receiver) = mpsc::channel();
            let mut app = app(jobs, true);
            match case {
                0 => app.vm.cancel_cleanup(),
                1 => {
                    *app.vm
                        .cleanup_confirmation_mut()
                        .unwrap()
                        .acknowledged_mut() = false
                }
                2..=4 => {
                    let mut read = crate::model::tests::pending_diagnostic(true);
                    if let DiagnosticRead::Detailed(r) = &mut read {
                        match case {
                            2 => r.freshness = Freshness::Stale,
                            3 => r.stamp = None,
                            _ => r.session = DiagnosticSession::Active,
                        }
                    }
                    app.vm.apply_diagnostic(app.vm.ticket(), read);
                }
                5 => app.vm.apply_diagnostic(
                    app.vm.ticket(),
                    DiagnosticRead::Fallback {
                        compatibility: Compatibility::Unconfirmed,
                        diagnostic_failure: ReadFailure::Rejected(ErrorCode::BadRequest),
                        status: Err(ReadFailure::Rejected(ErrorCode::BadRequest)),
                    },
                ),
                6 | 7 => {
                    app.vm
                        .start_ticketed(if case == 6 {
                            Command::Check
                        } else {
                            Command::Disconnect
                        })
                        .unwrap();
                }
                8 => app.backend_started = false,
                _ => {
                    app.vm.cancel_cleanup();
                    let mut status = first_run::blocking_status();
                    status.ui = UiState::Blocked {
                        reason: BlockReason::ConnectFailed,
                    };
                    status.revision += 1;
                    app.vm.apply_status(Some(status));
                    app.vm.open_unlock();
                    assert!(app.vm.overlay().is_some());
                }
            }
            let before = app.vm.clone();
            let saved = app.saved_meta.clone();
            let fr = app.first_run.clone();
            app.submit_cleanup();
            assert_eq!(app.vm, before);
            assert_eq!(app.saved_meta, saved);
            assert_eq!(app.first_run, fr);
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn cleanup_queue_old_token_cannot_settle_new_pending_owner() {
        let (jobs, _receiver) = mpsc::channel();
        let mut app = app(jobs, true);
        let old = app.vm.confirm_cleanup(None).unwrap();
        app.vm.start_ticketed(Command::Check).unwrap();
        let before = app.vm.clone();
        // Finisher guard unit check, not a claimed race within synchronous send.
        app.vm.command_not_queued(old, Command::Disconnect);
        assert_eq!(app.vm, before);
        assert_eq!(app.vm.pending(), Some(Command::Check));
        assert!(app.vm.cleanup_may_be_pending());
    }

    fn at_exit() -> FirstRun {
        let mut fr = FirstRun::new();
        fr.on_service(Some(&first_run::blocking_status()));
        fr.understood();
        fr
    }

    #[test]
    fn cleanup_queue_rejection_keeps_existing_first_run_and_panel_abandonment_baseline() {
        for case in 0..5 {
            let (jobs, receiver) = mpsc::channel();
            drop(receiver);
            let mut app = app(jobs, true);
            let mut fr = at_exit();
            match case {
                0 | 1 => {
                    fr.pick_exit_file().unwrap();
                    fr.file_picked(Some(PathBuf::from(r"Z:\synthetic.yaml")))
                        .unwrap();
                    if case == 1 {
                        fr.import_finished(Ok(LandingSummary {
                            check_url_present: None,
                            check_url_plaintext_http: false,
                            protocol: "vless-reality".into(),
                            connect_ready: true,
                        }));
                        fr.exit_continue();
                        fr.subscribe("https://example.com/synthetic").unwrap();
                    }
                }
                2 => {
                    fr.pick_exit_file().unwrap();
                }
                3 => {
                    fr = FirstRun::new();
                    fr.install().unwrap(); // Model action only, no installer.
                }
                _ => {
                    // Defensive model fixture; no picker/import process exists.
                    app.vm.show(View::ExitPanel);
                    assert!(app.vm.panel_pick());
                    app.vm
                        .panel_picked(Some(PathBuf::from(r"Z:\synthetic.yaml")))
                        .unwrap();
                }
            }
            if case < 4 {
                app.first_run = Some(fr);
            }
            let mut expected_vm = app.vm.clone();
            let mut expected_fr = app.first_run.clone();
            let saved = app.saved_meta.clone();
            let ticket = expected_vm.confirm_cleanup(expected_fr.as_mut()).unwrap();
            expected_vm.command_not_queued(ticket, Command::Disconnect);
            app.submit_cleanup();
            assert_eq!(app.vm, expected_vm);
            assert_eq!(
                app.first_run, expected_fr,
                "do not restore or additionally finish old owners"
            );
            assert_eq!(app.saved_meta, saved);
            assert!(app.vm.cleanup_may_be_pending());
            assert!(app.vm.cleanup_confirmation().is_none() && !app.vm.cleanup_ready());
            if case == 3 {
                assert_eq!(app.first_run.as_ref().unwrap().busy(), Some(Busy::Install));
            }
        }
    }
}

#[cfg(test)]
mod first_run_unlock_queue_tests {
    use super::*;
    use crate::model::Failure;
    use eframe::App as _;
    use nextfo_service::protocol::{BlockReason, UiState};

    fn app(jobs: Sender<Ticketed<Job>>, updates: Receiver<Ticketed<Update>>) -> NextfoApp {
        let mut app = ui_submit_integration_tests::own_app(jobs, updates);
        let mut status = first_run::blocking_status();
        status.ui = UiState::Blocked {
            reason: BlockReason::ConnectFailed,
        };
        app.vm.apply_status(Some(status));
        app.vm.meta.landing_file = Some("synthetic.yaml".into());
        app.vm.meta.sub_updated_at = Some(17);
        app.saved_meta = app.vm.meta.clone();
        app.first_run = Some(FirstRun::new());
        app.vm.open_unlock();
        *app.vm.overlay_mut().unwrap().acknowledged_mut() = true;
        assert_eq!(app.vm.confirm_unlock(), Some(Command::Unlock));
        assert!(app.marker.is_none() && app.meta_path.is_none() && app.tray.is_none());
        app
    }

    #[test]
    fn first_run_unlock_queue_closed_receiver_preserves_confirmed_overlay_and_state() {
        for sub_failed in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            drop(receiver); // Real SendError; no worker/thread/process.
            let (_updates, up) = mpsc::channel();
            let mut app = app(jobs, up);
            app.vm.meta.sub_failed = sub_failed;
            app.saved_meta = app.vm.meta.clone();
            let meta = app.vm.meta.clone();
            let saved = app.saved_meta.clone();
            let mut expected = app.vm.clone();
            let mut expected_fr = app.first_run.clone();
            let ticket = expected
                .start_with_first_run(Command::Unlock, expected_fr.as_mut())
                .unwrap();
            expected.command_not_queued(ticket, Command::Unlock);
            app.submit_unlock(); // The actual overlay confirmation submission helper.
            assert_eq!(app.vm, expected, "only local post-start settlement");
            assert_eq!(app.first_run, expected_fr);
            assert_eq!(app.vm.meta, meta);
            assert_eq!(app.saved_meta, saved);
            assert_eq!(app.vm.pending(), None);
            assert!(!app.vm.pending_stale() && !app.vm.unlock_waiting());
            assert!(app.vm.overlay().unwrap().confirm_enabled());
            assert_eq!(app.vm.last_failure(), Some(Failure::Unconfirmed));
            assert_eq!(app.vm.last_failure().unwrap().key(), Key::ErrUnconfirmed);
            assert_eq!(app.vm.unlock_cancel_key(), Key::UnlockClose);
            assert!(app.updates.try_recv().is_err() && app.side_rx.try_recv().is_err());
            assert!(app.marker.is_none() && app.meta_path.is_none() && !app.exiting);
        }
    }

    #[test]
    fn first_run_unlock_queue_open_receiver_and_matching_outcomes_keep_existing_contract() {
        for outcome in [
            Outcome::Done(Command::Unlock),
            Outcome::Failed(Command::Unlock, Failure::ElevationCancelled),
        ] {
            let success = matches!(outcome, Outcome::Done(_));
            let (jobs, receiver) = mpsc::channel();
            let (updates, up) = mpsc::channel();
            let mut app = app(jobs, up);
            let mut expected = app.vm.clone();
            let mut expected_fr = app.first_run.clone();
            let old = app.vm.ticket();
            let ticket = expected
                .start_with_first_run(Command::Unlock, expected_fr.as_mut())
                .unwrap();
            app.submit_unlock();
            assert_eq!(app.vm, expected);
            assert_eq!(app.first_run, expected_fr);
            let queued = receiver.try_recv().unwrap();
            assert_eq!(queued.ticket, ticket);
            assert_eq!(queued.value, Job::Run(Command::Unlock));
            assert!(receiver.try_recv().is_err());
            assert!(app.vm.unlock_waiting() && app.vm.overlay().is_some());
            let ctx = egui::Context::default();
            let mut frame = eframe::Frame::_new_kittest();
            app.logic(&ctx, &mut frame); // No reply is not a local rejection.
            assert_eq!(app.vm, expected);
            updates
                .send(Ticketed {
                    ticket: old,
                    value: Update::Outcome(Outcome::Done(Command::Unlock)),
                })
                .unwrap();
            app.logic(&ctx, &mut frame);
            assert_eq!(app.vm, expected, "old outcome cannot settle current owner");
            updates
                .send(Ticketed {
                    ticket,
                    value: Update::Outcome(outcome),
                })
                .unwrap();
            app.logic(&ctx, &mut frame);
            assert_eq!(app.vm.pending(), None);
            assert_eq!(app.vm.overlay().is_none(), success);
            assert_eq!(
                app.first_run, expected_fr,
                "Unlock does not complete FirstRun"
            );
            assert_eq!(
                app.vm.resident(),
                expected.resident(),
                "CLI result is not fresh status"
            );
            assert_eq!(app.vm.meta, expected.meta);
            assert!(receiver.try_recv().is_err());
            assert!(app.marker.is_none() && app.meta_path.is_none());
        }
    }

    #[test]
    fn first_run_unlock_queue_denied_confirmation_preserves_existing_owner() {
        for case in 0..5 {
            let (jobs, receiver) = mpsc::channel();
            let (_updates, up) = mpsc::channel();
            let mut app = app(jobs, up);
            match case {
                0 => app.vm.cancel_unlock(),
                1 => *app.vm.overlay_mut().unwrap().acknowledged_mut() = false,
                2 => app.vm.start(Command::Unlock),
                3 => app.vm.start(Command::Check),
                _ => app.backend_started = false,
            }
            let before = app.vm.clone();
            let fr = app.first_run.clone();
            app.submit_unlock();
            assert_eq!(app.vm, before, "denied case {case}");
            assert_eq!(app.first_run, fr);
            assert!(receiver.try_recv().is_err() && app.side_rx.try_recv().is_err());
        }
    }

    #[test]
    fn first_run_unlock_queue_rejection_guard_rejects_stale_or_missing_owner() {
        for case in 0..6 {
            let (jobs, receiver) = mpsc::channel();
            let (_updates, up) = mpsc::channel();
            let mut app = app(jobs, up);
            let old = app
                .vm
                .start_with_first_run(Command::Unlock, app.first_run.as_mut())
                .unwrap();
            match case {
                0 => app.vm.start(Command::Unlock), // New owner, same command.
                1 => app.vm.start(Command::Check),
                2 => app.first_run = None,
                3 => *app.vm.overlay_mut().unwrap().acknowledged_mut() = false,
                4 => {
                    app.vm.abandon_wait();
                    app.vm.cancel_unlock();
                }
                _ => app.vm.abandon_wait(),
            }
            let before = app.vm.clone();
            let fr = app.first_run.clone();
            app.unlock_not_queued(old);
            assert_eq!(app.vm, before, "stale/missing owner {case}");
            assert_eq!(app.first_run, fr);
            assert!(receiver.try_recv().is_err());
        }
    }

    #[test]
    fn first_run_unlock_queue_non_first_run_keeps_existing_send_baseline() {
        for closed in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let receiver = if closed {
                drop(receiver);
                None
            } else {
                Some(receiver)
            };
            let (_updates, up) = mpsc::channel();
            let mut app = app(jobs, up);
            app.first_run = None;
            let mut expected = app.vm.clone();
            let ticket = expected
                .start_with_first_run(Command::Unlock, None)
                .unwrap();
            if closed {
                expected.command_not_queued(ticket, Command::Unlock);
            }
            app.submit_unlock();
            assert_eq!(app.vm, expected);
            assert!(app.first_run.is_none());
            if let Some(receiver) = receiver {
                let queued = receiver.try_recv().unwrap();
                assert_eq!(queued.ticket, ticket);
                assert_eq!(queued.value, Job::Run(Command::Unlock));
                assert!(receiver.try_recv().is_err());
            }
        }
    }
}

#[cfg(test)]
mod guard_repair_tests {
    use super::*;
    use crate::first_run::Registration::{Missing, Present, Unknown};
    use crate::model::Failure;

    #[test]
    fn completed_setup_only_offers_repair_for_confirmed_absence_on_real_worker() {
        for state in [Present, Unknown] {
            assert!(FirstRun::startup(false, true, true, || state).is_none());
        }
        for (real, started) in [(false, true), (true, false), (false, false)] {
            assert!(FirstRun::startup(false, real, started, || panic!("SCM queried")).is_none());
        }
        let mut fr = FirstRun::startup(false, true, true, || Missing).unwrap();
        assert!(fr.is_guard_repair() && fr.can_install());
        assert_eq!(fr.busy(), None);
        assert!(fr.request_install(|| Unknown).is_none());
        assert!(fr.can_install());
        assert!(fr.request_install(|| Present).is_none());
        assert!(!fr.can_install());
    }

    #[test]
    fn new_or_forced_setup_keeps_all_steps_and_fake_backend_skips_scm() {
        let marker = Path::new("synthetic-marker");
        for (exists, forced) in [(false, false), (true, true)] {
            let needs_setup = first_run::needs_first_run(Some(marker), forced, &|_| exists);
            for state in [Missing, Present, Unknown] {
                let mut fr = FirstRun::startup(needs_setup, true, true, || state).unwrap();
                assert!(!fr.is_guard_repair());
                assert_eq!(fr.can_install(), state != Present);
                fr.on_service(Some(&first_run::blocking_status()));
                assert_eq!(fr.step(), Step::Promise);
            }
            assert_eq!(
                FirstRun::startup(needs_setup, false, true, || panic!("SCM queried")),
                Some(FirstRun::new())
            );
        }
    }

    #[test]
    fn repair_waits_for_verified_pipe_before_restoring_main_and_reading_fronts() {
        let (jobs, rx) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, mpsc::channel().1);
        app.first_run = FirstRun::startup(false, true, true, || Missing);
        app.handle_status(Err(Failure::Unreachable));
        let fr = app.first_run.as_mut().unwrap();
        assert!(fr.can_install());
        assert!(matches!(
            fr.request_install(|| Missing),
            Some(Action::Install)
        ));
        fr.install_finished(Err(InstallError::Cancelled));
        assert!(fr.can_install());
        assert!(matches!(
            fr.request_install(|| Missing),
            Some(Action::Install)
        ));
        app.handle_status(Ok(first_run::blocking_status()));
        let fr = app.first_run.as_mut().unwrap();
        assert_eq!(fr.busy(), Some(Busy::Install));
        fr.install_finished(Ok(()));
        app.handle_status(Err(Failure::Unreachable));
        let mut partial = first_run::blocking_status();
        partial.guard = None;
        app.handle_status(Ok(partial));
        assert!(!app.first_run.as_ref().unwrap().can_install());
        assert!(rx.try_recv().is_err());
        app.handle_status(Ok(first_run::blocking_status()));
        assert!(app.first_run.is_none());
        assert_eq!(app.vm.view(), View::Main);
        assert_eq!(
            rx.try_recv().unwrap().value,
            Job::Data(DataCall::ListFronts)
        );
        app.handle_status(Ok(first_run::blocking_status()));
        assert!(rx.try_recv().is_err());
    }
}

#[cfg(test)]
mod startup_list_queue_tests {
    use super::*;
    use crate::model::Failure;

    fn saved_meta(chosen: bool, failed: bool) -> Meta {
        Meta {
            landing_file: Some("synthetic.yaml".into()),
            front_ref: chosen.then(|| "saved-synthetic-front".into()),
            sub_updated_at: Some(17),
            sub_usable: Some(3),
            sub_failed: failed,
            ..Meta::default()
        }
    }

    #[test]
    fn startup_list_queue_closed_receiver_reports_unconfirmed_without_invalidating_saved_choice() {
        for chosen in [false, true] {
            for failed in [false, true] {
                let (jobs, receiver) = mpsc::channel();
                drop(receiver); // A real SendError, no worker or service.
                let meta = saved_meta(chosen, failed);
                let mut vm = ViewModel::with_meta(meta.clone());
                let mut expected = vm.clone();
                assert_eq!(expected.apply_fronts(Err(Failure::Unconfirmed)), None);
                queue_initial_fronts(true, &jobs, &mut vm); // Actual constructor helper.
                assert_eq!(vm.list_failure(), Some(Failure::Unconfirmed));
                assert_eq!(vm.list_failure().unwrap().key(), Key::ErrUnconfirmed);
                assert_eq!(vm, expected, "only existing initial-list failure state");
                assert_eq!(vm.meta, meta, "not evidence that saved choice is absent");
                assert_eq!(vm.ticket(), 0);
                assert!(vm.fronts().is_none(), "no fabricated successful list");
                assert!(vm.panel_problem().is_none() && vm.last_failure().is_none());
                assert!(vm.pending().is_none() && vm.panel_busy().is_none());
            }
        }
    }

    #[test]
    fn startup_list_queue_open_receiver_sends_only_ticket_zero_list_and_preserves_model() {
        let (jobs, receiver) = mpsc::channel();
        let mut vm = ViewModel::with_meta(saved_meta(true, true));
        let before = vm.clone();
        queue_initial_fronts(true, &jobs, &mut vm);
        assert_eq!(vm, before, "no start_list/busy/ticket or fabricated reply");
        let queued = receiver.try_recv().unwrap();
        assert_eq!(queued.ticket, 0);
        assert_eq!(queued.value, Job::Data(DataCall::ListFronts));
        assert!(
            receiver.try_recv().is_err(),
            "no SetFront(None) or other job"
        );
        assert!(vm.list_failure().is_none());
    }

    #[test]
    fn startup_list_queue_backend_not_started_keeps_existing_worker_failure_path() {
        for first_run in [false, true] {
            let (jobs, receiver) = mpsc::channel();
            let mut vm = ViewModel::with_meta(saved_meta(true, true));
            let before = vm.clone();
            queue_initial_fronts(false, &jobs, &mut vm);
            assert_eq!(vm, before);
            assert!(receiver.try_recv().is_err());
            let mut fr = first_run.then(FirstRun::new);
            let mut expected_fr = fr.clone();
            let mut expected = before;
            apply_backend_start(false, &mut expected, &mut expected_fr);
            apply_backend_start(false, &mut vm, &mut fr); // Existing constructor order.
            assert_eq!(vm, expected);
            assert_eq!(fr, expected_fr);
            assert_eq!(vm.last_failure(), Some(Failure::WorkerNotStarted));
            assert_eq!(vm.list_failure(), None, "not a list request rejection");
            if let Some(fr) = fr {
                assert_eq!(
                    fr.problem(),
                    Some(first_run::Problem::Service(Failure::WorkerNotStarted))
                );
            }
            assert_eq!(vm.meta, saved_meta(true, true));
        }
    }
}

#[test]
fn only_current_admitted_commands_offer_cancellation() {
    let (jobs, _jobs) = mpsc::channel();
    let (updates, rx) = mpsc::channel();
    let mut app = ui_submit_integration_tests::own_app(jobs, rx);
    let (_tx, changes) = mpsc::channel();
    app.live = Some(LiveControl {
        changes,
        updates,
        ctx: egui::Context::default(),
        alive: Default::default(),
    });
    let ticket = app.vm.start_ticketed(Command::Connect).unwrap();
    assert!(app.release_action().is_none());
    app.accepted = Some((ticket, 19));
    assert_eq!(app.release_action(), Some(Key::CancelAndRelease));
    let newer = app.vm.start_ticketed(Command::Retry).unwrap();
    assert_ne!(newer, ticket);
    assert!(app.release_action().is_none());
    app.accepted = Some((newer, 20));
    assert_eq!(app.release_action(), Some(Key::CancelAndRelease));
    app.vm.start(Command::Unlock);
    assert!(app.release_action().is_none());
}
