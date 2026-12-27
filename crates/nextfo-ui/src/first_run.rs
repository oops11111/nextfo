//! First run: five steps in a fixed order (spec §3, policy M6 "首次运行顺序
//! （硬门槛，不得重排）").
//!
//! 1. Install the guard and grant administrator rights: the only button is
//!    「安装并授权」, there is no skip; the step completes only when the
//!    service answers on its pipe.
//! 2. Promises and non-promises: 「我已了解，继续」.
//! 3. Import the exit from a file (file picker, no input box).
//! 4. Optional acceleration subscription: 「更新订阅」 or 「跳过，直接连 VPS」.
//!    After an update the usable nodes are listed (`list_fronts`: names,
//!    opaque ids, protocols); choosing one is experimental and off by
//!    default (「不使用加速（直连 VPS）」 stays selected).
//! 5. Ready: summary and 「先启用保护，再连接」.
//!
//! There is no way back or forward other than completing the current step.
//! This module only holds the state and decides what may happen; the app
//! performs the returned [`Action`]s and reports their results.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[cfg(test)]
use nextfo_service::protocol::GuardSummary;
use nextfo_service::protocol::{ErrorCode, LandingSummary, StatusReport};

use crate::copy::Key;
use crate::elevate::InstallError;
use crate::model::{Command, Failure, FrontsView, Outcome};

/// The five steps, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    /// ① 守卫 (hard gate).
    Guard,
    /// ② 承诺.
    Promise,
    /// ③ 出口.
    Exit,
    /// ④ 加速 (optional).
    Accel,
    /// ⑤ 连接.
    Ready,
}

impl Step {
    /// All steps, in the only order they can be taken.
    pub const ORDER: [Step; 5] = [
        Step::Guard,
        Step::Promise,
        Step::Exit,
        Step::Accel,
        Step::Ready,
    ];

    /// Position, 0-based.
    pub fn index(self) -> usize {
        Self::ORDER.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// Short label in the progress row.
    pub fn label(self) -> Key {
        match self {
            Step::Guard => Key::FrStepGuard,
            Step::Promise => Key::FrStepPromise,
            Step::Exit => Key::FrStepExit,
            Step::Accel => Key::FrStepAccel,
            Step::Ready => Key::FrStepConnect,
        }
    }

    /// Heading of the step.
    pub fn title(self) -> Key {
        match self {
            Step::Guard => Key::FrGuardTitle,
            Step::Promise => Key::FrPromiseTitle,
            Step::Exit => Key::FrExitTitle,
            Step::Accel => Key::FrAccelTitle,
            Step::Ready => Key::FrReadyTitle,
        }
    }

    /// 「必需」 / 「可选」 badge.
    pub fn badge(self) -> Option<Key> {
        match self {
            Step::Guard => Some(Key::FrRequired),
            Step::Accel => Some(Key::FrOptional),
            _ => None,
        }
    }
}

/// What the app has to do next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Run the elevated install (step 1).
    Install,
    /// Open the file picker (step 3).
    PickExitFile,
    PickSubscription,
    ImportSubscription(PathBuf),
    /// Send `import_landing` with this absolute path (step 3).
    Import(PathBuf),
    /// Send `update_subscription` with this URL (step 4). The URL is a
    /// secret: it is never shown again or logged.
    Subscribe(String),
    /// Send `list_fronts` (step 4, after a successful update).
    ListFronts,
    /// Send `connect` (step 5) with the chosen opaque front id (`None` =
    /// straight to the VPS); first run is then complete.
    Connect(Option<String>),
}

/// The imported exit file, as far as the UI may show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedExit {
    /// File name only (no directory).
    pub file_name: String,
    /// Protocol family reported by the service.
    pub protocol: String,
    /// Whether the landing can be used for `connect`.
    pub connect_ready: bool,
}

/// Step 4 result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accel {
    /// Nothing chosen yet.
    Undecided,
    /// 「跳过，直接连 VPS」.
    Skipped,
    /// Subscription stored by the service.
    Subscribed {
        /// Usable fronts.
        usable: usize,
        /// Skipped entries.
        skipped: usize,
    },
}

/// Inject only local thread creation; Err must not run the supplied work.
#[cfg(any(windows, test))]
pub(crate) fn start_picker_worker<W, E>(
    start: impl FnOnce(W) -> Result<(), E>,
    work: W,
) -> Result<(), ()>
where
    W: FnOnce() + Send + 'static,
{
    start(work).map_err(|_| ())
}

/// The last problem, shown under the step (fixed texts only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Step 1 did not complete.
    Install(InstallError),
    /// A service call failed.
    Service(Failure),
    /// Not a `.yaml` / `.yml` / `.json` file, or not an absolute path.
    BadFile,
    BadSubscriptionFile,
    /// The local file-dialog worker was not created.
    PickerNotStarted,
    /// The subscription link is not an https URL.
    BadUrl,
}

impl Problem {
    /// Fixed text.
    pub fn key(self) -> Key {
        match self {
            Problem::Install(InstallError::WorkerNotStarted) => Key::FrInstallWorkerNotStarted,
            Problem::Install(InstallError::Cancelled) => Key::FrInstallCancelled,
            Problem::Install(InstallError::CliMissing) => Key::FrInstallCliMissing,
            Problem::Install(InstallError::CliInvalid) => Key::FrInstallCliInvalid,
            Problem::Install(InstallError::Timeout) => Key::FrInstallTimeout,
            Problem::Install(_) => Key::FrInstallFailed,
            Problem::Service(f) => f.key(),
            Problem::BadSubscriptionFile => Key::BadSubscriptionFile,
            Problem::BadFile => Key::FrBadFile,
            Problem::PickerNotStarted => Key::FrPickerNotStarted,
            Problem::BadUrl => Key::FrSubBadUrl,
        }
    }

    /// Code shown after the text, when there is one.
    pub fn code(self) -> Option<String> {
        match self {
            Problem::Install(e) => e.code(),
            Problem::Service(f) => f.code().map(str::to_string),
            Problem::BadFile
            | Problem::BadSubscriptionFile
            | Problem::BadUrl
            | Problem::PickerNotStarted => None,
        }
    }
}

