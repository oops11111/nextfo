//! `nextfo-cli service install|uninstall|status|disconnect` and the
//! `--via-service` client mode (`guard status`, `guard unlock`, `connect`).
//!
//! The service is the `nextfo-service` crate: a LocalSystem Windows service
//! (`NextfoGuard`) that serves `\\.\pipe\NextfoGuard`. Its executable is this
//! binary, started by the SCM as `nextfo-cli service run` (hidden).
//!
//! Stopping or uninstalling the service never unlocks: the WFP block stays
//! until `guard unlock --i-understand` (directly or `--via-service`).

use std::process::ExitCode;

use clap::Subcommand;
use nextfo_service::protocol::{ConnectParams, Request, Response, StatusReport, UNLOCK_CONFIRM};
use nextfo_service::{ClientError, PIPE_NAME};

/// Acknowledgement for `service install` / `service uninstall`.
pub(crate) const SERVICE_ACK_HINT: &str = "service install / uninstall changes the system service configuration (LocalSystem service `NextfoGuard`, Administrator). Stopping or removing it does NOT unlock the WFP guard. Re-run with --i-understand.";

#[derive(Subcommand, Debug)]
pub(crate) enum ServiceCommand {
    /// Register and start the NextfoGuard service (LocalSystem, auto-start,
    /// after BFE). Administrator. Requires --i-understand.
    Install {
        /// Acknowledge the system service change.
        #[arg(long)]
        i_understand: bool,
    },
    /// Stop and delete the NextfoGuard service. The WFP block stays.
    /// Administrator. Requires --i-understand.
    Uninstall {
        /// Acknowledge the system service change.
        #[arg(long)]
        i_understand: bool,
    },
    /// Show whether the service is installed and running (read-only).
    Status,
    /// Ask the service to stop its session. The WFP block stays unless the
    /// session was started with --unlock-on-exit.
    Disconnect,
    /// Service entry point used by the SCM. Not for interactive use.
    #[command(hide = true)]
    Run,
}

/// The install / uninstall gate, checked before any SCM call.
pub(crate) fn service_ack(i_understand: bool) -> Result<(), &'static str> {
    if i_understand {
        Ok(())
    } else {
        Err(SERVICE_ACK_HINT)
    }
}

pub(crate) fn run(cmd: ServiceCommand) -> ExitCode {
    match cmd {
        ServiceCommand::Install { i_understand } => {
            if let Err(msg) = service_ack(i_understand) {
                eprintln!("nextfo-cli: {msg}");
                return ExitCode::from(2);
            }
            imp::install()
        }
        ServiceCommand::Uninstall { i_understand } => {
            if let Err(msg) = service_ack(i_understand) {
                eprintln!("nextfo-cli: {msg}");
                return ExitCode::from(2);
            }
            imp::uninstall()
        }
        ServiceCommand::Status => imp::status(),
        ServiceCommand::Disconnect => via_disconnect(),
        ServiceCommand::Run => imp::run_service(),
    }
}

#[cfg(windows)]
mod imp {
    use std::process::ExitCode;

    use nextfo_service::windows::scm::{self, InstalledState};

