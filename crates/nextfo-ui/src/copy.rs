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
    BtnRetry => "重试连接", "Retry connection";
    BtnReconnect => "重新连接", "Reconnect";
    BtnRefresh => "重新读取状态", "Read status again";
    HintDisconnect => "断开后将保持阻断", "The block stays after you disconnect";
    HintBlocked => "保护保持开启；恢复普通上网请用紧急解除", "Protection stays on; use Emergency unlock to return to normal internet";

    // Landing / acceleration rows.
    RowLanding => "落地", "Landing";
    RowLandingSource => "从文件导入", "Imported from a file";
    RowAccel => "加速", "Acceleration";
    RowAccelSource => "从订阅获取", "From a subscription";
    RowEmpty => "—", "—";

    // Secondary actions (last row).
    ActImportExit => "导入出口文件", "Import exit file";
    ActAccel => "加速订阅", "Subscription";
    ActCheck => "检查", "Check";
    ActLogDir => "日志文件夹", "Log folder";
    ActUnlock => "紧急解除", "Emergency unlock";

    // Protected window footer.
    FooterProtected => "你的 VPS 运营方可以看到出口流量", "Your VPS operator can see your exit traffic";

    // Service pipe not reachable (not a resident state).
    ServiceUnreachable => "未连接到守卫服务", "Guard service not reachable";
    ServiceUnreachableLine => "阻断由服务维持，与本界面是否打开无关", "The block is kept by the service, whether or not this window is open";

    // Check result line (protected only).
    CheckPassed => "检查通过：出口是你的落地", "Check passed: the exit is your landing";
    CheckFailed => "检查未通过：出口不是你的落地", "Check failed: the exit is not your landing";
    CheckNoUrl => "无法检查；不会改用第三方", "Cannot check; no third-party fallback";
    CheckIncomplete => "检查未完成", "Check did not complete";

    // Errors from a command (fixed texts; service messages are not shown).
    ErrUnreachable => "无法连接守卫服务", "Cannot reach the guard service";
    ErrNeedsAdmin => "此操作需要以管理员身份运行界面", "This needs the window to run as administrator";
    ErrNothingToRetry => "还没有可重试的连接", "Nothing to retry yet";
    ErrRejected => "服务未执行此操作", "The service did not do this";

    // Emergency unlock overlay.
    UnlockTitle => "紧急解除", "Emergency unlock";
    UnlockBody => "解除后，公网不再经你的 VPS，直接走普通网络，直到你再次连接。", "After unlocking, public traffic no longer goes through your VPS; it uses your normal network until you connect again.";
    UnlockAck => "我知道此时公网不再经 VPS，保护已关闭", "I understand public traffic no longer goes through the VPS and protection is off";
    UnlockCancel => "取消，保持阻断", "Cancel, keep the block";
    UnlockConfirm => "解除保护", "Turn off protection";
    UnlockNeedAck => "请先勾选上方确认，才能解除保护", "Tick the confirmation above before turning off protection";

    // Tray menu and the small lines under its items.
    TrayOpen => "打开主窗", "Open window";
    TrayUpdateSub => "更新加速订阅", "Update subscription";
    TrayUnlock => "紧急解除…", "Emergency unlock…";
    TrayExit => "退出", "Exit";
    TraySubDisconnect => "断开后保持阻断", "The block stays after you disconnect";
    TraySubCheck => "经当前隧道验证", "Verified through the current tunnel";
    TraySubExit => "仅关闭界面，阻断在关机、重启或崩溃后仍保持", "Closes only this window; the block stays after shutdown, restart or a crash";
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
