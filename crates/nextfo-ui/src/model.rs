//! The UI view-model: everything the window and the tray show, derived from
//! the service's protocol v2 `status` reply, without any rendering. The
//! egui / tray code only draws what this module returns, so the behaviour
//! is unit-tested here with a fake backend.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nextfo_service::protocol::{
    BlockReason, CheckReport, CountryCode, EgressCheck, ErrorCode, FirstHopCheck, FrontEntry,
    GuardCheck, LandingSummary, SecretUrl, ServiceCheck, SessionState, StatusReport, UiState,
};

use crate::copy::{Key, Lang};
use crate::first_run::{is_exit_file, is_https_url};
use crate::meta::Meta;

/// How the stored subscription link is shown: the scheme only, the rest
/// masked (the UI never has the stored URL; subscription links are https).
pub const MASKED_SUB_URL: &str = "https://•••";

/// The four resident states (spec: 未保护 / 正在连接 / 已保护 / 已阻断).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resident {
    /// No Nextfo block.
    Unprotected,
    /// `connect` / `retry` in progress.
    Connecting,
    /// Session running behind the block.
    Protected,
    /// Block installed, no session.
    Blocked(BlockKind),
}

/// Why the block is up, as the UI shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    /// 链路失败: the last connect / retry failed.
    LinkFailed,
    /// 你已断开: the user disconnected and the block stayed.
    UserDisconnected,
    /// Found at startup (reboot, crash, service restart, CLI session).
    FoundAtStartup,
    /// The guard could not be read (treated as blocked).
    GuardUnreadable,
}

impl From<BlockReason> for BlockKind {
    fn from(r: BlockReason) -> Self {
        match r {
            BlockReason::ConnectFailed => BlockKind::LinkFailed,
            BlockReason::KeptAfterDisconnect => BlockKind::UserDisconnected,
            BlockReason::FoundAtStartup => BlockKind::FoundAtStartup,
            BlockReason::GuardUnreadable => BlockKind::GuardUnreadable,
        }
    }
}

impl From<UiState> for Resident {
    fn from(s: UiState) -> Self {
        match s {
            UiState::Unprotected => Resident::Unprotected,
            UiState::Connecting => Resident::Connecting,
            UiState::Protected => Resident::Protected,
            UiState::Blocked { reason } => Resident::Blocked(reason.into()),
        }
    }
}

/// Shape of a state mark (window and tray). States differ by shape and
/// colour, never by colour alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// 空心圆 (unprotected).
    HollowCircle,
    /// 缺口环 (connecting).
    NotchedRing,
    /// 实心盾 (protected).
    SolidShield,
    /// 八角加横杠 (blocked).
    OctagonBar,
    /// 警示三角 (only while the unlock overlay is open).
    WarningTriangle,
}

/// sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

/// Dark dashboard colours in sRGB.
pub mod palette {
    use super::Rgb;
    /// Charcoal background.
    pub const PAPER: Rgb = Rgb(0xff, 0xff, 0xff);
    /// Card background.
    pub const CARD: Rgb = Rgb(0xFF, 0xFF, 0xFF);
    /// Body text.
    pub const INK: Rgb = Rgb(0x19, 0x1B, 0x18);
    /// Secondary text.
    pub const MUTED: Rgb = Rgb(105, 113, 124);
    /// 石灰 (unprotected).
    pub const STONE: Rgb = Rgb(114, 123, 133);
    /// 钢蓝 (connecting).
    pub const STEEL_BLUE: Rgb = Rgb(0x19, 0x1B, 0x18);
    /// 青绿 (protected).
    pub const TEAL: Rgb = Rgb(40, 48, 56);
    /// 赭红 (blocked).
    pub const OCHRE_RED: Rgb = Rgb(0xC0, 0x39, 0x2B);
    /// Deeper 赭红 banner (link failed / guard unreadable).
    pub const OCHRE_DEEP: Rgb = Rgb(0xE8, 0xB4, 0xAC);
    /// Lighter 赭红 banner (you disconnected / found at startup).
    pub const OCHRE_LIGHT: Rgb = Rgb(0xF6, 0xDC, 0xD6);
    /// Text on the light banner (same hue).
    pub const OCHRE_TEXT: Rgb = Rgb(0x8F, 0x2B, 0x1E);
    /// Amber (unlock overlay triangle only).
    pub const AMBER: Rgb = Rgb(0xB7, 0x79, 0x00);
    /// White.
    pub const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);
    /// Focus ring.
    pub const FOCUS_BLUE: Rgb = Rgb(0x0A, 0x8A, 0x5F);
}

impl Resident {
    /// Shape of the state mark.
    pub fn shape(self) -> Shape {
        match self {
            Resident::Unprotected => Shape::HollowCircle,
            Resident::Connecting => Shape::NotchedRing,
            Resident::Protected => Shape::SolidShield,
            Resident::Blocked(_) => Shape::OctagonBar,
        }
    }

    /// State colour.
    pub fn color(self) -> Rgb {
        self.shape().color()
    }

    /// State word.
    pub fn word(self) -> Key {
        match self {
            Resident::Unprotected => Key::StateUnprotected,
            Resident::Connecting => Key::StateConnecting,
            Resident::Protected => Key::StateProtected,
            Resident::Blocked(_) => Key::StateBlocked,
        }
    }

    /// The single line under the state word (`None` for blocked: the reason
    /// banner takes its place).
    pub fn line(self) -> Option<Key> {
        match self {
            Resident::Unprotected => Some(Key::LineUnprotected),
            Resident::Connecting => Some(Key::LineConnecting),
            Resident::Protected => Some(Key::LineProtected),
            Resident::Blocked(_) => None,
        }
    }
}

/// Whether the exit list may be changed (switch or delete) right now: no
/// exit request in flight and no session running. While protected or
/// connecting the buttons stay disabled instead of relying on the service
/// to refuse (U-14); blocked-without-session still allows it, matching the
/// service's idle-session precondition.
pub fn exit_change_allowed(idle: bool, resident: Option<Resident>) -> bool {
    idle && matches!(resident, Some(Resident::Unprotected | Resident::Blocked(_)))
}

/// How long an armed exit-delete confirmation stays live (U-15). After
/// this the button falls back to plain "delete", so a stray later click
/// cannot confirm a deletion armed long ago.
pub const EXIT_DELETE_CONFIRM_WINDOW: Duration = Duration::from_secs(10);

/// Whether a delete confirmation armed at `armed_at` is still live.
pub fn exit_delete_confirm_live(armed_at: Instant, now: Instant) -> bool {
    now.checked_duration_since(armed_at)
        .is_some_and(|elapsed| elapsed < EXIT_DELETE_CONFIRM_WINDOW)
}

/// Settles a sent subscription link once its import finishes (U-16): on
/// success the held copy is dropped; on failure it goes back into the
/// input field so the user need not retype a token link — unless they
/// already typed something else meanwhile, which is kept instead.
pub fn settle_sent_link(link: &mut String, sent: &mut Option<String>, ok: bool) {
    if let Some(sent) = sent.take() {
        if !ok && link.trim().is_empty() {
            *link = sent;
        }
    }
}

impl Shape {
    /// Colour of the shape.
    pub fn color(self) -> Rgb {
        match self {
            Shape::HollowCircle => palette::STONE,
            Shape::NotchedRing => palette::STEEL_BLUE,
            Shape::SolidShield => palette::TEAL,
            Shape::OctagonBar => palette::OCHRE_RED,
            Shape::WarningTriangle => palette::AMBER,
        }
    }
}

/// Shade of the blocked-reason banner. Both are the 赭红 hue (so they never
/// mix with the amber of the unlock triangle); link failure is darker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BannerShade {
    /// Darker: link failed / guard unreadable.
    Deep,
    /// Lighter: you disconnected / found at startup.
    Light,
}

/// The reason banner of the blocked state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Banner {
    /// Reason (链路失败 / 你已断开 / …).
    pub reason: Key,
    /// Always 「公网保持阻断，不会改走直连」.
    pub suffix: Key,
    /// Shade.
    pub shade: BannerShade,
}

impl Banner {
    /// Background colour.
    pub fn fill(self) -> Rgb {
        match self.shade {
            BannerShade::Deep => palette::OCHRE_DEEP,
            BannerShade::Light => palette::OCHRE_LIGHT,
        }
    }

    /// Text colour.
    pub fn text_color(self) -> Rgb {
        match self.shade {
            BannerShade::Deep => palette::WHITE,
            BannerShade::Light => palette::OCHRE_TEXT,
        }
    }
}

impl BlockKind {
    /// The banner for this reason.
    pub fn banner(self) -> Banner {
        let (reason, shade) = match self {
            BlockKind::LinkFailed => (Key::ReasonConnectFailed, BannerShade::Deep),
            BlockKind::GuardUnreadable => (Key::ReasonGuardUnreadable, BannerShade::Deep),
            BlockKind::UserDisconnected => (Key::ReasonUserDisconnected, BannerShade::Light),
            BlockKind::FoundAtStartup => (Key::ReasonFoundAtStartup, BannerShade::Light),
        };
        Banner {
            reason,
            suffix: Key::ReasonSuffix,
            shade,
        }
    }
}

/// Something the UI asks the service to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// `connect` with the caller's imported landing, keeping the block on
    /// exit.
    Connect,
    /// `retry`.
    Retry,
    /// `disconnect` (the block stays).
    Disconnect,
    /// `unlock` (only from the confirmed overlay).
    Unlock,
    /// `check` with the egress probe.
    Check,
    /// `update_subscription` with the stored URL.
    UpdateSubscription,
    /// `open_log_dir`.
    OpenLogDir,
}

/// What the main button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainAction {
    /// Send a command.
    Send(Command),
    /// Poll the status again now.
    Refresh,
    /// Stop waiting for the in-flight command without cancelling it.
    AbandonWait,
}

/// Main button style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Filled with the colour.
    Solid(Rgb),
    /// Outline only (「断开」: never looks like a one-click way back online).
    Outline,
}

/// The one main button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MainButton {
    /// Text.
    pub label: Key,
    /// Style.
    pub style: ButtonStyle,
    /// Small line under it.
    pub hint: Option<Key>,
    /// Action.
    pub action: MainAction,
}

/// Secondary actions (the last row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Secondary {
    /// Label.
    pub label: Key,
    /// Clickable.
    pub enabled: bool,
    /// Red text (emergency unlock).
    pub danger: bool,
    /// What it does.
    pub action: SecondaryAction,
}

/// What a secondary action does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecondaryAction {
    Diagnostics,
    /// Exit-file panel (PR-b).
    ExitFilePanel,
    /// Acceleration panel (PR-c).
    AccelPanel,
    /// Send a command.
    Send(Command),
    /// Open the unlock overlay.
    OpenUnlock,
}

/// Result of the last check, as one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckLine {
    Passed,
    Failed,
    NoCheckUrl,
    NoSession,
    NotRequested,
    NotProtected,
    Unverified,
    Unrecognized,
    ProbeFailed,
    NotAvailable,
    /// The egress probe matched, but the rest of the check report does
    /// not confirm the session (service, guard, session, first hop).
    Unconfirmed,
}

impl CheckLine {
    /// One line per probe outcome; every `EgressCheck` variant maps to
    /// exactly one line.
    pub fn from_egress(e: EgressCheck) -> Self {
        match e {
            EgressCheck::MatchesLanding => CheckLine::Passed,
            EgressCheck::DiffersFromLanding => CheckLine::Failed,
            EgressCheck::NoCheckUrl => CheckLine::NoCheckUrl,
            EgressCheck::NoSession => CheckLine::NoSession,
            EgressCheck::NotRequested => CheckLine::NotRequested,
            EgressCheck::NotProtected => CheckLine::NotProtected,
            EgressCheck::Unverified => CheckLine::Unverified,
            EgressCheck::Unrecognized => CheckLine::Unrecognized,
            EgressCheck::Failed => CheckLine::ProbeFailed,
            EgressCheck::NotAvailable => CheckLine::NotAvailable,
        }
    }

    /// The whole report decides "passed": a matching egress probe alone
    /// is not a pass when the service, guard, session, or first-hop
    /// evidence does not confirm it.
    pub fn from_report(report: &CheckReport) -> Self {
        if report.egress == EgressCheck::MatchesLanding
            && report.service == ServiceCheck::Ok
            && report.guard == GuardCheck::Blocking
            && report.session == SessionState::Connected
            && report.first_hop == FirstHopCheck::Pinned
        {
            CheckLine::Passed
        } else if report.egress == EgressCheck::MatchesLanding {
            CheckLine::Unconfirmed
        } else {
            CheckLine::from_egress(report.egress)
        }
    }

    /// Text.
    pub fn key(self) -> Key {
        match self {
            CheckLine::Passed => Key::CheckPassed,
            CheckLine::Failed => Key::CheckFailed,
            CheckLine::NoCheckUrl => Key::CheckNoUrl,
            CheckLine::NoSession => Key::CheckNoSession,
            CheckLine::NotRequested => Key::CheckNotRequested,
            CheckLine::NotProtected => Key::CheckNotProtected,
            CheckLine::Unverified => Key::CheckUnverified,
            CheckLine::Unrecognized => Key::CheckUnrecognized,
            CheckLine::ProbeFailed => Key::CheckProbeFailed,
            CheckLine::NotAvailable => Key::CheckNotAvailable,
            CheckLine::Unconfirmed => Key::CheckUnconfirmed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportIssue {
    NotReady,
    Owner,
    Acl,
    Read,
    Size,
    Path,
    Sub,
    Parse,
    Identity,
    Store,
    Dir,
    Write,
    Replace,
}
impl ImportIssue {
    fn key(self) -> Key {
        match self {
            Self::Owner => Key::ImportOwner,
            Self::NotReady => Key::LandingRetained,
            Self::Acl => Key::ImportAcl,
            Self::Read => Key::ImportRead,
            Self::Size => Key::ImportSize,
            Self::Path => Key::ImportPath,
            Self::Sub => Key::ImportSub,
            Self::Parse => Key::ImportParse,
            Self::Identity => Key::ImportIdentity,
            Self::Store => Key::ImportStore,
            Self::Dir => Key::ImportDir,
            Self::Write => Key::ImportWrite,
            Self::Replace => Key::ImportReplace,
        }
    }
    fn code(self) -> &'static str {
        match self {
            Self::Owner => "I01",
            Self::Acl => "I02",
            Self::Read => "I03",
            Self::Size => "I04",
            Self::Path => "I05",
            Self::Sub => "I06",
            Self::Parse => "I07",
            Self::Identity => "I08",
            Self::Store => "I09",
            Self::Dir => "I10",
            Self::Write => "I11",
            Self::Replace => "I12",
            Self::NotReady => "I13",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectIssue {
    Landing,
    Clash,
    Wintun,
    Cleanup,
    RunDir,
    OtherTun,
    Route,
    Resolve,
    GuardOne,
    Tun,
    TunPath,
    GuardTwo,
    Dns,
    Restore,
    Preparation,
    PlanValidation,
    Start,
    WinHash,
    Supervision,
    RestrictedLaunch,
}
impl ConnectIssue {
    fn key(self) -> Key {
        match self {
            Self::Landing => Key::ConnLanding,
            Self::Clash => Key::ConnClash,
            Self::Wintun => Key::ConnWintun,
            Self::Cleanup => Key::ConnCleanup,
            Self::RunDir => Key::ConnRunDir,
            Self::OtherTun => Key::ConnOtherTun,
            Self::Route => Key::ConnRoute,
            Self::Resolve => Key::ConnResolve,
            Self::GuardOne => Key::ConnGuardOne,
            Self::Tun => Key::ConnTun,
            Self::TunPath => Key::ConnTunPath,
            Self::GuardTwo => Key::ConnGuardTwo,
            Self::Dns => Key::ConnDns,
            Self::Restore => Key::ConnRestore,
            Self::Preparation => Key::ConnPreparation,
            Self::PlanValidation => Key::ConnPlanValidation,
            Self::Start => Key::ConnStart,
            Self::WinHash => Key::ConnWinHash,
            Self::Supervision => Key::ConnSupervision,
            Self::RestrictedLaunch => Key::ConnRestrictedLaunch,
        }
    }
    fn code(self) -> &'static str {
        match self {
            Self::Landing => "C01",
            Self::Clash => "C02",
            Self::Wintun => "C03",
            Self::Cleanup => "C04",
            Self::RunDir => "C05",
            Self::OtherTun => "C06",
            Self::Route => "C07",
            Self::Resolve => "C08",
            Self::GuardOne => "C09",
            Self::Tun => "C10",
            Self::TunPath => "C20",
            Self::GuardTwo => "C11",
            Self::Dns => "C12",
            Self::Restore => "C13",
            Self::Preparation => "C18",
            Self::PlanValidation => "C19",
            Self::Start => "C14",
            Self::WinHash => "C15",
            Self::Supervision => "C16",
            Self::RestrictedLaunch => "C17",
        }
    }
}

/// Why a command did not happen (fixed texts only; the service's message is
/// never shown).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    Import(ImportIssue),
    Connect(ConnectIssue),
    Subscription(Key),
    /// The explicit administrator prompt was declined before a child started.
    ElevationCancelled,
    /// The adjacent privileged CLI could not be started.
    ElevationFailed,
    /// The local main backend worker did not start; no request was sent.
    WorkerNotStarted,
    /// Pipe not reachable.
    Unreachable,
    /// Pipe remained busy before the request was sent.
    Busy,
    /// A read-only request or hello timed out.
    Timeout,
    /// A mutation may have executed; only read-only status is retried.
    Unknown,
    /// Finite recheck ended without settling the mutation's result.
    Unconfirmed,
    /// Passive evidence cannot authorize/confirm the active check.
    StateUnconfirmed,
    /// Refused with a code.
    Rejected(ErrorCode),
    /// Unreadable reply.
    Protocol,
}

impl Failure {
    /// Text.
    pub fn key(self) -> Key {
        match self {
            Failure::Import(issue) => issue.key(),
            Failure::Connect(issue) => issue.key(),
            Failure::Subscription(key) => key,
            Failure::ElevationCancelled => Key::ErrUnlockCancelled,
            Failure::ElevationFailed => Key::ErrUnlockStart,
            Failure::WorkerNotStarted => Key::ErrWorkerNotStarted,
            Failure::Unreachable => Key::ErrUnreachable,
            Failure::Busy => Key::ErrBusy,
            Failure::Timeout => Key::ErrTimeout,
            Failure::Unknown => Key::ErrUnknown,
            Failure::Unconfirmed => Key::ErrUnconfirmed,
            Failure::StateUnconfirmed => Key::ErrStateUnconfirmed,
            Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin) => Key::ErrNeedsAdmin,
            Failure::Rejected(ErrorCode::NothingToRetry) => Key::ErrNothingToRetry,
            Failure::Rejected(ErrorCode::VersionMismatch) => Key::ErrVersionMismatch,
            Failure::Rejected(ErrorCode::BlockedNoSession) => Key::ErrBlockedNoSession,
            Failure::Rejected(ErrorCode::DisconnectFirst) => Key::ErrDisconnectFirst,
            Failure::Rejected(ErrorCode::AlreadyConnected) => Key::ErrAlreadyConnected,
            Failure::Rejected(ErrorCode::ConfirmRequired) => Key::ErrConfirmRequired,
            Failure::Rejected(_) | Failure::Protocol => Key::ErrRejected,
        }
    }

    /// The error code as sent by the service (snake_case), shown after the
    /// fixed text so a report can name it.
    pub fn code(self) -> Option<&'static str> {
        match self {
            Failure::Import(issue) => Some(issue.code()),
            Failure::Connect(issue) => Some(issue.code()),
            Failure::Rejected(c) => Some(error_code_name(c)),
            _ => None,
        }
    }
}

/// snake_case name of an error code (as on the wire).
pub fn error_code_name(c: ErrorCode) -> &'static str {
    match c {
        ErrorCode::BadRequest => "bad_request",
        ErrorCode::LineTooLong => "line_too_long",
        ErrorCode::VersionMismatch => "version_mismatch",
        ErrorCode::HelloRequired => "hello_required",
        ErrorCode::ConfirmRequired => "confirm_required",
        ErrorCode::AlreadyConnected => "already_connected",
        ErrorCode::NotConnected => "not_connected",
        ErrorCode::NothingToRetry => "nothing_to_retry",
        ErrorCode::BlockedNoSession => "blocked_no_session",
        ErrorCode::DisconnectFirst => "disconnect_first",
        ErrorCode::Unsupported => "unsupported",
        ErrorCode::ForbiddenNotElevatedAdmin => "forbidden_not_elevated_admin",
        ErrorCode::Failed => "failed",
    }
}

