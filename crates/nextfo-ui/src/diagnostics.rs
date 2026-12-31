//! Safe bilingual diagnostics. Never formats instance IDs or wire strings.
use crate::copy::{Key, Lang};
use nextfo_service::diagnostic_client::{Compatibility, DiagnosticRead, ReadFailure};
use nextfo_service::diagnostics::*;
use nextfo_service::protocol::{ServiceCheck, SessionState};

fn text(lang: Lang, pair: (&str, &str)) -> String {
    match lang {
        Lang::Zh => pair.0,
        Lang::En => pair.1,
    }
    .into()
}
macro_rules! labels {
    ($name:ident, $ty:ident, {$($variant:ident => $zh:literal, $en:literal;)*}) => {
        fn $name(value: $ty, lang: Lang) -> String { text(lang, match value { $($ty::$variant => ($zh, $en),)* }) }
    };
}
labels!(service, ServiceCheck, {
    Ok => "服务已应答", "Service replied";
    AuditDegraded => "审计记录降级", "Audit degraded";
});
labels!(guard, GuardObservation, {
    Clean => "保护未开启", "Guard off";
    Blocking => "正在阻断", "Blocking";
    ObjectsPresent => "存在守卫对象，未确认阻断", "Guard objects present; blocking unconfirmed";
    Unreadable => "守卫状态不可读", "Guard unreadable";
});
labels!(session, DiagnosticSession, {
    Idle => "无可用会话", "No usable session";
    Active => "服务报告会话已建立（非健康证明）", "Established per service (not health proof)";
    Connecting => "连接进行中", "Connection in progress";
    CleanupPending => "资源待清理", "Resource cleanup pending";
});
labels!(process, ProcessObservation, {
    Unknown => "进程状态未确认", "Process state unconfirmed";
    NotStarted => "尚无进程启动记录", "No process startup recorded";
    Running => "观测到进程仍在运行", "Child process observed running";
    Exited => "已确认进程退出", "Child exit confirmed";
});
labels!(freshness, Freshness, {
    Current => "同代次采集，非实时健康证明", "Same-generation capture, not live health";
    Stale => "证据已变化，请重新读取", "Evidence changed; read again";
    IdentityUnavailable => "实例身份未确认，不判定健康", "Instance identity unavailable; health unconfirmed";
    ObservationUnavailable => "缺少被动观测", "Passive observation unavailable";
});
labels!(tun, TunEvidence, {
    Unknown => "TUN 记录未确认", "TUN evidence unknown";
    NotStarted => "尚无 TUN 启动记录", "No TUN startup recorded";
    RecordedReady => "仅启动记录：TUN 步骤曾完成", "Recorded TUN startup completed earlier";
    RecordedIncomplete => "仅启动记录：TUN 步骤未完成", "Recorded incomplete TUN startup";
    RestorePending => "TUN 或路由待恢复", "TUN or routes restore pending";
});
labels!(dns, DnsEvidence, {
    Unknown => "DNS 记录未确认", "DNS evidence unknown";
    NotApplied => "未记录跨步修改 DNS", "No Nextfo DNS write recorded";
    RecordedApplied => "仅设置记录：曾完成 DNS 设置", "Recorded DNS setup completed earlier";
    RestorePending => "DNS 待恢复", "DNS restore pending";
});
labels!(failure_stage, FailureStage, {
    Prepare => "前期准备", "Preparation";
    Guard => "守卫", "Guard";
    Tun => "TUN 健康检查", "TUN health check";
    Dns => "设置 DNS", "DNS setup";
    Connect => "建立连接", "Connection";
    Restore => "恢复资源", "Resource recovery";
    DataPlane => "数据面", "Dataplane";
    Generation => "会话代次", "Session generation";
});
labels!(failure_kind, FailureKind, {
    Failed => "失败", "Failed";
    Unsupported => "此项不支持", "Unsupported operation";
    Cancelled => "已取消", "Cancelled";
    Deadline => "预算已到期", "Deadline reached";
    Exited => "确认进程退出", "Process exit confirmed";
    Exhausted => "代次不可继续", "Generation exhausted";
    Unknown => "结果未确认", "Outcome unconfirmed";
});
labels!(compatibility, Compatibility, {
    ExplicitUnsupported => "服务明确表示不支持", "Service explicitly reports unsupported";
    Unconfirmed => "兼容性尚未确认", "Compatibility unconfirmed";
});
fn failure(value: &ReadFailure, lang: Lang) -> String {
    use nextfo_service::client::{FailureKind as K, FailureStage as S};
    match value {
        ReadFailure::Rejected(code) => format!(
            "{} ({})",
            crate::model::Failure::Rejected(*code).key().text(lang),
            crate::model::error_code_name(*code)
        ),
        ReadFailure::Transport(f) => {
            let stage = text(
                lang,
                match f.stage {
                    S::Open => ("打开服务管道", "Open service pipe"),
                    S::Hello => ("协议握手", "Handshake"),
                    S::Write => ("发送请求", "Send request"),
                    S::Flush => ("完成发送", "Complete send"),
                    S::Read => ("读取回复", "Read reply"),
                    S::Decode => ("校验回复", "Validate reply"),
                },
            );
            let kind = text(
                lang,
                match f.kind {
                    K::Busy => ("服务忙", "Service busy"),
                    K::Unreachable => ("服务不可达", "Service unreachable"),
                    K::Timeout => ("预算已到期", "Deadline reached"),
                    K::Protocol => ("回复无效", "Invalid reply"),
                },
            );
            format!("{stage} / {kind}")
        }
    }
}
pub fn rows(read: Option<&DiagnosticRead>, lang: Lang) -> Vec<(Key, String)> {
    match read {
        None => vec![],
        Some(DiagnosticRead::Detailed(r)) => vec![
            (Key::DiagService, service(r.service, lang)),
            (Key::DiagGuard, guard(r.guard, lang)),
            (Key::DiagSession, session(r.session, lang)),
            (Key::DiagProcess, process(r.process, lang)),
            (Key::DiagFreshness, freshness(r.freshness, lang)),
            (Key::DiagTun, tun(r.tun, lang)),
            (Key::DiagDns, dns(r.dns, lang)),
            (
                Key::DiagPending,
                (if r.cleanup_pending {
                    Key::DiagYes
                } else {
                    Key::DiagNo
                })
                .text(lang)
                .into(),
            ),
            (
                Key::DiagFailure,
                r.last_failure
                    .map(|f| {
                        format!(
                            "{} / {}",
                            failure_stage(f.stage, lang),
                            failure_kind(f.kind, lang)
                        )
                    })
                    .unwrap_or_else(|| Key::DiagNone.text(lang).into()),
            ),
        ],
        Some(DiagnosticRead::Fallback {
            compatibility: compat,
            diagnostic_failure,
            status,
        }) => {
            let mut rows = vec![
                (Key::DiagCompatibility, compatibility(*compat, lang)),
                (Key::DiagFailure, failure(diagnostic_failure, lang)),
            ];
            match status {
                Ok(s) => {
                    let state = match s.session {
                        SessionState::Idle => session(DiagnosticSession::Idle, lang),
                        SessionState::Connected => session(DiagnosticSession::Active, lang),
                    };
                    rows.push((
                        Key::DiagLegacy,
                        format!(
                            "{state} / {}",
                            crate::model::Resident::from(s.ui).word().text(lang)
                        ),
                    ));
                    rows.push((Key::DiagGuard, guard(s.guard, lang)));
                }
                Err(f) => rows.push((Key::DiagLegacy, failure(f, lang))),
            }
            rows
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_new_enum_values_have_readable_bilingual_fixed_copy() {
        macro_rules! check { ($f:ident, [$($v:expr),+]) => { for value in [$($v),+] { let zh = $f(value, Lang::Zh); let en = $f(value, Lang::En); assert!(!zh.is_empty() && !en.is_empty()); assert_ne!(zh, en); assert!(zh.chars().any(|c| !c.is_ascii())); } }; }
        check!(service, [ServiceCheck::Ok, ServiceCheck::AuditDegraded]);
        check!(
            guard,
            [
                GuardObservation::Clean,
                GuardObservation::Blocking,
                GuardObservation::ObjectsPresent,
                GuardObservation::Unreadable
            ]
        );
        check!(
            session,
            [
                DiagnosticSession::Idle,
                DiagnosticSession::Active,
                DiagnosticSession::Connecting,
                DiagnosticSession::CleanupPending
            ]
        );
        check!(
            process,
            [
                ProcessObservation::Unknown,
                ProcessObservation::NotStarted,
                ProcessObservation::Running,
                ProcessObservation::Exited
            ]
        );
        check!(
            freshness,
            [
                Freshness::Current,
                Freshness::Stale,
                Freshness::IdentityUnavailable,
                Freshness::ObservationUnavailable
            ]
        );
        check!(
            tun,
            [
                TunEvidence::Unknown,
                TunEvidence::NotStarted,
                TunEvidence::RecordedReady,
                TunEvidence::RecordedIncomplete,
                TunEvidence::RestorePending
            ]
        );
        check!(
            dns,
            [
                DnsEvidence::Unknown,
                DnsEvidence::NotApplied,
                DnsEvidence::RecordedApplied,
                DnsEvidence::RestorePending
            ]
        );
        check!(
            failure_stage,
            [
                FailureStage::Prepare,
                FailureStage::Guard,
                FailureStage::Tun,
                FailureStage::Dns,
                FailureStage::Connect,
                FailureStage::Restore,
                FailureStage::DataPlane,
                FailureStage::Generation
            ]
        );
        check!(
            failure_kind,
            [
                FailureKind::Failed,
                FailureKind::Unsupported,
                FailureKind::Cancelled,
                FailureKind::Deadline,
                FailureKind::Exited,
                FailureKind::Exhausted,
                FailureKind::Unknown
            ]
        );
        check!(
            compatibility,
            [
                Compatibility::ExplicitUnsupported,
                Compatibility::Unconfirmed
            ]
        );
    }
    #[test]
    fn rows_do_not_echo_instance_or_legacy_error_bodies() {
        use nextfo_service::{
            diagnostic_client::SafeStatus,
            protocol::{ErrorCode, StatusReport, UiState},
        };
        let read = crate::model::tests::diagnostic(9, 7);
        let safe: SafeStatus = StatusReport {
            check_url_present: None,
            session: SessionState::Idle,
            guard: None,
            guard_error: Some("SENSITIVE_UUID_HOST_KEY_PATH".into()),
            ui: UiState::Unprotected,
            revision: 1,
            audit_degraded: false,
        }
        .into();
        let legacy = DiagnosticRead::Fallback {
            compatibility: Compatibility::Unconfirmed,
            diagnostic_failure: ReadFailure::Rejected(ErrorCode::BadRequest),
            status: Ok(safe),
        };
        for lang in [Lang::Zh, Lang::En] {
            for read in [&read, &legacy] {
                let output = format!("{:?}", rows(Some(read), lang));
                assert!(!output.contains("SENSITIVE") && !output.contains("090909"));
                assert!(!nextfo_service::audit::contains_ip_like(&output));
            }
        }
    }
    #[test]
    fn transport_failures_are_bilingual_and_preserve_fixed_stage() {
        use nextfo_service::client::{ClientFailure, FailureKind as K, FailureStage as S};
        for stage in [S::Open, S::Hello, S::Write, S::Flush, S::Read, S::Decode] {
            for kind in [K::Busy, K::Unreachable, K::Timeout, K::Protocol] {
                let failure_value = ReadFailure::Transport(ClientFailure {
                    stage,
                    kind,
                    outcome_unknown: false,
                });
                assert_ne!(
                    failure(&failure_value, Lang::Zh),
                    failure(&failure_value, Lang::En)
                );
            }
        }
    }
    #[test]
    fn cleanup_policy_and_consent_explicitly_warn_about_inherited_release_effect() {
        assert!(Key::DiagPolicy.zh().contains("可能解除保护"));
        assert!(Key::DiagPolicy.en().contains("may release protection"));
        assert!(Key::DiagCleanupConsent
            .zh()
            .contains("可能按原策略解除保护"));
        assert!(Key::DiagCleanupConsent
            .en()
            .contains("may release protection"));
    }
}