/// Work in flight (buttons are disabled meanwhile).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    /// Elevated install running.
    Install,
    /// File picker open.
    Pick,
    /// `import_landing` sent.
    Import,
    /// `update_subscription` sent.
    Subscribe,
    /// `list_fronts` sent.
    List,
    /// `connect` sent; first run completes only on its outcome.
    Connect,
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Registration {
    Missing,
    Present,
    Unknown,
}

/// First-run state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstRun {
    step: Step,
    #[cfg(windows)]
    guard_repair: bool,
    installed: bool,
    guard_hint: Option<Key>,
    busy: Option<Busy>,
    pending_file: Option<String>,
    exit: Option<ImportedExit>,
    accel: Accel,
    fronts: Option<FrontsView>,
    chosen: Option<String>,
    problem: Option<Problem>,
    done: bool,
}

impl Default for FirstRun {
    fn default() -> Self {
        Self::new()
    }
}

impl FirstRun {
    /// Starts at step 1.
    pub fn new() -> Self {
        Self {
            step: Step::Guard,
            #[cfg(windows)]
            guard_repair: false,
            installed: false,
            guard_hint: None,
            busy: None,
            pending_file: None,
            exit: None,
            accel: Accel::Undecided,
            fronts: None,
            chosen: None,
            problem: None,
            done: false,
        }
    }

    /// A completed user needs only the guard step when SCM confirms
    /// removal. A failed pipe connection alone cannot authorize repair.
    #[cfg(windows)]
    pub(crate) fn startup(
        needs_setup: bool,
        real_backend: bool,
        backend_started: bool,
        query: impl FnOnce() -> Registration,
    ) -> Option<Self> {
        let mut fr = Self::new();
        if needs_setup {
            if real_backend && query() == Registration::Present {
                fr.registered();
            }
        } else if real_backend && backend_started && query() == Registration::Missing {
            fr.guard_repair = true;
        } else {
            return None;
        }
        Some(fr)
    }

    #[cfg(windows)]
    pub(crate) fn is_guard_repair(&self) -> bool {
        self.guard_repair
    }

    /// Recheck on each repair click, including retries after cancellation.
    #[cfg(windows)]
    pub(crate) fn request_install(
        &mut self,
        query: impl FnOnce() -> Registration,
    ) -> Option<Action> {
        if self.guard_repair && self.can_install() {
            match query() {
                Registration::Missing => {}
                Registration::Present => {
                    self.problem = None;
                    self.registered();
                    return None;
                }
                Registration::Unknown => {
                    self.problem = Some(Problem::Service(Failure::Unconfirmed));
                    return None;
                }
            }
        }
        self.install()
    }

    /// Current step.
    pub fn step(&self) -> Step {
        self.step
    }

    /// Work in flight.
    pub fn busy(&self) -> Option<Busy> {
        self.busy
    }

    /// Last problem.
    pub fn problem(&self) -> Option<Problem> {
        self.problem
    }

    /// Finite status recovery cannot settle the earlier mutation.
    pub fn recovery_finished(&mut self) {
        if self.problem == Some(Problem::Service(Failure::Unknown)) {
            self.problem = Some(Problem::Service(Failure::Unconfirmed));
        }
    }
    /// A new UI control abandons association with prior data work, not the
    /// already-issued service write. Stay on this step and require user action.
    pub fn abandon_data_work(&mut self) {
        if matches!(
            self.busy,
            Some(Busy::Pick | Busy::Import | Busy::Subscribe | Busy::List)
        ) {
            if self.busy == Some(Busy::Import) {
                self.exit = None;
            }
            self.busy = None;
            self.pending_file = None;
            self.problem = Some(Problem::Service(Failure::Unconfirmed));
        }
    }

    /// The imported exit, once step 3 succeeded.
    pub fn exit(&self) -> Option<&ImportedExit> {
        self.exit.as_ref()
    }

    /// Step 3 only. Reuse the service's validated copy, never a remembered
    /// path. A restored copy has no authoritative client-side file name.
    #[cfg(windows)]
    pub(crate) fn restore_exit(&mut self, summary: Option<&LandingSummary>) {
        if self.step == Step::Exit && self.busy.is_none() {
            self.exit = summary.map(|s| ImportedExit {
                file_name: String::new(),
                protocol: s.protocol.clone(),
                connect_ready: s.connect_ready,
            });
            self.problem = None;
        }
    }

    /// Step 4 result.
    pub fn accel(&self) -> Accel {
        self.accel
    }

    /// Step 4 node list, once read.
    pub fn fronts(&self) -> Option<&FrontsView> {
        self.fronts.as_ref()
    }

    /// Chosen opaque front id (`None` = straight to the VPS).
    pub fn chosen(&self) -> Option<&str> {
        self.chosen.as_deref()
    }

    /// Name of the chosen node.
    pub fn chosen_name(&self) -> Option<&str> {
        let id = self.chosen.as_ref()?;
        self.fronts
            .as_ref()?
            .fronts
            .iter()
            .find(|f| &f.id == id)
            .map(|f| f.name.as_str())
    }

    /// True once 「先启用保护，再连接」 was pressed.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Step 1 status line: installing / installed and waiting.
    pub fn guard_line(&self) -> Option<Key> {
        if self.step != Step::Guard {
            return None;
        }
        match self.busy {
            Some(Busy::Install) => Some(Key::FrInstalling),
            _ if self.installed => Some(self.guard_hint.unwrap_or(Key::FrWaitingService)),
            _ => None,
        }
    }

    /// The main backend worker was never started; no request was submitted.
    /// Independent installer/picker owners are not settled by this fact.
    #[cfg(any(windows, test))]
    pub(crate) fn backend_not_started(&mut self) {
        if matches!(self.busy, Some(Busy::Install | Busy::Pick)) {
            return;
        }
        self.busy = None;
        self.pending_file = None;
        self.problem = Some(Problem::Service(Failure::WorkerNotStarted));
    }

    /// SCM registration is only a reason to avoid reinstallation.
    /// It never proves that the pipe is ready or that traffic is protected.
    #[cfg(windows)]
    pub(crate) fn registered(&mut self) {
        self.installed = true;
    }