/// Outcome of a command, reported back by the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Done.
    Done(Command),
    /// Check finished: the whole check report (service, guard, session,
    /// first hop, egress probe) and the snapshot stamp it was gated on.
    Checked(CheckReport, nextfo_service::diagnostics::SnapshotStamp),
    /// Log directory path (the client opens it).
    LogDir(String),
    /// Did not happen.
    Failed(Command, Failure),
}

/// The emergency-unlock overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockOverlay {
    acknowledged: bool,
    initial_focus_pending: bool,
}

/// Separate consent for Disconnect's inherited unlock-on-exit policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupConfirmation {
    acknowledged: bool,
    focus_cancel: bool,
}
impl CleanupConfirmation {
    pub fn acknowledged_mut(&mut self) -> &mut bool {
        &mut self.acknowledged
    }
    pub fn confirm_enabled(&self) -> bool {
        self.acknowledged
    }
    pub fn default_focus(&self) -> OverlayButton {
        OverlayButton::Cancel
    }
    pub fn take_initial_focus(&mut self) -> bool {
        std::mem::take(&mut self.focus_cancel)
    }
}

/// Overlay buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayButton {
    /// 「取消，保持阻断」 (the real default focus).
    Cancel,
    /// 「解除保护」.
    Confirm,
}

impl UnlockOverlay {
    fn new() -> Self {
        Self {
            acknowledged: false,
            initial_focus_pending: true,
        }
    }

    /// The checkbox.
    pub fn acknowledged_mut(&mut self) -> &mut bool {
        &mut self.acknowledged
    }

    /// Checkbox state.
    pub fn acknowledged(&self) -> bool {
        self.acknowledged
    }

    /// 「解除保护」 is clickable only after the checkbox is ticked.
    pub fn confirm_enabled(&self) -> bool {
        self.acknowledged
    }

    /// The button that has keyboard focus when the overlay opens (and that
    /// Enter activates): always cancel.
    pub fn default_focus(&self) -> OverlayButton {
        OverlayButton::Cancel
    }

    /// True exactly once after opening: the renderer then moves the real
    /// keyboard focus to the default button.
    pub fn take_initial_focus(&mut self) -> bool {
        std::mem::take(&mut self.initial_focus_pending)
    }

    /// Small line under the buttons while confirm is disabled.
    pub fn hint(&self) -> Option<Key> {
        (!self.acknowledged).then_some(Key::UnlockNeedAck)
    }
}

/// Link to the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// No reply yet.
    Starting,
    /// The pipe could not be opened or answered badly.
    Unreachable,
    /// Last `status` reply.
    Status(StatusReport),
}

/// One tray menu entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEntry {
    /// A clickable item (or greyed out when `enabled` is false).
    Item {
        /// Id.
        id: TrayId,
        /// Text.
        label: Key,
        /// Clickable.
        enabled: bool,
    },
    /// Small explanatory line under the item above (never clickable).
    Subtitle(Key),
    /// Separator.
    Separator,
}

/// Tray item ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayId {
    /// First item (connect / retry / reconnect / disconnect).
    Primary,
    /// Open the window.
    Open,
    /// Update the subscription.
    UpdateSubscription,
    /// Check.
    Check,
    /// Emergency unlock.
    Unlock,
    /// Exit the UI only.
    Exit,
}

impl TrayId {
    /// Stable menu id string.
    pub fn as_str(self) -> &'static str {
        match self {
            TrayId::Primary => "nextfo.primary",
            TrayId::Open => "nextfo.open",
            TrayId::UpdateSubscription => "nextfo.update_subscription",
            TrayId::Check => "nextfo.check",
            TrayId::Unlock => "nextfo.unlock",
            TrayId::Exit => "nextfo.exit",
        }
    }

    /// Reverse of [`TrayId::as_str`].
    pub fn parse(s: &str) -> Option<Self> {
        [
            TrayId::Primary,
            TrayId::Open,
            TrayId::UpdateSubscription,
            TrayId::Check,
            TrayId::Unlock,
            TrayId::Exit,
        ]
        .into_iter()
        .find(|i| i.as_str() == s)
    }
}

/// What the app should do after a tray click.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEffect {
    /// Nothing.
    None,
    /// Send a command.
    Send(Command),
    /// Poll again.
    Refresh,
    /// Stop waiting for the stale in-flight command (P1-39); the
    /// command itself is not cancelled.
    AbandonWait,
    /// Show and focus the window.
    ShowWindow,
    /// Show the window with the unlock overlay open.
    ShowUnlock,
    /// Close the UI process (the block is untouched).
    ExitUi,
}

/// `list_fronts` result as the UI keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontsView {
    /// Usable fronts (name, opaque id, protocol).
    pub fronts: Vec<FrontEntry>,
    /// Entries skipped by the service.
    pub skipped: usize,
    /// Usable fronts not listed (cap).
    pub unlisted: usize,
}

/// Which screen the main window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Diagnostics,
    /// The one-screen main window.
    Main,
    /// 「落地（出口）」 panel.
    ExitPanel,
    /// 「加速（可选）」 panel.
    AccelPanel,
    /// Settings page (bottom navigation).
    Settings,
}

/// Panel work in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelBusy {
    /// File picker open.
    Pick,
    /// `import_landing` sent.
    Import,
    /// `update_subscription` sent.
    Subscribe,
    /// `list_fronts` sent.
    List,
}

/// A panel problem (fixed texts only).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelProblem {
    /// The local file-dialog worker was not created.
    PickerNotStarted,
    /// Not a `.yaml` / `.yml` / `.json` file.
    BadFile,
    BadSubscriptionFile,
    /// Not an https link.
    BadUrl,
    /// A service call failed.
    Service(Failure),
}

impl PanelProblem {
    /// Fixed text.
    pub fn key(self) -> Key {
        match self {
            PanelProblem::PickerNotStarted => Key::FrPickerNotStarted,
            PanelProblem::BadSubscriptionFile => Key::BadSubscriptionFile,
            PanelProblem::BadFile => Key::FrBadFile,
            PanelProblem::BadUrl => Key::FrSubBadUrl,
            PanelProblem::Service(f) => f.key(),
        }
    }

    /// Code shown after the text.
    pub fn code(self) -> Option<&'static str> {
        match self {
            PanelProblem::Service(f) => f.code(),
            _ => None,
        }
    }
}

/// The exit card: the check result and the country code only (no
/// addresses; see the deviation notes in `docs/policy/m6-ui.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitCard {
    /// Result text: a check line, 「未检测」 or 「未确认」.
    pub result: Key,
    /// Geo-database country code, shown with the estimate note.
    pub country: Option<CountryCode>,
}

