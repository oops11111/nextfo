//! The UI view-model: everything the window and the tray show, derived from
//! the service's protocol v2 `status` reply, without any rendering. The
//! egui / tray code only draws what this module returns, so the behaviour
//! is unit-tested here with a fake backend.

use nextfo_service::protocol::{BlockReason, EgressCheck, ErrorCode, StatusReport, UiState};

use crate::copy::{Key, Lang};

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

/// Palette (spec: 米纸底, 石灰 / 钢蓝 / 青绿 / 赭红, amber triangle).
pub mod palette {
    use super::Rgb;
    /// 米纸 background.
    pub const PAPER: Rgb = Rgb(0xF5, 0xF0, 0xE6);
    /// Card background.
    pub const CARD: Rgb = Rgb(0xFB, 0xF8, 0xF2);
    /// Body text.
    pub const INK: Rgb = Rgb(0x2B, 0x2A, 0x27);
    /// Secondary text.
    pub const MUTED: Rgb = Rgb(0x6F, 0x6B, 0x63);
    /// 石灰 (unprotected).
    pub const STONE: Rgb = Rgb(0x8C, 0x8A, 0x84);
    /// 钢蓝 (connecting).
    pub const STEEL_BLUE: Rgb = Rgb(0x3E, 0x6A, 0x8F);
    /// 青绿 (protected).
    pub const TEAL: Rgb = Rgb(0x1E, 0x80, 0x72);
    /// 赭红 (blocked).
    pub const OCHRE_RED: Rgb = Rgb(0xA3, 0x46, 0x2F);
    /// Deeper 赭红 banner (link failed / guard unreadable).
    pub const OCHRE_DEEP: Rgb = Rgb(0x7E, 0x33, 0x22);
    /// Lighter 赭红 banner (you disconnected / found at startup).
    pub const OCHRE_LIGHT: Rgb = Rgb(0xF2, 0xDD, 0xD5);
    /// Text on the light banner (same hue).
    pub const OCHRE_TEXT: Rgb = Rgb(0x6E, 0x2A, 0x1C);
    /// Amber (unlock overlay triangle only).
    pub const AMBER: Rgb = Rgb(0xD1, 0x9A, 0x1E);
    /// White.
    pub const WHITE: Rgb = Rgb(0xFF, 0xFF, 0xFF);
    /// Focus ring.
    pub const FOCUS_BLUE: Rgb = Rgb(0x2F, 0x6F, 0xD6);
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
    /// Passed.
    Passed,
    /// The exit is not the landing.
    Failed,
    /// No check address in the exit file.
    NoCheckUrl,
    /// Anything else.
    Incomplete,
}

impl CheckLine {
    /// From the service's enum.
    pub fn from_egress(e: EgressCheck) -> Self {
        match e {
            EgressCheck::MatchesLanding => CheckLine::Passed,
            EgressCheck::DiffersFromLanding => CheckLine::Failed,
            EgressCheck::NoCheckUrl => CheckLine::NoCheckUrl,
            _ => CheckLine::Incomplete,
        }
    }

    /// Text.
    pub fn key(self) -> Key {
        match self {
            CheckLine::Passed => Key::CheckPassed,
            CheckLine::Failed => Key::CheckFailed,
            CheckLine::NoCheckUrl => Key::CheckNoUrl,
            CheckLine::Incomplete => Key::CheckIncomplete,
        }
    }
}

/// Why a command did not happen (fixed texts only; the service's message is
/// never shown).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Pipe not reachable.
    Unreachable,
    /// Refused with a code.
    Rejected(ErrorCode),
    /// Unreadable reply.
    Protocol,
}

impl Failure {
    /// Text.
    pub fn key(self) -> Key {
        match self {
            Failure::Unreachable => Key::ErrUnreachable,
            Failure::Rejected(ErrorCode::ForbiddenNotElevatedAdmin) => Key::ErrNeedsAdmin,
            Failure::Rejected(ErrorCode::NothingToRetry) => Key::ErrNothingToRetry,
            Failure::Rejected(_) | Failure::Protocol => Key::ErrRejected,
        }
    }

    /// The error code as sent by the service (snake_case), shown after the
    /// fixed text so a report can name it.
    pub fn code(self) -> Option<&'static str> {
        match self {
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
    /// Check finished.
    Checked(EgressCheck),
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
    /// Show and focus the window.
    ShowWindow,
    /// Show the window with the unlock overlay open.
    ShowUnlock,
    /// Close the UI process (the block is untouched).
    ExitUi,
}

/// The whole UI state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewModel {
    /// Language.
    pub lang: Lang,
    link: Link,
    revision: Option<u64>,
    overlay: Option<UnlockOverlay>,
    pending: Option<Command>,
    last_failure: Option<Failure>,
    check: Option<CheckLine>,
}

