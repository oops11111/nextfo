//! Every user-visible string of the UI, in one zh / en table.
//!
//! The spec (`docs/ui/sketch.md`, `docs/policy/m6-ui.md`) fixes the main
//! button texts and bans a list of words; the tests at the bottom enforce
//! both over the whole table, so new copy has to be added here.

/// UI language. Chinese is the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    /// 中文 (default).
    #[default]
    Zh,
    /// English.
    En,
}

impl Lang {
    /// The other language (the 中 | EN toggle).
    pub fn toggled(self) -> Self {
        match self {
            Lang::Zh => Lang::En,
            Lang::En => Lang::Zh,
        }
    }
}

macro_rules! copy_table {
    ($($key:ident => $zh:literal, $en:literal;)*) => {
        /// A string in the copy table.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Key {
            $(
                #[doc = $zh]
                $key,
            )*
        }

        impl Key {
            /// Every key, in table order.
            pub const ALL: &'static [Key] = &[$(Key::$key,)*];

            /// Chinese text.
            pub fn zh(self) -> &'static str {
                match self {
                    $(Key::$key => $zh,)*
                }
            }

            /// English text.
            pub fn en(self) -> &'static str {
                match self {
                    $(Key::$key => $en,)*
                }
            }
        }
    };
}

copy_table! {
    // Title: 「跨步」 first, small "Nextfo" after, in both languages.
    TitleMain => "跨步", "跨步";
    TitleSmall => "Nextfo", "Nextfo";
    LangZh => "中", "中";
    LangEn => "EN", "EN";

    // The four resident states.
    StateUnprotected => "未保护", "Unprotected";
    StateConnecting => "正在连接", "Connecting";
    StateProtected => "已保护", "Protected";
    StateBlocked => "已阻断", "Blocked";

    // The one line under the state word.
    LineUnprotected => "未启用保护，流量走普通网络", "Protection is off; traffic uses your normal network";
    LineConnecting => "正在建立到你的 VPS 的隧道", "Setting up the tunnel to your VPS";
    LineProtected => "公网流量经你的 VPS 出口", "Public traffic exits through your VPS";

    // Blocked: the reason banner.
    ReasonConnectFailed => "链路失败", "Link failed";
    ReasonUserDisconnected => "你已断开", "You disconnected";
    ReasonFoundAtStartup => "启动时已处于阻断", "Blocked since startup";
    ReasonGuardUnreadable => "无法读取阻断状态，按阻断处理", "Block state unreadable; treated as blocked";
    ReasonSuffix => "公网保持阻断，不会改走直连", "Public internet stays blocked; no fallback to a direct connection";

    // Main button (fixed texts, see sketch §2.3) and the small line under it.
    BtnEnableConnect => "先启用保护，再连接", "Enable protection, then connect";
    BtnDisconnect => "断开", "Disconnect";
    LoginConnect => "Windows 启动后自动连接", "Auto-connect at Windows sign-in";
    LoginSaveFailed => "设置保存失败", "Could not save this setting";
    BtnRetry => "重试连接", "Retry connection";
    BtnReconnect => "重新连接", "Reconnect";
    BtnRefresh => "重新读取状态", "Read status again";
    BtnStopWaiting => "停止等待", "Stop waiting";
    StalePendingHint => "命令可能仍在执行；停止等待不会取消它。", "The command may still be running; stopping the wait does not cancel it.";
    HintDisconnect => "断开后将保持阻断", "The block stays after you disconnect";
    HintBlocked => "保护保持开启；恢复普通上网请用紧急解除", "Protection stays on; use Emergency unlock to return to normal internet";

    // Landing / acceleration rows.
    RowLanding => "落地", "Landing";
    RowLandingSource => "从文件导入", "Imported from a file";
    RowAccel => "加速", "Acceleration";
    RowAccelSource => "从订阅获取", "From a subscription";
    RowEmpty => "—", "—";
    MetaImported => "导入于", "imported";
    MetaUpdated => "更新于", "updated";
    MetaNodes => "个节点", "nodes";
    MetaNoFile => "尚未导入出口文件", "No exit file imported yet";
    MetaNoSub => "未添加订阅", "No subscription added";
    MetaDirect => "直连 VPS", "Straight to the VPS";

    // Exit card: the check result and a country code only.
    CardExit => "出口", "Exit";
    CardUnchecked => "未检测", "Not checked";
    CardUnconfirmed => "未确认", "Not confirmed";
    CardRegion => "国家代码", "Country code";
    CardEstimate => "这只是估计，不能证明所在国家", "This is only an estimate; it does not prove a country";

    // Panels.
    PanelBack => "‹ 返回", "‹ Back";
    ExitPanelTitle => "落地（出口）", "Landing (exit)";
    ExitPanelBody => "请选择本地出口文件。", "Choose a local exit file.";
    ImportTime => "导入时间", "Imported at";
    LandingReload => "读取已保存出口", "Reload saved exit";
    LandingStored => "已保存的出口", "Saved exit";
    LandingSaved => "出口已保存，下次可直接使用", "Exit saved for future connections";
    CheckUrlPlaintext => "出口已保存。检查地址是 http 明文，出口验证不安全", "Exit saved. Note: the check address uses plaintext http, so exit verification can be forged";
    LandingLoaded => "已读取本机保存的出口", "Saved exit loaded";
    LandingReading => "正在读取已保存的出口…", "Reading saved exit…";
    LandingReadFailed => "无法读取已保存的出口，请重试或选择文件", "Could not read the saved exit. Retry or choose a file.";
    LandingRetained => "新文件不能用于连接，已保留原出口", "Cannot connect with this file. Previous exit kept.";
    LandingAutoSave => "导入成功后自动保存在本机", "Successful imports are saved on this PC";
    ExitPanelNext => "新文件从下次连接起使用", "A new file is used from the next connection";
    AccelPanelTitle => "加速（可选）", "Acceleration (optional)";
    AccelSaved => "加速节点", "Acceleration";
    AccelInputHint => "留空更新会使用上次的 HTTPS 链接，并更改本地节点。", "Updating with an empty field uses the saved HTTPS link and replaces local nodes.";
    AccelNodes => "节点数", "Nodes";
    AccelUpdated => "最近更新", "Last update";
    SubFailed => "最近一次更新失败。继续用上次节点，不会改走直连", "The last update failed. The previous nodes stay in use; no fallback to a direct connection";
    SubFailedNote => "加速订阅更新失败：继续用上次节点，不会改走直连", "Subscription update failed: the previous nodes stay in use; no fallback to a direct connection";
    AccelNone => "不使用加速（直连 VPS）", "No acceleration (straight to the VPS)";
    AccelExperimental => "实验", "Experimental";
    WatchEnable => "自动检测并换节点（仅本次连接）", "Auto-check and switch nodes this session";
    WatchReady => "已启用，等待检测", "Waiting for next check";
    WatchRunning => "正在检测节点", "Checking node";
    WatchHealthy => "节点检测通过", "Node check passed";
    WatchSuspect => "检测失败，等待重试", "Check failed, retrying";
    WatchSwitched => "已换节点，等待验证", "Node changed, awaiting check";
    WatchTrying => "连接失败，将试下一个节点", "Start failed, trying next node";
    WatchUnknown => "未能确认，保留节点", "Inconclusive, keeping node";
    WatchStopped => "状态未确认，自动检测已停止", "Unconfirmed, auto-check stopped";
    WatchExhausted => "无可用节点，自动检测已停止", "No nodes left, auto-check stopped";
    AccelChoiceNote => "选择节点是实验功能，默认不使用；从下次连接起生效", "Choosing a node is experimental and off by default; it applies from the next connection";
    AccelUnlisted => "个节点未列出", "more nodes not listed";
    AccelNoList => "还没有节点，请更新订阅或导入节点文件", "No nodes yet. Update or import a file.";

    // Bottom navigation and the home connection flow (2026-12-27 redesign).
    RoutesTitle => "线路管理", "Routes";
    RoutesName => "线路名称", "Route";
    RoutesListFile => "订阅文件（替换线路列表）", "Subscription file (replace list)";
    RoutesExitFile => "单个出口文件（保留订阅）", "Single exit file (keep list)";
    RoutesFile => "导入文件", "Import file";
    RoutesUrl => "订阅链接", "Subscription";
    RoutesShare => "粘贴分享链接", "Paste share link";
    RoutesTest => "全部检测", "Test all";
    RoutesTesting => "待检测", "Pending";
    RoutesCancel => "停止检测", "Stop tests";
    RoutesDelay => "延迟", "Latency";
    RoutesActive => "已选加速", "Boost";
    RoutesEmpty => "请先导入线路", "Import routes to start";
    RoutesOne => "检测此线路", "Test route";
    RoutesApply => "应用选择", "Apply selection";
    RoutesFail => "不通", "Failed";
    RoutesUse => "设为当前加速", "Use for boost";
    RoutesDirect => "不使用加速", "Disable boost";
    RoutesMore => "更多选项", "More options";
    RoutesReplace => "替换当前订阅。保护关闭时将直连检测节点端口。", "Replace this subscription. When protection is off, test node ports directly.";
    RoutesImport => "导入", "Import";
    RoutesApplied => "已应用选择", "Selection applied";
    SmartBoost => "智能加速", "Smart acceleration";
    BoostGroup => "加速组", "Group";
    RoutePeriod => "检测间隔", "Check interval";
    RouteThreshold => "延迟超过", "Latency threshold";
    RouteCount => "连续异常", "Consecutive failures";
    RouteCooldown => "切换后冷却", "Switch cooldown";
    GroupHint => "仅在加速组内切换，出口保持不变。", "Switch within this group. Keep the same exit.";
    NavRoutes => "线路", "Routes";
    NavHome => "主页", "Home";
    SyncingStatus => "正在同步状态", "Syncing status";
    NavSettings => "设置", "Settings";
    FlowExit => "选出口", "Select exit";
    FlowFront => "前置加速", "Front";
    FlowTunnel => "建隧道", "Tunnel";
    FlowCheck => "验出口", "Verify";
    LangLabel => "中文 / English", "中文 / English";
    AboutRow => "关于", "About";

    // Secondary actions (last row).
    ActImportExit => "导入出口文件", "Import exit file";
    HomeVerifying => "正在验证出口", "Verifying exit";
    HomeRestoring => "正在断开或恢复网络", "Disconnecting or restoring network";
    HomeLocation => "出口位置", "Location";
    HomeConfig => "出口配置", "Exit config";
    HomeLanguage => "中/英", "中/英";
    Brand => "Nextfo Guard", "Nextfo Guard";
    DiagProtection => "保护状态", "Protection";
    DiagLatency => "响应时间", "Latency";
    DiagUptime => "运行时间", "Uptime";
    DiagPath => "连接链路", "Connection path";
    DiagTraffic => "实时流量", "Live traffic";
    DiagNoData => "无数据", "Unavailable";
    DiagFilters => "Nextfo WFP 策略数", "Nextfo WFP filters";
    FilterPermit => "通行", "Permit";
    FilterBlock => "阻断", "Block";
    DiagCopy => "Copy 诊断", "Copy diagnostics";
    GuardReady => "守卫已就绪，保护未开启", "Fail-closed protection ready";
    GuardActive => "失败关闭保护已开启", "Fail-closed protection active";
    NoLandingYet => "尚未保护", "Not protected yet";
    ImportToStart => "请先导入出口文件", "Import a landing file to begin";
    LandingFile => "出口文件", "Exit file";
    ExitsShow => "查看已导入的出口", "Show imported exits";
    ExitsTitle => "已导入的出口", "Imported exits";
    ExitsEmpty => "还没有已导入的出口", "No imported exits yet";
    ExitsUse => "使用", "Use";
    ExitsRemove => "删除", "Delete";
    ExitsConfirmRemove => "确认删除", "Confirm delete";
    ExitsInUse => "当前使用", "In use";
    ExitsUnverified => "未验证出口", "Unverified exit";
    ExitsEstimate => "只是估计", "estimate only";
    ExitPaste => "粘贴", "Paste";
    ExitImportBusy => "正在处理订阅，请稍候…", "Processing subscription…";
    ExitImportOk => "已导入，出口总数", "Imported. Total exits";
    ExitNeedsIdle => "请先确认守卫已就绪、保护已关闭且没有连接。", "Requires an idle guard with protection off.";
    ExitAddress => "订阅地址不可用，请检查域名解析或导入文件。", "Address unavailable. Check DNS or import a file.";
    ExitUserOnly => "请使用普通用户权限打开界面，或导入订阅文件。", "Open as a standard user or import a file.";
    ExitTooBig => "订阅超过传输上限，请从文件导入。", "Subscription exceeds the transfer limit. Import a file.";
    ExitInvalid => "未识别订阅内容，请检查文件或链接。", "Unrecognized subscription. Check the file or link.";
    ExitNoNew => "没有新增出口。节点已存在或协议不支持。", "No new exits. Nodes already exist or are unsupported.";
    ExitStorage => "出口列表已满或保存失败。", "Exit list full or unable to save.";
    ExitUpdate => "请更新守卫服务，或从文件导入。", "Update the guard service or import a file.";
    ExitsImportTitle => "从订阅导入出口节点", "Import exit nodes from a subscription";
    ExitsLinkHint => "HTTPS 订阅链接（不会保存）", "Subscription link (not saved)";
    ExitsImportLink => "从链接导入", "Import from link";
    ExitsImportFile => "从订阅文件导入", "Import from file";
    ExitsSupported => "仅导入 Shadowsocks AEAD 和 VLESS REALITY 节点", "Only Shadowsocks AEAD and VLESS REALITY nodes are imported";
    ExitsGeoCredit => "国家估计数据：DB-IP.com（CC BY 4.0）", "Country data: DB-IP.com (CC BY 4.0)";
    ExitsIdleOnly => "断开后才能更换出口", "Disconnect before changing the exit";
    ExitsFailed => "出口操作失败，请重试", "The exit action failed. Retry.";
    ActionAccel => "加速", "Accel";
    TestExit => "检测出口", "Test connectivity";
    LabelUnavailable => "等待确认", "Unconfirmed";
    ActDiagnostics => "诊断", "Diagnostics";
    DiagRefresh => "刷新诊断", "Refresh diagnostics";
    DiagCleanup => "重试清理", "Retry cleanup";
    DiagUnavailable => "当前没有可确认的诊断依据，请刷新。", "No confirmed diagnostic evidence is available; refresh to read again.";
    DiagRecorded => "Current 仅表示同代次采集；Recorded 仅表示设置曾完成，不证明当前网卡或 DNS 健康。", "Current means same-generation capture. Recorded means setup completed earlier, not current adapter or DNS health.";
    DiagPolicy => "清理按原断开策略执行，可能解除保护并需要管理员授权。不会自动连接。", "Cleanup follows the original disconnect policy; it may release protection and require administrator authorization. It never connects automatically.";
    DiagPendingHint => "仍有资源可能待清理。请打开诊断，刷新并确认后重试清理。", "Resources may still need cleanup. Open diagnostics, refresh, then confirm retrying cleanup.";
    DiagCleanupTitle => "确认重试清理", "Confirm cleanup retry";
    DiagCleanupConsent => "我理解这次断开清理可能按原策略解除保护。", "I accept that this disconnect cleanup may release protection under the original policy.";
    DiagCleanupCancel => "取消清理", "Cancel cleanup";
    DiagService => "服务", "Service";
    DiagGuard => "守卫", "Guard";
    DiagSession => "会话", "Session";
    DiagProcess => "进程", "Process";
    DiagFreshness => "证据状态", "Evidence freshness";
    DiagTun => "TUN 设置记录", "TUN setup record";
    DiagDns => "DNS 设置记录", "DNS setup record";
    DiagPending => "待清理", "Cleanup pending";
    DiagFailure => "失败阶段 / 分类", "Failure stage / kind";
    DiagCompatibility => "兼容性", "Compatibility";
    DiagLegacy => "旧服务报告（非当前健康证据）", "Legacy service report (not current health evidence)";
    DiagYes => "是", "yes";
    DiagNo => "否", "no";
    DiagNone => "无", "none";
    ActAccel => "加速订阅", "Subscription";
    ActCheck => "检查", "Check";
    ActLogDir => "日志文件夹", "Log folder";
    ActUnlock => "紧急解除", "Emergency unlock";
    CancelAndRelease => "取消并解除保护", "Cancel and turn off protection";
    ReleaseNow => "断开并解除保护", "Disconnect and turn off protection";
    ReleaseBlocked => "解除保护", "Turn off protection";

    // Protected window footer.
    FooterProtected => "你的 VPS 运营方可以看到出口流量", "Your VPS operator can see your exit traffic";

    // Service pipe not reachable (not a resident state).
    ServiceBusy => "守卫服务正忙", "Guard service busy";
    ServiceBusyLine => "保护状态未确认，稍后自动刷新", "Protection unconfirmed. Retrying status automatically.";
    ServiceUnreachable => "未连接到守卫服务", "Guard service not reachable";
    ServiceUnreachableLine => "阻断由服务维持，与本界面是否打开无关", "The block is kept by the service, whether or not this window is open";

    // Check result line (protected only).
    CheckPassed => "检查通过：出口是你的落地", "Check passed: the exit is your landing";
    CheckFailed => "检查未通过：出口不是你的落地", "Check failed: the exit is not your landing";
    CheckNoUrl => "无法检查；不会改用第三方", "Cannot check; no third-party fallback";
    CheckIncomplete => "检查未完成", "Check did not complete";
    CheckNoSession => "没有会话，无法检查", "No session; cannot check";
    CheckNotRequested => "未请求出口检查", "Egress check was not requested";
    CheckNotProtected => "未受保护，检查未运行", "Not protected; the check did not run";
    CheckUnverified => "检查地址有应答，但落地地址未知", "The check address answered, but the landing addresses are unknown";
    CheckUnrecognized => "检查地址未返回可识别的地址", "The check address returned no recognizable address";
    CheckProbeFailed => "出口检查请求失败", "The egress probe request failed";
    CheckNotAvailable => "此后端不支持出口检查", "Egress checks are not available in this backend";
    CheckUnconfirmed => "检查证据不完整，出口未确认", "Check evidence is incomplete; the exit is unconfirmed";

    // Errors from a command (fixed texts; service messages are not shown).
    ErrWorkerNotStarted => "操作未启动，请重新启动 Nextfo", "Background worker did not start. Restart Nextfo.";
    ErrUnreachable => "无法连接守卫服务", "Cannot reach the guard service";
    ErrBusy => "守卫服务正忙，请稍后重新读取状态", "The guard service is busy; refresh status shortly";
    ErrTimeout => "读取守卫状态超时，当前保护状态未确认", "Guard status timed out; current protection is unconfirmed";
    ErrUnknown => "操作结果尚未确认。正在重新读取守卫状态，请勿重复操作。", "Operation result unknown. Rechecking guard status; do not repeat the operation.";
    ErrUnconfirmed => "操作结果仍未确认，请勿重复操作。可重新读取状态，或使用原有紧急解除流程。", "Operation result remains unknown; do not repeat it. Refresh status or use the existing emergency unlock flow.";
    ErrStateUnconfirmed => "状态未确认或已变化，请刷新诊断后重试。", "State is unconfirmed or changed; refresh diagnostics before retrying.";
    ErrNeedsAdmin => "此操作需要以管理员身份运行界面", "This needs the window to run as administrator";
    ErrVersionMismatch => "界面与守卫服务版本不一致", "The window and the guard service versions do not match";
    ErrBlockedNoSession => "已阻断且无会话，无法执行此操作", "Blocked with no session; this cannot run now";
    ErrDisconnectFirst => "请先断开连接", "Disconnect first";
    ErrAlreadyConnected => "已有连接会话", "A session is already connected";
    ErrConfirmRequired => "此操作需要先确认", "This needs confirmation first";
    ErrNothingToRetry => "还没有可重试的连接", "Nothing to retry yet";
    ImportOwner => "文件所有权不一致。请用当前身份新建文件。", "Save a new copy under your own account.";
    ImportAcl => "文件可由别的身份改动。请在受保护的文件夹新建文件。", "Other accounts can write this file. Save it in a private folder.";
    ImportRead => "服务无法读取文件，请选择本机文件。", "Cannot read file. Select a downloaded local copy.";
    ImportSize => "文件超过 4 MiB，请选择一个出口文件。", "File exceeds 4 MiB. Select one exit configuration.";
    ImportPath => "请选择本机普通文件，不支持网络文件或链接。", "Select a regular local file, not a link or network path.";
    ImportSub => "这是订阅文件，请在第 3 步选择出口文件。", "This is a subscription. Select one exit configuration.";
    ImportParse => "出口文件无效，请检查 YAML 或 JSON。", "Check the YAML or JSON format and required fields.";
    ImportIdentity => "服务无法确认当前身份。", "The service could not identify your account.";
    ImportStore => "服务文件夹不可用，请检查保护状态。", "The service configuration directory is unavailable.";
    ImportDir => "服务无法新建文件夹。", "Cannot create the per-user configuration folder.";
    ImportWrite => "文件已解析，但服务无法保存。", "Parsed the file but could not write the configuration.";
    ImportReplace => "文件已解析，但服务无法更新旧文件。", "Parsed the file but could not replace the old configuration.";
    ConnLanding => "已导入的出口不可用", "Imported exit unavailable";
    ConnClash => "clash-rs 文件检查失败", "clash-rs file check failed";
    ConnWintun => "Wintun 文件检查失败", "Wintun file check failed";
    ConnCleanup => "上次会话尚未清理", "Session cleanup pending";
    ConnRunDir => "服务运行文件夹检查失败", "Service work directory check failed";
    ConnOtherTun => "默认路由已由别的隧道接管", "Another tunnel owns the default route";
    ConnRoute => "无法确认网卡默认路由", "Physical default route unavailable";
    ConnResolve => "第一跳地址解析失败", "First hop resolution failed";
    ConnGuardOne => "守卫第一阶段失败", "Guard phase one failed";
    ConnTunPath => "上次隧道检查失败，请检查网卡和路由", "Last tunnel check failed. Check the adapter and routes";
    ConnTun => "TUN 启动失败", "TUN startup failed";
    ConnGuardTwo => "守卫第 2 阶段失败", "Guard phase two failed";
    ConnDns => "DNS 设置失败", "DNS setup failed";
    ConnRestore => "路由或 DNS 恢复失败", "Route or DNS restore failed";
    ConnStart => "会话启动失败，阶段未知", "Session startup failed at an unknown stage";
    ConnPreparation => "会话准备失败", "Session preparation failed";
    ConnPlanValidation => "会话验证失败", "Session plan validation failed";

    ConnWinHash => "Wintun 文件验证未通过", "Wintun integrity check failed";
    ConnSupervision => "无法确认隧道进程正在运行，请检查守卫状态", "Cannot verify the tunnel process is running. Check guard status";
    ConnRestrictedLaunch => "无法以受限权限启动隧道进程", "Cannot start the tunnel process with restricted privileges";
    ErrRejected => "服务拒绝请求或回复无效", "The service rejected the request or the reply was invalid";

    // Emergency unlock overlay.
    UnlockTitle => "紧急解除", "Emergency unlock";
    UnlockBody => "解除后，公网不再经你的 VPS，直接走普通网络，直到你再次连接。", "After unlocking, public traffic no longer goes through your VPS; it uses your normal network until you connect again.";
    UnlockAck => "我知道此时公网不再经 VPS，保护已关闭", "I understand public traffic no longer goes through the VPS and protection is off";
    UnlockCancel => "取消，保持阻断", "Cancel, keep the block";
    UnlockClose => "关闭", "Close";
    UnlockWaiting => "等待授权或解除结果", "Waiting for authorization or unlock result";
    UnlockConfirm => "解除保护", "Turn off protection";
    ErrUnlockCancelled => "已取消管理员授权，未发送解除请求", "Administrator authorization cancelled; no unlock request sent";
    ErrUnlockStart => "无法启动解除程序，保护状态未确认", "Could not start the unlock helper; protection state is unconfirmed";
    UnlockNeedAck => "请先勾选上方确认，才能解除保护", "Tick the confirmation above before turning off protection";

    // Tray menu and the small lines under its items.
    TrayOpen => "打开主窗", "Open window";
    TrayUpdateSub => "更新加速订阅", "Update subscription";
    TrayUnlock => "紧急解除…", "Emergency unlock…";
    TrayExit => "退出", "Exit";
    TraySubDisconnect => "断开后保持阻断", "The block stays after you disconnect";
    TraySubCheck => "经当前隧道验证", "Verified through the current tunnel";
    TraySubExit => "仅关闭界面，阻断在关机、重启或崩溃后仍保持", "Closes only this window; the block stays after shutdown, restart or a crash";

    // First run: five steps in a fixed order (spec §3, policy M6).
    FrStepGuard => "守卫", "Guard";
    FrStepPromise => "承诺", "Promises";
    FrStepExit => "出口", "Exit";
    FrStepAccel => "加速", "Acceleration";
    FrStepConnect => "连接", "Connect";
    FrRequired => "必需", "Required";
    FrOptional => "可选", "Optional";
    FrContinue => "继续", "Continue";
    FrBusy => "处理中…", "Working…";

    // Step 1: hard gate, the only button is 「安装并授权」.
    FrGuardTitle => "安装守卫并授予管理员权限", "Install the guard and grant administrator rights";
    FrGuardGate => "这一步不能跳过：没有守卫，跨步不会连接", "This step cannot be skipped: without the guard, 跨步 does not connect";
    FrGuardBody => "守卫是一个 Windows 服务，由它维持阻断。安装时 Windows 会请求管理员权限。", "The guard is a Windows service that keeps the block in place. Windows asks for administrator rights while it installs.";
    FrInstall => "安装并授权", "Install and authorize";
    FrInstalling => "正在安装，请在 Windows 弹窗中确认", "Installing; confirm in the Windows prompt";
    FrPipeUnavailable => "未能通过管道确认服务状态，正在重试。请勿重复安装。", "Cannot verify the service over the pipe. Retrying. Do not reinstall.";
    FrGuardIncomplete => "服务已响应，请检查守卫状态。", "Service responded but guard state is incomplete or unreadable.";
    FrWaitingService => "已安装，正在等待守卫服务响应", "Installed; waiting for the guard service to answer";
    FrInstallCancelled => "你取消了管理员授权，守卫未安装", "You declined administrator rights; the guard is not installed";
    FrInstallCliMissing => "找不到 nextfo-cli.exe（应与本界面在同一文件夹）", "nextfo-cli.exe not found (it belongs in the same folder as this window)";
    FrInstallCliInvalid => "nextfo-cli.exe 不是可执行文件（应与本界面在同一文件夹）", "nextfo-cli.exe is not an executable file (it belongs in the same folder as this window)";
    FrInstallWorkerNotStarted => "安装操作未启动，请重试", "Background work did not start. Please try again";
    FrInstallFailed => "安装未完成", "Installation did not complete";
    FrInstallTimeout => "安装等待超时，结果未确认", "The install wait timed out; the result is unconfirmed";

    // Step 2: what it does and does not do.
    FrPromiseTitle => "承诺与非承诺", "What it does and does not do";
    FrPromiseDo => "承诺", "It does";
    FrPromiseDont => "非承诺", "It does not";
    FrPromise1 => "公网流量只经你的 VPS 出口", "Send public traffic out only through your VPS";
    FrPromise2 => "链路失败或你断开时保持阻断，不会改走直连", "Keep the block when the link fails or you disconnect; no fallback to a direct connection";
    FrPromise3 => "阻断在关机、重启或崩溃后仍保持，直到你紧急解除", "Keep the block after shutdown, restart or a crash, until you use Emergency unlock";
    FrNot1 => "不对 VPS 运营方隐藏流量：你的 VPS 运营方可以看到出口流量", "Hide traffic from the VPS operator: your VPS operator can see your exit traffic";
    FrNot2 => "不证明所在国家：出口位置只是地理库估计", "Prove a country: the exit location is only a geo-database estimate";
    FrUnderstood => "我已了解，继续", "I understand, continue";

    // Step 3: the exit only comes from a local file (no input box).
    FrExitTitle => "从文件导入出口", "Import the exit from a file";
    FrExitBody => "只从本地文件导入（.yaml 或 .json，一个落地节点和一个检查地址）。", "Only from a local file (.yaml or .json, with one landing node and one check address).";
    FrChooseFile => "选择出口文件", "Choose exit file";
    FrChooseAgain => "重新导入文件", "Import the file again";
    FrFileName => "文件名", "File name";
    FrProtocol => "协议", "Protocol";
    FrParseResult => "解析结果", "Parse result";
    FrParseOk => "可以用于连接", "Ready to connect";
    FrParseNotReady => "不能用于连接，请换一个出口文件", "Cannot be used to connect; choose another exit file";
    FrPickerNotStarted => "文件选择未启动，请重试", "File selection did not start. Please try again";
    FrBadFile => "请选择 .yaml、.yml 或 .json 文件", "Choose a .yaml, .yml or .json file";

    // Step 4: optional acceleration, from an HTTPS link or local file.
    FrAccelTitle => "添加加速订阅并选节点", "Add an acceleration subscription";
    FrAccelBody => "使用订阅链接或导入本地文件，也可跳过并直连 VPS。", "Enter a link, import a local file or skip to connect directly to your VPS.";
    FrSubUrlHint => "订阅链接（https）", "Subscription link (https)";
    ImportSubscription => "导入节点文件", "Import file";
    FrontSaved => "已保存", "Saved";
    BadSubscriptionFile => "请选择 YAML、YML、JSON 或 TXT 文件", "Choose a YAML, YML, JSON or TXT file";
    FrontRefused => "文件无法读取或权限不安全，请检查文件权限。", "Check file access or save a private copy.";
    FrontInvalid => "未找到可用的加速节点，请检查订阅。", "No usable nodes found. Check the subscription.";
    FrontFetch => "无法获取订阅，请检查链接和网络。", "Download failed. Check the link and network.";
    FrUpdateSub => "更新订阅", "Update subscription";
    FrSubBadUrl => "订阅链接须以 https 开头，且不含空格", "The subscription link must start with https and contain no spaces";
    FrSubUsable => "可用节点", "Usable nodes";
    FrSubSkipped => "已跳过", "Skipped";
    FrSubSaved => "订阅已保存；不选节点则直连 VPS", "Subscription saved; without a chosen node you connect straight to your VPS";
    FrSkipAccel => "跳过，直接连 VPS", "Skip, connect straight to the VPS";
    FrPickFront => "选择节点", "Choose a node";
    FilterAll => "所有节点", "All nodes";
    FilterWorking => "上次可用", "Last check passed";
    FilterFast => "响应时间 A", "Fast (A)";
    FilterNormal => "响应时间 B", "Medium (B)";
    FilterSlow => "响应时间 C", "Slow (C)";
    FilterRefresh => "读取记录", "Load history";
    FrontPort => "直连检查 TCP 端口", "Direct TCP test";
    FrontBusy => "请稍后再检查端口", "Wait 3 seconds between port tests";
    FrontConnect => "启用保护并连接检查", "Protect, connect & check";
    FrontCheck => "检查当前连接", "Check active connection";
    FrontPick => "请先选择加速节点", "Select an accelerator first";
    FrontDirect => "检查端口会在未受保护时直接连接所选节点。", "The port test contacts the selected node directly without protection.";
    FrontReady => "第 5 步连接后自动检查出口。", "Step 5 checks the exit after connecting.";
    FrontChecking => "正在检查所选节点…", "Checking selected node…";
    FrontReachable => "TCP 连接成功，出口未检查", "TCP connected. Exit untested.";
    FrontUnreachable => "TCP 连接失败或超时", "TCP connection failed or timed out";
    FrontUnsupported => "此节点不支持 TCP 端口检查", "This node does not support a TCP port test";
    FrontUnavailable => "无法检查此节点，请确认守卫状态和节点选择", "Check unavailable. Verify protection and the selected node.";
    FrontNotActive => "当前连接未使用所选节点", "This node is not in use by the active connection";
    FilterWaiting => "正在读取", "Reading results";
    FilterFailed => "上次检查失败", "Last check failed";
    FilterUnknown => "未检查", "Not checked";
    FilterEmpty => "没有可用记录。连接后检查出口。", "No matching results. Connect and check the exit.";
    FilterError => "无法读取检查结果", "Could not read check results";
    FilterHint => "上次出口检查 · 响应时间 A < B < C", "Last exit check · fastest A to slowest C";

    // Step 5: summary, then the fixed main button.
    FrReadyTitle => "准备就绪", "Ready";
    FrAccelNone => "不使用（直连 VPS）", "None (straight to the VPS)";
    FrAccelSavedShort => "订阅已保存 · 本次直连 VPS", "Subscription saved · straight to the VPS this time";
}