    pub(crate) fn can_install(&self) -> bool {
        self.step == Step::Guard && self.busy.is_none() && !self.installed
    }

    /// Require a verified status. A pristine, idle service is ready for
    /// setup only. Protection is enabled separately at step 5.
    pub fn on_service(&mut self, status: Option<&StatusReport>) {
        use nextfo_service::protocol::{SessionState, UiState};
        if self.step != Step::Guard || self.busy == Some(Busy::Install) {
            return;
        }
        let Some(s) = status else {
            self.guard_hint = Some(Key::FrPipeUnavailable);
            return;
        };
        self.installed = true;
        self.problem = None;
        self.guard_hint = Some(Key::FrGuardIncomplete);
        if s.guard_error.is_some() {
            return;
        }
        let Some(g) = s.guard.as_ref() else {
            return;
        };
        let pristine =
            g.is_clean() && s.session == SessionState::Idle && s.ui == UiState::Unprotected;
        let blocking = g.blocking_shape();
        if pristine || blocking {
            self.guard_hint = None;
            self.step = Step::Promise;
        }
    }

    /// 「安装并授权」 (step 1 only; there is no other button there).
    pub fn install(&mut self) -> Option<Action> {
        if !self.can_install() {
            return None;
        }
        self.guard_hint = None;
        self.busy = Some(Busy::Install);
        self.problem = None;
        Some(Action::Install)
    }

    /// Result of the elevated install. Success still waits for the service
    /// to answer before step 2.
    pub fn install_finished(&mut self, result: Result<(), InstallError>) {
        if self.busy != Some(Busy::Install) {
            return;
        }
        self.busy = None;
        match result {
            Ok(()) => self.installed = true,
            Err(e) => self.problem = Some(Problem::Install(e)),
        }
    }

    /// 「我已了解，继续」 (step 2).
    pub fn understood(&mut self) {
        if self.step == Step::Promise {
            self.step = Step::Exit;
        }
    }

    /// 「选择出口文件」 / 「重新导入文件」 (step 3).
    pub fn pick_exit_file(&mut self) -> Option<Action> {
        if self.step != Step::Exit || self.busy.is_some() {
            return None;
        }
        self.busy = Some(Busy::Pick);
        self.problem = None;
        Some(Action::PickExitFile)
    }

    pub fn pick_subscription(&mut self) -> Option<Action> {
        if self.step != Step::Accel || self.busy.is_some() {
            return None;
        }
        self.busy = Some(Busy::Pick);
        self.problem = None;
        Some(Action::PickSubscription)
    }

    /// Local worker creation failed; no dialog or picker result exists.
    pub fn picker_start_failed(&mut self) {
        if matches!(self.step, Step::Exit | Step::Accel) && self.busy == Some(Busy::Pick) {
            self.busy = None;
            self.problem = Some(Problem::PickerNotStarted);
        }
    }

    /// The picker closed: `None` when cancelled.
    pub fn file_picked(&mut self, path: Option<PathBuf>) -> Option<Action> {
        if self.busy != Some(Busy::Pick) {
            return None;
        }
        self.busy = None;
        let path = path?;
        if self.step == Step::Accel {
            if !is_subscription_file(&path) {
                self.problem = Some(Problem::BadSubscriptionFile);
                return None;
            }
            self.busy = Some(Busy::Subscribe);
            return Some(Action::ImportSubscription(path));
        }
        if !is_exit_file(&path) {
            self.problem = Some(Problem::BadFile);
            return None;
        }
        self.pending_file = path.file_name().map(|n| n.to_string_lossy().into_owned());
        self.busy = Some(Busy::Import);
        Some(Action::Import(path))
    }

    /// Reply to `import_landing`.
    pub fn import_finished(&mut self, result: Result<LandingSummary, Failure>) {
        if self.busy != Some(Busy::Import) {
            return;
        }
        self.busy = None;
        let file_name = self.pending_file.take().unwrap_or_default();
        match result {
            Ok(summary) => {
                self.problem = None;
                self.exit = Some(ImportedExit {
                    file_name,
                    protocol: summary.protocol,
                    connect_ready: summary.connect_ready,
                });
            }
            Err(f) => self.problem = Some(Problem::Service(f)),
        }
    }

    /// 「继续」 in step 3: only with a landing that can connect.
    pub fn exit_continue(&mut self) {
        if self.step == Step::Exit
            && self.busy.is_none()
            && self.exit.as_ref().is_some_and(|e| e.connect_ready)
        {
            self.problem = None;
            self.step = Step::Accel;
        }
    }

    /// Whether step 3's 「继续」 is enabled.
    pub fn exit_can_continue(&self) -> bool {
        self.busy.is_none() && self.exit.as_ref().is_some_and(|e| e.connect_ready)
    }

    /// 「更新订阅」 (step 4).
    pub fn subscribe(&mut self, url: &str) -> Option<Action> {
        if self.step != Step::Accel || self.busy.is_some() {
            return None;
        }
        let url = url.trim();
        if !is_https_url(url) {
            self.problem = Some(Problem::BadUrl);
            return None;
        }
        self.problem = None;
        self.busy = Some(Busy::Subscribe);
        Some(Action::Subscribe(url.to_string()))
    }

    /// Reply to `update_subscription`; on success the node list is read
    /// next (the returned action).
    pub fn subscribe_finished(
        &mut self,
        result: Result<(usize, usize), Failure>,
    ) -> Option<Action> {
        if self.busy != Some(Busy::Subscribe) {
            return None;
        }
        self.busy = None;
        match result {
            Ok((usable, skipped)) => {
                self.problem = None;
                self.accel = Accel::Subscribed { usable, skipped };
                // A new copy means new ids: the old choice is gone.
                self.fronts = None;
                self.chosen = None;
                self.busy = Some(Busy::List);
                Some(Action::ListFronts)
            }
            Err(f) => {
                self.problem = Some(Problem::Service(f));
                None
            }
        }
    }