/// File name (no directory) of a path.
fn file_name_of(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The whole UI state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewModel {
    cleanup_confirmation: Option<CleanupConfirmation>,
    cleanup_may_be_pending: bool,
    diagnostic_ticket: Option<u64>,
    ticket: u64,
    ticket_exhausted: bool,
    diagnostic: Option<nextfo_service::diagnostic_client::DiagnosticRead>,
    evidence_stamp: Option<nextfo_service::diagnostics::SnapshotStamp>,
    check_stamp: Option<nextfo_service::diagnostics::SnapshotStamp>,
    /// Language.
    pub lang: Lang,
    /// UI-local metadata (persisted by the app).
    pub meta: Meta,
    link: Link,
    revision: Option<u64>,
    overlay: Option<UnlockOverlay>,
    pending: Option<Command>,
    /// The in-flight command has waited past the budget (see
    /// `mark_pending_stale`); the main button offers to stop waiting.
    pending_stale: bool,
    last_failure: Option<Failure>,
    link_failure: Option<Failure>,
    may_need_unlock: bool,
    check: Option<CheckLine>,
    /// An egress check is owed for the current entry into the
    /// protected state (armed by `apply_status`, consumed once by
    /// `take_auto_check`).
    auto_check_armed: bool,
    /// The full report behind `check` (service, guard, session, first
    /// hop, egress), retained so a "passed" line never hides a failed
    /// part of the report.
    check_report: Option<CheckReport>,
    country: Option<CountryCode>,
    view: View,
    fronts: Option<FrontsView>,
    panel_busy: Option<PanelBusy>,
    panel_problem: Option<PanelProblem>,
    /// The last `list_fronts` failure, in every view (the panel-only
    /// `panel_problem` hid it from the main window).
    list_failure: Option<Failure>,
    /// A `list_fronts` reply (success or failure) has settled the saved
    /// front choice at least once since startup (P1-42).
    fronts_settled: bool,
    pending_file: Option<String>,
}

impl Default for ViewModel {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewModel {
    pub fn ticket(&self) -> u64 {
        self.ticket
    }
    pub fn accepts_ticket(&self, ticket: u64) -> bool {
        !self.ticket_exhausted && self.ticket == ticket
    }
    fn clear_evidence(&mut self) {
        self.cleanup_confirmation = None;
        self.diagnostic_ticket = None;
        self.diagnostic = None;
        self.evidence_stamp = None;
        self.clear_exit_check();
    }
    pub(crate) fn clear_exit_check(&mut self) {
        self.check_stamp = None;
        self.check = None;
        self.check_report = None;
        self.country = None;
    }
    pub fn diagnostic(&self) -> Option<&nextfo_service::diagnostic_client::DiagnosticRead> {
        self.diagnostic.as_ref()
    }
    pub fn diagnostic_current(&self) -> bool {
        self.diagnostic_ticket == Some(self.ticket) && !self.ticket_exhausted
    }
    pub fn cleanup_may_be_pending(&self) -> bool {
        self.cleanup_may_be_pending
    }
    pub fn first_run_connect_enabled(&self) -> bool {
        self.pending.is_none()
            && !self.cleanup_may_be_pending
            && self.overlay.is_none()
            && self.cleanup_confirmation.is_none()
    }
    pub fn cleanup_ready(&self) -> bool {
        self.pending.is_none()
            && self.overlay.is_none()
            && self.diagnostic_current()
            && self
                .diagnostic
                .as_ref()
                .is_some_and(crate::backend::cleanup_pending_confirmed)
    }
    pub fn open_cleanup_confirmation(&mut self) {
        if self.cleanup_ready() && self.cleanup_confirmation.is_none() {
            self.cleanup_confirmation = Some(CleanupConfirmation {
                acknowledged: false,
                focus_cancel: true,
            });
        }
    }
    pub fn cleanup_confirmation(&self) -> Option<&CleanupConfirmation> {
        self.cleanup_confirmation.as_ref()
    }
    pub fn cleanup_confirmation_mut(&mut self) -> Option<&mut CleanupConfirmation> {
        self.cleanup_confirmation.as_mut()
    }
    pub fn cancel_cleanup(&mut self) {
        self.cleanup_confirmation = None;
    }
    pub fn confirm_cleanup(
        &mut self,
        first_run: Option<&mut crate::first_run::FirstRun>,
    ) -> Option<u64> {
        if !self
            .cleanup_confirmation
            .as_ref()
            .is_some_and(CleanupConfirmation::confirm_enabled)
        {
            return None;
        }
        let ticket = self.start_cleanup(first_run)?;
        self.cleanup_confirmation = None;
        Some(ticket)
    }
    fn start_cleanup(&mut self, first_run: Option<&mut crate::first_run::FirstRun>) -> Option<u64> {
        if !self.cleanup_ready() {
            return None;
        }
        self.start_with_first_run(Command::Disconnect, first_run)
    }
    pub fn apply_diagnostic(
        &mut self,
        ticket: u64,
        read: nextfo_service::diagnostic_client::DiagnosticRead,
    ) {
        if !self.accepts_ticket(ticket) {
            return;
        }
        let stamp = crate::backend::eligible_stamp(&read);
        if let nextfo_service::diagnostic_client::DiagnosticRead::Detailed(r) = &read {
            if r.cleanup_pending {
                self.cleanup_may_be_pending = true;
            } else if crate::backend::cleanup_metadata_current(&read)
                && r.session != nextfo_service::diagnostics::DiagnosticSession::CleanupPending
            {
                self.cleanup_may_be_pending = false;
                // Only a read that affirmatively shows cleanup is no
                // longer pending dismisses the confirmation overlay.
                // A fallback or stale read says nothing and must not
                // silently drop an explicit confirmation.
                self.cleanup_confirmation = None;
            }
        }
        if stamp.is_none()
            || self
                .check_stamp
                .as_ref()
                .is_some_and(|s| Some(s) != stamp.as_ref())
        {
            self.check = None;
            self.check_report = None;
            self.country = None;
            self.check_stamp = None;
        }
        self.evidence_stamp = stamp;
        self.diagnostic_ticket = Some(ticket);
        self.diagnostic = Some(read);
    }
    pub fn apply_ticketed_outcome(&mut self, ticket: u64, outcome: Outcome, now: u64) -> bool {
        if !self.accepts_ticket(ticket) {
            return false;
        }
        self.apply_outcome(outcome, now)
    }
    /// Starting state (Chinese, no reply yet).
    pub fn new() -> Self {
        Self {
            lang: Lang::Zh,
            cleanup_confirmation: None,
            cleanup_may_be_pending: false,
            diagnostic_ticket: None,
            ticket: 0,
            ticket_exhausted: false,
            diagnostic: None,
            evidence_stamp: None,
            check_stamp: None,
            meta: Meta::default(),
            link: Link::Starting,
            revision: None,
            overlay: None,
            pending: None,
            pending_stale: false,
            last_failure: None,
            link_failure: None,
            may_need_unlock: false,
            check: None,
            auto_check_armed: false,
            check_report: None,
            country: None,
            view: View::Main,
            fronts: None,
            panel_busy: None,
            panel_problem: None,
            list_failure: None,
            fronts_settled: false,
            pending_file: None,
        }
    }

    /// Starting state with remembered metadata.
    pub fn with_meta(meta: Meta) -> Self {
        Self {
            meta,
            ..Self::new()
        }
    }

    /// Link to the service.
    pub fn link(&self) -> &Link {
        &self.link
    }

    /// Resident state, when the service answered.
    pub fn resident(&self) -> Option<Resident> {
        match &self.link {
            Link::Status(s) => Some(s.ui.into()),
            _ => None,
        }
    }

    /// Applies one poll. Returns true when the sanitized report or link changed.
    pub fn apply_status(&mut self, poll: Option<StatusReport>) -> bool {
        let before = self.resident();
        let changed = match poll {
            Some(status) => {
                let status = crate::backend::sanitize_status(status);
                // P0-3: the service reports whether the running
                // session's landing carries a check address; that is
                // authoritative over anything a past check learned.
                // `None` (idle, or a service predating the field)
                // leaves the learned/persisted value alone.
                if status.check_url_present.is_some() {
                    self.meta.check_url_present = status.check_url_present;
                }
                if status.ui != UiState::Protected
                    || status.guard_error.is_some()
                    || status.session != SessionState::Connected
                    || status.guard.as_ref().is_some_and(|g| !g.blocking_shape())
                {
                    self.check = None;
                    self.check_report = None;
                    self.country = None;
                    self.check_stamp = None;
                    self.evidence_stamp = None;
                }
                self.may_need_unlock = !matches!(status.ui, UiState::Unprotected);
                // Recovery can reuse a revision. Compare all sanitized fields, but
                // keep revision-based invalidation separate from display changes.
                if matches!(&self.link, Link::Status(previous) if *previous == status) {
                    return false;
                }
                if self.revision != Some(status.revision) || !matches!(self.link, Link::Status(_)) {
                    self.revision = Some(status.revision);
                    if Resident::from(status.ui) != Resident::Protected {
                        self.check = None;
                        self.check_report = None;
                        self.country = None;
                    }
                    if matches!(status.ui, UiState::Unprotected) {
                        // Nothing left to unlock.
                        self.overlay = None;
                    }
                }
                self.link = Link::Status(status);
                true
            }
            None => {
                self.clear_evidence();
                let changed = !matches!(self.link, Link::Unreachable);
                self.link = Link::Unreachable;
                self.revision = None;
                self.check = None;
                self.check_report = None;
                self.country = None;
                changed
            }
        };
        let after = self.resident();
        if after == Some(Resident::Protected)
            && before != Some(Resident::Protected)
            && !self.check_url_absent()
        {
            // A fresh entry into the protected state owes one check.
            self.auto_check_armed = true;
        } else if after != Some(Resident::Protected) {
            self.auto_check_armed = false;
        }
        changed
    }

    /// Consumes the owed automatic check, if any, when nothing is in
    /// flight and no overlay or confirmation is open. A manual check
    /// (through `start_ticketed`) supersedes it; leaving the protected
    /// state or a finished check disarms it.
    pub fn take_auto_check(&mut self) -> bool {
        if !self.auto_check_armed {
            return false;
        }
        if self.check_url_absent() {
            self.auto_check_armed = false;
            return false;
        }
        // Still owed while busy or while an overlay is open: it fires
        // on a later tick, once nothing is in flight.
        let fire =
            self.pending.is_none() && self.overlay.is_none() && self.cleanup_confirmation.is_none();
        if fire {
            self.auto_check_armed = false;
        }
        fire
    }

    /// Restores the owed automatic check after the local job channel
    /// rejected it before queueing (U-7): the check never ran, so the
    /// debt from entering the protected state is still owed and fires
    /// on a later tick. Only the automatic path calls this; a rejected
    /// manual check must not create an automatic debt. No-op once the
    /// protected state or the check address is gone, or when tickets
    /// are exhausted and no command can ever be queued again.
    pub fn rearm_auto_check(&mut self) {
        if self.resident() == Some(Resident::Protected)
            && !self.check_url_absent()
            && !self.ticket_exhausted
        {
            self.auto_check_armed = true;
        }
    }

    /// Preserves busy/timeout/protocol detail while invalidating stale
    /// protection and egress evidence on every failed poll.
    pub fn apply_poll(&mut self, poll: Result<StatusReport, Failure>) -> bool {
        let failure = poll.as_ref().err().copied();
        let changed = self.link_failure != failure;
        self.link_failure = failure;
        self.apply_status(poll.ok()) || changed
    }

    /// Reading a status is not proof of the previous command's outcome.
    pub fn recovery_finished(&mut self) {
        if self.last_failure == Some(Failure::Unknown) {
            self.last_failure = Some(Failure::Unconfirmed);
        }
        if let Some(PanelProblem::Service(Failure::Unknown)) = self.panel_problem {
            self.panel_problem = Some(PanelProblem::Service(Failure::Unconfirmed));
        }
    }

    /// Applies a command outcome (`now`: Unix seconds). Returns true when
    /// the front list should be read again (a subscription update from the
    /// tray changed the stored copy, so every opaque id changed).
    pub fn apply_outcome(&mut self, outcome: Outcome, now: u64) -> bool {
        self.pending = None;
        self.pending_stale = false;
        let keep_uncertainty = matches!(
            &outcome,
            Outcome::Checked(..)
                | Outcome::LogDir(_)
                | Outcome::Done(Command::Check | Command::OpenLogDir)
                | Outcome::Failed(Command::Check | Command::OpenLogDir, _)
        )
        .then_some(self.last_failure)
        .flatten()
        .filter(|f| matches!(f, Failure::Unknown | Failure::Unconfirmed));
        match outcome {
            Outcome::Done(Command::Unlock) => {
                self.overlay = None;
                self.last_failure = None;
            }
            Outcome::Done(Command::Disconnect) => {
                self.cleanup_may_be_pending = false;
                self.clear_evidence();
                self.last_failure = None;
            }
            Outcome::Done(Command::UpdateSubscription) => {
                self.last_failure = None;
                self.meta.sub_updated_at = Some(now);
                self.meta.sub_failed = false;
                return true;
            }
            Outcome::Done(Command::Check) => {
                self.auto_check_armed = false;
                self.last_failure = None;
            }
            Outcome::Done(_) | Outcome::LogDir(_) => self.last_failure = None,
            Outcome::Checked(report, stamp) => {
                if self.evidence_stamp.as_ref() != Some(&stamp) || !self.diagnostic_current() {
                    self.clear_evidence();
                    self.last_failure = Some(Failure::StateUnconfirmed);
                    return false;
                }
                self.evidence_stamp = Some(stamp.clone());
                self.check_stamp = Some(stamp);
                self.last_failure = None;
                self.auto_check_armed = false;
                self.check = Some(CheckLine::from_report(&report));
                self.country = report.egress_country;
                self.check_report = Some(report);
                // Learn whether this exit carries a check address from
                // the check that just ran. Other outcomes say nothing
                // about it and leave the learned value alone.
                match report.egress {
                    EgressCheck::NoCheckUrl => {
                        self.meta.check_url_present = Some(false);
                    }
                    EgressCheck::MatchesLanding
                    | EgressCheck::DiffersFromLanding
                    | EgressCheck::Unverified
                    | EgressCheck::Unrecognized
                    | EgressCheck::Failed => {
                        self.meta.check_url_present = Some(true);
                    }
                    _ => {}
                }
            }
            Outcome::Failed(Command::UpdateSubscription, f) => {
                self.meta.sub_failed = true;
                self.last_failure = Some(f);
            }
            Outcome::Failed(cmd, f) => {
                if matches!(
                    cmd,
                    Command::Connect | Command::Retry | Command::Disconnect | Command::Unlock
                ) {
                    self.diagnostic_ticket = None;
                }
                if cmd == Command::Check {
                    self.auto_check_armed = false;
                    self.check = None;
                    self.check_report = None;
                    self.country = None;
                    self.check_stamp = None;
                    self.evidence_stamp = None;
                    if f != Failure::StateUnconfirmed {
                        self.diagnostic = None;
                    }
                }
                if f == Failure::Unknown
                    && matches!(
                        cmd,
                        Command::Connect | Command::Retry | Command::Disconnect | Command::Unlock
                    )
                {
                    self.may_need_unlock = true;
                    self.check = None;
                    self.check_report = None;
                    self.country = None;
                }
                self.last_failure = Some(f);
            }
        }
        if let Some(failure) = keep_uncertainty {
            self.last_failure = Some(failure);
        }
        false
    }

    /// Which screen is shown.
    pub fn view(&self) -> View {
        self.view
    }

    /// Opens a panel (or goes back with [`View::Main`]). The unlock overlay
    /// and running panel work keep the current screen.
    pub fn show(&mut self, view: View) {
        if self.panel_busy.is_none() {
            self.panel_problem = None;
            self.view = view;
        }
    }

    pub(crate) fn return_from_route_file(&mut self) {
        if self.view == View::ExitPanel && self.panel_busy.is_none() {
            self.view = View::AccelPanel;
        }
    }
    /// Panel work in flight.
    pub fn panel_busy(&self) -> Option<PanelBusy> {
        self.panel_busy
    }

    /// Last panel problem.
    pub fn panel_problem(&self) -> Option<PanelProblem> {
        self.panel_problem
    }

    fn panel_idle(&self) -> bool {
        self.panel_busy.is_none() && self.pending.is_none() && self.resident().is_some()
    }

    /// 「重新导入文件」 in the exit panel: true when the picker should open.
    pub fn panel_pick(&mut self) -> bool {
        if self.view != View::ExitPanel || !self.panel_idle() {
            return false;
        }
        self.panel_busy = Some(PanelBusy::Pick);
        self.panel_problem = None;
        true
    }

    pub fn panel_pick_subscription(&mut self) -> bool {
        if self.view != View::AccelPanel || !self.panel_idle() {
            return false;
        }
        self.panel_busy = Some(PanelBusy::Pick);
        self.panel_problem = None;
        true
    }

    /// No dialog or result exists after a local worker-start rejection.
    pub fn panel_picker_start_failed(&mut self) {
        if matches!(self.view, View::ExitPanel | View::AccelPanel)
            && self.panel_busy == Some(PanelBusy::Pick)
        {
            self.panel_busy = None;
            self.panel_problem = Some(PanelProblem::PickerNotStarted);
        }
    }

    /// The picker closed; returns the path to import.
    pub fn panel_picked(&mut self, path: Option<PathBuf>) -> Option<PathBuf> {
        if self.panel_busy != Some(PanelBusy::Pick) {
            return None;
        }
        self.panel_busy = None;
        let path = path?;
        if self.view == View::AccelPanel {
            if !crate::first_run::is_subscription_file(&path) {
                self.panel_problem = Some(PanelProblem::BadSubscriptionFile);
                return None;
            }
            self.panel_busy = Some(PanelBusy::Subscribe);
            return Some(path);
        }
        if !is_exit_file(&path) {
            self.panel_problem = Some(PanelProblem::BadFile);
            return None;
        }
        self.pending_file = file_name_of(&path);
        self.panel_busy = Some(PanelBusy::Import);
        Some(path)
    }

    /// Reply to the panel's `import_landing`.
    pub fn panel_imported(&mut self, result: Result<LandingSummary, Failure>, now: u64) {
        if self.panel_busy != Some(PanelBusy::Import) {
            return;
        }
        self.panel_busy = None;
        let name = self.pending_file.take();
        match result {
            Ok(summary) => {
                self.panel_problem = None;
                self.record_import(name, &summary, now);
            }
            Err(f) => self.panel_problem = Some(PanelProblem::Service(f)),
        }
    }

    /// Records a successful import (first run or panel).
    pub fn record_import(&mut self, file_name: Option<String>, s: &LandingSummary, now: u64) {
        // A parse-only first import must not arm the next sign-in connection.
        if !s.connect_ready {
            return;
        }
        self.meta.landing_file = file_name;
        self.meta.landing_protocol = Some(s.protocol.clone());
        self.meta.landing_imported_at = Some(now);
        // P0-3: the import reply says whether this file carries a
        // check address, so the check greys out immediately. `None`
        // (a service predating the field) falls back to learning it
        // from the first check that runs.
        self.meta.check_url_present = s.check_url_present;
    }

    /// 「更新订阅」 in the accel panel. An empty box updates from the stored
    /// link; otherwise the link must be https. Returns the call argument.
    pub(crate) fn begin_share(&mut self) -> bool {
        if self.view != View::AccelPanel || !self.panel_idle() {
            return false;
        }
        self.panel_problem = None;
        self.panel_busy = Some(PanelBusy::Subscribe);
        true
    }
    pub fn panel_subscribe(&mut self, input: &str) -> Option<Option<SecretUrl>> {
        if self.view != View::AccelPanel || !self.panel_idle() {
            return None;
        }
        let input = input.trim();
        let url = if input.is_empty() {
            if !self.meta.has_subscription() {
                self.panel_problem = Some(PanelProblem::BadUrl);
                return None;
            }
            None
        } else if is_https_url(input) {
            Some(SecretUrl(input.to_string()))
        } else {
            self.panel_problem = Some(PanelProblem::BadUrl);
            return None;
        };
        self.panel_problem = None;
        self.panel_busy = Some(PanelBusy::Subscribe);
        Some(url)
    }

    /// Caller must have just acquired Subscribe via `panel_subscribe`.
    /// A local enqueue rejection is not a subscription reply or metadata update.
    #[cfg(any(windows, test))]
    pub(crate) fn panel_subscription_not_queued(&mut self, ticket: u64) {
        if self.accepts_ticket(ticket)
            && self.view == View::AccelPanel
            && self.panel_busy == Some(PanelBusy::Subscribe)
            && self.pending.is_none()
        {
            self.panel_busy = None;
            self.panel_problem = Some(PanelProblem::Service(Failure::Unconfirmed));
        }
    }

    /// Records a subscription update result (first run, panel or tray
    /// reply). On success the app reads the front list again.
    pub fn record_subscription(&mut self, result: &Result<(usize, usize), Failure>, now: u64) {
        match result {
            Ok((usable, _)) => {
                self.meta.sub_updated_at = Some(now);
                self.meta.sub_usable = Some(*usable);
                self.meta.sub_failed = false;
            }
            Err(_) => self.meta.sub_failed = true,
        }
    }

    /// Reply to the panel's `update_subscription`. True when the front
    /// list should be read next.
    pub fn panel_subscribed(&mut self, result: Result<(usize, usize), Failure>, now: u64) -> bool {
        self.record_subscription(&result, now);
        if self.panel_busy == Some(PanelBusy::Subscribe) {
            self.panel_busy = None;
            self.panel_problem = result.as_ref().err().copied().map(PanelProblem::Service);
        }
        result.is_ok()
    }

    /// `list_fronts` was sent.
    pub fn start_list(&mut self) {
        self.list_failure = None;
        if self.panel_busy.is_none() {
            self.panel_busy = Some(PanelBusy::List);
        }
    }

    /// Reply to `list_fronts`. Returns `Some(new)` when the chosen front had
    /// to change (it is not in the new list): the app then tells the worker.
    /// Applies a `list_fronts` reply. Returns the front the worker
    /// must use, when the reply settles it: the saved choice, once
    /// validated against this list; `Some(None)` when the saved choice
    /// is gone from the list (back to direct); `None` when the reply
    /// settles nothing (no saved choice, or the read failed).
    pub fn apply_fronts(&mut self, result: Result<FrontsView, Failure>) -> Option<Option<String>> {
        if self.panel_busy == Some(PanelBusy::List) {
            self.panel_busy = None;
        }
        // Any reply settles the startup window: after this, a connect
        // no longer races the initial validation read.
        self.fronts_settled = true;
        match result {
            Ok(list) => {
                self.list_failure = None;
                self.meta.sub_usable = Some(list.fronts.len() + list.unlisted);
                let keep = self
                    .meta
                    .front_ref
                    .as_ref()
                    .is_some_and(|id| list.fronts.iter().any(|f| &f.id == id));
                // P1-42: a saved choice missing from a capped list may
                // be among the unlisted usable fronts; that is not
                // proof it is gone, so keep it and tell the worker.
                let maybe_unlisted = list.unlisted > 0;
                self.fronts = Some(list);
                if self.meta.front_ref.is_some() && !keep && !maybe_unlisted {
                    // A changed subscription must not silently become a direct
                    // connection on the next sign-in, even across UI restarts.
                    self.meta.auto_connect_off = true;
                    self.meta.front_ref = None;
                    return Some(None);
                }
                // The saved choice survived validation against this
                // list: tell the worker, which starts with no front.
                self.meta.front_ref.clone().map(Some)
            }
            // Failed also includes an unreadable store, not proof of no copy.
            // Only a successful list may invalidate the remembered selection.
            Err(f) => {
                self.list_failure = Some(f);
                if self.view == View::AccelPanel {
                    self.panel_problem = Some(PanelProblem::Service(f));
                }
                None
            }
        }
    }

    /// The listed fronts, when known.
    pub fn fronts(&self) -> Option<&FrontsView> {
        self.fronts.as_ref()
    }

    /// The radio choice: `None` = 「不使用加速（直连 VPS）」. Returns true when
    /// it changed (the app persists it and tells the worker).
    pub fn select_front(&mut self, id: Option<String>) -> bool {
        if self.pending.is_some() || self.panel_busy.is_some() {
            return false;
        }
        let valid = match &id {
            None => true,
            Some(id) => self
                .fronts
                .as_ref()
                .is_some_and(|l| l.fronts.iter().any(|f| &f.id == id)),
        };
        if !valid || self.meta.front_ref == id {
            return false;
        }
        self.meta.front_ref = id;
        true
    }

    /// Name of the chosen front, when it is in the current list.
    pub fn chosen_front_name(&self) -> Option<&str> {
        let id = self.meta.front_ref.as_ref()?;
        self.fronts
            .as_ref()?
            .fronts
            .iter()
            .find(|f| &f.id == id)
            .map(|f| f.name.as_str())
    }

    /// The exit card (when the service answered): protected shows the last
    /// check (or 「未检测」), blocked 「未确认」 (an old result is not shown
    /// as current), unprotected 「未检测」.
    pub fn exit_card(&self) -> Option<ExitCard> {
        let resident = self.resident()?;
        Some(match resident {
            Resident::Protected => match self.check {
                Some(c) => ExitCard {
                    result: c.key(),
                    country: self.country,
                },
                None => ExitCard {
                    result: if self.check_url_absent() {
                        Key::CheckNoUrl
                    } else {
                        Key::CardUnchecked
                    },
                    country: None,
                },
            },
            Resident::Blocked(_) => ExitCard {
                result: Key::CardUnconfirmed,
                country: None,
            },
            Resident::Unprotected | Resident::Connecting => ExitCard {
                result: Key::CardUnchecked,
                country: None,
            },
        })
    }

    /// Note in the blocked window after a failed subscription update.
    pub fn sub_failure_note(&self) -> Option<Key> {
        (matches!(self.resident(), Some(Resident::Blocked(_))) && self.meta.sub_failed)
            .then_some(Key::SubFailedNote)
    }

    /// Records that a command was sent (buttons are disabled until its
    /// outcome arrives).
    pub fn start(&mut self, cmd: Command) {
        let _ = self.start_ticketed(cmd);
    }
    pub fn start_ticketed(&mut self, cmd: Command) -> Option<u64> {
        let Some(next) = self
            .ticket
            .checked_add(1)
            .filter(|_| !self.ticket_exhausted)
        else {
            self.ticket_exhausted = true;
            self.clear_evidence();
            self.last_failure = Some(Failure::Unconfirmed);
            return None;
        };
        self.ticket = next;
        self.cleanup_confirmation = None;
        self.diagnostic = None;
        self.diagnostic_ticket = None;
        if self.panel_busy.take().is_some() {
            self.pending_file = None;
            self.panel_problem = Some(PanelProblem::Service(Failure::Unconfirmed));
        }
        self.pending = Some(cmd);
        self.pending_stale = false;
        if cmd == Command::Check {
            self.auto_check_armed = false;
        }
        if matches!(
            cmd,
            Command::Connect | Command::Retry | Command::Disconnect | Command::Unlock
        ) {
            self.clear_evidence();
        }
        if !matches!(cmd, Command::Check | Command::OpenLogDir)
            || !matches!(
                self.last_failure,
                Some(Failure::Unknown | Failure::Unconfirmed)
            )
        {
            self.last_failure = None;
        }
        Some(self.ticket)
    }
    pub fn start_with_first_run(
        &mut self,
        cmd: Command,
        first_run: Option<&mut crate::first_run::FirstRun>,
    ) -> Option<u64> {
        let ticket = self.start_ticketed(cmd)?;
        if let Some(first_run) = first_run {
            first_run.abandon_data_work();
        }
        Some(ticket)
    }

    /// Only the matching command rejected by the local job channel is settled.
    /// This is not a service outcome or proof about any earlier request.
    #[cfg(any(windows, test))]
    pub(crate) fn command_not_queued(&mut self, ticket: u64, cmd: Command) {
        if self.accepts_ticket(ticket) && self.pending == Some(cmd) {
            self.pending = None;
            self.pending_stale = false;
            self.last_failure = Some(Failure::Unconfirmed);
        }
    }

    /// Command in flight.
    /// True when the in-flight command has waited past the budget and
    /// the main button may offer to stop waiting for it.
    pub fn pending_stale(&self) -> bool {
        self.pending_stale && self.pending.is_some()
    }

    /// Marks the in-flight command stale (called by the app after its
    /// wait budget expires). No-op when nothing is in flight.
    pub fn mark_pending_stale(&mut self) {
        if self.pending.is_some() {
            self.pending_stale = true;
        }
    }

    /// Stops waiting for the in-flight command: clears the pending
    /// marker without bumping the ticket, so a late outcome is still
    /// accepted and applied. The command itself is not cancelled.
    pub fn abandon_wait(&mut self) {
        self.pending = None;
        self.pending_stale = false;
    }

    pub fn pending(&self) -> Option<Command> {
        self.pending
    }

    /// Last failure (fixed text plus code).
    /// The last `list_fronts` failure, if the last read failed.
    pub fn list_failure(&self) -> Option<Failure> {
        self.list_failure
    }

    pub fn last_failure(&self) -> Option<Failure> {
        self.last_failure.or(self.link_failure)
    }

    /// Poll contention is already explained in the heading. Never hide an
    /// independent command failure, even when that command also returned Busy.
    pub fn dashboard_failure(&self) -> Option<Failure> {
        use nextfo_service::diagnostic_client::DiagnosticRead;
        use nextfo_service::diagnostics as d;
        if matches!(
            self.last_failure,
            None | Some(Failure::Rejected(ErrorCode::Failed))
        ) && self.link_failure.is_none()
            && self.list_failure.is_none()
            && self.resident() == Some(Resident::Blocked(BlockKind::LinkFailed))
            && self.diagnostic_current()
            && matches!(self.diagnostic(), Some(DiagnosticRead::Detailed(r))
            if r.stamp.is_some() && r.freshness == d::Freshness::Current
            && r.guard == d::GuardObservation::Blocking
            && r.session == d::DiagnosticSession::Idle && !r.cleanup_pending
            && r.last_failure == Some(d::DiagnosticFailure {
                stage: d::FailureStage::Tun, kind: d::FailureKind::Failed
            }))
        {
            return Some(Failure::Connect(ConnectIssue::TunPath));
        }
        self.last_failure
            .or(self.link_failure.filter(|e| *e != Failure::Busy))
            .or(self.list_failure)
    }

    /// Check line (protected only).
    /// True when a past check learned this exit has no check address,
    /// so the Check action is greyed out until a new import.
    pub fn check_url_absent(&self) -> bool {
        self.meta.check_url_present == Some(false)
    }

    /// The full check report behind `check_line`, if any.
    pub fn check_report(&self) -> Option<&CheckReport> {
        self.check_report.as_ref()
    }

    pub fn check_line(&self) -> Option<CheckLine> {
        match self.resident() {
            Some(Resident::Protected) => self.check,
            _ => None,
        }
    }

    /// The shape shown in the window header and the tray: the state's
    /// shape, the triangle while the overlay is open, and the hollow circle
    /// while the service is not reachable.
    pub fn tray_shape(&self) -> Shape {
        if self.overlay.is_some() || self.cleanup_confirmation.is_some() {
            return Shape::WarningTriangle;
        }
        self.resident()
            .map(Resident::shape)
            .unwrap_or(Shape::HollowCircle)
    }

    /// Tray tooltip / state word.
    pub fn state_word(&self) -> Key {
        match self.resident() {
            Some(r) => r.word(),
            None if self.link_failure == Some(Failure::Busy) => Key::ServiceBusy,
            None => Key::ServiceUnreachable,
        }
    }

    /// The single line under the state word, or `None` when the banner is
    /// shown instead.
    pub fn state_line(&self) -> Option<Key> {
        match self.resident() {
            Some(r) => r.line(),
            None if self.link_failure == Some(Failure::Busy) => Some(Key::ServiceBusyLine),
            None => Some(Key::ServiceUnreachableLine),
        }
    }

    /// Blocked-reason banner.
    pub fn banner(&self) -> Option<Banner> {
        match self.resident() {
            Some(Resident::Blocked(k)) => Some(k.banner()),
            _ => None,
        }
    }

    /// The one main button.
    pub fn main_button(&self) -> MainButton {
        if self.pending_stale() {
            return MainButton {
                label: Key::BtnStopWaiting,
                style: ButtonStyle::Outline,
                hint: Some(Key::StalePendingHint),
                action: MainAction::AbandonWait,
            };
        }
        if matches!(
            self.last_failure,
            Some(Failure::Unknown | Failure::Unconfirmed)
        ) {
            return MainButton {
                label: Key::BtnRefresh,
                style: ButtonStyle::Outline,
                hint: self.cleanup_may_be_pending.then_some(Key::DiagPendingHint),
                action: MainAction::Refresh,
            };
        }
        match self.resident() {
            None => MainButton {
                label: Key::BtnRefresh,
                style: ButtonStyle::Outline,
                hint: None,
                action: MainAction::Refresh,
            },
            Some(Resident::Unprotected) => MainButton {
                label: Key::BtnEnableConnect,
                style: ButtonStyle::Solid(palette::TEAL),
                hint: self.cleanup_may_be_pending.then_some(Key::DiagPendingHint),
                action: MainAction::Send(Command::Connect),
            },
            Some(Resident::Connecting) | Some(Resident::Protected) => MainButton {
                label: Key::BtnDisconnect,
                style: ButtonStyle::Outline,
                hint: Some(Key::HintDisconnect),
                action: MainAction::Send(Command::Disconnect),
            },
            Some(Resident::Blocked(kind)) => {
                let (label, cmd) = match kind {
                    BlockKind::LinkFailed | BlockKind::GuardUnreadable => {
                        (Key::BtnRetry, Command::Retry)
                    }
                    BlockKind::UserDisconnected => (Key::BtnReconnect, Command::Retry),
                    // A cold service has no earlier parameters for Retry.
                    // This explicit click uses the UI's imported landing and selection.
                    BlockKind::FoundAtStartup => (Key::BtnReconnect, Command::Connect),
                };
                MainButton {
                    label,
                    style: ButtonStyle::Solid(palette::OCHRE_RED),
                    hint: Some(Key::HintBlocked),
                    action: MainAction::Send(cmd),
                }
            }
        }
    }

    /// Whether the main button can be clicked now. The stop-waiting
    /// button is the one case where a click is allowed while a command
    /// is in flight.
    /// A saved front choice exists but the initial `list_fronts` reply
    /// has not settled it yet: connecting now would silently go direct
    /// because the worker starts with no front (P1-42).
    pub fn front_choice_unsettled(&self) -> bool {
        self.meta.front_ref.is_some() && !self.fronts_settled
    }

    pub fn main_enabled(&self) -> bool {
        (self.pending.is_none() || self.pending_stale())
            && self.overlay.is_none()
            && self.cleanup_confirmation.is_none()
            && !(self.cleanup_may_be_pending
                && self.main_button().action == MainAction::Send(Command::Connect))
            && !(self.front_choice_unsettled()
                && self.main_button().action == MainAction::Send(Command::Connect))
    }

    /// The last row.
    pub fn secondary(&self) -> [Secondary; 6] {
        let resident = self.resident();
        let idle = self.pending.is_none();
        let reachable = resident.is_some();
        [
            // Panel navigation is local: it stays available while a
            // long command occupies the worker (P1-39); submissions
            // inside the panels remain gated on pending.
            Secondary {
                label: Key::ActImportExit,
                enabled: reachable,
                danger: false,
                action: SecondaryAction::ExitFilePanel,
            },
            Secondary {
                label: Key::ActAccel,
                enabled: reachable,
                danger: false,
                action: SecondaryAction::AccelPanel,
            },
            Secondary {
                label: Key::ActCheck,
                enabled: idle && resident == Some(Resident::Protected) && !self.check_url_absent(),
                danger: false,
                action: SecondaryAction::Send(Command::Check),
            },
            Secondary {
                label: Key::ActLogDir,
                enabled: idle && reachable,
                danger: false,
                action: SecondaryAction::Send(Command::OpenLogDir),
            },
            Secondary {
                label: Key::ActUnlock,
                enabled: self.unlock_available(),
                danger: true,
                action: SecondaryAction::OpenUnlock,
            },
            Secondary {
                label: Key::ActDiagnostics,
                enabled: self.overlay.is_none() && self.panel_busy.is_none(),
                danger: false,
                action: SecondaryAction::Diagnostics,
            },
        ]
    }

    /// Emergency unlock is offered only when something can be unlocked.
    pub fn unlock_available(&self) -> bool {
        self.pending.is_none()
            && self.cleanup_confirmation.is_none()
            && (matches!(
                self.resident(),
                Some(Resident::Connecting | Resident::Protected | Resident::Blocked(_))
            ) || matches!(
                self.link_failure,
                Some(Failure::Busy | Failure::Unreachable)
            ) || (self.link_failure.is_some() && self.may_need_unlock))
    }

    /// Opens the overlay (no-op when unlock is not available).
    pub fn open_unlock(&mut self) {
        if self.unlock_available() && self.overlay.is_none() {
            self.overlay = Some(UnlockOverlay::new());
        }
    }

    /// The overlay, when open.
    pub fn overlay(&self) -> Option<&UnlockOverlay> {
        self.overlay.as_ref()
    }

    /// The overlay, when open.
    pub fn overlay_mut(&mut self) -> Option<&mut UnlockOverlay> {
        self.overlay.as_mut()
    }

    /// Dismiss only when no command is pending; this never cancels a child.
    pub fn cancel_unlock(&mut self) {
        if self.pending.is_none() {
            self.overlay = None;
        }
    }

    pub fn unlock_waiting(&self) -> bool {
        self.pending.is_some()
    }

    pub fn unlock_cancel_key(&self) -> Key {
        if matches!(
            self.last_failure,
            Some(Failure::Unknown | Failure::Unconfirmed)
        ) {
            Key::UnlockClose
        } else {
            Key::UnlockCancel
        }
    }

    /// 「解除保护」: returns the unlock command only when the overlay is open
    /// and the checkbox is ticked.
    pub fn confirm_unlock(&mut self) -> Option<Command> {
        (!self.unlock_waiting() && self.overlay.as_ref().is_some_and(|o| o.confirm_enabled()))
            .then_some(Command::Unlock)
    }

    /// Footer of the protected window.
    pub fn footer(&self) -> Option<Key> {
        (self.resident() == Some(Resident::Protected)).then_some(Key::FooterProtected)
    }

    /// The tray menu, top to bottom (spec §4: 断开｜打开主窗｜更新加速订阅｜
    /// 检查｜—｜紧急解除…｜—｜退出, with the small lines).
    pub fn tray_entries(&self) -> Vec<TrayEntry> {
        let resident = self.resident();
        let idle = self.pending.is_none();
        let mut out = Vec::new();
        let primary = if self.pending_stale() {
            // P1-39: the tray offers the same stop-waiting escape as
            // the main window instead of a disabled primary item.
            Some((Key::BtnStopWaiting, None))
        } else {
            match resident {
                None => Some((Key::BtnRefresh, None)),
                Some(Resident::Unprotected) => Some((Key::BtnEnableConnect, None)),
                Some(Resident::Connecting | Resident::Protected) => {
                    Some((Key::BtnDisconnect, Some(Key::TraySubDisconnect)))
                }
                Some(Resident::Blocked(_)) => Some((self.main_button().label, None)),
            }
        };
        if let Some((label, sub)) = primary {
            out.push(TrayEntry::Item {
                id: TrayId::Primary,
                label,
                enabled: (idle || self.pending_stale())
                    && self.main_enabled()
                    && !(resident == Some(Resident::Unprotected) && self.cleanup_may_be_pending),
            });
            if let Some(sub) = sub {
                out.push(TrayEntry::Subtitle(sub));
            }
        }
        out.push(TrayEntry::Item {
            id: TrayId::Open,
            label: Key::TrayOpen,
            enabled: true,
        });
        out.push(TrayEntry::Item {
            id: TrayId::UpdateSubscription,
            label: Key::TrayUpdateSub,
            enabled: idle && resident.is_some(),
        });
        out.push(TrayEntry::Item {
            id: TrayId::Check,
            label: Key::ActCheck,
            enabled: idle && resident == Some(Resident::Protected) && !self.check_url_absent(),
        });
        out.push(TrayEntry::Subtitle(Key::TraySubCheck));
        if self.unlock_available() {
            out.push(TrayEntry::Separator);
            out.push(TrayEntry::Item {
                id: TrayId::Unlock,
                label: Key::TrayUnlock,
                enabled: true,
            });
        }
        out.push(TrayEntry::Separator);
        out.push(TrayEntry::Item {
            id: TrayId::Exit,
            label: Key::TrayExit,
            enabled: true,
        });
        out.push(TrayEntry::Subtitle(Key::TraySubExit));
        out
    }

    /// Maps a tray click to an effect. Disabled or hidden items do nothing.
    pub fn on_tray(&mut self, id: TrayId) -> TrayEffect {
        let enabled = self
            .tray_entries()
            .iter()
            .any(|e| matches!(e, TrayEntry::Item { id: i, enabled: true, .. } if *i == id));
        if !enabled {
            return TrayEffect::None;
        }
        match id {
            TrayId::Primary => match self.main_button().action {
                MainAction::Send(c) => TrayEffect::Send(c),
                MainAction::Refresh => TrayEffect::Refresh,
                MainAction::AbandonWait => TrayEffect::AbandonWait,
            },
            TrayId::Open => TrayEffect::ShowWindow,
            TrayId::UpdateSubscription => TrayEffect::Send(Command::UpdateSubscription),
            TrayId::Check => TrayEffect::Send(Command::Check),
            TrayId::Unlock => {
                self.open_unlock();
                TrayEffect::ShowUnlock
            }
            TrayId::Exit => TrayEffect::ExitUi,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    include!("cleanup_model_tests.rs");
    include!("model_diagnostic_tests.rs");
    include!("model_subscription_tests.rs");
    include!("model_unlock_tests.rs");
    use nextfo_service::protocol::SessionState;

    #[test]
    fn exit_change_is_refused_while_a_session_runs() {
        // U-14: switch and delete share this gate.
        assert!(exit_change_allowed(true, Some(Resident::Unprotected)));
        assert!(exit_change_allowed(
            true,
            Some(Resident::Blocked(BlockKind::UserDisconnected))
        ));
        assert!(!exit_change_allowed(true, Some(Resident::Protected)));
        assert!(!exit_change_allowed(true, Some(Resident::Connecting)));
        assert!(!exit_change_allowed(true, None));
        assert!(!exit_change_allowed(false, Some(Resident::Unprotected)));
    }

    #[test]
    fn exit_delete_confirm_expires() {
        // U-15: armed confirmation dies after the window.
        let armed = Instant::now();
        assert!(exit_delete_confirm_live(armed, armed));
        assert!(exit_delete_confirm_live(
            armed,
            armed + EXIT_DELETE_CONFIRM_WINDOW - Duration::from_millis(1)
        ));
        assert!(!exit_delete_confirm_live(
            armed,
            armed + EXIT_DELETE_CONFIRM_WINDOW
        ));
        assert!(!exit_delete_confirm_live(
            armed,
            armed + Duration::from_secs(3600)
        ));
    }

    #[test]
    fn failed_link_import_restores_the_input() {
        // U-16: failure puts the sent link back; success drops it; fresh
        // typing during the wait is not overwritten.
        let mut link = String::new();
        let mut sent = Some("https://example.invalid/sub?token=x".to_string());
        settle_sent_link(&mut link, &mut sent, false);
        assert_eq!(link, "https://example.invalid/sub?token=x");
        assert_eq!(sent, None);

        let mut link = String::new();
        let mut sent = Some("https://example.invalid/sub?token=x".to_string());
        settle_sent_link(&mut link, &mut sent, true);
        assert!(link.is_empty());
        assert_eq!(sent, None);

        let mut link = "https://example.invalid/other".to_string();
        let mut sent = Some("https://example.invalid/sub?token=x".to_string());
        settle_sent_link(&mut link, &mut sent, false);
        assert_eq!(link, "https://example.invalid/other");
        assert_eq!(sent, None);
    }

    pub(crate) fn report(egress: EgressCheck, country: Option<CountryCode>) -> CheckReport {
        CheckReport {
            service: ServiceCheck::Ok,
            guard: GuardCheck::Blocking,
            session: SessionState::Connected,
            first_hop: FirstHopCheck::Pinned,
            egress,
            egress_country: country,
        }
    }

    pub(crate) fn stamp(seed: u8, generation: u64) -> nextfo_service::diagnostics::SnapshotStamp {
        nextfo_service::diagnostics::SnapshotStamp {
            instance: nextfo_service::diagnostics::InstanceId::from_bytes([seed; 16]),
            generation,
        }
    }
    pub(crate) fn diagnostic(
        seed: u8,
        generation: u64,
    ) -> nextfo_service::diagnostic_client::DiagnosticRead {
        use nextfo_service::diagnostics as d;
        nextfo_service::diagnostic_client::DiagnosticRead::Detailed(d::DiagnosticReport {
            service: nextfo_service::protocol::ServiceCheck::Ok,
            stamp: Some(stamp(seed, generation)),
            freshness: d::Freshness::Current,
            guard: d::GuardObservation::Blocking,
            session: d::DiagnosticSession::Active,
            cleanup_pending: false,
            process: d::ProcessObservation::Running,
            tun: d::TunEvidence::RecordedReady,
            dns: d::DnsEvidence::RecordedApplied,
            last_failure: None,
        })
    }
    pub(crate) fn status(ui: UiState, revision: u64) -> StatusReport {
        StatusReport {
            check_url_present: None,
            session: match ui {
                UiState::Protected => SessionState::Connected,
                _ => SessionState::Idle,
            },
            guard: None,
            guard_error: None,
            audit_degraded: false,
            ui,
            revision,
        }
    }

    #[test]
    fn current_blocked_tun_failure_explains_generic_rejection_only() {
        use nextfo_service::diagnostics as d;
        let mut vm = vm_in(blocked(BlockReason::ConnectFailed));
        let generic = Failure::Rejected(ErrorCode::Failed);
        vm.last_failure = Some(generic);
        let mut read = diagnostic(1, 2);
        let nextfo_service::diagnostic_client::DiagnosticRead::Detailed(r) = &mut read else {
            unreachable!()
        };
        r.session = d::DiagnosticSession::Idle;
        r.last_failure = Some(d::DiagnosticFailure {
            stage: d::FailureStage::Tun,
            kind: d::FailureKind::Failed,
        });
        r.freshness = d::Freshness::Stale;
        vm.apply_diagnostic(vm.ticket(), read);
        assert_eq!(vm.dashboard_failure(), Some(generic));
        let Some(nextfo_service::diagnostic_client::DiagnosticRead::Detailed(r)) =
            vm.diagnostic.as_mut()
        else {
            unreachable!()
        };
        r.freshness = d::Freshness::Current;
        r.cleanup_pending = true;
        assert_eq!(vm.dashboard_failure(), Some(generic));
        let Some(nextfo_service::diagnostic_client::DiagnosticRead::Detailed(r)) =
            vm.diagnostic.as_mut()
        else {
            unreachable!()
        };
        r.cleanup_pending = false;
        assert_eq!(vm.dashboard_failure().unwrap().code(), Some("C20"));
        vm.last_failure = Some(Failure::Unknown);
        assert_eq!(vm.dashboard_failure(), Some(Failure::Unknown));
        vm.last_failure = Some(generic);
        vm.diagnostic_ticket = None;
        assert_eq!(vm.dashboard_failure(), Some(generic));
    }

    fn vm_in(ui: UiState) -> ViewModel {
        let mut vm = ViewModel::new();
        vm.apply_status(Some(status(ui, 1)));
        vm.apply_diagnostic(vm.ticket(), diagnostic(1, 1));
        vm
    }

    fn blocked(reason: BlockReason) -> UiState {
        UiState::Blocked { reason }
    }

    #[test]
    fn four_states_map_to_four_shapes_and_colors() {
        let all = [
            Resident::Unprotected,
            Resident::Connecting,
            Resident::Protected,
            Resident::Blocked(BlockKind::LinkFailed),
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[i + 1..] {
                assert_ne!(a.shape(), b.shape(), "{a:?} / {b:?}");
                assert_ne!(a.color(), b.color(), "{a:?} / {b:?}");
                assert_ne!(a.word(), b.word());
            }
        }
        assert_eq!(Resident::Unprotected.shape(), Shape::HollowCircle);
        assert_eq!(Resident::Connecting.shape(), Shape::NotchedRing);
        assert_eq!(Resident::Protected.shape(), Shape::SolidShield);
        assert_eq!(
            Resident::Blocked(BlockKind::UserDisconnected).shape(),
            Shape::OctagonBar
        );
        // The triangle is not a resident state.
        assert!(all.iter().all(|r| r.shape() != Shape::WarningTriangle));
    }

    #[test]
    fn status_v2_ui_states_drive_the_view() {
        assert_eq!(
            vm_in(UiState::Unprotected).resident(),
            Some(Resident::Unprotected)
        );
        assert_eq!(
            vm_in(UiState::Connecting).resident(),
            Some(Resident::Connecting)
        );
        assert_eq!(
            vm_in(UiState::Protected).resident(),
            Some(Resident::Protected)
        );
        for (reason, kind) in [
            (BlockReason::ConnectFailed, BlockKind::LinkFailed),
            (
                BlockReason::KeptAfterDisconnect,
                BlockKind::UserDisconnected,
            ),
            (BlockReason::FoundAtStartup, BlockKind::FoundAtStartup),
            (BlockReason::GuardUnreadable, BlockKind::GuardUnreadable),
        ] {
            assert_eq!(
                vm_in(blocked(reason)).resident(),
                Some(Resident::Blocked(kind))
            );
        }
    }

    #[test]
    fn startup_reconnect_uses_connect_without_changing_other_blocked_actions() {
        for (reason, label, command) in [
            (
                BlockReason::FoundAtStartup,
                Key::BtnReconnect,
                Command::Connect,
            ),
            (
                BlockReason::KeptAfterDisconnect,
                Key::BtnReconnect,
                Command::Retry,
            ),
            (BlockReason::ConnectFailed, Key::BtnRetry, Command::Retry),
            (BlockReason::GuardUnreadable, Key::BtnRetry, Command::Retry),
        ] {
            let mut vm = vm_in(blocked(reason));
            let button = vm.main_button();
            assert_eq!(button.label, label);
            assert_eq!(button.style, ButtonStyle::Solid(palette::OCHRE_RED));
            assert_eq!(button.action, MainAction::Send(command));
            assert!(vm.main_enabled());
            assert_eq!(vm.on_tray(TrayId::Primary), TrayEffect::Send(command));
            vm.start(command);
            assert!(!vm.main_enabled());
            assert_eq!(vm.on_tray(TrayId::Primary), TrayEffect::None);
        }
    }

    #[test]
    fn startup_reconnect_respects_the_existing_connect_cleanup_gate() {
        let mut vm = vm_in(blocked(BlockReason::FoundAtStartup));
        vm.apply_diagnostic(vm.ticket(), pending_diagnostic(true));
        assert!(vm.cleanup_may_be_pending());
        assert_eq!(vm.main_button().action, MainAction::Send(Command::Connect));
        assert!(!vm.main_enabled());
        assert_eq!(vm.on_tray(TrayId::Primary), TrayEffect::None);
    }

    #[test]
    fn main_button_per_state_follows_the_spec() {
        let b = vm_in(UiState::Unprotected).main_button();
        assert_eq!(b.label, Key::BtnEnableConnect);
        assert_eq!(b.style, ButtonStyle::Solid(palette::TEAL));
        assert_eq!(b.action, MainAction::Send(Command::Connect));

        for ui in [UiState::Connecting, UiState::Protected] {
            let b = vm_in(ui).main_button();
            assert_eq!(b.label, Key::BtnDisconnect);
            assert_eq!(b.style, ButtonStyle::Outline, "断开 is never solid");
            assert_eq!(b.hint, Some(Key::HintDisconnect));
            assert_eq!(b.action, MainAction::Send(Command::Disconnect));
        }

        let fail = vm_in(blocked(BlockReason::ConnectFailed)).main_button();
        assert_eq!(fail.label, Key::BtnRetry);
        assert_eq!(fail.style, ButtonStyle::Solid(palette::OCHRE_RED));
        let user = vm_in(blocked(BlockReason::KeptAfterDisconnect)).main_button();
        assert_eq!(user.label, Key::BtnReconnect);
        assert_eq!(user.style, fail.style, "same shape, only the text differs");
        assert_eq!(user.hint, Some(Key::HintBlocked));
    }

    #[test]
    fn blocked_banner_is_same_hue_deeper_for_link_failure() {
        let fail = vm_in(blocked(BlockReason::ConnectFailed)).banner().unwrap();
        let user = vm_in(blocked(BlockReason::KeptAfterDisconnect))
            .banner()
            .unwrap();
        assert_eq!(fail.reason, Key::ReasonConnectFailed);
        assert_eq!(user.reason, Key::ReasonUserDisconnected);
        assert_eq!(fail.suffix, Key::ReasonSuffix);
        assert_eq!(user.suffix, Key::ReasonSuffix);
        assert_eq!(fail.shade, BannerShade::Deep);
        assert_eq!(user.shade, BannerShade::Light);
        let (hf, lf) = hue_lightness(fail.fill());
        let (hu, lu) = hue_lightness(user.fill());
        let (hs, _) = hue_lightness(palette::OCHRE_RED);
        let (ha, _) = hue_lightness(palette::AMBER);
        assert!((hf - hs).abs() < 6.0 && (hu - hs).abs() < 6.0, "same hue");
        assert!(lf < lu, "link failure is darker");
        assert!((ha - hs).abs() > 20.0, "banner hue is away from the amber");
        // No banner outside the blocked state; blocked has no plain line.
        assert!(vm_in(UiState::Protected).banner().is_none());
        assert!(vm_in(blocked(BlockReason::ConnectFailed))
            .state_line()
            .is_none());
    }

    fn hue_lightness(c: Rgb) -> (f32, f32) {
        let (r, g, b) = (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) / 2.0;
        let d = max - min;
        let h = if d == 0.0 {
            0.0
        } else if max == r {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        (h, l)
    }

    #[test]
    fn unlock_overlay_needs_the_checkbox_and_focuses_cancel() {
        let mut vm = vm_in(blocked(BlockReason::KeptAfterDisconnect));
        assert!(vm.confirm_unlock().is_none(), "no overlay yet");
        vm.open_unlock();
        assert_eq!(vm.tray_shape(), Shape::WarningTriangle);
        assert!(!vm.main_enabled());
        let o = vm.overlay_mut().unwrap();
        assert_eq!(o.default_focus(), OverlayButton::Cancel);
        assert!(o.take_initial_focus());
        assert!(!o.take_initial_focus(), "focus is moved once");
        assert!(!o.confirm_enabled());
        assert_eq!(o.hint(), Some(Key::UnlockNeedAck));
        assert!(vm.confirm_unlock().is_none(), "disabled before ticking");
        *vm.overlay_mut().unwrap().acknowledged_mut() = true;
        assert!(vm.overlay().unwrap().confirm_enabled());
        assert!(vm.overlay().unwrap().hint().is_none());
        assert_eq!(
            vm.overlay().unwrap().default_focus(),
            OverlayButton::Cancel,
            "ticking does not move the default"
        );
        assert_eq!(vm.confirm_unlock(), Some(Command::Unlock));
        vm.start(Command::Unlock);
        vm.apply_outcome(Outcome::Done(Command::Unlock), 0);
        assert!(vm.overlay().is_none());

        // Cancel keeps the block and closes the overlay.
        vm.open_unlock();
        vm.cancel_unlock();
        assert!(vm.overlay().is_none());
        assert_eq!(vm.tray_shape(), Shape::OctagonBar);
    }

    #[test]
    fn unlock_entry_is_off_when_unprotected() {
        let mut vm = vm_in(UiState::Unprotected);
        assert!(!vm.unlock_available());
        assert!(!vm.secondary()[4].enabled);
        vm.open_unlock();
        assert!(vm.overlay().is_none());
        assert!(!vm.tray_entries().iter().any(|e| matches!(
            e,
            TrayEntry::Item {
                id: TrayId::Unlock,
                ..
            }
        )));
        // A status change to unprotected closes an open overlay.
        let mut vm = vm_in(UiState::Protected);
        vm.open_unlock();
        vm.apply_status(Some(status(UiState::Unprotected, 2)));
        assert!(vm.overlay().is_none());
    }

    #[test]
    fn tray_menu_matches_the_spec_per_state() {
        let labels = |vm: &ViewModel| -> Vec<Key> {
            vm.tray_entries()
                .iter()
                .filter_map(|e| match e {
                    TrayEntry::Item { label, .. } => Some(*label),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            labels(&vm_in(UiState::Protected)),
            vec![
                Key::BtnDisconnect,
                Key::TrayOpen,
                Key::TrayUpdateSub,
                Key::ActCheck,
                Key::TrayUnlock,
                Key::TrayExit
            ]
        );
        let blocked_fail = vm_in(blocked(BlockReason::ConnectFailed));
        assert_eq!(labels(&blocked_fail)[0], Key::BtnRetry);
        let blocked_user = vm_in(blocked(BlockReason::KeptAfterDisconnect));
        assert_eq!(labels(&blocked_user)[0], Key::BtnReconnect);
        let check_enabled = |vm: &ViewModel| {
            vm.tray_entries().iter().any(|e| {
                matches!(
                    e,
                    TrayEntry::Item {
                        id: TrayId::Check,
                        enabled: true,
                        ..
                    }
                )
            })
        };
        assert!(check_enabled(&vm_in(UiState::Protected)));
        assert!(!check_enabled(&blocked_fail), "检查 greyed when blocked");
        let unprot = vm_in(UiState::Unprotected);
        assert_eq!(labels(&unprot)[0], Key::BtnEnableConnect);
        assert!(!labels(&unprot).contains(&Key::TrayUnlock));

        // Subtitles: disconnect, check and exit carry a small line.
        let entries = vm_in(UiState::Protected).tray_entries();
        let sub_after = |id: TrayId| -> Option<Key> {
            let i = entries
                .iter()
                .position(|e| matches!(e, TrayEntry::Item { id: x, .. } if *x == id))?;
            match entries.get(i + 1) {
                Some(TrayEntry::Subtitle(k)) => Some(*k),
                _ => None,
            }
        };
        assert_eq!(sub_after(TrayId::Primary), Some(Key::TraySubDisconnect));
        assert_eq!(sub_after(TrayId::Check), Some(Key::TraySubCheck));
        assert_eq!(sub_after(TrayId::Exit), Some(Key::TraySubExit));
        // Exit is last and only closes the UI.
        assert_eq!(entries.last(), Some(&TrayEntry::Subtitle(Key::TraySubExit)));
    }

    #[test]
    fn tray_clicks_map_to_effects_and_ignore_disabled_items() {
        let mut vm = vm_in(UiState::Protected);
        assert_eq!(
            vm.on_tray(TrayId::Primary),
            TrayEffect::Send(Command::Disconnect)
        );
        assert_eq!(vm.on_tray(TrayId::Exit), TrayEffect::ExitUi);
        assert_eq!(vm.on_tray(TrayId::Open), TrayEffect::ShowWindow);
        assert_eq!(vm.on_tray(TrayId::Check), TrayEffect::Send(Command::Check));
        assert_eq!(vm.on_tray(TrayId::Unlock), TrayEffect::ShowUnlock);
        assert!(vm.overlay().is_some());

        let mut vm = vm_in(UiState::Unprotected);
        assert_eq!(vm.on_tray(TrayId::Unlock), TrayEffect::None);
        assert_eq!(vm.on_tray(TrayId::Check), TrayEffect::None);
        let mut vm = vm_in(blocked(BlockReason::ConnectFailed));
        assert_eq!(
            vm.on_tray(TrayId::Primary),
            TrayEffect::Send(Command::Retry)
        );
        for id in [
            TrayId::Primary,
            TrayId::Open,
            TrayId::UpdateSubscription,
            TrayId::Check,
            TrayId::Unlock,
            TrayId::Exit,
        ] {
            assert_eq!(TrayId::parse(id.as_str()), Some(id));
        }
        assert_eq!(TrayId::parse("other"), None);
    }

    #[test]
    fn protected_footer_and_check_line_only_when_protected() {
        let mut vm = vm_in(UiState::Protected);
        assert_eq!(vm.footer(), Some(Key::FooterProtected));
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::MatchesLanding, None), stamp(1, 1)),
            0,
        );
        assert_eq!(vm.check_line(), Some(CheckLine::Passed));
        vm.apply_status(Some(status(blocked(BlockReason::ConnectFailed), 2)));
        assert_eq!(vm.footer(), None);
        assert_eq!(vm.check_line(), None);
        assert_eq!(
            CheckLine::from_egress(EgressCheck::NoCheckUrl).key(),
            Key::CheckNoUrl
        );
        assert_eq!(
            CheckLine::from_egress(EgressCheck::DiffersFromLanding),
            CheckLine::Failed
        );
        assert_eq!(
            CheckLine::from_egress(EgressCheck::Failed),
            CheckLine::ProbeFailed
        );
    }

    #[test]
    fn rejected_error_codes_have_distinct_texts() {
        let cases = [
            (ErrorCode::VersionMismatch, Key::ErrVersionMismatch),
            (ErrorCode::BlockedNoSession, Key::ErrBlockedNoSession),
            (ErrorCode::DisconnectFirst, Key::ErrDisconnectFirst),
            (ErrorCode::AlreadyConnected, Key::ErrAlreadyConnected),
            (ErrorCode::ConfirmRequired, Key::ErrConfirmRequired),
        ];
        let mut keys = Vec::new();
        for (code, key) in cases {
            assert_eq!(Failure::Rejected(code).key(), key);
            keys.push(key);
        }
        keys.sort_by_key(|k| *k as u8);
        keys.dedup();
        assert_eq!(keys.len(), cases.len());
    }

    #[test]
    fn every_egress_variant_has_its_own_check_line() {
        let mapped = [
            (
                EgressCheck::MatchesLanding,
                CheckLine::Passed,
                Key::CheckPassed,
            ),
            (
                EgressCheck::DiffersFromLanding,
                CheckLine::Failed,
                Key::CheckFailed,
            ),
            (
                EgressCheck::NoCheckUrl,
                CheckLine::NoCheckUrl,
                Key::CheckNoUrl,
            ),
            (
                EgressCheck::NoSession,
                CheckLine::NoSession,
                Key::CheckNoSession,
            ),
            (
                EgressCheck::NotRequested,
                CheckLine::NotRequested,
                Key::CheckNotRequested,
            ),
            (
                EgressCheck::NotProtected,
                CheckLine::NotProtected,
                Key::CheckNotProtected,
            ),
            (
                EgressCheck::Unverified,
                CheckLine::Unverified,
                Key::CheckUnverified,
            ),
            (
                EgressCheck::Unrecognized,
                CheckLine::Unrecognized,
                Key::CheckUnrecognized,
            ),
            (
                EgressCheck::Failed,
                CheckLine::ProbeFailed,
                Key::CheckProbeFailed,
            ),
            (
                EgressCheck::NotAvailable,
                CheckLine::NotAvailable,
                Key::CheckNotAvailable,
            ),
        ];
        let mut lines = Vec::new();
        for (egress, line, key) in mapped {
            assert_eq!(CheckLine::from_egress(egress), line);
            assert_eq!(line.key(), key);
            lines.push(line);
        }
        lines.sort_by_key(|l| *l as u8);
        lines.dedup();
        assert_eq!(lines.len(), mapped.len(), "each variant has its own line");
    }

    #[test]
    fn matching_egress_without_guard_evidence_is_not_shown_as_passed() {
        let mut vm = vm_in(UiState::Protected);
        let mut bad_guard = report(EgressCheck::MatchesLanding, CountryCode::parse("NL"));
        bad_guard.guard = GuardCheck::Clean;
        vm.apply_outcome(Outcome::Checked(bad_guard, stamp(1, 1)), 0);
        assert_eq!(vm.check_line(), Some(CheckLine::Unconfirmed));
        // The full report is retained behind the line.
        assert_eq!(vm.check_report().unwrap().guard, GuardCheck::Clean);
        assert_eq!(
            vm.check_report().unwrap().egress,
            EgressCheck::MatchesLanding
        );
    }

    #[test]
    fn stale_stamp_clears_the_retained_check_report() {
        // P1-34 residual: the retained report must die with the check
        // line when the evidence stamp moves or vanishes, and on check
        // failure — never outlive the session it described.
        let mut vm = vm_in(UiState::Protected);
        vm.apply_outcome(
            Outcome::Checked(
                report(EgressCheck::MatchesLanding, CountryCode::parse("NL")),
                stamp(1, 1),
            ),
            0,
        );
        assert!(vm.check_report().is_some());
        // A diagnostic under a different stamp invalidates the check.
        vm.apply_diagnostic(vm.ticket(), diagnostic(2, 2));
        assert!(vm.check_report().is_none());
        assert!(vm.check_line().is_none());
        // A failed check clears it too.
        let mut vm = vm_in(UiState::Protected);
        vm.apply_outcome(
            Outcome::Checked(
                report(EgressCheck::MatchesLanding, CountryCode::parse("NL")),
                stamp(1, 1),
            ),
            0,
        );
        vm.apply_outcome(Outcome::Failed(Command::Check, Failure::Unknown), 0);
        assert!(vm.check_report().is_none());
    }

    #[test]
    fn entering_protected_arms_one_automatic_check() {
        let mut vm = vm_in(UiState::Unprotected);
        assert!(!vm.take_auto_check());
        vm.apply_status(Some(status(UiState::Protected, 2)));
        assert!(vm.take_auto_check(), "one check is owed");
        assert!(!vm.take_auto_check(), "it fires only once");
        // A later poll in the same protected stay does not re-arm.
        vm.apply_status(Some(status(UiState::Protected, 3)));
        assert!(!vm.take_auto_check());
        // Leaving the protected state disarms; re-entering re-arms.
        vm.apply_status(Some(status(blocked(BlockReason::ConnectFailed), 4)));
        assert!(!vm.take_auto_check());
        vm.apply_status(Some(status(UiState::Protected, 5)));
        assert!(vm.take_auto_check());
    }

    #[test]
    fn automatic_check_waits_for_an_idle_moment_and_yields_to_a_manual_one() {
        let mut vm = vm_in(UiState::Unprotected);
        vm.apply_status(Some(status(UiState::Protected, 2)));
        vm.start(Command::Retry);
        assert!(
            !vm.take_auto_check(),
            "still owed while a command is in flight"
        );
        vm.apply_outcome(Outcome::Done(Command::Retry), 0);
        assert!(vm.take_auto_check(), "fires once idle");
        // A manual check supersedes the owed one.
        vm.apply_status(Some(status(blocked(BlockReason::ConnectFailed), 3)));
        vm.apply_status(Some(status(UiState::Protected, 4)));
        vm.start(Command::Check);
        assert!(
            !vm.auto_check_armed,
            "a manual check supersedes the owed one"
        );
        assert!(!vm.take_auto_check());
    }

    #[test]
    fn automatic_check_debt_survives_a_local_queue_rejection() {
        let mut vm = vm_in(UiState::Unprotected);
        vm.apply_status(Some(status(UiState::Protected, 2)));
        assert!(vm.take_auto_check(), "the owed check fires");
        // The local job channel rejected it before queueing: the app
        // restores the debt instead of losing the check (U-7).
        vm.rearm_auto_check();
        assert!(vm.take_auto_check(), "still owed on the next tick");
        assert!(!vm.take_auto_check(), "and only once more");
        // Leaving the protected state cancels a restored debt.
        vm.rearm_auto_check();
        vm.apply_status(Some(status(blocked(BlockReason::ConnectFailed), 3)));
        assert!(!vm.take_auto_check());
        // A rejected manual check creates no automatic debt, even
        // though it superseded the owed one.
        vm.apply_status(Some(status(UiState::Protected, 4)));
        let ticket = vm.start_ticketed(Command::Check).unwrap();
        vm.command_not_queued(ticket, Command::Check);
        assert!(!vm.auto_check_armed);
        assert!(!vm.take_auto_check(), "manual rejection does not arm");
    }

    #[test]
    fn command_queue_rejection_changes_only_matching_pending_and_failure() {
        for cmd in [
            Command::Connect,
            Command::Retry,
            Command::Disconnect,
            Command::Unlock,
            Command::Check,
            Command::UpdateSubscription,
            Command::OpenLogDir,
        ] {
            let mut vm = vm_in(UiState::Protected);
            vm.meta.sub_updated_at = Some(17);
            vm.cleanup_may_be_pending = true;
            vm.may_need_unlock = true;
            vm.open_unlock();
            let ticket = vm.start_ticketed(cmd).unwrap();
            vm.mark_pending_stale();
            let mut expected = vm.clone();
            expected.pending = None;
            expected.pending_stale = false;
            expected.last_failure = Some(Failure::Unconfirmed);
            vm.command_not_queued(ticket, cmd);
            assert_eq!(
                vm, expected,
                "no service/guard/overlay/meta/evidence changes"
            );
        }
    }

    #[test]
    fn command_queue_old_or_mismatched_rejection_cannot_settle_current_owner() {
        let mut vm = vm_in(UiState::Protected);
        let old = vm.start_ticketed(Command::Check).unwrap();
        let current = vm.start_ticketed(Command::Connect).unwrap();
        let before = vm.clone();
        vm.command_not_queued(old, Command::Check);
        assert_eq!(vm, before);
        vm.command_not_queued(current, Command::Check);
        assert_eq!(vm, before);
        vm.command_not_queued(current, Command::Connect);
        assert_eq!(vm.pending(), None);
        assert!(!vm.accepts_ticket(old));
        let before = vm.clone();
        vm.command_not_queued(current, Command::Connect);
        assert_eq!(
            vm, before,
            "an already-settled command is not changed again"
        );
        vm.ticket_exhausted = true;
        vm.pending = Some(Command::Connect);
        let before = vm.clone();
        vm.command_not_queued(current, Command::Connect);
        assert_eq!(vm, before);
    }

    #[test]
    fn a_stale_wait_offers_stop_waiting_without_cancelling() {
        let mut vm = vm_in(UiState::Protected);
        assert!(!vm.pending_stale());
        vm.mark_pending_stale();
        assert!(!vm.pending_stale(), "nothing in flight, nothing stale");
        let ticket = vm.start_ticketed(Command::Check).unwrap();
        // The worker re-diagnoses before the check, as usual.
        vm.apply_diagnostic(ticket, diagnostic(1, 1));
        assert!(!vm.main_enabled(), "a command is in flight");
        vm.mark_pending_stale();
        assert!(vm.pending_stale());
        let button = vm.main_button();
        assert_eq!(button.action, MainAction::AbandonWait);
        assert_eq!(button.label, Key::BtnStopWaiting);
        assert_eq!(button.hint, Some(Key::StalePendingHint));
        assert!(vm.main_enabled(), "stop-waiting is clickable while pending");
        // Stopping the wait does not bump the ticket: a late outcome
        // is still accepted and applied.
        vm.abandon_wait();
        assert_eq!(vm.pending(), None);
        assert!(!vm.pending_stale());
        assert!(vm.accepts_ticket(ticket));
        vm.apply_ticketed_outcome(
            ticket,
            Outcome::Checked(report(EgressCheck::MatchesLanding, None), stamp(1, 1)),
            0,
        );
        assert_eq!(vm.check_line(), Some(CheckLine::Passed));
        // A fresh command starts a fresh wait.
        vm.start_ticketed(Command::Check).unwrap();
        assert!(!vm.pending_stale());
    }

    #[test]
    fn automatic_check_is_not_armed_without_a_check_address() {
        let mut vm = vm_in(UiState::Unprotected);
        vm.meta.check_url_present = Some(false);
        vm.apply_status(Some(status(UiState::Protected, 2)));
        assert!(!vm.take_auto_check());
    }

    #[test]
    fn check_url_presence_comes_from_import_and_status_without_a_check() {
        // P0-3: the import reply greys the check out immediately.
        let mut vm = vm_in(UiState::Unprotected);
        vm.record_import(
            Some("exit.yaml".into()),
            &LandingSummary {
                check_url_present: Some(false),
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            },
            9,
        );
        assert!(vm.check_url_absent());
        // Entering the protected state arms no automatic check.
        vm.apply_status(Some(status(UiState::Protected, 2)));
        assert!(!vm.take_auto_check());
        // A status that reports presence overrides a stale learned
        // absence, and the automatic check is owed again on entry.
        let mut vm = vm_in(UiState::Unprotected);
        vm.meta.check_url_present = Some(false);
        let mut s = status(UiState::Protected, 2);
        s.check_url_present = Some(true);
        vm.apply_status(Some(s));
        assert_eq!(vm.meta.check_url_present, Some(true));
        assert!(vm.take_auto_check());
        // A status without the field (idle, or an older service)
        // leaves the learned value alone.
        let mut vm = vm_in(UiState::Unprotected);
        vm.meta.check_url_present = Some(false);
        vm.apply_status(Some(status(UiState::Protected, 2)));
        assert_eq!(vm.meta.check_url_present, Some(false));
    }

    #[test]
    fn check_url_absence_is_learned_from_a_finished_check() {
        let mut vm = vm_in(UiState::Protected);
        assert!(!vm.check_url_absent());
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::NoCheckUrl, None), stamp(1, 1)),
            0,
        );
        assert!(vm.check_url_absent());
        assert_eq!(vm.meta.check_url_present, Some(false));
        // The Check action is greyed out in the main window and the tray.
        assert!(
            !vm.secondary()
                .iter()
                .find(|s| s.label == Key::ActCheck)
                .unwrap()
                .enabled
        );
        assert!(vm.tray_entries().iter().any(|e| matches!(
            e,
            TrayEntry::Item {
                id: TrayId::Check,
                enabled: false,
                ..
            }
        )));
        assert_eq!(vm.exit_card().unwrap().result, Key::CheckNoUrl);
        // A check that ran against an address teaches presence; an
        // inconclusive outcome teaches nothing.
        let mut vm = vm_in(UiState::Protected);
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::DiffersFromLanding, None), stamp(1, 1)),
            0,
        );
        assert_eq!(vm.meta.check_url_present, Some(true));
        let mut vm = vm_in(UiState::Protected);
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::NoSession, None), stamp(1, 1)),
            0,
        );
        assert_eq!(vm.meta.check_url_present, None);
        // A new import invalidates what was learned.
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::NoCheckUrl, None), stamp(1, 1)),
            0,
        );
        assert!(vm.check_url_absent());
        vm.record_import(
            Some("other.yaml".into()),
            &LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            },
            9,
        );
        assert_eq!(vm.meta.check_url_present, None);
    }

    #[test]
    fn emergency_unlock_survives_failed_poll_without_prior_block_evidence() {
        for failure in [Failure::Busy, Failure::Unreachable] {
            for mut vm in [ViewModel::new(), vm_in(UiState::Unprotected)] {
                vm.apply_poll(Err(failure));
                assert_eq!(vm.resident(), None);
                assert!(vm.unlock_available());
                vm.open_unlock();
                assert!(vm.overlay().is_some());
                assert!(vm.pending.is_none());
            }
        }
    }

    #[test]
    fn home_status_changes_only_on_new_information() {
        assert_eq!(Key::NavHome.zh(), "主页");
        let mut vm = ViewModel::new();
        let first = status(UiState::Protected, 7);
        assert!(vm.apply_poll(Ok(first.clone())));
        assert!(!vm.apply_poll(Ok(first)));
        assert!(vm.apply_poll(Ok(status(UiState::Unprotected, 7))));
        assert!(vm.apply_poll(Err(Failure::Busy)));
        assert!(!vm.apply_poll(Err(Failure::Busy)));
        assert_eq!(vm.resident(), None);
        assert!(vm.apply_poll(Ok(status(UiState::Protected, 7))));
    }

    #[test]
    fn busy_poll_invalidates_protection_without_claiming_disconnection() {
        let mut vm = vm_in(UiState::Protected);
        assert!(vm.apply_poll(Err(Failure::Busy)));
        assert_eq!(vm.resident(), None);
        assert_eq!(vm.tray_shape(), Shape::HollowCircle);
        assert_eq!(vm.main_button().action, MainAction::Refresh);
        assert!(vm.unlock_available());
        assert_eq!(vm.state_word().zh(), "守卫服务正忙");
        assert_eq!(vm.state_line(), Some(Key::ServiceBusyLine));
        assert_eq!(vm.dashboard_failure(), None);
        vm.last_failure = Some(Failure::Busy);
        assert_eq!(vm.dashboard_failure(), Some(Failure::Busy));
        vm.last_failure = None;
        assert!(vm.apply_poll(Err(Failure::Unreachable)));
        assert_eq!(vm.state_word(), Key::ServiceUnreachable);
        assert!(vm.apply_poll(Err(Failure::Busy)));
        assert!(vm.apply_poll(Ok(status(UiState::Unprotected, 1))));
        assert_eq!(vm.state_word(), Key::StateUnprotected);
        assert_eq!(vm.last_failure(), None);
    }

    #[test]
    fn unreachable_service_is_not_shown_as_a_resident_state() {
        let mut vm = ViewModel::new();
        assert!(vm.apply_status(None));
        assert_eq!(vm.resident(), None);
        assert_eq!(vm.state_word(), Key::ServiceUnreachable);
        assert_eq!(vm.state_line(), Some(Key::ServiceUnreachableLine));
        assert_eq!(vm.main_button().action, MainAction::Refresh);
        assert!(!vm.unlock_available());
        assert!(!vm.apply_status(None), "no change on a repeated failure");
        assert!(vm.apply_status(Some(status(UiState::Protected, 7))));
        assert!(!vm.apply_status(Some(status(UiState::Protected, 7))));
        assert!(vm.apply_status(Some(status(UiState::Protected, 8))));
    }

    #[test]
    fn pending_command_disables_buttons_and_failures_use_fixed_text() {
        let mut vm = vm_in(blocked(BlockReason::ConnectFailed));
        vm.start(Command::Retry);
        assert!(!vm.main_enabled());
        assert!(!vm.unlock_available());
        vm.apply_outcome(
            Outcome::Failed(Command::Retry, Failure::Rejected(ErrorCode::NothingToRetry)),
            0,
        );
        assert!(vm.main_enabled());
        let f = vm.last_failure().unwrap();
        assert_eq!(f.key(), Key::ErrNothingToRetry);
        assert_eq!(f.code(), Some("nothing_to_retry"));
        assert_eq!(
            Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin).key(),
            Key::ErrNeedsAdmin
        );
        assert_eq!(Failure::Unreachable.code(), None);
        // The code names match the wire format.
        for c in [
            ErrorCode::BadRequest,
            ErrorCode::BlockedNoSession,
            ErrorCode::ForbiddenNotElevatedAdmin,
            ErrorCode::Failed,
        ] {
            let wire = serde_json::to_string(&c).unwrap();
            assert_eq!(wire.trim_matches('"'), error_code_name(c));
        }
    }

    fn fronts(n: usize) -> FrontsView {
        FrontsView {
            fronts: (0..n)
                .map(|i| FrontEntry {
                    id: format!("0a1b2c3d4e5f-{i}"),
                    name: format!("front-{i}"),
                    protocol: "trojan".into(),
                })
                .collect(),
            skipped: 1,
            unlisted: 0,
        }
    }

    fn abs(name: &str) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(format!(r"C:\Users\me\{name}"))
        } else {
            PathBuf::from(format!("/home/me/{name}"))
        }
    }

    #[test]
    fn panels_open_from_the_secondary_row_when_reachable() {
        let vm = ViewModel::new();
        let row = vm.secondary();
        assert!(!row[0].enabled && !row[1].enabled, "service not reachable");
        let mut vm = vm_in(UiState::Unprotected);
        let row = vm.secondary();
        assert!(row[0].enabled && row[1].enabled);
        assert_eq!(row[0].action, SecondaryAction::ExitFilePanel);
        assert_eq!(row[1].action, SecondaryAction::AccelPanel);
        vm.show(View::ExitPanel);
        assert_eq!(vm.view(), View::ExitPanel);
        vm.show(View::Main);
        assert_eq!(vm.view(), View::Main);
    }

    #[test]
    fn panel_picker_start_failure_only_settles_pick_and_preserves_metadata() {
        let mut vm = vm_in(UiState::Protected);
        vm.show(View::ExitPanel);
        vm.meta.landing_file = Some("synthetic.yaml".into());
        vm.meta.front_ref = Some("synthetic-front".into());
        let meta = vm.meta.clone();
        assert!(vm.panel_pick());
        vm.panel_picker_start_failed();
        assert_eq!(vm.panel_busy(), None);
        assert_eq!(vm.panel_problem(), Some(PanelProblem::PickerNotStarted));
        assert_eq!(vm.panel_problem().unwrap().key(), Key::FrPickerNotStarted);
        assert_eq!(vm.panel_problem().unwrap().code(), None);
        assert_eq!(vm.meta, meta);
        assert!(vm.panel_pick(), "only an explicit later click retries");
        assert_eq!(vm.panel_problem(), None);
        vm.panel_picked(None);
        for busy in [
            None,
            Some(PanelBusy::Import),
            Some(PanelBusy::Subscribe),
            Some(PanelBusy::List),
        ] {
            vm.panel_busy = busy;
            vm.panel_problem = Some(PanelProblem::BadFile);
            vm.pending_file = Some("synthetic-pending.yaml".into());
            vm.panel_picker_start_failed();
            assert_eq!(vm.panel_busy, busy);
            assert_eq!(vm.panel_problem, Some(PanelProblem::BadFile));
            assert_eq!(vm.pending_file.as_deref(), Some("synthetic-pending.yaml"));
            assert_eq!(vm.meta, meta);
        }
    }

    #[test]
    fn unusable_reimport_does_not_replace_the_last_saved_exit_details() {
        let mut vm = vm_in(UiState::Unprotected);
        vm.show(View::ExitPanel);
        vm.record_import(
            Some("previous.yaml".into()),
            &LandingSummary {
                protocol: "ss-aead".into(),
                check_url_present: Some(true),
                check_url_plaintext_http: false,
                connect_ready: true,
            },
            17,
        );
        let last = vm.meta.clone();
        assert!(vm.panel_pick());
        assert!(vm.panel_picked(Some(abs("other.json"))).is_some());
        vm.panel_imported(
            Ok(LandingSummary {
                protocol: "hysteria2".into(),
                check_url_present: Some(false),
                check_url_plaintext_http: false,
                connect_ready: false,
            }),
            23,
        );
        assert_eq!(vm.meta, last);
        assert!(vm.panel_pick());
    }

    #[test]
    fn exit_panel_reimport_records_name_protocol_and_time() {
        let mut vm = vm_in(UiState::Protected);
        assert!(!vm.panel_pick(), "only inside the exit panel");
        vm.show(View::ExitPanel);
        assert!(vm.panel_pick());
        assert!(!vm.panel_pick(), "one at a time");
        vm.show(View::Main);
        assert_eq!(vm.view(), View::ExitPanel, "stays while busy");
        assert_eq!(vm.panel_picked(Some(abs("notes.txt"))), None);
        assert_eq!(vm.panel_problem(), Some(PanelProblem::BadFile));
        assert!(vm.panel_pick());
        assert_eq!(vm.panel_picked(None), None, "cancelled");
        assert_eq!(vm.panel_busy(), None);
        assert!(vm.panel_pick());
        let p = abs("vps-exit.yaml");
        assert_eq!(vm.panel_picked(Some(p.clone())), Some(p));
        vm.panel_imported(Err(Failure::Rejected(ErrorCode::Failed)), 10);
        assert_eq!(vm.panel_problem().unwrap().code(), Some("failed"));
        assert_eq!(vm.meta.landing_file, None);
        assert!(vm.panel_pick());
        vm.panel_picked(Some(abs("vps-exit.yaml")));
        vm.panel_imported(
            Ok(LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
                protocol: "vless-reality".into(),
                connect_ready: true,
            }),
            1_795_707_600,
        );
        assert_eq!(vm.meta.landing_file.as_deref(), Some("vps-exit.yaml"));
        assert_eq!(vm.meta.landing_protocol.as_deref(), Some("vless-reality"));
        assert_eq!(vm.meta.landing_imported_at, Some(1_795_707_600));
        assert_eq!(vm.panel_problem(), None);
    }

    #[test]
    fn accel_panel_updates_from_the_saved_or_a_new_https_link() {
        let mut vm = vm_in(UiState::Unprotected);
        vm.show(View::AccelPanel);
        // Nothing saved yet: an empty box is refused.
        assert_eq!(vm.panel_subscribe("  "), None);
        assert_eq!(vm.panel_problem(), Some(PanelProblem::BadUrl));
        assert_eq!(vm.panel_subscribe("http://example.com/s"), None);
        let arg = vm
            .panel_subscribe(" https://example.com/s?token=x ")
            .unwrap();
        assert_eq!(arg, Some(SecretUrl("https://example.com/s?token=x".into())));
        assert!(vm.panel_subscribed(Ok((5, 1)), 100));
        assert_eq!(vm.meta.sub_usable, Some(5));
        assert_eq!(vm.meta.sub_updated_at, Some(100));
        // Saved now: an empty box updates from the stored link.
        assert_eq!(vm.panel_subscribe(""), Some(None));
        assert!(!vm.panel_subscribed(Err(Failure::Rejected(ErrorCode::Failed)), 200));
        assert!(vm.meta.sub_failed);
        assert_eq!(vm.meta.sub_updated_at, Some(100), "last good time kept");
        assert_eq!(vm.panel_problem().unwrap().code(), Some("failed"));
    }

    #[test]
    fn subscription_failure_shows_in_the_blocked_window() {
        let mut vm = vm_in(blocked(BlockReason::ConnectFailed));
        assert_eq!(vm.sub_failure_note(), None);
        // A tray update while blocked is refused (no way out); it counts.
        vm.apply_outcome(
            Outcome::Failed(
                Command::UpdateSubscription,
                Failure::Rejected(ErrorCode::BlockedNoSession),
            ),
            5,
        );
        assert_eq!(vm.sub_failure_note(), Some(Key::SubFailedNote));
        // Only in the blocked window.
        vm.apply_status(Some(status(UiState::Protected, 9)));
        assert_eq!(vm.sub_failure_note(), None);
        // A later success clears it and asks for a fresh list (new ids).
        assert!(vm.apply_outcome(Outcome::Done(Command::UpdateSubscription), 6));
        assert!(!vm.meta.sub_failed);
        assert_eq!(vm.meta.sub_updated_at, Some(6));
    }

    #[test]
    fn local_subscription_cancel_or_failure_preserves_choice() {
        let mut vm = vm_in(UiState::Protected);
        vm.show(View::AccelPanel);
        vm.meta.front_ref = Some("old".into());
        assert!(vm.panel_pick_subscription());
        vm.show(View::ExitPanel);
        assert_eq!(vm.view(), View::AccelPanel);
        assert_eq!(vm.panel_picked(None), None);
        assert_eq!(vm.panel_busy(), None);
        assert!(vm.panel_pick_subscription());
        let path = std::env::current_dir().unwrap().join("fronts.yaml");
        assert_eq!(vm.panel_picked(Some(path.clone())), Some(path));
        assert_eq!(vm.panel_busy(), Some(PanelBusy::Subscribe));
        assert!(!vm.panel_subscribed(Err(Failure::Unreachable), 1));
        assert_eq!(vm.meta.front_ref.as_deref(), Some("old"));
    }

    #[test]
    fn panel_subscribe_queue_local_finisher_changes_only_busy_and_problem() {
        for failed in [false, true] {
            let mut vm = vm_in(UiState::Protected);
            vm.show(View::AccelPanel);
            vm.meta.sub_failed = failed;
            vm.meta.sub_updated_at = Some(17);
            vm.meta.sub_usable = Some(2);
            vm.meta.front_ref = Some("synthetic-front".into());
            vm.panel_subscribe("https://example.com/synthetic").unwrap();
            let ticket = vm.ticket();
            let mut expected = vm.clone();
            expected.panel_busy = None;
            expected.panel_problem = Some(PanelProblem::Service(Failure::Unconfirmed));
            vm.panel_subscription_not_queued(ticket);
            assert_eq!(
                vm, expected,
                "all metadata and service/owner state preserved"
            );
        }
    }

    #[test]
    fn panel_subscribe_queue_local_finisher_rejects_stale_or_mismatched_owner() {
        for case in 0..8 {
            let mut vm = vm_in(UiState::Protected);
            vm.show(View::AccelPanel);
            vm.panel_subscribe("https://example.com/synthetic").unwrap();
            let ticket = vm.ticket();
            // Defensive model-state fixtures, not claimed reachable UI histories.
            match case {
                0 => {
                    vm.start_ticketed(Command::Check).unwrap();
                }
                1 => vm.ticket_exhausted = true,
                2 => vm.view = View::Main,
                3 => vm.pending = Some(Command::Check),
                4 => vm.panel_busy = None,
                5 => vm.panel_busy = Some(PanelBusy::Pick),
                6 => vm.panel_busy = Some(PanelBusy::Import),
                _ => vm.panel_busy = Some(PanelBusy::List),
            }
            let before = vm.clone();
            vm.panel_subscription_not_queued(ticket);
            assert_eq!(vm, before);
        }
    }

    #[test]
    fn a_failed_list_read_is_visible_outside_the_accel_panel() {
        // In the main view the panel problem stays empty, but the
        // failure is still recorded for the main window.
        let mut vm = vm_in(UiState::Unprotected);
        assert_eq!(vm.list_failure(), None);
        assert_eq!(vm.apply_fronts(Err(Failure::Unreachable)), None);
        assert_eq!(vm.list_failure(), Some(Failure::Unreachable));
        assert_eq!(vm.panel_problem(), None);
        assert_eq!(vm.last_failure(), None);
        // A successful read clears it.
        assert_eq!(vm.apply_fronts(Ok(fronts(3))), None);
        assert_eq!(vm.list_failure(), None);
        // In the accel panel the same failure also sets the panel problem.
        vm.show(View::AccelPanel);
        assert_eq!(vm.apply_fronts(Err(Failure::Timeout)), None);
        assert_eq!(vm.list_failure(), Some(Failure::Timeout));
        assert_eq!(
            vm.panel_problem(),
            Some(PanelProblem::Service(Failure::Timeout))
        );
    }

    #[test]
    fn front_choice_is_validated_and_dropped_when_the_list_changes() {
        let mut vm = vm_in(UiState::Unprotected);
        assert!(
            !vm.select_front(Some("0a1b2c3d4e5f-1".into())),
            "no list yet"
        );
        assert_eq!(vm.apply_fronts(Ok(fronts(3))), None);
        assert_eq!(vm.meta.sub_usable, Some(3));
        assert!(!vm.select_front(None), "already direct");
        assert!(!vm.select_front(Some("other".into())));
        assert!(vm.select_front(Some("0a1b2c3d4e5f-2".into())));
        assert_eq!(vm.chosen_front_name(), Some("front-2"));
        // Still listed: kept, and the worker is told the validated choice.
        assert_eq!(
            vm.apply_fronts(Ok(fronts(3))),
            Some(Some("0a1b2c3d4e5f-2".into()))
        );
        // Gone from a new list: back to direct, and the worker is told.
        assert_eq!(vm.apply_fronts(Ok(fronts(2))), Some(None));
        assert_eq!(vm.meta.front_ref, None);
        assert!(vm.select_front(Some("0a1b2c3d4e5f-1".into())));
        // Service unreachable: keep the choice.
        assert_eq!(vm.apply_fronts(Err(Failure::Unreachable)), None);
        assert!(vm.meta.front_ref.is_some());
        // A failed read must not silently select direct.
        let previous = vm.fronts().cloned();
        assert_eq!(
            vm.apply_fronts(Err(Failure::Rejected(ErrorCode::Failed))),
            None
        );
        assert_eq!(vm.fronts(), previous.as_ref());
        assert!(vm.meta.front_ref.is_some());
        // No choice while a command runs.
        vm.apply_fronts(Ok(fronts(2)));
        vm.start(Command::Connect);
        assert!(!vm.select_front(Some("0a1b2c3d4e5f-0".into())));
    }

    #[test]
    fn saved_front_beyond_the_cap_is_kept_and_connect_waits_for_the_first_list() {
        // P1-42: startup window — a saved choice blocks Connect until
        // the first list reply settles it, so it cannot silently go
        // direct; a choice missing from a capped list is kept.
        let mut vm = vm_in(UiState::Unprotected);
        vm.meta.front_ref = Some("0a1b2c3d4e5f-9".into());
        assert!(vm.front_choice_unsettled());
        assert_eq!(vm.main_button().action, MainAction::Send(Command::Connect));
        assert!(!vm.main_enabled(), "connect waits for the first list");
        // Capped list without the choice: kept, worker told, settled.
        let mut capped = fronts(2);
        capped.unlisted = 8;
        assert_eq!(
            vm.apply_fronts(Ok(capped)),
            Some(Some("0a1b2c3d4e5f-9".into()))
        );
        assert_eq!(vm.meta.front_ref.as_deref(), Some("0a1b2c3d4e5f-9"));
        assert!(!vm.front_choice_unsettled());
        assert!(vm.main_enabled());
        // An uncapped list without it still drops it to direct.
        assert_eq!(vm.apply_fronts(Ok(fronts(2))), Some(None));
        assert_eq!(vm.meta.front_ref, None);
        // A failed first read also settles the window (choice kept;
        // the failure is visible via list_failure).
        let mut vm = vm_in(UiState::Unprotected);
        vm.meta.front_ref = Some("0a1b2c3d4e5f-9".into());
        assert!(!vm.main_enabled());
        assert_eq!(vm.apply_fronts(Err(Failure::Unreachable)), None);
        assert!(vm.meta.front_ref.is_some());
        assert!(vm.main_enabled());
        // No saved choice: never blocked.
        let vm = vm_in(UiState::Unprotected);
        assert!(!vm.front_choice_unsettled());
        assert!(vm.main_enabled());
    }

    #[test]
    fn stale_pending_offers_tray_stop_waiting_and_panel_navigation() {
        // P1-39 mitigations: tray primary becomes stop-waiting once
        // stale; panel navigation stays available while pending.
        let mut vm = vm_in(UiState::Unprotected);
        vm.start(Command::Connect);
        let row = vm.secondary();
        assert!(row[0].enabled && row[1].enabled, "panels navigable");
        assert!(!row[2].enabled, "send actions stay gated");
        // Not stale yet: tray primary disabled.
        let primary = vm
            .tray_entries()
            .into_iter()
            .find(|e| {
                matches!(
                    e,
                    TrayEntry::Item {
                        id: TrayId::Primary,
                        ..
                    }
                )
            })
            .unwrap();
        assert!(matches!(primary, TrayEntry::Item { enabled: false, .. }));
        assert_eq!(vm.on_tray(TrayId::Primary), TrayEffect::None);
        vm.mark_pending_stale();
        let primary = vm
            .tray_entries()
            .into_iter()
            .find(|e| {
                matches!(
                    e,
                    TrayEntry::Item {
                        id: TrayId::Primary,
                        ..
                    }
                )
            })
            .unwrap();
        assert!(matches!(
            primary,
            TrayEntry::Item {
                label: Key::BtnStopWaiting,
                enabled: true,
                ..
            }
        ));
        assert_eq!(vm.on_tray(TrayId::Primary), TrayEffect::AbandonWait);
    }

    #[test]
    fn failed_poll_invalidates_egress_even_if_same_status_returns() {
        let mut vm = vm_in(UiState::Protected);
        vm.apply_outcome(
            Outcome::Checked(
                report(EgressCheck::MatchesLanding, CountryCode::parse("NL")),
                stamp(1, 1),
            ),
            0,
        );
        assert_eq!(vm.exit_card().unwrap().result, Key::CheckPassed);
        vm.apply_poll(Err(Failure::Busy));
        assert_eq!(vm.last_failure(), Some(Failure::Busy));
        assert!(vm.exit_card().is_none());
        assert!(
            vm.unlock_available(),
            "manual emergency path remains reachable after status loss"
        );
        vm.apply_poll(Ok(status(UiState::Protected, 1)));
        assert_eq!(vm.exit_card().unwrap().result, Key::CardUnchecked);
        assert_eq!(vm.exit_card().unwrap().country, None);
    }

    #[test]
    fn a_new_connection_attempt_cannot_reuse_old_egress_evidence() {
        for command in [Command::Connect, Command::Retry] {
            let mut vm = vm_in(UiState::Protected);
            vm.apply_outcome(
                Outcome::Checked(
                    report(EgressCheck::MatchesLanding, CountryCode::parse("NL")),
                    stamp(1, 1),
                ),
                0,
            );
            vm.start(command);
            assert_eq!(vm.exit_card().unwrap().result, Key::CardUnchecked);
            assert_eq!(vm.exit_card().unwrap().country, None);
        }
    }

    #[test]
    fn a_read_only_check_cannot_settle_an_unknown_control_result() {
        let mut vm = vm_in(UiState::Protected);
        vm.apply_outcome(Outcome::Failed(Command::Disconnect, Failure::Unknown), 0);
        vm.recovery_finished();
        vm.start(Command::Check);
        vm.apply_diagnostic(vm.ticket(), diagnostic(1, 1));
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::MatchesLanding, None), stamp(1, 1)),
            0,
        );
        assert_eq!(vm.last_failure(), Some(Failure::Unconfirmed));
    }

    #[test]
    fn exit_card_shows_the_result_enum_and_country_code_only() {
        let mut vm = vm_in(UiState::Unprotected);
        assert_eq!(vm.exit_card().unwrap().result, Key::CardUnchecked);
        vm.apply_status(Some(status(UiState::Protected, 2)));
        vm.apply_diagnostic(vm.ticket(), diagnostic(1, 1));
        assert_eq!(
            vm.exit_card(),
            Some(ExitCard {
                result: Key::CardUnchecked,
                country: None
            })
        );
        vm.apply_outcome(
            Outcome::Checked(
                report(EgressCheck::MatchesLanding, CountryCode::parse("nl")),
                stamp(1, 1),
            ),
            0,
        );
        let card = vm.exit_card().unwrap();
        assert_eq!(card.result, Key::CheckPassed);
        assert_eq!(card.country.unwrap().as_str(), "NL");
        // Blocked: 「未确认」, the old result is not shown as current.
        vm.apply_status(Some(status(blocked(BlockReason::ConnectFailed), 3)));
        assert_eq!(
            vm.exit_card(),
            Some(ExitCard {
                result: Key::CardUnconfirmed,
                country: None
            })
        );
        vm.apply_status(Some(status(UiState::Protected, 4)));
        assert_eq!(vm.exit_card().unwrap().result, Key::CardUnchecked);
        vm.apply_status(None);
        assert_eq!(vm.exit_card(), None);
    }
}

