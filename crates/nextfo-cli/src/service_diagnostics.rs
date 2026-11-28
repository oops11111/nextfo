use nextfo_service::diagnostic_client::{Compatibility, DiagnosticRead, ReadFailure};
use nextfo_service::diagnostics::Freshness;
use std::process::ExitCode;

fn failure(error: &ReadFailure) -> String {
    match error {
        ReadFailure::Rejected(code) => format!("rejected:{code:?}"),
        ReadFailure::Transport(f) => format!("transport:{:?}:{:?}", f.stage, f.kind),
    }
}
pub(super) fn format(read: &DiagnosticRead) -> String {
    match read {
        DiagnosticRead::Detailed(r) => {
            let freshness = match r.freshness {
                Freshness::Current => "current (same-generation capture; not live health)",
                Freshness::Stale => "stale (evidence unavailable)",
                Freshness::IdentityUnavailable => "identity_unavailable (evidence unavailable)",
                Freshness::ObservationUnavailable => "observation_unavailable",
            };
            let last = r
                .last_failure
                .map_or_else(|| "none".into(), |f| format!("{:?}:{:?}", f.stage, f.kind));
            format!("NextfoGuard diagnostics: detailed\nfreshness: {freshness}\nservice: {:?}\nguard: {:?}\nsession: {:?}\ncleanup_pending: {}\nprocess: {:?}\ntun: {:?}\ndns: {:?}\nlast_failure: {last}\nRecorded setup is historical completion, not current adapter/DNS health. No active probe was requested.", r.service, r.guard, r.session, r.cleanup_pending, r.process, r.tun, r.dns)
        }
        DiagnosticRead::Fallback {
            compatibility,
            diagnostic_failure,
            status,
        } => {
            let compatibility = match compatibility {
                Compatibility::ExplicitUnsupported => "unsupported (explicit service rejection)",
                Compatibility::Unconfirmed => "unconfirmed",
            };
            let status = match status {
                Ok(s) => format!("legacy session: {:?}\nlegacy guard: {:?}\nlegacy ui: {}\naudit_degraded: {}\nLegacy status is not current tunnel-health evidence.", s.session, s.guard, super::ui_text(&s.ui), s.audit_degraded),
                Err(error) => format!("legacy status: unavailable ({})", failure(error)),
            };
            format!("NextfoGuard diagnostics compatibility: {compatibility}\ndiagnostic failure: {}\n{status}", failure(diagnostic_failure))
        }
    }
}
pub(super) fn run() -> ExitCode {
    let read = nextfo_service::diagnostic_client::diagnose(&super::client_name());
    println!("{}", format(&read));
    if matches!(read, DiagnosticRead::Detailed(_)) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

#[cfg(test)]
mod tests {
    include!("service_diagnostics_tests.rs");
}