    pub(super) fn install() -> ExitCode {
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("nextfo-cli: cannot locate this executable: {e}");
                return ExitCode::from(1);
            }
        };
        match scm::install(&exe) {
            Ok(()) => {
                println!(
                    "service NextfoGuard installed (LocalSystem, auto-start) and started; pipe {}",
                    super::PIPE_NAME
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("nextfo-cli: service install failed (Administrator required): {e}");
                ExitCode::from(1)
            }
        }
    }

    pub(super) fn uninstall() -> ExitCode {
        match scm::uninstall() {
            Ok(deleted) => {
                if deleted {
                    println!("service NextfoGuard removed.");
                } else {
                    println!("service NextfoGuard marked for deletion.");
                }
                println!("the WFP guard was NOT unlocked; use `nextfo-cli guard unlock --i-understand` if needed.");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("nextfo-cli: service uninstall failed (Administrator required): {e}");
                ExitCode::from(1)
            }
        }
    }

    pub(super) fn status() -> ExitCode {
        match scm::query() {
            Ok(InstalledState::NotInstalled) => {
                println!("service NextfoGuard: not installed");
                ExitCode::SUCCESS
            }
            Ok(InstalledState::Installed(state)) => {
                println!("service NextfoGuard: installed, {state:?}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("nextfo-cli: cannot query the service: {e}");
                ExitCode::from(1)
            }
        }
    }

    pub(super) fn run_service() -> ExitCode {
        match nextfo_service::windows::service::run_dispatcher() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!(
                    "nextfo-cli: `service run` is started by the Service Control Manager only: {e}"
                );
                ExitCode::from(1)
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::process::ExitCode;

    fn windows_only() -> ExitCode {
        eprintln!("nextfo-cli: the Nextfo Guard service is only supported on Windows.");
        ExitCode::from(1)
    }

    pub(super) fn install() -> ExitCode {
        windows_only()
    }

    pub(super) fn uninstall() -> ExitCode {
        windows_only()
    }

    pub(super) fn status() -> ExitCode {
        windows_only()
    }

    pub(super) fn run_service() -> ExitCode {
        windows_only()
    }
}

fn client_name() -> String {
    format!("nextfo-cli {}", env!("CARGO_PKG_VERSION"))
}

fn unreachable_hint(e: &std::io::Error) -> String {
    format!(
        "cannot reach the Nextfo Guard service on {PIPE_NAME}: {e}. Is it installed and running? See `nextfo-cli service status`."
    )
}

/// Opens the pipe, says hello, sends one request.
fn call(request: Request) -> Result<Response, (u8, String)> {
    let mut client =
        nextfo_service::client::connect_pipe().map_err(|e| (1, unreachable_hint(&e)))?;
    client
        .hello(&client_name())
        .map_err(|e| (1, e.to_string()))?;
    client.call(request).map_err(|e| match e {
        ClientError::Rejected(err) => (1, refusal_text(&err)),
        other => (1, other.to_string()),
    })
}

fn finish(result: Result<Response, (u8, String)>, ok: impl FnOnce(Response)) -> ExitCode {
    match result {
        Ok(r) => {
            ok(r);
            ExitCode::SUCCESS
        }
        Err((code, msg)) => {
            eprintln!("nextfo-cli: {msg}");
            ExitCode::from(code)
        }
    }
}

/// Text for a refused request; adds a hint for the elevation tier.
pub(crate) fn refusal_text(err: &nextfo_service::ProtocolError) -> String {
    let mut text = format!("service refused: {err}");
    if err.code == nextfo_service::ErrorCode::ForbiddenNotElevatedAdmin {
        text.push_str(
            "\nRun this from an elevated prompt (Run as administrator). The WFP block was not changed.",
        );
    }
    text
}

pub(crate) fn format_status(s: &StatusReport) -> String {
    let mut out = format!("session: {:?}\n", s.session).to_lowercase();
    match (&s.guard, &s.guard_error) {
        (Some(g), _) if g.is_clean() => out.push_str("guard: no Nextfo WFP objects (guard off)"),
        (Some(g), _) => out.push_str(&format!(
            "guard: Nextfo fail-closed filters installed (permit {}, block {}). This is a block, not proof the tunnel is up.",
            g.permit_filters, g.block_filters
        )),
        (None, Some(e)) => out.push_str(&format!("guard: unreadable ({e})")),
        (None, None) => out.push_str("guard: unknown"),
    }
    if s.audit_degraded {
        out.push_str("\naudit: DEGRADED (the service audit log is not being written; see the service event log / log directory ACL)");
    }
    out
}

/// `guard status --via-service`.
pub(crate) fn via_status() -> ExitCode {
    finish(call(Request::Status), |r| match r {
        Response::Status { status } => println!("{}", format_status(&status)),
        other => println!("{other:?}"),
    })
}

/// `guard unlock --i-understand --via-service`. The acknowledgement is
/// checked before the pipe is opened; the request carries it as `confirm`.
pub(crate) fn via_unlock(i_understand: bool) -> ExitCode {
    if let Err(e) = nextfo_guard::require_acknowledgement(i_understand) {
        eprintln!("nextfo-cli: {e}");
        return ExitCode::from(2);
    }
    finish(
        call(Request::Unlock {
            confirm: UNLOCK_CONFIRM.to_string(),
        }),
        |r| {
            if let Response::Unlocked {
                filters_deleted, ..
            } = r
            {
                println!("emergency unlock via service: {filters_deleted} filter(s) deleted");
            }
            println!("protection is OFF: public traffic is no longer forced through the VPS.");
        },
    )
}

/// `service disconnect`.
pub(crate) fn via_disconnect() -> ExitCode {
    finish(call(Request::Disconnect), |r| {
        if let Response::Disconnected { block_kept } = r {
            if block_kept {
                println!("session stopped; the WFP block is kept (fail-closed). Unlock with `nextfo-cli guard unlock --i-understand`.");
            } else {
                println!("session stopped; the WFP block was removed (--unlock-on-exit).");
            }
        }
    })
}

/// `connect --tun --guard --i-understand --via-service`: paths are made
/// absolute (the service runs with another working directory).
pub(crate) fn via_connect(params: ConnectParams) -> ExitCode {
    finish(call(Request::Connect { params }), |_| {
        println!("service session started (guarded). Stop with `nextfo-cli service disconnect`.");
    })
}

/// `connect --via-service` preconditions, checked before any file is read:
/// the service only runs guarded sessions, and the sidecar / wintun options
/// are not part of the protocol yet. Returns `unlock_on_exit`.
pub(crate) fn via_service_gate(
    gate: &crate::connect_guard::Gate,
    local_only_options: bool,
) -> Result<bool, String> {
    use crate::connect_guard::Gate;
    let unlock_on_exit = match gate {
        Gate::On { unlock_on_exit } => *unlock_on_exit,
        Gate::Off => {
            return Err(
                "--via-service requires --guard --i-understand: the service only runs guarded sessions. Nothing was changed."
                    .into(),
            )
        }
        Gate::Refuse(msg) => return Err(msg.clone()),
    };
    if local_only_options {
        return Err(
            "--wintun-sha256 is not supported with --via-service (the service only accepts the official wintun.dll). Nothing was changed."
                .into(),
        );
    }
    Ok(unlock_on_exit)
}

fn absolute(p: &std::path::Path) -> Result<String, String> {
    let abs = std::path::absolute(p).map_err(|e| format!("cannot resolve a path: {e}"))?;
    abs.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "paths must be valid UTF-8 for --via-service".to_string())
}