impl Key {
    /// Text in `lang`.
    pub fn text(self, lang: Lang) -> &'static str {
        match lang {
            Lang::Zh => self.zh(),
            Lang::En => self.en(),
        }
    }
}

/// Words that must never appear in the UI (spec §7 "文案禁词" and the
/// over-promises it lists), Chinese.
pub const BANNED_ZH: &[&str] = &[
    "匿名",
    "隐身",
    "不可追踪",
    "你在某国",
    "国旗",
    "解锁流媒体",
    "流媒体",
    "住宅",
    "干净 IP",
    "干净IP",
    "干净",
    "已加密",
    "确保安全",
    "绕过安全策略",
    "防泄漏",
];

/// English equivalents (matched case-insensitively).
pub const BANNED_EN: &[&str] = &[
    "anonym",
    "invisible",
    "stealth",
    "untraceable",
    "you are in",
    "flag",
    "unblock",
    "streaming",
    "residential",
    "clean ip",
    "encrypted",
    "ensure",
    "guarantee",
    "bypass",
    "leak",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn state_keys() -> [Key; 4] {
        [
            Key::StateUnprotected,
            Key::StateConnecting,
            Key::StateProtected,
            Key::StateBlocked,
        ]
    }

    #[test]
    fn every_key_has_both_languages() {
        for k in Key::ALL {
            assert!(!k.zh().trim().is_empty(), "{k:?} zh");
            assert!(!k.en().trim().is_empty(), "{k:?} en");
        }
    }

    #[test]
    fn banned_words_have_zero_hits() {
        for k in Key::ALL {
            for (lang, text) in [("zh", k.zh()), ("en", k.en())] {
                let lower = text.to_lowercase();
                for w in BANNED_ZH {
                    assert!(!text.contains(w), "{k:?} {lang} contains {w}");
                }
                for w in BANNED_EN {
                    assert!(!lower.contains(w), "{k:?} {lang} contains {w}");
                }
                // No flags (regional indicator symbols) or other emoji.
                assert!(
                    !text
                        .chars()
                        .any(|c| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
                            || ('\u{1F300}'..='\u{1FAFF}').contains(&c)),
                    "{k:?} {lang} contains an emoji"
                );
            }
        }
    }

    #[test]
    fn disconnected_is_never_a_state_name() {
        for k in state_keys() {
            assert!(!k.zh().contains("断开"), "{k:?}");
            assert!(!k.en().to_lowercase().contains("disconnect"), "{k:?}");
        }
        // 「已断开」 only ever appears as part of 「你已断开」 (a reason).
        for k in Key::ALL {
            let zh = k.zh();
            let total = zh.matches("已断开").count();
            let in_reason = zh.matches("你已断开").count();
            assert_eq!(total, in_reason, "{k:?}: 「已断开」 used on its own");
            assert_ne!(zh.trim(), "已断开", "{k:?}");
            assert_ne!(k.en().trim().to_lowercase(), "disconnected", "{k:?}");
        }
    }

    #[test]
    fn main_button_texts_are_fixed_by_the_spec() {
        assert_eq!(Key::BtnEnableConnect.zh(), "先启用保护，再连接");
        assert_eq!(Key::BtnDisconnect.zh(), "断开");
        assert_eq!(Key::HintDisconnect.zh(), "断开后将保持阻断");
        assert_eq!(Key::BtnRetry.zh(), "重试连接");
        assert_eq!(Key::BtnReconnect.zh(), "重新连接");
        assert_eq!(Key::ReasonConnectFailed.zh(), "链路失败");
        assert_eq!(Key::ReasonUserDisconnected.zh(), "你已断开");
        assert_eq!(Key::ReasonSuffix.zh(), "公网保持阻断，不会改走直连");
        assert_eq!(Key::UnlockAck.zh(), "我知道此时公网不再经 VPS，保护已关闭");
        assert_eq!(Key::UnlockConfirm.zh(), "解除保护");
        assert_eq!(Key::UnlockCancel.zh(), "取消，保持阻断");
        assert_eq!(Key::FooterProtected.zh(), "你的 VPS 运营方可以看到出口流量");
        assert!(Key::TraySubExit
            .zh()
            .contains("阻断在关机、重启或崩溃后仍保持"));
        assert_eq!(Key::TraySubDisconnect.zh(), "断开后保持阻断");
        assert_eq!(Key::TraySubCheck.zh(), "经当前隧道验证");
        assert_eq!(Key::CheckNoUrl.zh(), "无法检查；不会改用第三方");
    }

    #[test]
    fn first_run_fixed_texts() {
        assert_eq!(Key::FrInstall.zh(), "安装并授权");
        assert_eq!(Key::FrGuardTitle.zh(), "安装守卫并授予管理员权限");
        assert_eq!(Key::FrPromiseTitle.zh(), "承诺与非承诺");
        assert_eq!(Key::FrUnderstood.zh(), "我已了解，继续");
        assert_eq!(Key::FrExitTitle.zh(), "从文件导入出口");
        assert_eq!(Key::FrSkipAccel.zh(), "跳过，直接连 VPS");
        assert_eq!(Key::FrReadyTitle.zh(), "准备就绪");
        // The non-promise names the VPS operator, as on the protected footer.
        assert!(Key::FrNot1.zh().contains(Key::FooterProtected.zh()));
        // Step 3 has no input box and never mentions a subscription.
        for k in [Key::FrExitTitle, Key::FrExitBody] {
            assert!(!k.zh().contains("订阅"), "{k:?}");
        }
    }

    #[test]
    fn panel_and_meta_fixed_texts() {
        assert_eq!(Key::AccelNone.zh(), "不使用加速（直连 VPS）");
        assert_eq!(Key::AccelExperimental.zh(), "实验");
        assert_eq!(Key::AccelExperimental.en(), "Experimental");
        assert_eq!(Key::FrChooseAgain.zh(), "重新导入文件");
        assert_eq!(Key::RowLandingSource.zh(), "从文件导入");
        assert_eq!(Key::RowAccelSource.zh(), "从订阅获取");
        assert_eq!(Key::CardUnchecked.zh(), "未检测");
        assert_eq!(Key::CardUnconfirmed.zh(), "未确认");
        assert_eq!(Key::CardEstimate.zh(), "这只是估计，不能证明所在国家");
        // Both subscription-failure texts say there is no fallback to direct.
        for k in [Key::SubFailed, Key::SubFailedNote] {
            assert!(k.zh().contains("不会改走直连"), "{k:?}");
            assert!(k.zh().contains("继续用上次节点"), "{k:?}");
            assert!(
                k.en().contains("no fallback to a direct connection"),
                "{k:?}"
            );
        }
        // The exit panel never mentions a subscription or a check address.
        for k in [Key::ExitPanelTitle, Key::ExitPanelBody, Key::ExitPanelNext] {
            assert!(
                !k.zh().contains("订阅") && !k.zh().contains("检查地址"),
                "{k:?}"
            );
        }
        // The masked link shows the scheme only.
        assert_eq!(crate::model::MASKED_SUB_URL, "https://•••");
    }

    #[test]
    fn title_is_kuabu_first_then_nextfo_in_both_languages() {
        for lang in [Lang::Zh, Lang::En] {
            assert_eq!(Key::TitleMain.text(lang), "跨步");
            assert_eq!(Key::TitleSmall.text(lang), "Nextfo");
        }
        assert_eq!(Lang::default(), Lang::Zh);
        assert_eq!(Lang::Zh.toggled(), Lang::En);
        assert_eq!(Lang::En.toggled(), Lang::Zh);
    }

    #[test]
    fn copy_holds_no_addresses() {
        for k in Key::ALL {
            for text in [k.zh(), k.en()] {
                let digits_and_dots = text
                    .split_whitespace()
                    .any(|w| w.chars().filter(|c| *c == '.').count() >= 3);
                assert!(!digits_and_dots, "{k:?}: looks like an address");
                assert!(!text.contains("://"), "{k:?}: contains a URL");
            }
        }
    }
}
