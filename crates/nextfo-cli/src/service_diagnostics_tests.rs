use super::*;
use nextfo_service::diagnostic_client::{SafeStatus, ReadFailure};
use nextfo_service::diagnostics as d;
use nextfo_service::protocol::{ServiceCheck, SessionState, StatusReport, UiState, ErrorCode};

fn report(freshness: Freshness) -> d::DiagnosticReport {
    d::DiagnosticReport { service: ServiceCheck::Ok, stamp: Some(d::SnapshotStamp { instance: d::InstanceId::from_bytes([9; 16]), generation: 1 }), freshness,
        guard: d::GuardObservation::Blocking, session: d::DiagnosticSession::Active, cleanup_pending: false, process: d::ProcessObservation::Running,
        tun: d::TunEvidence::RecordedReady, dns: d::DnsEvidence::RecordedApplied, last_failure: None }
}

#[test]
fn recorded_and_current_do_not_claim_live_health_or_print_identity() {
    for freshness in [Freshness::Current, Freshness::Stale, Freshness::IdentityUnavailable, Freshness::ObservationUnavailable] {
        let read = DiagnosticRead::Detailed(report(freshness));
        let output = format(&read);
        assert!(output.contains("Recorded setup is historical completion"));
        assert!(output.contains("No active probe was requested"));
        assert!(!output.contains("090909") && !output.contains("healthy"));
        assert!(output.contains("RecordedReady") && output.contains("RecordedApplied"));
        if freshness == Freshness::Current { assert!(output.contains("same-generation capture; not live health")); }
        if freshness == Freshness::Stale || freshness == Freshness::IdentityUnavailable { assert!(output.contains("evidence unavailable")); }
        assert!(!nextfo_service::audit::contains_ip_like(&output));
    }
}

#[test]
fn fallback_discards_raw_guard_error_in_helper_debug_and_cli_output() {
    let status: SafeStatus = StatusReport { check_url_present: None, session: SessionState::Idle, guard: Some(nextfo_service::protocol::GuardSummary { provider_present: false, sublayer_present: false, permit_filters: 0, block_filters: 0 }), guard_error: Some("SENSITIVE_NODE_URL_UUID_PATH".into()), audit_degraded: false, ui: UiState::Unprotected, revision: 2 }.into();
    assert_eq!(status.guard, d::GuardObservation::Unreadable);
    for compatibility in [Compatibility::Unconfirmed, Compatibility::ExplicitUnsupported] {
        let read = DiagnosticRead::Fallback { compatibility, diagnostic_failure: ReadFailure::Rejected(ErrorCode::BadRequest), status: Ok(status.clone()) };
        let output = format(&read);
        assert!(!output.contains("SENSITIVE") && !format!("{read:?}").contains("SENSITIVE"));
        assert!(output.contains("not current tunnel-health evidence"));
        assert!(!nextfo_service::audit::contains_ip_like(&output));
        if compatibility == Compatibility::Unconfirmed { assert!(!output.contains("unsupported")); }
    }
}

#[test]
fn diagnose_parses_and_help_is_read_only_without_dispatching() {
    use clap::{CommandFactory, Parser};
    let cli = crate::Cli::try_parse_from(["nextfo-cli", "service", "diagnose"]).unwrap();
    assert!(matches!(cli.command, Some(crate::Command::Service { action: crate::service_cmd::ServiceCommand::Diagnose })));
    assert!(crate::help_text().contains("service diagnose"));
    let mut command = crate::Cli::command();
    let help = command.find_subcommand_mut("service").unwrap().find_subcommand_mut("diagnose").unwrap().render_long_help().to_string();
    assert!(help.contains("Read-only") && help.contains("4 seconds"));
    assert!(crate::Cli::try_parse_from(["nextfo-cli", "service", "diagnose", "--egress"]).is_err());
}
