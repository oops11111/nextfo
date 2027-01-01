//! Separate own-viewport test. The existing layout fixture remains effect-isolated.
use super::*;
use crate::model::Failure;
use nextfo_service::protocol::{SessionState, UiState};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
const ACK: &str = "own-viewport-fixed-submit-v1";
const LIMIT_MS: u64 = 60_000;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Control {
    Open,
    Ack,
    Submit,
}
#[derive(Clone, Copy)]
struct Hit {
    rect: egui::Rect,
    enabled: bool,
    visible: bool,
    frame: u64,
    viewport: egui::ViewportId,
}
#[derive(Clone, Copy)]
struct Status {
    serial: u64,
    ticket: u64,
    blocking: bool,
    clean: bool,
    observed_ms: u64,
}
#[derive(Clone, Copy)]
enum Completion {
    Done,
    Unknown,
    Failed,
}
#[derive(Clone, Default)]
struct Probe {
    frame: u64,
    now_ms: u64,
    hits: [Option<Hit>; 3],
    status: Option<Status>,
    outcome: Option<(u64, Completion, u64)>,
    ticket: u64,
    overlay: bool,
    ack: bool,
    pending: bool,
}
fn key() -> Id {
    Id::unique("own-submit-observation-only")
}
fn probe(ctx: &egui::Context) -> Probe {
    ctx.data(|d| d.get_temp::<Probe>(key())).unwrap_or_default()
}
pub(super) fn record_hit(ui: &egui::Ui, control: Control, response: &egui::Response) {
    let viewport = ui.ctx().viewport_id();
    let visible = ui.clip_rect().contains(response.rect.center());
    ui.ctx().data_mut(|d| {
        if let Some(mut p) = d.get_temp::<Probe>(key()) {
            p.hits[control as usize] = Some(Hit {
                rect: response.rect,
                enabled: response.enabled(),
                visible,
                frame: p.frame,
                viewport,
            });
            d.insert_temp(key(), p);
        }
    });
}
pub(super) fn record_update(ctx: &egui::Context, ticket: u64, update: &Update) {
    ctx.data_mut(|d| {
        let Some(mut p) = d.get_temp::<Probe>(key()) else {
            return;
        };
        match update {
            Update::Status(result) => {
                let serial = p.status.map_or(1, |s| s.serial + 1);
                p.status = Some(match result {
                    Ok(s) => Status {
                        serial,
                        ticket,
                        blocking: s.session == SessionState::Idle
                            && matches!(s.ui, UiState::Blocked { .. })
                            && s.guard_error.is_none()
                            && s.guard.as_ref().is_some_and(|g| {
                                g.provider_present && g.sublayer_present && g.block_filters > 0
                            }),
                        clean: s.session == SessionState::Idle
                            && s.ui == UiState::Unprotected
                            && s.guard.as_ref().is_some_and(|g| g.is_clean())
                            && s.guard_error.is_none(),
                        observed_ms: p.now_ms,
                    },
                    Err(_) => Status {
                        serial,
                        ticket,
                        blocking: false,
                        clean: false,
                        observed_ms: p.now_ms,
                    },
                });
            }
            Update::Outcome(Outcome::Done(Command::Unlock)) => {
                p.outcome = Some((ticket, Completion::Done, p.status.map_or(0, |s| s.serial)))
            }
            Update::Outcome(Outcome::Failed(Command::Unlock, f)) => {
                p.outcome = Some((
                    ticket,
                    if matches!(f, Failure::Unknown | Failure::Unconfirmed) {
                        Completion::Unknown
                    } else {
                        Completion::Failed
                    },
                    p.status.map_or(0, |s| s.serial),
                ))
            }
            _ => {}
        }
        d.insert_temp(key(), p);
    });
}
// Exactly four captures and three press/release pairs. No arbitrary action API.
#[derive(Default)]
struct Flow {
    step: u8,
    capture: Option<u8>,
    failed: bool,
    last_ms: u64,
    last_input: Option<u64>,
    initial_ticket: u64,
    initial_serial: u64,
    submits: u8,
    press: Option<(Control, egui::Rect, egui::ViewportId)>,
    manual_boundary: bool,
    closing: bool,
}
impl Flow {
    fn check(&mut self, ms: u64) {
        if ms < self.last_ms || ms > LIMIT_MS {
            self.failed = true
        }
        self.last_ms = ms;
    }
    fn blocking_now(&self, p: &Probe) -> bool {
        !p.pending
            && p.status.is_some_and(|s| {
                s.blocking
                    && self.last_ms >= s.observed_ms
                    && self.last_ms - s.observed_ms
                        <= nextfo_service::client::LOCAL_BUDGET.as_millis() as u64
            })
    }
    fn observe(&mut self, p: &Probe, ms: u64) {
        // Accepted late uncertainty remains an ownership fact even after a
        // logical deadline/capture failure. Never resume input or wash failure.
        if matches!(p.outcome,Some((ticket,Completion::Unknown,_)) if ticket==p.ticket && ticket>self.initial_ticket)
        {
            self.manual_boundary = true;
            self.failed = true;
        }
        self.check(ms);
        if self.failed {
            return;
        }
        if (1..=11).contains(&self.step) && !self.blocking_now(p) {
            self.failed = true;
            return;
        }
        match self.step {
            0 if self.blocking_now(p) => {
                self.initial_ticket = p.ticket;
                self.initial_serial = p.status.unwrap().serial;
                self.step = 1;
            }
            4 if p.overlay && !p.ack && p.hits[2].is_some_and(|h| !h.enabled) => self.step = 5,
            8 if p.overlay && p.ack && p.hits[2].is_some_and(|h| h.enabled) => self.step = 9,
            12 => {
                if let Some((ticket, outcome, done_serial)) = p.outcome {
                    if ticket > self.initial_ticket && ticket == p.ticket {
                        match outcome {
                            Completion::Done
                                if !p.pending
                                    && p.status.is_some_and(|s| {
                                        s.clean
                                            && s.ticket == ticket
                                            && s.serial > done_serial
                                            && s.serial > self.initial_serial
                                            && ms >= s.observed_ms
                                            && ms - s.observed_ms
                                                <= nextfo_service::client::LOCAL_BUDGET.as_millis()
                                                    as u64
                                    }) =>
                            {
                                self.step = 13
                            }
                            Completion::Unknown => {
                                self.failed = true;
                                self.manual_boundary = true;
                            }
                            Completion::Failed => self.failed = true,
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    fn close_ready(&mut self, external: bool, pending: bool) -> bool {
        if self.closing {
            return true;
        }
        if external {
            self.failed = true;
            return !pending;
        }
        if self.manual_boundary || pending {
            return false;
        }
        if self.failed || self.step == 14 {
            self.closing = true;
            return true;
        }
        false
    }
    fn capture_request(&mut self) -> Option<u8> {
        if self.failed || self.capture.is_some() {
            return None;
        }
        let shot = match self.step {
            1 => 0,
            5 => 1,
            9 => 2,
            13 => 3,
            _ => return None,
        };
        self.capture = Some(shot);
        Some(shot)
    }
    fn captured(&mut self, shot: u8) -> bool {
        if self.failed
            || self.capture != Some(shot)
            || !matches!((self.step, shot), (1, 0) | (5, 1) | (9, 2) | (13, 3))
        {
            self.failed = true;
            return false;
        }
        self.capture = None;
        self.step += 1;
        true
    }
    fn input(&mut self, p: &Probe, viewport: egui::ViewportId) -> Option<(egui::Pos2, bool)> {
        if self.failed || self.last_input == Some(p.frame) {
            return None;
        }
        let (control, pressed) = match self.step {
            2 => (Control::Open, true),
            3 => (Control::Open, false),
            6 => (Control::Ack, true),
            7 => (Control::Ack, false),
            10 => (Control::Submit, true),
            11 => (Control::Submit, false),
            _ => return None,
        };
        if !self.blocking_now(p) {
            self.failed = true;
            return None;
        }
        let Some(h) = p.hits[control as usize] else {
            self.failed = true;
            return None;
        };
        if viewport != egui::ViewportId::ROOT
            || h.viewport != viewport
            || h.frame != p.frame
            || !h.enabled
            || !h.visible
            || !h.rect.is_finite()
            || !h.rect.is_positive()
        {
            self.failed = true;
            return None;
        }
        if pressed {
            self.press = Some((control, h.rect, viewport));
        } else if self.press.take() != Some((control, h.rect, viewport)) {
            self.failed = true;
            return None;
        }
        if self.step == 10 {
            self.submits += 1;
            if self.submits != 1 {
                self.failed = true;
                return None;
            }
        }
        self.last_input = Some(p.frame);
        self.step += 1;
        Some((h.rect.center(), pressed))
    }
}
fn gate(ack: Option<&str>) -> bool {
    ack == Some(ACK)
}
pub(super) fn ppm(image: &egui::ColorImage) -> Result<Vec<u8>, ()> {
    let [w, h] = image.size;
    if w == 0 || h == 0 || w > 2048 || h > 2048 || w.checked_mul(h) != Some(image.pixels.len()) {
        return Err(());
    }
    let mut b = format!("P6\n{w} {h}\n255\n").into_bytes();
    for p in &image.pixels {
        let [r, g, b0, _] = p.to_array();
        b.extend_from_slice(&[r, g, b0]);
    }
    Ok(b)
}

#[derive(Clone, Copy)]
pub(super) struct Stamp {
    pub(super) utc_ns: u128,
    pub(super) qpc: i64,
    pub(super) frequency: i64,
}
// Test-only clock, used only by the explicitly gated native entry/callback.
pub(super) fn stamp() -> Option<Stamp> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    }
    let (mut qpc, mut frequency) = (0, 0);
    if unsafe { QueryPerformanceCounter(&mut qpc) } == 0
        || unsafe { QueryPerformanceFrequency(&mut frequency) } == 0
        || qpc <= 0
        || frequency <= 0
    {
        return None;
    }
    Some(Stamp {
        utc_ns: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos(),
        qpc,
        frequency,
    })
}
struct Capture {
    shot: u8,
    image: Arc<egui::ColorImage>,
    request: Stamp,
    callback: Option<Stamp>,
    request_frame: u64,
    callback_frame: u64,
}

struct OwnWindow {
    app: NextfoApp,
    flow: Flow,
    directory: PathBuf,
    captures: Receiver<Capture>,
    capture_tx: Sender<Capture>,
    accepted: Arc<std::sync::atomic::AtomicBool>,
    started: Instant,
    last_utc: u128,
    manual_announced: bool,
}
impl eframe::App for OwnWindow {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // This test owns ONLY this viewport. Never synthesize desktop input.
        raw.events.clear();
        raw.dropped_files.clear();
        raw.hovered_files.clear();
        self.flow
            .check(self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64);
        if let Some((pos, pressed)) = self.flow.input(&probe(ctx), raw.viewport_id) {
            raw.events.push(egui::Event::PointerMoved(pos));
            raw.events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if self.flow.closing {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        ctx.data_mut(|d| {
            let mut p = d.get_temp::<Probe>(key()).unwrap_or_default();
            p.now_ms = self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
            d.insert_temp(key(), p);
        });
        eframe::App::logic(&mut self.app, ctx, frame);
        let utc = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        if utc == 0 || utc < self.last_utc {
            self.flow.failed = true
        }
        self.last_utc = utc;
        while let Ok(capture) = self.captures.try_recv() {
            let Capture {
                shot,
                image,
                request,
                callback,
                request_frame,
                callback_frame,
            } = capture;
            let Some(callback) = callback else {
                self.flow.failed = true;
                continue;
            };
            if self.flow.capture != Some(shot)
                || shot >= 4
                || callback.frequency != request.frequency
                || callback.qpc < request.qpc
                || callback.utc_ns < request.utc_ns
                || callback_frame < request_frame
            {
                self.flow.failed = true;
                continue;
            }
            let saved=ppm(&image).and_then(|bytes| {
                use std::io::Write;
                let mut file=std::fs::File::create_new(self.directory.join(format!("captured-{shot}.ppm"))).map_err(|_|())?;
                file.write_all(&bytes).map_err(|_|())?;file.sync_all().map_err(|_|())?;
                let row=serde_json::json!({"class":"captured","index":shot,"request_utc_unix_ns":request.utc_ns.to_string(),"callback_utc_unix_ns":callback.utc_ns.to_string(),"request_qpc":request.qpc,"callback_qpc":callback.qpc,"frequency":request.frequency,"request_frame":request_frame,"callback_frame":callback_frame,"width":image.size[0],"height":image.size[1]});
                let mut record=std::fs::File::create_new(self.directory.join(format!("captured-{shot}.json"))).map_err(|_|())?;
                record.write_all(row.to_string().as_bytes()).map_err(|_|())?;record.sync_all().map_err(|_|())
            });
            if saved.is_err() || !self.flow.captured(shot) {
                self.flow.failed = true
            } else {
                println!(
                    "captured index={shot} callback_qpc={} frequency={}",
                    callback.qpc, callback.frequency
                );
            }
        }
        self.flow.observe(
            &probe(ctx),
            self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64,
        );
        // eframe may run logic without ui while occluded/minimized. A real
        // pending operation must still prevent a close in that path.
        if self.app.vm.pending().is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ctx.data_mut(|d| {
            let mut p = d.get_temp::<Probe>(key()).unwrap_or_default();
            p.frame += 1;
            p.hits = [None; 3];
            d.insert_temp(key(), p);
        });
        eframe::App::ui(&mut self.app, ui, frame);
        ctx.data_mut(|d| {
            let mut p = d.get_temp::<Probe>(key()).unwrap_or_default();
            p.ticket = self.app.vm.ticket();
            p.overlay = self.app.vm.overlay().is_some();
            p.ack = self.app.vm.overlay().is_some_and(|o| o.confirm_enabled());
            p.pending = self.app.vm.pending().is_some();
            d.insert_temp(key(), p);
        });
        // Decide close only AFTER this frame's actual widget release has
        // been consumed and pending reflects a potentially started operation.
        let external = ctx.input(|i| i.viewport().close_requested());
        if self.flow.manual_boundary && !self.manual_announced {
            println!("manual_boundary=true outcome_unknown; retain owner, Root must verify helper before closing");
            self.manual_announced = true;
        }
        if self
            .flow
            .close_ready(external, self.app.vm.pending().is_some())
        {
            self.accepted.store(
                !self.flow.failed
                    && !self.flow.manual_boundary
                    && self.flow.step == 14
                    && self.flow.submits == 1,
                std::sync::atomic::Ordering::SeqCst,
            );
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if self.app.vm.pending().is_some() || self.flow.manual_boundary {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if let Some(shot) = self.flow.capture_request() {
            let tx = self.capture_tx.clone();
            let Some(request) = stamp() else {
                self.flow.failed = true;
                return;
            };
            let request_frame = ctx.cumulative_frame_nr();
            let callback_ctx = ctx.clone();
            ctx.request_screenshot(move |image| {
                let callback = stamp();
                let callback_frame = callback_ctx.cumulative_frame_nr();
                let _ = tx.send(Capture {
                    shot,
                    image,
                    request,
                    callback,
                    request_frame,
                    callback_frame,
                });
            });
        }
    }
}

// Own the real worker through success, error and unwinding. Sending Stop is
// not exit proof; a receiver already closed is normal, actual join is required.
pub(super) struct WorkerOwner {
    pub(super) jobs: Sender<Ticketed<Job>>,
    pub(super) handle: Option<std::thread::JoinHandle<()>>,
    pub(super) stop_attempted: bool,
}
impl WorkerOwner {
    pub(super) fn finish(&mut self) -> bool {
        if !self.stop_attempted {
            self.stop_attempted = true;
            let _ = self.jobs.send(Ticketed {
                ticket: u64::MAX,
                value: Job::Stop,
            });
        }
        self.handle.take().is_none_or(|h| h.join().is_ok())
    }
}
impl Drop for WorkerOwner {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}
pub(super) fn own_app(
    jobs: Sender<Ticketed<Job>>,
    updates: Receiver<Ticketed<Update>>,
) -> NextfoApp {
    let (side_tx, side_rx) = mpsc::channel();
    let (_, tray_rx) = mpsc::channel();
    NextfoApp {
        landing: Default::default(),
        exits: Default::default(),
        login: Default::default(),
        filter: Default::default(),
        watch: Default::default(),
        backend_started: true,
        live: None,
        accepted: None,
        vm: ViewModel::new(),
        jobs,
        updates,
        tray_rx,
        tray: None,
        exiting: false,
        first_run: None,
        marker: None,
        side_tx,
        side_rx,
        sub_input: String::new(),
        meta_path: None,
        saved_meta: Meta::default(),
        fixture_effects: None,
        pending_since: None,
    }
}

// Only the ignored entry calls this function. ACK is checked before all I/O.
fn with_ack(ack: Option<&str>, work: impl FnOnce() -> Result<(), ()>) -> Result<(), ()> {
    if !gate(ack) {
        return Err(());
    }
    work()
}
fn native_run(ack: Option<&str>) -> Result<(), ()> {
    if !gate(ack) {
        eprintln!("submit stage=ack_required");
    }
    with_ack(ack, native_body)
}
fn native_body() -> Result<(), ()> {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/d-live/ui-submit-own-window-native");
    super::create_capture_dir(&directory).map_err(|err| {
        eprintln!("submit stage=capture_directory kind={:?}", err.kind());
    })?;
    let (jobs, rx) = mpsc::channel();
    let (updates, up) = mpsc::channel();
    let worker = std::thread::Builder::new()
        .name("submit-test-production-worker".into())
        .spawn(move || run_worker(&mut PipeBackend, &rx, &updates, &|| {}, POLL_INTERVAL))
        .map_err(|_| ())?;
    let mut owner = WorkerOwner {
        jobs: jobs.clone(),
        handle: Some(worker),
        stop_attempted: false,
    };
    let app = own_app(jobs, up);
    let accepted = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let result = accepted.clone();
    let (capture_tx, captures) = mpsc::channel();
    let options = eframe::NativeOptions {
        viewport: window_viewport(),
        run_and_return: true,
        persist_window: false,
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..Default::default()
    };
    let window = eframe::run_native(
        "own-viewport-submit",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            cc.egui_ctx
                .data_mut(|d| d.insert_temp(key(), Probe::default()));
            println!("UI_SUBMIT_READY test-owned-window; awaiting actual Idle/Blocking");
            Ok(Box::new(OwnWindow {
                app,
                flow: Flow::default(),
                directory,
                captures,
                capture_tx,
                accepted: result,
                started: Instant::now(),
                last_utc: 0,
                manual_announced: false,
            }))
        }),
    );
    // Outer scope owns the actual JoinHandle even when native window creation fails.
    // Stop is queued once. Join may wait for a real outstanding OS operation; no detach/kill/replay.
    let joined = owner.finish();
    if let Err(error) = window {
        eprintln!(
            "submit stage={} joined={joined}",
            crate::fixture_window_error(&error)
        );
        return Err(());
    }
    if !joined || !accepted.load(std::sync::atomic::Ordering::SeqCst) {
        eprintln!("submit stage=completion joined={joined}");
        return Err(());
    }
    Ok(())
}
#[test]
#[ignore = "real own native window + installed pipe + confirmed elevation; Root recovery/baseline approval required"]
fn ui_submit_own_window_native() {
    let ack = std::env::var("NEXTFO_UI_SUBMIT_NATIVE_ACK").ok();
    assert!(
        native_run(ack.as_deref()).is_ok(),
        "own-window-submit fixed failure; not native acceptance"
    );
}

#[test]
fn capture_dir_bootstraps_parent_but_never_reuses_evidence() {
    let root = std::env::temp_dir().join(format!(
        "nextfo-capture-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let parent = root.join("d-live");
    let out = parent.join("submit");
    super::create_capture_dir(&out).unwrap();
    assert_eq!(
        super::create_capture_dir(&out).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    std::fs::remove_dir(out).unwrap();
    std::fs::remove_dir(parent).unwrap();
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn missing_ack_refuses_before_native_run_io() {
    let calls = std::cell::Cell::new(0);
    for ack in [None, Some("wrong")] {
        assert!(with_ack(ack, || {
            calls.set(calls.get() + 1);
            Ok(())
        })
        .is_err());
    }
    assert_eq!(calls.get(), 0);
    assert!(with_ack(Some(ACK), || {
        calls.set(calls.get() + 1);
        Ok(())
    })
    .is_ok());
    assert_eq!(calls.get(), 1);
}
#[test]
fn phase_rejects_bad_hits_and_scope_without_submit() {
    for bad in 0..4 {
        let mut f = Flow {
            step: 2,
            ..Default::default()
        };
        let mut p = Probe {
            frame: 1,
            status: Some(Status {
                serial: 1,
                ticket: 0,
                blocking: true,
                clean: false,
                observed_ms: 0,
            }),
            ..Default::default()
        };
        p.hits[0] = Some(Hit {
            rect: egui::Rect::from_min_max(egui::pos2(1., 1.), egui::pos2(20., 20.)),
            enabled: bad != 0,
            visible: bad != 1,
            frame: 1,
            viewport: egui::ViewportId::ROOT,
        });
        if bad == 2 {
            p.hits[0].as_mut().unwrap().rect = egui::Rect::NOTHING;
        }
        let scope = if bad == 3 {
            egui::ViewportId::from_hash_of("foreign")
        } else {
            egui::ViewportId::ROOT
        };
        assert!(f.input(&p, scope).is_none());
        assert!(f.failed);
        assert_eq!(f.submits, 0);
    }
}
#[test]
fn capture_must_complete_and_late_unknown_cannot_pass() {
    let mut f = Flow {
        step: 1,
        ..Default::default()
    };
    assert_eq!(f.capture_request(), Some(0));
    assert_eq!(f.capture_request(), None);
    assert_eq!(f.step, 1);
    f.check(LIMIT_MS + 1);
    assert!(!f.captured(0));
    assert!(f.failed);
    let mut f = Flow {
        step: 12,
        initial_ticket: 0,
        ..Default::default()
    };
    let mut p = Probe {
        ticket: 1,
        outcome: Some((0, Completion::Done, 2)),
        status: Some(Status {
            serial: 2,
            ticket: 1,
            blocking: false,
            clean: true,
            observed_ms: 0,
        }),
        ..Default::default()
    };
    f.observe(&p, 1);
    assert_eq!(f.step, 12);
    p.outcome = Some((1, Completion::Unknown, 2));
    f.observe(&p, 2);
    assert!(f.failed);
    assert_ne!(f.step, 14);
}
#[test]
fn fixed_submit_press_release_is_once_and_frames_are_distinct() {
    let mut f = Flow {
        step: 10,
        ..Default::default()
    };
    let mut p = Probe {
        frame: 1,
        status: Some(Status {
            serial: 1,
            ticket: 0,
            blocking: true,
            clean: false,
            observed_ms: 0,
        }),
        ..Default::default()
    };
    p.hits[2] = Some(Hit {
        rect: egui::Rect::from_min_max(egui::pos2(1., 1.), egui::pos2(20., 20.)),
        enabled: true,
        visible: true,
        frame: 1,
        viewport: egui::ViewportId::ROOT,
    });
    assert_eq!(f.input(&p, egui::ViewportId::ROOT).map(|x| x.1), Some(true));
    assert!(f.input(&p, egui::ViewportId::ROOT).is_none());
    p.frame = 2;
    p.hits[2].as_mut().unwrap().frame = 2;
    assert_eq!(
        f.input(&p, egui::ViewportId::ROOT).map(|x| x.1),
        Some(false)
    );
    assert_eq!(f.submits, 1);
    assert!(f.input(&p, egui::ViewportId::ROOT).is_none());
}
#[test]
fn ppm_is_bounded_and_worker_stop_is_actually_joined() {
    assert!(ppm(&egui::ColorImage::new([0, 0], Vec::new())).is_err());
    assert!(ppm(&egui::ColorImage::new([1, 1], vec![Color32::RED])).is_ok());
    let (jobs, rx) = mpsc::channel();
    let (up, _) = mpsc::channel();
    struct NoIo;
    impl Backend for NoIo {
        fn call(
            &mut self,
            _: nextfo_service::Request,
        ) -> Result<nextfo_service::Response, Failure> {
            panic!("Stop must precede all fake I/O")
        }
    }
    jobs.send(Ticketed {
        ticket: 0,
        value: Job::Stop,
    })
    .unwrap();
    let owner = std::thread::spawn(move || run_worker(&mut NoIo, &rx, &up, &|| {}, POLL_INTERVAL));
    assert!(owner.join().is_ok());
}

#[test]
fn old_clean_before_done_and_guard_change_before_click_are_refused() {
    let mut f = Flow {
        step: 12,
        initial_ticket: 0,
        ..Default::default()
    };
    let mut p = Probe {
        ticket: 1,
        outcome: Some((1, Completion::Done, 2)),
        status: Some(Status {
            serial: 2,
            ticket: 1,
            blocking: false,
            clean: true,
            observed_ms: 0,
        }),
        ..Default::default()
    };
    f.observe(&p, 1);
    assert_eq!(f.step, 12, "old Clean cannot settle late Done");
    p.status.as_mut().unwrap().serial = 3;
    f.observe(&p, 2);
    assert_eq!(f.step, 13);
    for mark in [
        None,
        Some(Status {
            serial: 1,
            ticket: 0,
            blocking: false,
            clean: true,
            observed_ms: 0,
        }),
        Some(Status {
            serial: 1,
            ticket: 0,
            blocking: true,
            clean: false,
            observed_ms: 0,
        }),
    ] {
        let mut f = Flow {
            step: 10,
            last_ms: 3000,
            ..Default::default()
        };
        let p = Probe {
            status: mark,
            ..Default::default()
        };
        assert!(f.input(&p, egui::ViewportId::ROOT).is_none());
        assert!(f.failed);
        assert_eq!(f.submits, 0);
    }
}
#[test]
fn release_never_moves_to_a_different_rect() {
    let mut f = Flow {
        step: 10,
        ..Default::default()
    };
    let mut p = Probe {
        frame: 1,
        status: Some(Status {
            serial: 1,
            ticket: 0,
            blocking: true,
            clean: false,
            observed_ms: 0,
        }),
        ..Default::default()
    };
    p.hits[2] = Some(Hit {
        rect: egui::Rect::from_min_max(egui::pos2(1., 1.), egui::pos2(20., 20.)),
        enabled: true,
        visible: true,
        frame: 1,
        viewport: egui::ViewportId::ROOT,
    });
    assert!(f.input(&p, egui::ViewportId::ROOT).is_some());
    p.frame = 2;
    let h = p.hits[2].as_mut().unwrap();
    h.frame = 2;
    h.rect = h.rect.translate(egui::vec2(1., 0.));
    assert!(f.input(&p, egui::ViewportId::ROOT).is_none());
    assert!(f.failed);
}
#[test]
fn accepted_observer_requires_all_guard_objects_clean_and_post_done_status() {
    use nextfo_service::protocol::GuardSummary;
    let ctx = egui::Context::default();
    ctx.data_mut(|d| d.insert_temp(key(), Probe::default()));
    let mut status = crate::model::tests::status(UiState::Unprotected, 1);
    status.guard = Some(GuardSummary {
        provider_present: true,
        ..Default::default()
    });
    record_update(&ctx, 1, &Update::Status(Ok(status.clone())));
    assert!(!probe(&ctx).status.unwrap().clean);
    status.guard = Some(GuardSummary::default());
    record_update(&ctx, 1, &Update::Status(Ok(status.clone())));
    record_update(&ctx, 1, &Update::Outcome(Outcome::Done(Command::Unlock)));
    let mut p = probe(&ctx);
    p.ticket = 1;
    let mut flow = Flow {
        step: 12,
        initial_ticket: 0,
        ..Default::default()
    };
    flow.observe(&p, 1);
    assert_eq!(flow.step, 12);
    record_update(&ctx, 1, &Update::Status(Ok(status)));
    p = probe(&ctx);
    p.ticket = 1;
    flow.observe(&p, 2);
    assert_eq!(flow.step, 13);
}

#[test]
fn unknown_latch_requires_manual_close_and_normal_close_does_not_flip_success() {
    let mut f = Flow {
        step: 12,
        initial_ticket: 0,
        ..Default::default()
    };
    let p = Probe {
        ticket: 1,
        outcome: Some((1, Completion::Unknown, 1)),
        ..Default::default()
    };
    f.observe(&p, 0);
    assert!(f.manual_boundary);
    assert!(!f.close_ready(false, false));
    assert!(f.close_ready(true, false));
    assert!(f.failed);
    let mut f = Flow {
        step: 14,
        submits: 1,
        ..Default::default()
    };
    assert!(f.close_ready(false, false));
    assert!(f.close_ready(true, false));
    assert!(!f.failed);
}
#[test]
fn worker_owner_joins_after_receiver_closed_and_on_unwind() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let (jobs, rx) = mpsc::channel();
    let worker = std::thread::spawn(move || drop(rx));
    worker.thread().unpark();
    let mut owner = WorkerOwner {
        jobs,
        handle: Some(worker),
        stop_attempted: false,
    };
    assert!(owner.finish());
    assert!(owner.handle.is_none());
    let finished = Arc::new(AtomicBool::new(false));
    let flag = finished.clone();
    let result = std::panic::catch_unwind(move || {
        let (jobs, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let _ = rx.recv();
            flag.store(true, Ordering::SeqCst);
        });
        let _owner = WorkerOwner {
            jobs,
            handle: Some(handle),
            stop_attempted: false,
        };
        panic!("fixed fake unwind");
    });
    assert!(result.is_err());
    assert!(finished.load(Ordering::SeqCst));
}

fn draw_fake_run(deadline_at_release: bool) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct FakeService {
        unlocked: bool,
        calls: Arc<AtomicUsize>,
    }
    impl Backend for FakeService {
        fn call(
            &mut self,
            r: nextfo_service::Request,
        ) -> Result<nextfo_service::Response, Failure> {
            assert!(matches!(r, nextfo_service::Request::Status));
            let ui = if self.unlocked {
                UiState::Unprotected
            } else {
                UiState::Blocked {
                    reason: nextfo_service::BlockReason::KeptAfterDisconnect,
                }
            };
            let mut status = crate::model::tests::status(ui, 1);
            status.guard = Some(if self.unlocked {
                Default::default()
            } else {
                nextfo_service::protocol::GuardSummary {
                    provider_present: true,
                    sublayer_present: true,
                    permit_filters: 1,
                    block_filters: 2,
                }
            });
            Ok(nextfo_service::Response::Status { status })
        }
        fn unlock(&mut self) -> Result<(), Failure> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.unlocked = true;
            Ok(())
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    let (jobs, rx) = mpsc::channel();
    let (up, updates) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        run_worker(
            &mut FakeService {
                unlocked: false,
                calls: count,
            },
            &rx,
            &up,
            &|| {},
            POLL_INTERVAL,
        )
    });
    let mut owner = WorkerOwner {
        jobs: jobs.clone(),
        handle: Some(handle),
        stop_attempted: false,
    };
    let mut app = own_app(jobs, updates);
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    ctx.set_visuals(egui::Visuals::light());
    ctx.data_mut(|d| d.insert_temp(key(), Probe::default()));
    let mut flow = Flow::default();
    let mut captures = Vec::new();
    for frame in 0..100 {
        let ms = frame * 16;
        ctx.data_mut(|d| {
            let mut p = d.get_temp::<Probe>(key()).unwrap();
            p.now_ms = ms;
            d.insert_temp(key(), p);
        });
        while let Ok(Ticketed { ticket, value }) = app.updates.try_recv() {
            if !app.vm.accepts_ticket(ticket) {
                continue;
            }
            record_update(&ctx, ticket, &value);
            match value {
                Update::Diagnostic(read) => app.vm.apply_diagnostic(ticket, read),
                Update::Status(s) => {
                    app.vm.apply_poll(s);
                }
                Update::Accepted(id) => app.accepted = Some((ticket, id)),
                Update::Outcome(o) => app.handle_outcome(o),
                Update::RecoveryFinished => app.vm.recovery_finished(),
                Update::Tested(..)
                | Update::FrontChecked(..)
                | Update::SavedLanding(..)
                | Update::Exits(..)
                | Update::Observations(..)
                | Update::Watched(_)
                | Update::Data(_) => {
                    panic!("unexpected fake data call")
                }
            }
        }
        flow.observe(&probe(&ctx), ms);
        let events = flow
            .input(&probe(&ctx), egui::ViewportId::ROOT)
            .map_or_else(Vec::new, |(pos, pressed)| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            });
        let release_race = deadline_at_release && flow.step == 12 && !events.is_empty();
        if release_race {
            flow.check(LIMIT_MS + 1);
        }
        ctx.data_mut(|d| {
            let mut p = d.get_temp::<Probe>(key()).unwrap();
            p.frame += 1;
            p.hits = [None; 3];
            d.insert_temp(key(), p);
        });
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::from(WINDOW_SIZE),
                )),
                time: Some(ms as f64 / 1000.),
                events,
                ..Default::default()
            },
            |ui| app.draw_ui(ui),
        );
        output.textures_delta.clear();
        ctx.data_mut(|d| {
            let mut p = d.get_temp::<Probe>(key()).unwrap();
            p.ticket = app.vm.ticket();
            p.overlay = app.vm.overlay().is_some();
            p.ack = app.vm.overlay().is_some_and(|o| o.confirm_enabled());
            p.pending = app.vm.pending().is_some();
            d.insert_temp(key(), p);
        });
        if release_race {
            assert!(
                app.vm.pending().is_some(),
                "actual Submit release must first become pending"
            );
            assert!(!flow.close_ready(false, app.vm.pending().is_some()));
            assert!(!flow.closing);
            break;
        }
        if let Some(shot) = flow.capture_request() {
            captures.push(shot);
            assert!(flow.captured(shot));
        } // managed fake callback, not native pixels
        if flow.step == 14 || flow.failed {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(owner.finish());
    if deadline_at_release {
        assert!(flow.failed);
        assert!(!flow.closing);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        return;
    }
    assert!(!flow.failed, "actual fake widget sequence refused");
    assert_eq!(flow.step, 14, "actual fake widget sequence did not finish");
    assert_eq!(captures, [0, 1, 2, 3]);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(flow.close_ready(false, false));
    assert!(flow.close_ready(true, false));
    assert!(!flow.failed);
}

#[test]
fn late_unknown_after_deadline_still_retains_manual_boundary() {
    let mut f = Flow {
        step: 12,
        initial_ticket: 0,
        submits: 1,
        ..Default::default()
    };
    f.check(LIMIT_MS + 1);
    assert!(f.failed);
    let p = Probe {
        ticket: 1,
        outcome: Some((1, Completion::Unknown, 2)),
        pending: false,
        ..Default::default()
    };
    f.observe(&p, LIMIT_MS + 2);
    assert!(
        f.manual_boundary,
        "logical failure must not hide a later accepted unknown"
    );
    assert!(!f.close_ready(false, false));
}

#[test]
fn actual_draw_pointer_frames_fake_worker_complete_then_close() {
    draw_fake_run(false);
}
#[test]
fn queued_release_then_deadline_must_draw_pending_before_close() {
    draw_fake_run(true);
}
