//! `nextfo-cli service install|uninstall|status|disconnect|retry|import-landing|check|log-dir`
//! and the `--via-service` client mode (`guard status`, `guard unlock`, `guard release`,
//! `connect`).
//!
//! The service is the `nextfo-service` crate: a LocalSystem Windows service
//! (`NextfoGuard`) that serves `\\.\pipe\NextfoGuard`. Its executable is this
//! binary, started by the SCM as `nextfo-cli service run` (hidden).
//!
//! Stopping the service never unlocks: the WFP block stays until
//! `guard unlock --i-understand` (directly or `--via-service`).
//! Uninstalling is the one exception (decision (a)): once the SCM
//! deletion succeeds, uninstall clears the guard rules, restoring
//! public network access.

use std::process::ExitCode;
#[path = "service_diagnostics.rs"]
mod diagnostics;

use clap::Subcommand;
use nextfo_service::protocol::{
    BlockReason, CheckReport, ConnectParams, EgressCheck, FirstHopCheck, GuardCheck, Request,
    Response, SecretUrl, ServiceCheck, StatusReport, UiState, UNLOCK_CONFIRM,
};
use nextfo_service::ClientError;
#[cfg(windows)]
use nextfo_service::PIPE_NAME;

/// Acknowledgement for `service install` / `service uninstall`.
pub(crate) const SERVICE_ACK_HINT: &str = "service install / uninstall changes the system service configuration (LocalSystem service `NextfoGuard`, Administrator). Stopping the service does NOT unlock the WFP guard. Uninstalling it DOES clear the guard rules once the service is deleted, restoring public network access. Re-run with --i-understand.";

#[derive(Subcommand, Debug)]
pub(crate) enum ServiceCommand {
    /// Passive diagnostics (recorded setup is not live health). Read-only,
    /// at most 4 seconds including a fresh legacy status fallback.
    Diagnose,
    /// Register and start the NextfoGuard service (LocalSystem, auto-start,
    /// after BFE). Administrator. Requires --i-understand.
    Install {
        /// Acknowledge the system service change.
        #[arg(long)]
        i_understand: bool,
    },
    /// Stop and delete the NextfoGuard service. Once the deletion
    /// succeeds, the WFP guard rules are cleared (decision (a)):
    /// uninstall restores public network access. Administrator.
    /// Requires --i-understand.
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
    /// Ask the service to reconnect with the parameters of the last connect
    /// (files are read again, as you). Reusing --unlock-on-exit needs an
    /// elevated prompt.
    Retry,
    /// Validate an exit file and store a copy in your protected per-user
    /// service config (%ProgramData%\Nextfo\config\<SID>\). Then use
    /// `connect --imported-landing --via-service`. Secrets are never printed.
    ImportLanding {
        /// The exit file (landing). A subscription is refused.
        path: std::path::PathBuf,
    },
    /// Read-only health check through the service (enums only, no addresses).
    Check {
        /// Also probe the landing's check_url through the running session
        /// (only behind the block; result and country code only).
        #[arg(long)]
        egress: bool,
    },
    /// Ask the service to fetch your front subscription and store it (with
    /// its URL) in your protected per-user config. The URL is never printed.
    UpdateSubscription {
        /// Read a new https URL from stdin (one line). Without it, the
        /// stored URL is used. Never pass the URL as an argument.
        #[arg(long)]
        url_stdin: bool,
    },
    /// Quarantine a damaged subscription journal for one user SID
    /// (S-8): renames `subscription.transaction[.next]` to a
    /// timestamped quarantine name, never deletes anything. Stop the
    /// service first (stopping does not unlock). Administrator.
    /// Requires --i-understand. Afterwards run
    /// `service update-subscription` before using the stored
    /// subscription: the legacy copy/URL pair may be stale.
    RepairSubscriptionJournal {
        /// The user SID whose journal is damaged (S-1-...).
        #[arg(long)]
        sid: String,
        /// Acknowledge the repair (quarantine, not deletion).
        #[arg(long)]
        i_understand: bool,
    },
    /// Print the service's audit log directory.
    LogDir {
        /// Also open it in Explorer.
        #[arg(long)]
        open: bool,
    },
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

/// Acknowledgement gate for the journal repair, checked before any
/// filesystem or SCM access.
pub(crate) fn repair_ack(i_understand: bool) -> Result<(), &'static str> {
    if i_understand {
        Ok(())
    } else {
        Err("service repair-subscription-journal quarantines (renames, never deletes) a damaged subscription journal so stored values become readable again. Stop the NextfoGuard service first (stopping does NOT unlock the WFP guard), then re-run with --i-understand, and run `service update-subscription` afterwards before using the stored subscription.")
    }
}