/// Builds the connect request (absolute paths; the service has another
/// working directory).
pub(crate) fn connect_params(
    exit_file: &std::path::Path,
    sub_file: Option<&std::path::Path>,
    front_id: Option<String>,
    front_name: Option<String>,
    unlock_on_exit: bool,
    clash_bin: Option<&std::path::Path>,
    wintun_dll: Option<&std::path::Path>,
) -> Result<ConnectParams, String> {
    Ok(ConnectParams {
        exit_file: absolute(exit_file)?,
        sub_file: sub_file.map(absolute).transpose()?,
        front_id,
        front_name,
        unlock_on_exit,
        // The service accepts these only from admin-controlled locations
        // (Program Files or its admin-owned config); see docs/policy.
        clash_bin: clash_bin.map(absolute).transpose()?,
        wintun_dll: wintun_dll.map(absolute).transpose()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect_guard::Gate;
    use nextfo_service::protocol::{GuardSummary, SessionState};

    #[test]
    fn via_service_needs_acknowledged_guard() {
        assert!(via_service_gate(&Gate::Off, false).is_err());
        assert_eq!(
            via_service_gate(&Gate::Refuse("x".into()), false),
            Err("x".to_string())
        );
        assert_eq!(
            via_service_gate(
                &Gate::On {
                    unlock_on_exit: true
                },
                false
            ),
            Ok(true)
        );
        assert!(via_service_gate(
            &Gate::On {
                unlock_on_exit: false
            },
            true
        )
        .is_err());
    }

    #[test]
    fn connect_params_are_absolute() {
        let p = connect_params(
            std::path::Path::new("exit.yaml"),
            Some(std::path::Path::new("sub.yaml")),
            None,
            Some("front-a".into()),
            false,
            Some(std::path::Path::new("clash-rs.exe")),
            None,
        )
        .unwrap();
        assert!(std::path::Path::new(p.clash_bin.as_deref().unwrap()).is_absolute());
        assert!(p.wintun_dll.is_none());
        assert!(std::path::Path::new(&p.exit_file).is_absolute());
        assert!(std::path::Path::new(p.sub_file.as_deref().unwrap()).is_absolute());
        assert_eq!(p.front_name.as_deref(), Some("front-a"));
    }

    #[test]
    fn forbidden_refusal_has_elevation_hint() {
        use nextfo_service::{ErrorCode, ProtocolError};
        let t = refusal_text(&ProtocolError::new(
            ErrorCode::ForbiddenNotElevatedAdmin,
            "x",
        ));
        assert!(t.contains("forbidden_not_elevated_admin"));
        assert!(t.contains("Run as administrator"));
        let t = refusal_text(&ProtocolError::new(ErrorCode::Failed, "x"));
        assert!(!t.contains("Run as administrator"));
    }

    #[test]
    fn service_ack_gate() {
        assert!(service_ack(false).is_err());
        assert!(service_ack(true).is_ok());
        assert!(SERVICE_ACK_HINT.contains("--i-understand"));
        assert!(SERVICE_ACK_HINT.contains("NOT unlock"));
    }

    #[test]
    fn status_text_never_says_protected() {
        let s = StatusReport {
            session: SessionState::Connected,
            guard: Some(GuardSummary {
                provider_present: true,
                sublayer_present: true,
                permit_filters: 3,
                block_filters: 2,
            }),
            guard_error: None,
            audit_degraded: false,
        };
        let text = format_status(&s);
        assert!(!text.contains("audit"));
        assert!(text.starts_with("session: connected"));
        assert!(text.contains("not proof"));
        let idle = StatusReport {
            session: SessionState::Idle,
            guard: Some(GuardSummary::default()),
            guard_error: None,
            audit_degraded: true,
        };
        assert!(format_status(&idle).contains("audit: DEGRADED"));
        assert!(format_status(&idle).contains("guard off"));
        let err = StatusReport {
            session: SessionState::Idle,
            guard: None,
            guard_error: Some("access denied".into()),
            audit_degraded: false,
        };
        assert!(format_status(&err).contains("unreadable"));
    }
}