    /// Reply to `list_fronts`. Without a list the user can still continue
    /// (straight to the VPS).
    pub fn fronts_finished(&mut self, result: Result<FrontsView, Failure>) {
        if self.busy != Some(Busy::List) {
            return;
        }
        self.busy = None;
        match result {
            Ok(list) => self.fronts = Some(list),
            Err(f) => self.problem = Some(Problem::Service(f)),
        }
    }

    /// Radio choice in step 4 (`None` = 「不使用加速（直连 VPS）」). Only ids
    /// from the list are accepted.
    pub fn choose_front(&mut self, id: Option<String>) {
        if self.step != Step::Accel || self.busy.is_some() {
            return;
        }
        let ok = match &id {
            None => true,
            Some(id) => self
                .fronts
                .as_ref()
                .is_some_and(|l| l.fronts.iter().any(|f| &f.id == id)),
        };
        if ok {
            self.chosen = id;
        }
    }

    /// 「跳过，直接连 VPS」 (step 4).
    pub fn skip_accel(&mut self) {
        if self.step == Step::Accel && self.busy.is_none() {
            self.accel = Accel::Skipped;
            self.chosen = None;
            self.problem = None;
            self.step = Step::Ready;
        }
    }

    /// 「继续」 in step 4, after a subscription was stored.
    pub fn accel_continue(&mut self) {
        if self.step == Step::Accel
            && self.busy.is_none()
            && matches!(self.accel, Accel::Subscribed { .. })
        {
            self.problem = None;
            self.step = Step::Ready;
        }
    }

    /// 「先启用保护，再连接」 (step 5).
    pub fn connect(&mut self) -> Option<Action> {
        if self.step != Step::Ready || self.busy.is_some() || self.done {
            return None;
        }
        self.busy = Some(Busy::Connect);
        Some(Action::Connect(self.chosen.clone()))
    }

    /// Settles the step-5 connect. Returns true when first run is
    /// complete: the connect succeeded, or the service reported a
    /// session already connected. Any other failure leaves first run
    /// on step 5 with the failure shown, so the user can retry; the
    /// completion marker is not written.
    pub fn connect_finished(&mut self, outcome: &Outcome) -> bool {
        if self.busy != Some(Busy::Connect) {
            return false;
        }
        match outcome {
            Outcome::Done(Command::Connect) => {
                self.busy = None;
                self.done = true;
                true
            }
            Outcome::Failed(Command::Connect, Failure::Rejected(ErrorCode::AlreadyConnected)) => {
                self.busy = None;
                self.done = true;
                true
            }
            Outcome::Failed(Command::Connect, f) => {
                self.busy = None;
                self.problem = Some(Problem::Service(*f));
                false
            }
            _ => false,
        }
    }
}

/// `.yaml` / `.yml` / `.json`, absolute path.
pub fn is_exit_file(path: &Path) -> bool {
    path.is_absolute()
        && path
            .extension()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase)
            .is_some_and(|e| matches!(e.as_str(), "yaml" | "yml" | "json"))
}

pub fn is_subscription_file(path: &Path) -> bool {
    path.to_str().is_some()
        && (is_exit_file(path)
            || (path.is_absolute()
                && path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("txt"))))
}

/// `https://` followed by something, no whitespace.
pub fn is_https_url(url: &str) -> bool {
    url.len() > "https://".len()
        && url
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case("https://"))
        && !url.chars().any(char::is_whitespace)
}

/// Where the UI remembers that first run was completed:
/// `%LOCALAPPDATA%\Nextfo\ui\first-run-complete`.
pub fn marker_path(local_app_data: Option<&OsStr>) -> Option<PathBuf> {
    let base = PathBuf::from(local_app_data?);
    base.is_absolute()
        .then(|| base.join("Nextfo").join("ui").join("first-run-complete"))
}

/// First run is shown when it was never completed (or forced).
pub fn needs_first_run(
    marker: Option<&Path>,
    forced: bool,
    exists: &dyn Fn(&Path) -> bool,
) -> bool {
    forced || marker.is_none_or(|m| !exists(m))
}

/// A status report in which the guard is present and blocking, for
/// tests that drive first run past step 1.
#[cfg(test)]
pub(crate) fn blocking_status() -> StatusReport {
    StatusReport {
        check_url_present: None,
        session: nextfo_service::protocol::SessionState::Idle,
        guard: Some(GuardSummary {
            provider_present: true,
            sublayer_present: true,
            permit_filters: 0,
            block_filters: 2,
        }),
        guard_error: None,
        audit_degraded: false,
        ui: nextfo_service::protocol::UiState::Unprotected,
        revision: 1,
    }
}

#[cfg(test)]
mod tests {
    use nextfo_service::protocol::ErrorCode;

    use super::*;

    #[test]
    fn backend_start_failure_settles_only_unsent_backend_work_on_every_platform() {
        let mut initial = FirstRun::new();
        initial.backend_not_started();
        assert_eq!(initial.step(), Step::Guard);
        assert_eq!(initial.busy(), None);
        assert_eq!(
            initial.problem(),
            Some(Problem::Service(Failure::WorkerNotStarted))
        );

        let mut import = at(Step::Exit);
        import.pick_exit_file().unwrap();
        import.file_picked(Some(abs("synthetic.yaml"))).unwrap();
        let mut subscribe = at(Step::Accel);
        subscribe
            .subscribe("https://example.com/synthetic")
            .unwrap();
        let mut list = subscribe.clone();
        list.subscribe_finished(Ok((1, 0))).unwrap();
        let mut connect = at(Step::Ready);
        connect.connect().unwrap();
        for mut fr in [import, subscribe, list, connect] {
            let step = fr.step();
            fr.backend_not_started();
            assert_eq!(fr.step(), step);
            assert_eq!(fr.busy(), None);
            assert_eq!(
                fr.problem(),
                Some(Problem::Service(Failure::WorkerNotStarted))
            );
            assert!(!fr.done);
        }
        let mut install = FirstRun::new();
        install.install().unwrap();
        let mut picker = at(Step::Exit);
        picker.pick_exit_file().unwrap();
        for mut fr in [install, picker] {
            let before = fr.clone();
            fr.backend_not_started();
            assert_eq!(fr, before);
        }
    }

    fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!(r"C:\Users\me\Documents\{name}"))
        } else {
            PathBuf::from(format!("/home/me/{name}"))
        }
    }

    fn landing(ready: bool) -> LandingSummary {
        LandingSummary {
            check_url_present: None,
            check_url_plaintext_http: false,
            protocol: "vless-reality".into(),
            connect_ready: ready,
        }
    }

    /// Drives a first run to `step` the normal way.
    fn at(step: Step) -> FirstRun {
        let mut fr = FirstRun::new();
        if step == Step::Guard {
            return fr;
        }
        fr.on_service(Some(&blocking_status()));
        if step == Step::Promise {
            return fr;
        }
        fr.understood();
        if step == Step::Exit {
            return fr;
        }
        fr.pick_exit_file();
        fr.file_picked(Some(abs("vps-exit.yaml")));
        fr.import_finished(Ok(landing(true)));
        fr.exit_continue();
        if step == Step::Accel {
            return fr;
        }
        fr.skip_accel();
        fr
    }

    #[test]
    fn picker_not_started_is_retryable_without_dialog_import_or_advancement() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let mut fr = FirstRun::new();
        fr.step = Step::Exit;
        assert_eq!(fr.pick_exit_file(), Some(Action::PickExitFile));
        let work_calls = calls.clone();
        let started = super::start_picker_worker(
            |_work| Err(()),
            move || {
                work_calls.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert!(started.is_err());
        fr.picker_start_failed();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(fr.busy, None);
        assert_eq!(fr.step(), Step::Exit);
        assert_eq!(fr.problem().unwrap().key(), Key::FrPickerNotStarted);
        assert_eq!(fr.problem().unwrap().code(), None);
        assert!(fr.pending_file.is_none() && fr.exit.is_none() && !fr.done);
        // A stale/unsolicited completion cannot import without Busy::Pick.
        assert_eq!(fr.file_picked(Some(abs("exit.yaml"))), None);
        fr.exit_continue();
        assert_eq!(fr.step(), Step::Exit);
        // No automatic retry. This explicit action alone starts another attempt.
        assert_eq!(fr.pick_exit_file(), Some(Action::PickExitFile));
        assert_eq!(fr.file_picked(None), None); // Existing cancellation semantics.
        assert_eq!(fr.problem(), None);
        assert_eq!(fr.busy, None);
        fr.picker_start_failed(); // Late failure cannot replace a settled result.
        assert_eq!(fr.problem(), None);
        assert_eq!(fr.pick_exit_file(), Some(Action::PickExitFile));
        fn run_inline<W: FnOnce()>(work: W) -> Result<(), ()> {
            work();
            Ok(())
        }
        let work_calls = calls.clone();
        assert!(super::start_picker_worker(run_inline, move || {
            work_calls.fetch_add(1, Ordering::SeqCst);
        })
        .is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(fr.busy, Some(Busy::Pick));
        assert_eq!(
            fr.file_picked(Some(abs("exit.yaml"))),
            Some(Action::Import(abs("exit.yaml")))
        );
        fr.picker_start_failed(); // Cannot clear an import owner.
        assert_eq!(fr.busy, Some(Busy::Import));
        assert_eq!(fr.problem(), None);
    }

    #[test]
    fn install_worker_start_failure_is_local_not_started_and_explicitly_retryable() {
        use crate::elevate::start_install_worker;
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let calls = Arc::new(AtomicUsize::new(0));
        let work_calls = calls.clone();
        let mut fr = FirstRun::new();
        assert_eq!(fr.install(), Some(Action::Install));
        let result = start_install_worker(
            |_work| Err(()),
            move || {
                work_calls.fetch_add(1, Ordering::SeqCst);
            },
        );
        assert_eq!(result, Err(InstallError::WorkerNotStarted));
        fr.install_finished(result);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(fr.busy, None);
        assert_eq!(fr.step(), Step::Guard);
        assert!(!fr.installed && !fr.done);
        assert_eq!(fr.problem().unwrap().key(), Key::FrInstallWorkerNotStarted);
        assert_eq!(fr.problem().unwrap().code(), None);
        assert_eq!(fr.connect(), None);
        // No callback schedules a retry: only this next explicit action does.
        assert_eq!(fr.install(), Some(Action::Install));
        let work_calls = calls.clone();
        fn run_inline<W: FnOnce()>(work: W) -> Result<(), ()> {
            work();
            Ok(())
        }
        let result = start_install_worker(run_inline, move || {
            work_calls.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(result, Ok(()));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(fr.busy, Some(Busy::Install));
        // Successful worker creation is not successful installation.
        fr.install_finished(Err(InstallError::StartedUnknown));
        assert_eq!(
            fr.problem().unwrap(),
            Problem::Install(InstallError::StartedUnknown)
        );
        assert_eq!(fr.step(), Step::Guard);
        assert!(!fr.installed && !fr.done);
    }

    #[test]
    fn five_steps_in_the_fixed_order() {
        assert_eq!(
            Step::ORDER,
            [
                Step::Guard,
                Step::Promise,
                Step::Exit,
                Step::Accel,
                Step::Ready
            ]
        );
        let labels: Vec<&str> = Step::ORDER.iter().map(|s| s.label().zh()).collect();
        assert_eq!(labels, ["守卫", "承诺", "出口", "加速", "连接"]);
        for (i, s) in Step::ORDER.iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(at(*s).step(), *s);
        }
        assert_eq!(Step::Guard.badge(), Some(Key::FrRequired));
        assert_eq!(Step::Accel.badge(), Some(Key::FrOptional));
        assert_eq!(Step::Exit.badge(), None);
    }

    #[test]
    fn step_one_is_a_hard_gate() {
        let mut fr = FirstRun::new();
        // Nothing but the install moves past step 1.
        fr.understood();
        fr.exit_continue();
        fr.skip_accel();
        fr.accel_continue();
        assert_eq!(fr.pick_exit_file(), None);
        assert_eq!(fr.subscribe("https://example.com/sub"), None);
        assert_eq!(fr.connect(), None);
        fr.on_service(None);
        assert_eq!(fr.step(), Step::Guard);

        // A declined UAC prompt keeps step 1 with a fixed text.
        assert_eq!(fr.install(), Some(Action::Install));
        assert_eq!(fr.install(), None, "one install at a time");
        assert_eq!(fr.guard_line(), Some(Key::FrInstalling));
        fr.install_finished(Err(InstallError::Cancelled));
        assert_eq!(fr.step(), Step::Guard);
        assert_eq!(fr.problem().unwrap().key(), Key::FrInstallCancelled);

        // Installed, but the step completes only when the service
        // reports a clean idle or blocking state. Missing guard data,
        // partial objects or a guard read error
        // all keep step 1 waiting.
        fr.install();
        fr.install_finished(Ok(()));
        assert_eq!(fr.step(), Step::Guard);
        assert_eq!(fr.guard_line(), Some(Key::FrWaitingService));
        fr.on_service(Some(&StatusReport {
            check_url_present: None,
            guard: None,
            ..blocking_status()
        }));
        assert_eq!(fr.step(), Step::Guard);
        fr.on_service(Some(&StatusReport {
            check_url_present: None,
            guard: Some(GuardSummary {
                block_filters: 0,
                ..blocking_status().guard.unwrap()
            }),
            ..blocking_status()
        }));
        assert_eq!(fr.step(), Step::Guard);
        fr.on_service(Some(&StatusReport {
            check_url_present: None,
            guard_error: Some("read failed".into()),
            ..blocking_status()
        }));
        assert_eq!(fr.step(), Step::Guard);
        // A degraded audit log does not gate: the guard is blocking.
        fr.on_service(Some(&StatusReport {
            check_url_present: None,
            audit_degraded: true,
            ..blocking_status()
        }));
        assert_eq!(fr.step(), Step::Promise);
        assert_eq!(fr.problem(), None);
    }

    #[test]
    fn fresh_guard_service_accepts_clean_idle_only_after_valid_status() {
        use nextfo_service::protocol::{SessionState, UiState};
        let mut fr = FirstRun::new();
        let mut s = blocking_status();
        s.guard = Some(GuardSummary::default());
        fr.install().unwrap();
        fr.on_service(Some(&s));
        assert_eq!(fr.step(), Step::Guard);
        fr.install_finished(Ok(()));
        assert_eq!(fr.install(), None);
        fr.on_service(None);
        assert_eq!(fr.guard_line(), Some(Key::FrPipeUnavailable));
        assert_eq!(fr.step(), Step::Guard);
        s.guard_error = Some("unreadable".into());
        fr.on_service(Some(&s));
        assert_eq!(fr.step(), Step::Guard);
        s.guard_error = None;
        s.ui = UiState::Connecting;
        fr.on_service(Some(&s));
        assert_eq!(fr.step(), Step::Guard);
        s.ui = UiState::Unprotected;
        s.session = SessionState::Connected;
        fr.on_service(Some(&s));
        assert_eq!(fr.step(), Step::Guard);
        s.session = SessionState::Idle;
        s.guard.as_mut().unwrap().permit_filters = 1;
        fr.on_service(Some(&s));
        assert_eq!(fr.step(), Step::Guard);
        s.guard = Some(GuardSummary::default());
        fr.on_service(Some(&s));
        assert_eq!(fr.step(), Step::Promise);
        assert!(!fr.done);
        assert_eq!(fr.install(), None);
    }

    #[test]
    fn an_installed_guard_passes_step_one_without_elevating() {
        let mut fr = FirstRun::new();
        fr.on_service(Some(&blocking_status()));
        assert_eq!(fr.step(), Step::Promise);
        assert_eq!(fr.install(), None);
    }

    #[test]
    fn install_errors_have_fixed_texts() {
        for (e, key, code) in [
            (
                InstallError::WorkerNotStarted,
                Key::FrInstallWorkerNotStarted,
                None,
            ),
            (InstallError::CliMissing, Key::FrInstallCliMissing, None),
            (InstallError::CliInvalid, Key::FrInstallCliInvalid, None),
            (InstallError::Os(5), Key::FrInstallFailed, Some("os 5")),
            (
                InstallError::ExitCode(1),
                Key::FrInstallFailed,
                Some("exit 1"),
            ),
        ] {
            let mut fr = FirstRun::new();
            fr.install();
            fr.install_finished(Err(e));
            assert_eq!(fr.problem().unwrap().key(), key);
            assert_eq!(fr.problem().unwrap().code().as_deref(), code);
        }
    }

    #[test]
    fn promise_step_only_continues() {
        let mut fr = at(Step::Promise);
        fr.skip_accel();
        assert_eq!(fr.connect(), None);
        assert_eq!(fr.step(), Step::Promise);
        fr.understood();
        assert_eq!(fr.step(), Step::Exit);
    }

    #[test]
    fn exit_comes_only_from_a_picked_file() {
        let mut fr = at(Step::Exit);
        assert!(!fr.exit_can_continue());
        fr.exit_continue();
        assert_eq!(fr.step(), Step::Exit, "no landing yet");

        // Cancelled picker: nothing happens.
        assert_eq!(fr.pick_exit_file(), Some(Action::PickExitFile));
        assert_eq!(fr.file_picked(None), None);
        assert_eq!(fr.busy(), None);

        // Wrong kind of file.
        fr.pick_exit_file();
        assert_eq!(fr.file_picked(Some(abs("notes.txt"))), None);
        assert_eq!(fr.problem(), Some(Problem::BadFile));
        fr.pick_exit_file();
        assert_eq!(fr.file_picked(Some(PathBuf::from("exit.yaml"))), None);

        // Import refused by the service: fixed text plus code.
        fr.pick_exit_file();
        assert_eq!(
            fr.file_picked(Some(abs("exit.yaml"))),
            Some(Action::Import(abs("exit.yaml")))
        );
        fr.import_finished(Err(Failure::Rejected(ErrorCode::BadRequest)));
        assert_eq!(fr.problem().unwrap().code().as_deref(), Some("bad_request"));
        assert!(fr.exit().is_none());

        // Parsed but not usable for connect: cannot continue.
        fr.pick_exit_file();
        fr.file_picked(Some(abs("hy2.json")));
        fr.import_finished(Ok(landing(false)));
        assert!(!fr.exit_can_continue());
        fr.exit_continue();
        assert_eq!(fr.step(), Step::Exit);

        // Re-import a good file: only the file name is kept.
        fr.pick_exit_file();
        fr.file_picked(Some(abs("vps-exit.YAML")));
        fr.import_finished(Ok(landing(true)));
        let e = fr.exit().unwrap();
        assert_eq!(e.file_name, "vps-exit.YAML");
        assert_eq!(e.protocol, "vless-reality");
        assert!(fr.exit_can_continue());
        fr.exit_continue();
        assert_eq!(fr.step(), Step::Accel);
    }

    #[test]
    fn emergency_control_abandons_import_without_advancing_or_leaving_busy_forever() {
        let mut fr = at(Step::Exit);
        let mut vm = crate::model::ViewModel::new();
        fr.pick_exit_file();
        fr.file_picked(Some(abs("fixture.yaml")));
        assert_eq!(fr.busy(), Some(Busy::Import));
        let old = vm.ticket();
        vm.start_with_first_run(crate::model::Command::Unlock, Some(&mut fr))
            .unwrap();
        assert_eq!(fr.busy(), None);
        assert_eq!(fr.problem(), Some(Problem::Service(Failure::Unconfirmed)));
        assert_eq!(fr.step(), Step::Exit);
        assert!(!fr.exit_can_continue());
        let late = Ok(LandingSummary {
            check_url_present: None,
            check_url_plaintext_http: false,
            protocol: "vless-reality".into(),
            connect_ready: true,
        });
        if vm.accepts_ticket(old) {
            fr.import_finished(late);
        }
        assert_eq!(fr.busy(), None);
        assert_eq!(fr.step(), Step::Exit);
        assert!(fr.exit().is_none());
        fr.pick_exit_file();
        fr.file_picked(Some(abs("new.yaml")));
        if vm.accepts_ticket(old) {
            fr.import_finished(Ok(LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            }));
        }
        assert_eq!(fr.busy(), Some(Busy::Import));
    }

    #[test]
    fn local_front_picker_is_scoped_and_cancel_safe() {
        assert_eq!(at(Step::Exit).pick_subscription(), None);
        let mut fr = at(Step::Accel);
        assert_eq!(fr.pick_subscription(), Some(Action::PickSubscription));
        assert_eq!(fr.file_picked(None), None);
        assert_eq!(fr.busy(), None);
        fr.pick_subscription();
        assert_eq!(fr.file_picked(Some(abs("bad.exe"))), None);
        assert_eq!(fr.problem(), Some(Problem::BadSubscriptionFile));
        fr.pick_subscription();
        assert_eq!(
            fr.file_picked(Some(abs("front.TXT"))),
            Some(Action::ImportSubscription(abs("front.TXT")))
        );
        assert_eq!(fr.subscribe_finished(Ok((6, 0))), Some(Action::ListFronts));
        assert_eq!(fr.step(), Step::Accel);
    }

    #[test]
    fn acceleration_is_optional_and_can_use_https() {
        // Skip: 「跳过，直接连 VPS」.
        let mut fr = at(Step::Accel);
        fr.accel_continue();
        assert_eq!(fr.step(), Step::Accel, "continue needs a subscription");
        fr.skip_accel();
        assert_eq!(fr.step(), Step::Ready);
        assert_eq!(fr.accel(), Accel::Skipped);

        // Subscribe.
        let mut fr = at(Step::Accel);
        assert_eq!(fr.subscribe("http://example.com/sub"), None);
        assert_eq!(fr.problem(), Some(Problem::BadUrl));
        assert_eq!(fr.subscribe("https://exa mple.com"), None);
        assert_eq!(fr.subscribe("https://"), None);
        assert_eq!(
            fr.subscribe("  https://example.com/sub?token=x  "),
            Some(Action::Subscribe("https://example.com/sub?token=x".into()))
        );
        fr.skip_accel();
        assert_eq!(fr.step(), Step::Accel, "no skip while the update runs");
        fr.subscribe_finished(Err(Failure::Unreachable));
        assert_eq!(fr.problem().unwrap().key(), Key::ErrUnreachable);
        assert_eq!(fr.accel(), Accel::Undecided);
        fr.subscribe("https://example.com/sub");
        assert_eq!(fr.subscribe_finished(Ok((24, 2))), Some(Action::ListFronts));
        assert_eq!(
            fr.accel(),
            Accel::Subscribed {
                usable: 24,
                skipped: 2
            }
        );
        fr.accel_continue();
        assert_eq!(fr.step(), Step::Accel, "waits for the node list");
        fr.fronts_finished(Err(Failure::Unreachable));
        assert_eq!(fr.fronts(), None);
        // Without a list the user can still continue, straight to the VPS.
        fr.accel_continue();
        assert_eq!(fr.step(), Step::Ready);
        assert_eq!(fr.connect(), Some(Action::Connect(None)));
    }

    fn fronts(n: usize) -> FrontsView {
        FrontsView {
            fronts: (0..n)
                .map(|i| nextfo_service::protocol::FrontEntry {
                    id: format!("0a1b2c3d4e5f-{i}"),
                    name: format!("front-{i}"),
                    protocol: "ss".into(),
                })
                .collect(),
            skipped: 0,
            unlisted: 0,
        }
    }

    #[test]
    fn node_choice_is_experimental_and_off_by_default() {
        let mut fr = at(Step::Accel);
        fr.subscribe("https://example.com/sub");
        fr.subscribe_finished(Ok((3, 0)));
        fr.choose_front(Some("0a1b2c3d4e5f-1".into()));
        assert_eq!(fr.chosen(), None, "no choice while the list is read");
        fr.fronts_finished(Ok(fronts(3)));
        assert_eq!(fr.chosen(), None, "default: no acceleration");
        fr.choose_front(Some("unknown".into()));
        assert_eq!(fr.chosen(), None, "only listed ids");
        fr.choose_front(Some("0a1b2c3d4e5f-1".into()));
        assert_eq!(fr.chosen_name(), Some("front-1"));
        fr.choose_front(None);
        assert_eq!(fr.chosen(), None);
        fr.choose_front(Some("0a1b2c3d4e5f-2".into()));
        // A second update replaces the list and drops the choice.
        fr.subscribe("https://example.com/sub2");
        fr.subscribe_finished(Ok((2, 0)));
        assert_eq!(fr.chosen(), None);
        fr.fronts_finished(Ok(fronts(2)));
        fr.choose_front(Some("0a1b2c3d4e5f-0".into()));
        fr.accel_continue();
        assert_eq!(fr.step(), Step::Ready);
        assert_eq!(
            fr.connect(),
            Some(Action::Connect(Some("0a1b2c3d4e5f-0".into())))
        );

        // Skipping always means straight to the VPS.
        let mut fr = at(Step::Accel);
        fr.subscribe("https://example.com/sub");
        fr.subscribe_finished(Ok((3, 0)));
        fr.fronts_finished(Ok(fronts(3)));
        fr.choose_front(Some("0a1b2c3d4e5f-1".into()));
        fr.skip_accel();
        assert_eq!(fr.connect(), Some(Action::Connect(None)));
    }

    #[test]
    fn ready_connect_completes_only_on_its_outcome() {
        use crate::model::{Command, Outcome};
        use nextfo_service::protocol::ErrorCode;
        let mut fr = at(Step::Ready);
        assert!(!fr.is_done());
        assert_eq!(fr.connect(), Some(Action::Connect(None)));
        assert!(!fr.is_done(), "sending is not completing");
        assert_eq!(fr.connect(), None, "one connect at a time");
        // An unrelated outcome does not settle it.
        assert!(!fr.connect_finished(&Outcome::Done(Command::Check)));
        assert!(!fr.is_done());
        // A failed connect stays on step 5 with the failure shown, and
        // can be retried.
        assert!(!fr.connect_finished(&Outcome::Failed(
            Command::Connect,
            Failure::Rejected(ErrorCode::Failed)
        )));
        assert!(!fr.is_done());
        assert_eq!(fr.problem().unwrap().key(), Key::ErrRejected);
        assert_eq!(fr.connect(), Some(Action::Connect(None)));
        // Success completes it.
        assert!(fr.connect_finished(&Outcome::Done(Command::Connect)));
        assert!(fr.is_done());
        assert_eq!(fr.connect(), None);
    }

    #[test]
    fn already_connected_completes_first_run() {
        use crate::model::{Command, Outcome};
        let mut fr = at(Step::Ready);
        assert_eq!(fr.connect(), Some(Action::Connect(None)));
        assert!(fr.connect_finished(&Outcome::Failed(
            Command::Connect,
            Failure::Rejected(ErrorCode::AlreadyConnected)
        )));
        assert!(fr.is_done());
    }
    #[test]
    fn known_cleanup_pending_can_open_diagnostics_and_return_to_same_ready_step() {
        use crate::model::{Command, Outcome, View, ViewModel};
        let mut fr = at(Step::Ready);
        let mut vm = ViewModel::new();
        vm.apply_status(Some(crate::model::tests::status(
            nextfo_service::protocol::UiState::Unprotected,
            1,
        )));
        vm.apply_diagnostic(vm.ticket(), crate::model::tests::pending_diagnostic(true));
        assert!(!vm.first_run_connect_enabled());
        vm.show(View::Diagnostics);
        assert_eq!(fr.step(), Step::Ready);
        assert!(!fr.is_done());
        vm.open_cleanup_confirmation();
        *vm.cleanup_confirmation_mut().unwrap().acknowledged_mut() = true;
        let ticket = vm.confirm_cleanup(Some(&mut fr)).unwrap();
        assert_eq!(fr.step(), Step::Ready);
        assert!(!fr.is_done());
        vm.apply_ticketed_outcome(ticket, Outcome::Done(Command::Disconnect), 0);
        vm.show(View::Main);
        assert_eq!(fr.step(), Step::Ready);
        assert!(vm.first_run_connect_enabled());
        assert_eq!(
            fr.connect(),
            Some(Action::Connect(None)),
            "only the user's later Connect completes the original flow"
        );
        assert!(!fr.is_done(), "sending is not completing");
        assert!(fr.connect_finished(&Outcome::Done(Command::Connect)));
        assert!(fr.is_done());
    }

    #[test]
    fn late_replies_are_ignored() {
        let mut fr = at(Step::Exit);
        fr.import_finished(Ok(landing(true)));
        assert!(fr.exit().is_none(), "no import was sent");
        fr.install_finished(Ok(()));
        fr.subscribe_finished(Ok((1, 0)));
        assert_eq!(fr.accel(), Accel::Undecided);
        assert_eq!(fr.step(), Step::Exit);
    }

    #[test]
    fn marker_and_when_first_run_shows() {
        let base = if cfg!(windows) {
            r"C:\Users\me\AppData\Local"
        } else {
            "/home/me/.local"
        };
        let m = marker_path(Some(OsStr::new(base))).unwrap();
        assert!(m.ends_with(Path::new("Nextfo").join("ui").join("first-run-complete")));
        assert_eq!(marker_path(None), None);
        assert_eq!(marker_path(Some(OsStr::new("relative"))), None);

        assert!(needs_first_run(Some(&m), false, &|_| false));
        assert!(!needs_first_run(Some(&m), false, &|_| true));
        assert!(needs_first_run(Some(&m), true, &|_| true), "forced");
        assert!(needs_first_run(None, false, &|_| true));
    }

    #[test]
    fn exit_file_and_url_checks() {
        assert!(is_exit_file(&abs("a.yaml")));
        assert!(is_exit_file(&abs("a.YML")));
        assert!(is_exit_file(&abs("a.json")));
        assert!(!is_exit_file(&abs("a.txt")));
        assert!(!is_exit_file(&abs("yaml")));
        assert!(is_https_url("https://example.com/sub"));
        assert!(is_https_url("HTTPS://example.com"));
        assert!(!is_https_url("https://"));
        assert!(!is_https_url("ftp://example.com"));
    }
}