impl Default for ViewModel {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewModel {
    /// Starting state (Chinese, no reply yet).
    pub fn new() -> Self {
        Self {
            lang: Lang::Zh,
            link: Link::Starting,
            revision: None,
            overlay: None,
            pending: None,
            last_failure: None,
            check: None,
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

    /// Applies one poll. Returns true when something visible changed (a
    /// new `revision`, or the link came / went).
    pub fn apply_status(&mut self, poll: Option<StatusReport>) -> bool {
        match poll {
            Some(status) => {
                let changed =
                    self.revision != Some(status.revision) || !matches!(self.link, Link::Status(_));
                if changed {
                    self.revision = Some(status.revision);
                    if Resident::from(status.ui) != Resident::Protected {
                        self.check = None;
                    }
                    if matches!(status.ui, UiState::Unprotected) {
                        // Nothing left to unlock.
                        self.overlay = None;
                    }
                }
                self.link = Link::Status(status);
                changed
            }
            None => {
                let changed = !matches!(self.link, Link::Unreachable);
                self.link = Link::Unreachable;
                self.revision = None;
                changed
            }
        }
    }

    /// Applies a command outcome.
    pub fn apply_outcome(&mut self, outcome: Outcome) {
        self.pending = None;
        match outcome {
            Outcome::Done(Command::Unlock) => {
                self.overlay = None;
                self.last_failure = None;
            }
            Outcome::Done(_) | Outcome::LogDir(_) => self.last_failure = None,
            Outcome::Checked(e) => {
                self.last_failure = None;
                self.check = Some(CheckLine::from_egress(e));
            }
            Outcome::Failed(_, f) => self.last_failure = Some(f),
        }
    }

    /// Records that a command was sent (buttons are disabled until its
    /// outcome arrives).
    pub fn start(&mut self, cmd: Command) {
        self.pending = Some(cmd);
        self.last_failure = None;
    }

    /// Command in flight.
    pub fn pending(&self) -> Option<Command> {
        self.pending
    }

    /// Last failure (fixed text plus code).
    pub fn last_failure(&self) -> Option<Failure> {
        self.last_failure
    }

    /// Check line (protected only).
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
        if self.overlay.is_some() {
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
            None => Key::ServiceUnreachable,
        }
    }

    /// The single line under the state word, or `None` when the banner is
    /// shown instead.
    pub fn state_line(&self) -> Option<Key> {
        match self.resident() {
            Some(r) => r.line(),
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
                hint: None,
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
                    BlockKind::UserDisconnected | BlockKind::FoundAtStartup => {
                        (Key::BtnReconnect, Command::Retry)
                    }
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

    /// Whether the main button can be clicked now.
    pub fn main_enabled(&self) -> bool {
        self.pending.is_none() && self.overlay.is_none()
    }

    /// The last row.
    pub fn secondary(&self) -> [Secondary; 5] {
        let resident = self.resident();
        let idle = self.pending.is_none();
        let reachable = resident.is_some();
        [
            Secondary {
                label: Key::ActImportExit,
                enabled: false,
                danger: false,
                action: SecondaryAction::ExitFilePanel,
            },
            Secondary {
                label: Key::ActAccel,
                enabled: false,
                danger: false,
                action: SecondaryAction::AccelPanel,
            },
            Secondary {
                label: Key::ActCheck,
                enabled: idle && resident == Some(Resident::Protected),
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
        ]
    }

    /// Emergency unlock is offered only when something can be unlocked.
    pub fn unlock_available(&self) -> bool {
        self.pending.is_none()
            && matches!(
                self.resident(),
                Some(Resident::Connecting | Resident::Protected | Resident::Blocked(_))
            )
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

    /// 「取消，保持阻断」.
    pub fn cancel_unlock(&mut self) {
        self.overlay = None;
    }

    /// 「解除保护」: returns the unlock command only when the overlay is open
    /// and the checkbox is ticked.
    pub fn confirm_unlock(&mut self) -> Option<Command> {
        match &self.overlay {
            Some(o) if o.confirm_enabled() && self.pending.is_none() => Some(Command::Unlock),
            _ => None,
        }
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
        let primary = match resident {
            None => Some((Key::BtnRefresh, None)),
            Some(Resident::Unprotected) => Some((Key::BtnEnableConnect, None)),
            Some(Resident::Connecting | Resident::Protected) => {
                Some((Key::BtnDisconnect, Some(Key::TraySubDisconnect)))
            }
            Some(Resident::Blocked(_)) => Some((self.main_button().label, None)),
        };
        if let Some((label, sub)) = primary {
            out.push(TrayEntry::Item {
                id: TrayId::Primary,
                label,
                enabled: idle,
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
            enabled: idle && resident == Some(Resident::Protected),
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
    use nextfo_service::protocol::SessionState;

    pub(crate) fn status(ui: UiState, revision: u64) -> StatusReport {
        StatusReport {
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

    fn vm_in(ui: UiState) -> ViewModel {
        let mut vm = ViewModel::new();
        vm.apply_status(Some(status(ui, 1)));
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
        vm.apply_outcome(Outcome::Done(Command::Unlock));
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
        vm.apply_outcome(Outcome::Checked(EgressCheck::MatchesLanding));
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
            CheckLine::Incomplete
        );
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
        vm.apply_outcome(Outcome::Failed(
            Command::Retry,
            Failure::Rejected(ErrorCode::NothingToRetry),
        ));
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
}