#[cfg(test)]
mod signal_tests {
    use super::tests::{diagnostic, report, stamp, status};
    use super::*;
    #[test]
    fn signal_requires_matched_current_exit_and_drops_on_loss() {
        let mut vm = ViewModel::new();
        assert_eq!(vm.home_signal(), HomeSignal::Offline);
        vm.apply_poll(Ok(status(UiState::Unprotected, 1)));
        assert_eq!(vm.home_signal(), HomeSignal::Initial);
        vm.apply_poll(Ok(status(UiState::Connecting, 2)));
        assert_eq!(vm.home_signal(), HomeSignal::Connecting);
        vm.apply_poll(Ok(status(UiState::Protected, 3)));
        assert_eq!(vm.home_signal(), HomeSignal::Verifying);
        vm.apply_diagnostic(vm.ticket(), diagnostic(1, 3));
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::DiffersFromLanding, None), stamp(1, 3)),
            0,
        );
        assert_eq!(vm.home_signal(), HomeSignal::CheckFailed);
        vm.apply_outcome(
            Outcome::Checked(report(EgressCheck::MatchesLanding, None), stamp(1, 3)),
            0,
        );
        assert_eq!(vm.home_signal(), HomeSignal::Verified);
        let mut unreadable = status(UiState::Protected, 3);
        unreadable.guard_error = Some("unavailable".into());
        vm.apply_poll(Ok(unreadable));
        assert_eq!(vm.home_signal(), HomeSignal::Offline);
        vm.apply_poll(Ok(status(UiState::Protected, 3)));
        assert_ne!(vm.home_signal(), HomeSignal::Verified);
        vm.apply_poll(Err(Failure::Unreachable));
        assert_eq!(vm.home_signal(), HomeSignal::Offline);
        vm.apply_poll(Ok(status(UiState::Protected, 3)));
        assert_ne!(vm.home_signal(), HomeSignal::Verified);
        vm.apply_poll(Ok(status(
            UiState::Blocked {
                reason: BlockReason::ConnectFailed,
            },
            4,
        )));
        assert_eq!(vm.home_signal(), HomeSignal::Blocked);
    }
    #[test]
    fn animation_phases_are_exclusive_and_repeat() {
        use HomeSignal::*;
        let phases = |signal: HomeSignal, ms: u64| {
            (0u64..6)
                .map(|n| signal.frame(n * ms).0)
                .collect::<Vec<_>>()
        };
        assert_eq!(phases(Initial, 100), [None; 6]);
        assert_eq!(phases(Blocked, 100), [Some(0); 6]);
        assert_eq!(phases(Connecting, 100), [Some(1); 6]);
        assert_eq!(phases(Verified, 100), [Some(2); 6]);
        assert_eq!(
            phases(Offline, 300),
            [Some(0), Some(1), Some(2), Some(0), Some(1), Some(2)]
        );
        assert_eq!(phases(Verifying, 600), [Some(1), None].repeat(3));
        assert_eq!(phases(CheckFailed, 250), [Some(0), None].repeat(3));
        assert_eq!(phases(Restoring, 400), [Some(0), Some(1)].repeat(3));
        assert_eq!(Offline.frame(299).1, Some(1));
        assert_eq!(Initial.frame(100).1, None);
    }
    #[test]
    fn cleanup_and_failed_check_never_look_idle_or_verified() {
        let mut vm = ViewModel::new();
        vm.apply_poll(Ok(status(UiState::Protected, 1)));
        vm.start(Command::Check);
        assert_eq!(vm.home_signal(), HomeSignal::Verifying);
        vm.apply_outcome(Outcome::Failed(Command::Check, Failure::Timeout), 0);
        assert_eq!(vm.home_signal(), HomeSignal::CheckFailed);
        for cmd in [Command::Disconnect, Command::Unlock] {
            vm.start(cmd);
            assert_eq!(vm.home_signal(), HomeSignal::Restoring);
            vm.apply_outcome(Outcome::Done(cmd), 0);
        }
        let mut no_url = status(UiState::Protected, 2);
        no_url.check_url_present = Some(false);
        vm.apply_poll(Ok(no_url));
        assert_eq!(vm.home_signal(), HomeSignal::CheckFailed);
        vm.apply_poll(Err(Failure::Busy));
        assert_eq!(vm.home_signal(), HomeSignal::Offline);
    }
}