/// Journal file names in a per-SID config directory (kept in sync with
/// `nextfo-service`'s subscription store).
#[cfg(any(windows, test))]
const JOURNAL_NAMES: [&str; 2] = ["subscription.transaction", "subscription.transaction.next"];

#[cfg(any(windows, test))]
fn refuse_repair_link(path: &std::path::Path, what: &str) -> Result<bool, String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            Err(format!("{what} is a link or reparse point; refused"))
        }
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => Err(format!("{what} could not be inspected; refused")),
    }
}

/// Quarantines the subscription journal under `config_base/<sid>/`
/// (S-8): each journal file is renamed to
/// `<name>.quarantine-<stamp>` (with a numeric suffix if that name is
/// taken; an existing file is never overwritten) and the quarantined
/// paths are returned. Nothing is deleted and the legacy copy/URL
/// pair is not touched. Refuses a malformed SID, links at any level,
/// and a directory with no journal (nothing to repair).
#[cfg(any(windows, test))]
pub(crate) fn quarantine_subscription_journal(
    config_base: &std::path::Path,
    sid: &str,
    stamp: u64,
) -> Result<Vec<std::path::PathBuf>, String> {
    let dir_name = nextfo_service::service_session::store_dir_name(sid)
        .ok_or("the SID is not a well-formed user SID (S-1-...); refused")?;
    if !refuse_repair_link(config_base, "the service config directory")? {
        return Err("the service config directory does not exist; no journal to repair".into());
    }
    let dir = config_base.join(dir_name);
    if !refuse_repair_link(&dir, "the per-user config directory")? {
        return Err("no per-user config directory for that SID; no journal to repair".into());
    }
    let mut present = Vec::new();
    for name in JOURNAL_NAMES {
        let path = dir.join(name);
        if refuse_repair_link(&path, "a subscription journal file")? {
            if !path.is_file() {
                return Err("a subscription journal entry is not a regular file; refused".into());
            }
            present.push(path);
        }
    }
    if present.is_empty() {
        return Err(
            "no subscription journal found for that SID; nothing was changed. If stored values are still unavailable, the cause is not a damaged journal."
                .into(),
        );
    }
    let mut quarantined = Vec::new();
    for path in present {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut target = dir.join(format!("{name}.quarantine-{stamp}"));
        let mut suffix = 1u32;
        while refuse_repair_link(&target, "a quarantine target")? {
            suffix += 1;
            target = dir.join(format!("{name}.quarantine-{stamp}-{suffix}"));
        }
        if std::fs::rename(&path, &target).is_err() {
            let done: Vec<String> = quarantined
                .iter()
                .filter_map(|p: &std::path::PathBuf| {
                    p.file_name().map(|n| n.to_string_lossy().into_owned())
                })
                .collect();
            return Err(format!(
                "could not quarantine {name} (Administrator required, and the service must be stopped). Already quarantined: {}. Nothing was deleted.",
                if done.is_empty() { "none".into() } else { done.join(", ") }
            ));
        }
        quarantined.push(target);
    }
    Ok(quarantined)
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
        ServiceCommand::Diagnose => diagnostics::run(),
        ServiceCommand::Disconnect => via_disconnect(),
        ServiceCommand::Retry => via_retry(),
        ServiceCommand::ImportLanding { path } => via_import_landing(&path),
        ServiceCommand::Check { egress } => via_check(egress),
        ServiceCommand::UpdateSubscription { url_stdin } => via_update_subscription(url_stdin),
        ServiceCommand::RepairSubscriptionJournal { sid, i_understand } => {
            if let Err(msg) = repair_ack(i_understand) {
                eprintln!("nextfo-cli: {msg}");
                return ExitCode::from(2);
            }
            imp::repair_subscription_journal(&sid)
        }
        ServiceCommand::LogDir { open } => via_log_dir(open),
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
                    // P0-4 / decision (a): uninstall clears the guard
                    // rules, but only after the SCM deletion succeeded;
                    // an SCM failure below touches no guard state.
                    // The --i-understand acknowledgement was already
                    // enforced by service_ack before this ran, and the
                    // hint text states that uninstall clears the rules.
                    match nextfo_guard::emergency_unlock(true) {
                        Ok(report) => {
                            println!("guard rules cleared by uninstall: {report}");
                            println!(
                                "protection is OFF: public traffic is no longer forced through the VPS."
                            );
                            ExitCode::SUCCESS
                        }
                        Err(e) => {
                            eprintln!(
                                "nextfo-cli: service NextfoGuard was removed, BUT the WFP guard rules could NOT be cleared: {e}"
                            );
                            eprintln!(
                                "nextfo-cli: public traffic may still be blocked. Run `nextfo-cli guard unlock --i-understand` as Administrator to clear the guard rules."
                            );
                            ExitCode::from(1)
                        }
                    }
                } else {
                    // Marked for deletion only: the service may still be
                    // running, so the rules stay until the deletion
                    // completes or the operator unlocks directly.
                    // P0-4: uninstall must clear the rules; this branch
                    // did not, so it must not report success.
                    eprintln!("service NextfoGuard marked for deletion.");
                    eprintln!(
                        "nextfo-cli: uninstall did NOT clear the WFP guard rules: the service deletion has not completed and public traffic may still be blocked. Close open service handles and check `nextfo-cli service status`. Once NextfoGuard is absent, run `nextfo-cli guard unlock --i-understand` as Administrator to clear the guard rules."
                    );
                    ExitCode::from(1)
                }
            }
            Err(e) if scm::is_not_installed(&e) => {
                eprintln!(
                    "nextfo-cli: NextfoGuard is already absent. The WFP guard was NOT cleared. Check with `nextfo-cli guard status`. To explicitly restore traffic run `nextfo-cli guard unlock --i-understand` as Administrator."
                );
                ExitCode::from(1)
            }
            Err(e) => {
                eprintln!(
                    "nextfo-cli: service uninstall failed: {e} (the service may still be installed and running; check with `nextfo-cli service status`. The WFP guard was NOT cleared.)"
                );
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

    pub(super) fn repair_subscription_journal(sid: &str) -> ExitCode {
        // The journal is only safe to move while no service process can
        // be settling it. Stopping the service does not unlock.
        match scm::query() {
            Ok(state) if state.is_stopped_or_absent() => {}
            Ok(state) => {
                let state = match state {
                    InstalledState::Installed(state) => state,
                    InstalledState::NotInstalled => {
                        unreachable!("stopped-or-absent handled above")
                    }
                };
                eprintln!(
                    "nextfo-cli: the NextfoGuard service is {state:?}; stop it first (stopping does NOT unlock the WFP guard), then re-run the repair."
                );
                return ExitCode::from(1);
            }
            Err(e) => {
                eprintln!(
                    "nextfo-cli: cannot confirm the service is stopped ({e}); repair refused."
                );
                return ExitCode::from(1);
            }
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let base = nextfo_service::windows::session_host::config_dir();
        match super::quarantine_subscription_journal(&base, sid, stamp) {
            Ok(paths) => {
                for path in &paths {
                    if let Some(name) = path.file_name() {
                        println!("quarantined: {}", name.to_string_lossy());
                    }
                }
                println!(
                    "the damaged journal was renamed, not deleted; keep the quarantined file(s) until a subscription update succeeds. The stored copy/URL pair may now be stale or mismatched: start the service and run `nextfo-cli service update-subscription` before connecting with the stored subscription."
                );
                ExitCode::SUCCESS
            }
            Err(msg) => {
                eprintln!("nextfo-cli: journal repair failed: {msg}");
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

    pub(super) fn repair_subscription_journal(_sid: &str) -> ExitCode {
        windows_only()
    }

    pub(super) fn run_service() -> ExitCode {
        windows_only()
    }
}

fn client_name() -> String {
    format!("nextfo-cli {}", env!("CARGO_PKG_VERSION"))
}

/// Opens the pipe, says hello, sends one request.
fn call(request: Request) -> Result<Response, (u8, String)> {
    let result = nextfo_service::client::call_pipe(request, &client_name());
    if matches!(&result, Err(ClientError::Failed(f)) if f.outcome_unknown) {
        eprintln!("nextfo-cli: operation result unknown; rechecking guard status. Do not repeat the operation.");
        recheck_status(|budget| nextfo_service::client::call_status(&client_name(), budget));
    }
    result.map_err(|e| (1, service_error_text(&e)))
}

/// Fixed service identity and recovery hint; never prints an OS error.
fn service_error_text(error: &ClientError) -> String {
    use nextfo_service::client::FailureKind;
    match error {
        ClientError::Rejected(err) => refusal_text(err),
        ClientError::Failed(failure) => {
            let summary = match failure.kind {
                FailureKind::Busy => "NextfoGuard service is busy",
                FailureKind::Unreachable => "cannot reach the NextfoGuard service",
                FailureKind::Timeout => "NextfoGuard service request timed out",
                FailureKind::Protocol => "NextfoGuard service reply is invalid",
            };
            format!("{summary} ({error}). Inspect service installation/running state with `nextfo-cli service status`; read guard state with `nextfo-cli guard status --via-service`. Do not repeat an operation whose result is unknown.")
        }
    }
}

/// Rechecks only status, at most three times and within six seconds. A
/// fresh status cannot settle a previously timed-out control request.
fn recheck_status(mut read: impl FnMut(std::time::Duration) -> Result<Response, ClientError>) {
    let start = std::time::Instant::now();
    for _ in 0..3 {
        let remaining = std::time::Duration::from_secs(6).saturating_sub(start.elapsed());
        if remaining.is_zero() {
            break;
        }
        if let Ok(Response::Status { status }) =
            read(remaining.min(nextfo_service::client::LOCAL_BUDGET))
        {
            eprintln!("{}\nThe earlier operation result remains unknown; this is a current status snapshot only.", format_status(&status));
            return;
        }
    }
    eprintln!("nextfo-cli: current protection status cannot be confirmed. Refresh status, or use the existing emergency unlock flow.");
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
    out.push_str(&format!(
        "\nui: {} (revision {})",
        ui_text(&s.ui),
        s.revision
    ));
    out
}

/// One-line resident UI state.
pub(crate) fn ui_text(ui: &UiState) -> String {
    match ui {
        UiState::Unprotected => "unprotected".into(),
        UiState::Connecting => "connecting".into(),
        UiState::Protected => "protected".into(),
        UiState::Blocked { reason } => format!(
            "blocked ({})",
            match reason {
                BlockReason::KeptAfterDisconnect => "kept after disconnect",
                BlockReason::ConnectFailed => "connect failed",
                BlockReason::FoundAtStartup => "found at startup",
                BlockReason::GuardUnreadable => "guard unreadable",
            }
        ),
    }
}

/// `service check` output (enums only).
pub(crate) fn format_check(r: &CheckReport) -> String {
    let service = match r.service {
        ServiceCheck::Ok => "ok",
        ServiceCheck::AuditDegraded => "running, audit log degraded",
    };
    let guard = match r.guard {
        GuardCheck::Clean => "clean (no Nextfo WFP objects)",
        GuardCheck::Blocking => "blocking (fail-closed filters installed)",
        GuardCheck::Partial => "partial (Nextfo objects without block filters)",
        GuardCheck::Unreadable => "unreadable",
    };
    let first_hop = match r.first_hop {
        FirstHopCheck::Pinned => "pinned (session running)",
        FirstHopCheck::CacheAvailable => "cache available",
        FirstHopCheck::NoCache => "no cache",
        FirstHopCheck::Unknown => "unknown",
    };
    let egress = egress_text(r.egress);
    let session = format!("{:?}", r.session).to_lowercase();
    let mut out = format!(
        "service: {service}\nguard: {guard}\nsession: {session}\nfirst hop: {first_hop}\negress probe: {egress}"
    );
    if let Some(c) = r.egress_country {
        out.push_str(&format!("\negress country: {}", c.as_str()));
    }
    out
}

pub(crate) fn egress_text(e: EgressCheck) -> &'static str {
    match e {
        EgressCheck::NoSession => "no session",
        EgressCheck::NotRequested => "not requested (use --egress)",
        EgressCheck::NotProtected => "not run: the session is not behind the Nextfo block",
        EgressCheck::NoCheckUrl => "not run: the exit file has no check_url",
        EgressCheck::MatchesLanding => "egress is the landing",
        EgressCheck::DiffersFromLanding => "egress is NOT the landing",
        EgressCheck::Unverified => "answered, but the landing address is unknown",
        EgressCheck::Unrecognized => "the check URL answer was not recognized",
        EgressCheck::Failed => "probe failed (timeout, TLS or HTTP error)",
        EgressCheck::NotAvailable => "not available in this build",
    }
}

/// Reads one URL line from `input` (trimmed; empty is an error).
pub(crate) fn read_url_line(mut input: impl std::io::BufRead) -> Result<SecretUrl, String> {
    let mut line = String::new();
    input
        .read_line(&mut line)
        .map_err(|_| "could not read the URL from stdin".to_string())?;
    let url = line.trim();
    if url.is_empty() {
        return Err("no URL on stdin".into());
    }
    Ok(SecretUrl(url.to_string()))
}

/// `service update-subscription [--url-stdin]`.
pub(crate) fn via_update_subscription(url_stdin: bool) -> ExitCode {
    let url = if url_stdin {
        match read_url_line(std::io::stdin().lock()) {
            Ok(u) => Some(u),
            Err(msg) => {
                eprintln!("nextfo-cli: {msg}");
                return ExitCode::from(2);
            }
        }
    } else {
        None
    };
    finish(call(Request::UpdateSubscription { url }), |r| {
        if let Response::SubscriptionUpdated {
            usable_fronts,
            skipped,
        } = r
        {
            println!("subscription updated: {usable_fronts} usable front(s), {skipped} skipped. Use `connect --stored-subscription --front-name <name> --via-service`.");
        }
    })
}

/// `service retry`.
pub(crate) fn via_retry() -> ExitCode {
    finish(call(Request::Retry), |_| {
        println!(
            "service session started again (guarded). Stop with `nextfo-cli service disconnect`."
        );
    })
}

/// `service import-landing <path>`: the path is made absolute; the service
/// reads the file as the caller.
pub(crate) fn via_import_landing(path: &std::path::Path) -> ExitCode {
    let path = match absolute(path) {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(1);
        }
    };
    finish(call(Request::ImportLanding { path }), |r| {
        if let Response::Imported { landing } = r {
            println!("{}", import_text(&landing));
        }
    })
}

pub(crate) fn import_text(l: &nextfo_service::LandingSummary) -> String {
    if l.connect_ready {
        format!(
            "landing imported ({}); use `nextfo-cli connect --imported-landing --tun --guard --i-understand --via-service`.",
            l.protocol
        )
    } else {
        format!(
            "landing imported ({}), but it is parsed only and not enabled for connect.",
            l.protocol
        )
    }
}

/// `service check`.
pub(crate) fn via_check(egress: bool) -> ExitCode {
    finish(call(Request::Check { egress }), |r| {
        if let Response::Check { report } = r {
            println!("{}", format_check(&report));
        }
    })
}

/// The program and arguments that open `dir` (Explorer).
pub(crate) fn open_dir_command(dir: &str) -> (&'static str, Vec<String>) {
    ("explorer.exe", vec![dir.to_string()])
}

/// `service log-dir [--open]`: prints the path; `--open` starts Explorer
/// (the client opens it, never the service).
pub(crate) fn via_log_dir(open: bool) -> ExitCode {
    let mut opened = Ok(());
    let code = finish(call(Request::OpenLogDir), |r| {
        if let Response::LogDir { path } = r {
            println!("{path}");
            if open {
                let (prog, args) = open_dir_command(&path);
                opened = std::process::Command::new(prog)
                    .args(args)
                    .spawn()
                    .map(|_| ());
            }
        }
    });
    if let Err(e) = opened {
        eprintln!("nextfo-cli: could not open the directory: {e}");
        return ExitCode::from(1);
    }
    code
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
/// the service only runs guarded sessions, and external Wintun overrides
/// are refused. Returns `unlock_on_exit`.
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
            "--wintun-sha256 and --wintun-dll are not supported with embedded Wintun. Nothing was changed."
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
/// working directory). `exit_file = None` means the imported landing.
pub(crate) fn connect_params(
    exit_file: Option<&std::path::Path>,
    sub_file: Option<&std::path::Path>,
    front_id: Option<String>,
    front_name: Option<String>,
    unlock_on_exit: bool,
    clash_bin: Option<&std::path::Path>,
    wintun_dll: Option<&std::path::Path>,
) -> Result<ConnectParams, String> {
    if wintun_dll.is_some() {
        return Err("external Wintun overrides are not supported".into());
    }
    Ok(ConnectParams {
        exit_file: exit_file.map(absolute).transpose()?.unwrap_or_default(),
        imported_landing: exit_file.is_none(),
        stored_subscription: false,
        sub_file: sub_file.map(absolute).transpose()?,
        front_id,
        front_name,
        front_ref: None,
        unlock_on_exit,
        // The service accepts these only from admin-controlled locations
        // (Program Files or its admin-owned config); see docs/policy.
        clash_bin: clash_bin.map(absolute).transpose()?,
        wintun_dll: None,
    })
}

/// Send exactly one authenticated release request. Never replay a failed call
/// or fall back to direct WFP access on a missing or incompatible service.
pub(crate) fn via_release(i_understand: bool, via_service: bool) -> ExitCode {
    release_with(i_understand, via_service, |req| {
        nextfo_service::client::call_pipe(req, &client_name())
    })
}

fn release_with(
    i_understand: bool,
    via_service: bool,
    send: impl FnOnce(Request) -> Result<Response, ClientError>,
) -> ExitCode {
    if !i_understand || !via_service {
        eprintln!("nextfo-cli: guard release requires --i-understand and --via-service");
        return ExitCode::from(2);
    }
    match send(Request::ReleaseProtection {
        confirm: UNLOCK_CONFIRM.into(),
    }) {
        Ok(Response::Unlocked {
            filters_deleted,
            was_noop,
        }) if !was_noop || filters_deleted == 0 => {
            println!("NextfoGuard verified protection is off.");
            ExitCode::SUCCESS
        }
        Ok(_) => {
            eprintln!(
                "nextfo-cli: invalid service release reply. Check guard status before proceeding."
            );
            ExitCode::FAILURE
        }
        Err(ClientError::Rejected(err)) => {
            eprintln!(
                "nextfo-cli: service refused release ({:?}). Check guard status and cleanup state.",
                err.code
            );
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("nextfo-cli: {}", service_error_text(&error));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect_guard::Gate;
    use nextfo_service::protocol::{GuardSummary, SessionState};

    #[test]
    fn release_protection_requires_both_flags_and_exact_service_reply() {
        use crate::guard_cmd::GuardCommand;
        use clap::Parser;
        let parse = |extra: &[&str]| {
            crate::Cli::try_parse_from(
                ["nextfo-cli", "guard", "release"]
                    .into_iter()
                    .chain(extra.iter().copied()),
            )
        };
        for missing in [&[][..], &["--i-understand"], &["--via-service"]] {
            assert!(parse(missing).is_err());
        }
        assert!(matches!(
            parse(&["--i-understand", "--via-service"]).unwrap().command,
            Some(crate::Command::Guard {
                action: GuardCommand::Release {
                    i_understand: true,
                    via_service: true
                }
            })
        ));
        for (ack, service) in [(false, false), (false, true), (true, false)] {
            assert_eq!(
                release_with(ack, service, |_| panic!("no call")),
                ExitCode::from(2)
            );
        }
        let code = release_with(true, true, |req| {
            assert_eq!(
                req,
                Request::ReleaseProtection {
                    confirm: UNLOCK_CONFIRM.into()
                }
            );
            Ok(Response::Unlocked {
                filters_deleted: 2,
                was_noop: false,
            })
        });
        assert_eq!(code, ExitCode::SUCCESS);
        for response in [
            Ok(Response::Disconnected { block_kept: false }),
            Ok(Response::Unlocked {
                filters_deleted: 2,
                was_noop: true,
            }),
            Err(ClientError::Rejected(nextfo_service::ProtocolError::new(
                nextfo_service::ErrorCode::Failed,
                "refused",
            ))),
            Err(ClientError::Failed(nextfo_service::client::ClientFailure {
                stage: nextfo_service::client::FailureStage::Read,
                kind: nextfo_service::client::FailureKind::Timeout,
                outcome_unknown: true,
            })),
        ] {
            assert_eq!(release_with(true, true, |_| response), ExitCode::FAILURE);
        }
    }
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
    fn legacy_wintun_override_cannot_enter_a_v2_request() {
        let result = connect_params(
            None,
            None,
            None,
            None,
            false,
            None,
            Some(std::path::Path::new("private-override.dll")),
        );
        assert!(matches!(result, Err(m) if m == "external Wintun overrides are not supported"));
    }

    #[test]
    fn connect_params_are_absolute() {
        let p = connect_params(
            Some(std::path::Path::new("exit.yaml")),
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
    fn service_failure_text_identifies_the_service_without_os_details() {
        use nextfo_service::client::{ClientFailure, FailureKind, FailureStage};
        let raw = std::io::Error::new(std::io::ErrorKind::TimedOut, "synthetic-private-input");
        for kind in [
            FailureKind::Busy,
            FailureKind::Unreachable,
            FailureKind::Timeout,
            FailureKind::Protocol,
        ] {
            let mut failure = ClientFailure::from_io(FailureStage::Read, &raw, true);
            failure.kind = kind;
            let text = service_error_text(&ClientError::Failed(failure));
            assert!(text.contains("NextfoGuard"));
            assert!(text.contains("nextfo-cli service status"));
            assert!(text.contains("nextfo-cli guard status --via-service"));
            assert!(text.contains("Read") && text.contains(&format!("{kind:?}")));
            assert!(text.contains("operation result unknown"));
            assert!(!text.contains("synthetic-private-input"));
        }
    }

    #[test]
    fn unknown_result_recovery_has_three_read_only_attempts() {
        let mut attempts = 0;
        recheck_status(|budget| {
            attempts += 1;
            assert!(budget <= nextfo_service::client::LOCAL_BUDGET);
            Err(ClientError::Failed(nextfo_service::client::ClientFailure {
                stage: nextfo_service::client::FailureStage::Open,
                kind: nextfo_service::client::FailureKind::Busy,
                outcome_unknown: false,
            }))
        });
        assert_eq!(attempts, 3);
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
        // Behaviour change (P0-4): stopping does NOT unlock, but a
        // completed uninstall DOES clear the guard rules. The old
        // assertion ("NOT unlock" for removal) encoded the bug.
        assert!(SERVICE_ACK_HINT.contains("does NOT unlock"));
        assert!(SERVICE_ACK_HINT.contains("DOES clear the guard rules"));
    }

    #[test]
    fn status_text_never_says_protected() {
        let s = StatusReport {
            check_url_present: None,
            session: SessionState::Connected,
            guard: Some(GuardSummary {
                provider_present: true,
                sublayer_present: true,
                permit_filters: 3,
                block_filters: 2,
            }),
            guard_error: None,
            audit_degraded: false,
            ui: UiState::Protected,
            revision: 4,
        };
        let text = format_status(&s);
        assert!(text.contains("ui: protected (revision 4)"), "{text}");
        assert!(!text.contains("audit"));
        assert!(text.starts_with("session: connected"));
        assert!(text.contains("not proof"));
        let idle = StatusReport {
            check_url_present: None,
            session: SessionState::Idle,
            guard: Some(GuardSummary::default()),
            guard_error: None,
            audit_degraded: true,
            ui: UiState::Unprotected,
            revision: 0,
        };
        assert!(format_status(&idle).contains("audit: DEGRADED"));
        assert!(format_status(&idle).contains("guard off"));
        let err = StatusReport {
            check_url_present: None,
            session: SessionState::Idle,
            guard: None,
            guard_error: Some("access denied".into()),
            audit_degraded: false,
            ui: UiState::Blocked {
                reason: BlockReason::GuardUnreadable,
            },
            revision: 1,
        };
        assert!(format_status(&err).contains("unreadable"));
        assert!(format_status(&err).contains("ui: blocked (guard unreadable)"));
    }

    #[test]
    fn ui_text_names_all_four_states() {
        assert_eq!(ui_text(&UiState::Unprotected), "unprotected");
        assert_eq!(ui_text(&UiState::Connecting), "connecting");
        assert_eq!(ui_text(&UiState::Protected), "protected");
        for (reason, text) in [
            (BlockReason::KeptAfterDisconnect, "kept after disconnect"),
            (BlockReason::ConnectFailed, "connect failed"),
            (BlockReason::FoundAtStartup, "found at startup"),
            (BlockReason::GuardUnreadable, "guard unreadable"),
        ] {
            assert_eq!(
                ui_text(&UiState::Blocked { reason }),
                format!("blocked ({text})")
            );
        }
    }

    #[test]
    fn check_output_is_enums_only() {
        let text = format_check(&CheckReport {
            service: ServiceCheck::AuditDegraded,
            guard: GuardCheck::Partial,
            session: SessionState::Idle,
            first_hop: FirstHopCheck::CacheAvailable,
            egress: EgressCheck::NoSession,
            egress_country: None,
        });
        assert_eq!(
            text,
            "service: running, audit log degraded\nguard: partial (Nextfo objects without block filters)\nsession: idle\nfirst hop: cache available\negress probe: no session"
        );
    }

    #[test]
    fn import_text_has_no_node_details() {
        let t = import_text(&nextfo_service::LandingSummary {
            check_url_present: None,
            check_url_plaintext_http: false,
            protocol: "vless-reality".into(),
            connect_ready: true,
        });
        assert!(
            t.contains("vless-reality") && t.contains("--imported-landing"),
            "{t}"
        );
        let t = import_text(&nextfo_service::LandingSummary {
            check_url_present: None,
            check_url_plaintext_http: false,
            protocol: "hysteria2".into(),
            connect_ready: false,
        });
        assert!(t.contains("not enabled for connect"), "{t}");
    }

    #[test]
    fn log_dir_is_opened_by_the_client_with_explorer() {
        let (prog, args) = open_dir_command(r"C:\ProgramData\Nextfo\logs");
        assert_eq!(prog, "explorer.exe");
        assert_eq!(args, vec![r"C:\ProgramData\Nextfo\logs".to_string()]);
    }

    #[test]
    fn imported_landing_params_have_no_exit_file() {
        let p = connect_params(None, None, None, None, false, None, None).unwrap();
        assert!(p.imported_landing);
        assert!(p.exit_file.is_empty());
        let p = connect_params(
            Some(std::path::Path::new("exit.yaml")),
            None,
            None,
            None,
            false,
            None,
            None,
        )
        .unwrap();
        assert!(!p.imported_landing);
    }

    #[test]
    fn egress_result_and_country_are_printed_without_addresses() {
        let text = format_check(&CheckReport {
            service: ServiceCheck::Ok,
            guard: GuardCheck::Blocking,
            session: SessionState::Connected,
            first_hop: FirstHopCheck::Pinned,
            egress: EgressCheck::MatchesLanding,
            egress_country: nextfo_service::CountryCode::parse("jp"),
        });
        assert!(
            text.ends_with("egress probe: egress is the landing\negress country: JP"),
            "{text}"
        );
        assert_eq!(
            egress_text(EgressCheck::DiffersFromLanding),
            "egress is NOT the landing"
        );
    }

    #[test]
    fn journal_repair_quarantines_without_deleting() {
        // S-8: both journal files are renamed to timestamped
        // quarantine names with contents preserved; the legacy pair
        // is untouched and nothing is deleted.
        let base =
            std::env::temp_dir().join(format!("nextfo-journal-repair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let sid = "S-1-5-21-1000";
        let dir = base.join(sid);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("subscription.transaction"), b"damaged").unwrap();
        std::fs::write(dir.join("subscription.transaction.next"), b"partial").unwrap();
        std::fs::write(dir.join("subscription.yaml"), b"legacy-copy").unwrap();
        // A pre-existing quarantine name is never overwritten.
        std::fs::write(
            dir.join("subscription.transaction.quarantine-42"),
            b"earlier",
        )
        .unwrap();

        let done = quarantine_subscription_journal(&base, sid, 42).unwrap();
        assert_eq!(done.len(), 2);
        assert!(!dir.join("subscription.transaction").exists());
        assert!(!dir.join("subscription.transaction.next").exists());
        assert_eq!(
            std::fs::read(dir.join("subscription.transaction.quarantine-42")).unwrap(),
            b"earlier"
        );
        assert_eq!(
            std::fs::read(dir.join("subscription.transaction.quarantine-42-2")).unwrap(),
            b"damaged"
        );
        assert_eq!(
            std::fs::read(dir.join("subscription.transaction.next.quarantine-42")).unwrap(),
            b"partial"
        );
        assert_eq!(
            std::fs::read(dir.join("subscription.yaml")).unwrap(),
            b"legacy-copy"
        );
        // Second run: no journal left, explicit refusal, no change.
        assert!(quarantine_subscription_journal(&base, sid, 43).is_err());
        // Malformed SID and missing directory are refused.
        assert!(quarantine_subscription_journal(&base, "..\\evil", 42).is_err());
        assert!(quarantine_subscription_journal(&base, "S-1-5-21-9999", 42).is_err());
        assert!(repair_ack(false).is_err());
        assert!(repair_ack(true).is_ok());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn journal_repair_refuses_a_symlinked_journal() {
        let base =
            std::env::temp_dir().join(format!("nextfo-journal-repair-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let sid = "S-1-5-21-1000";
        let dir = base.join(sid);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(base.join("outside"), b"outside").unwrap();
        std::os::unix::fs::symlink(base.join("outside"), dir.join("subscription.transaction"))
            .unwrap();
        assert!(quarantine_subscription_journal(&base, sid, 42).is_err());
        assert_eq!(std::fs::read(base.join("outside")).unwrap(), b"outside");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn subscription_url_comes_from_one_stdin_line() {
        let u =
            read_url_line(&b"  https://sub.example.com/x?token=s3cret \nignored\n"[..]).unwrap();
        assert_eq!(u.expose(), "https://sub.example.com/x?token=s3cret");
        assert_eq!(format!("{u:?}"), "https://***");
        assert!(read_url_line(&b"\n"[..]).is_err());
        assert!(read_url_line(&b""[..]).is_err());
    }
}