#[cfg(any(windows, test))]
/// Only a verified check for the active session can light green.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HomeSignal {
    Initial,
    Blocked,
    Connecting,
    Verified,
    Offline,
    Verifying,
    CheckFailed,
    Restoring,
}

#[cfg(any(windows, test))]
impl HomeSignal {
    /// Red, amber, green in order. Wake at the next phase boundary even
    /// when the service is quiet. Static lights don't schedule any frames.
    pub(crate) fn frame(self, ms: u64) -> (Option<usize>, Option<u64>) {
        use HomeSignal::*;
        let (step, pattern): (u64, &[Option<usize>]) = match self {
            Initial => return (None, None),
            Blocked => return (Some(0), None),
            Connecting => return (Some(1), None),
            Verified => return (Some(2), None),
            Offline => (300, &[Some(0), Some(1), Some(2)]),
            Verifying => (600, &[Some(1), None]),
            CheckFailed => (250, &[Some(0), None]),
            Restoring => (400, &[Some(0), Some(1)]),
        };
        (
            pattern[((ms / step) % pattern.len() as u64) as usize],
            Some(step - ms % step),
        )
    }
}

#[cfg(any(windows, test))]
impl ViewModel {
    pub(crate) fn home_signal(&self) -> HomeSignal {
        use HomeSignal::*;
        if matches!(self.link(),Link::Status(status) if status.guard_error.is_some()) {
            return Offline;
        }
        match self.resident() {
            None | Some(Resident::Blocked(BlockKind::GuardUnreadable)) => Offline,
            _ if matches!(self.pending(), Some(Command::Disconnect | Command::Unlock))
                || self.cleanup_may_be_pending =>
            {
                Restoring
            }
            _ if matches!(self.pending(), Some(Command::Connect | Command::Retry)) => Connecting,
            Some(Resident::Blocked(_)) => Blocked,
            Some(Resident::Unprotected) => Initial,
            Some(Resident::Connecting) => Connecting,
            Some(Resident::Protected) if self.check_url_absent() => CheckFailed,
            Some(Resident::Protected) if self.pending() == Some(Command::Check) => Verifying,
            Some(Resident::Protected)
                if matches!(self.link(), Link::Status(status) if status.session==SessionState::Connected)
                    && matches!(self.diagnostic(), Some(nextfo_service::diagnostic_client::DiagnosticRead::Detailed(d)) if d.service==ServiceCheck::Ok)
                    && self.check_line() == Some(CheckLine::Passed)
                    && self.check_stamp.is_some()
                    && self.check_stamp == self.evidence_stamp
                    && self.diagnostic_current() =>
            {
                Verified
            }
            Some(Resident::Protected) if self.auto_check_armed => Verifying,
            Some(Resident::Protected) => CheckFailed,
        }
    }
}
