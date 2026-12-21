//! Nextfo command-line entry point.
//!
//! `smoke` starts a local SOCKS5 session through a landing file using the
//! clash-rs sidecar. `connect --tun` starts a Windows TUN session (Administrator
//! required) with the M3 DNS / IPv6 / UDP policy. An optional subscription
//! file selects a usable front hop (plugin-free Shadowsocks AEAD/TCP, complete
//! VLESS, Hysteria2, or AnyTLS). Two-hop still requires an explicit
//! `--front-id` or `--front-name`. `guard` manages the M4 user-mode WFP
//! guard: `guard unlock` / `guard cleanup` (emergency recovery, built first)
//! remove only Nextfo WFP objects; `guard plan` prints the fail-closed rule
//! set; `guard apply` installs it (Administrator). `connect --tun --guard
//! --i-understand` applies the guard before TUN starts and adds the TUN
//! permit once the adapter is up (see `connect_guard`).
//! `service install|uninstall|status|disconnect` manages the M5 NextfoGuard
//! Windows service, and `--via-service` (on `guard status`, `guard unlock`
//! and `connect`) talks to it over `\\.\pipe\NextfoGuard` (see
//! `service_cmd`).

mod connect_guard;
mod guard_cmd;
mod service_cmd;
#[cfg(windows)]
mod unguarded;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;

use clap::{Parser, Subcommand};
use nextfo_core::secret::SecretBytes;
use nextfo_core::{LandingParams, ProxyKind, ProxyNode};
use nextfo_dataplane::{ChainConfig, ClashRsSidecar, Dataplane, Inbound};
use nextfo_exitfile::ExitFile;
#[cfg(test)]
use nextfo_session::front::front_skip_reason;
use nextfo_session::front::{classify_fronts, kind_type_name, select_usable_front};
use nextfo_sub::SkippedNode;

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().collect();
    if raw.len() == 1 {
        print!("{}", help_text());
        return ExitCode::SUCCESS;
    }
    match raw.get(1).map(String::as_str) {
        Some("-h") | Some("--help") => {
            print!("{}", help_text());
            ExitCode::SUCCESS
        }
        Some("-V") | Some("--version") => {
            println!("{}", version_text());
            ExitCode::SUCCESS
        }
        _ => match Cli::try_parse() {
            Ok(cli) => dispatch(cli),
            Err(err) => {
                // clap already uses exit code 2 for usage errors (missing
                // required flags, unknown arguments, etc.).
                err.exit()
            }
        },
    }
}

fn dispatch(cli: Cli) -> ExitCode {
    match cli.command {
        None => {
            print!("{}", help_text());
            ExitCode::SUCCESS
        }
        Some(Command::Smoke {
            exit_file,
            sub_file,
            front_id,
            front_name,
            list_fronts,
            listen,
            clash_bin,
        }) => {
            if list_fronts {
                run_list_fronts(sub_file)
            } else {
                run_smoke(exit_file, sub_file, front_id, front_name, listen, clash_bin)
            }
        }
        Some(Command::Connect {
            exit_file,
            imported_landing,
            sub_file,
            stored_subscription,
            front_id,
            front_name,
            tun,
            listen,
            clash_bin,
            wintun_dll,
            wintun_sha256,
            guard,
            i_understand,
            unlock_on_exit,
            via_service,
        }) => run_connect(
            via_service,
            if imported_landing {
                LandingSource::Imported
            } else {
                match exit_file {
                    Some(p) => LandingSource::File(p),
                    None => LandingSource::Missing,
                }
            },
            match (sub_file, stored_subscription) {
                (Some(p), _) => FrontSource::File(p),
                (None, true) => FrontSource::Stored,
                (None, false) => FrontSource::None,
            },
            front_id,
            front_name,
            tun,
            listen,
            clash_bin,
            wintun_dll,
            wintun_sha256,
            connect_guard::GuardFlags {
                guard,
                i_understand,
                unlock_on_exit,
            },
        ),
        Some(Command::Guard { action }) => guard_cmd::run(action),
        Some(Command::Service { action }) => service_cmd::run(action),
    }
}

fn run_list_fronts(sub_file: Option<PathBuf>) -> ExitCode {
    let Some(path) = sub_file else {
        eprintln!("nextfo-cli: --list-fronts requires --sub-file <path>. See --help.");
        return ExitCode::from(2);
    };
    let parsed = match nextfo_sub::parse_path(&path) {
        Ok(parsed) => parsed,
        Err(e) => {
            eprintln!("nextfo-cli: failed to parse subscription file: {e}");
            return ExitCode::from(1);
        }
    };
    let (usable, skipped) = classify_fronts(&parsed);
    print_front_listing(&usable, &skipped);
    ExitCode::SUCCESS
}

fn run_smoke(
    exit_file: Option<PathBuf>,
    sub_file: Option<PathBuf>,
    front_id: Option<String>,
    front_name: Option<String>,
    listen: String,
    clash_bin: Option<PathBuf>,
) -> ExitCode {
    if exit_file.is_none() {
        eprintln!("nextfo-cli: --exit-file is required unless --list-fronts is used. See --help.");
        return ExitCode::from(2);
    }
    if (front_id.is_some() || front_name.is_some()) && sub_file.is_none() {
        eprintln!("nextfo-cli: --front-id / --front-name require --sub-file.");
        return ExitCode::from(2);
    }
    if sub_file.is_some() && front_id.is_none() && front_name.is_none() {
        eprintln!(
            "nextfo-cli: --sub-file was given without --front-id or --front-name. Use --list-fronts to inspect usable fronts. Refusing to start a single-hop or direct session."
        );
        return ExitCode::from(1);
    }

    let exit_file = exit_file.unwrap();
    let file = match nextfo_exitfile::parse_path(&exit_file) {
        Ok(file) => file,
        Err(_) => {
            eprintln!("nextfo-cli: failed to parse landing file");
            return ExitCode::from(1);
        }
    };

    if !file.landing.enabled_for_connect() {
        eprintln!("nextfo-cli: {}", unsupported_landing(&file.landing.params));
        return ExitCode::from(1);
    }

    let front = match resolve_front(sub_file, front_id, front_name) {
        Ok(front) => front,
        Err((code, msg)) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(code);
        }
    };

    let bin = match resolve_clash_bin(clash_bin) {
        Ok(path) => path,
        Err(msg) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(1);
        }
    };

    let chain = ChainConfig {
        landing: file.landing.clone(),
        front: front.clone(),
        inbound: Inbound::Socks {
            listen: listen.clone(),
        },
    };

    let mut dataplane = ClashRsSidecar::new(bin);
    if let Err(e) = dataplane.start(&chain) {
        eprintln!("nextfo-cli: {e}");
        return ExitCode::from(1);
    }

    print_smoke_banner(&listen, &file, front.as_ref());
    let code = match wait_for_ctrl_c() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("nextfo-cli: {msg}");
            ExitCode::from(1)
        }
    };
    if let Err(e) = dataplane.stop() {
        eprintln!("nextfo-cli: {e}");
        return ExitCode::from(1);
    }
    println!("stopped; temporary clash-rs profile deleted.");
    code
}

/// Where `connect` takes the landing from.
enum LandingSource {
    /// `--exit-file`.
    File(PathBuf),
    /// `--imported-landing` (service only).
    Imported,
    /// Neither (usage error).
    Missing,
}

/// Where `connect` takes the front from.
enum FrontSource {
    /// Single hop.
    None,
    /// `--sub-file`.
    File(PathBuf),
    /// `--stored-subscription` (service only).
    Stored,
}

// Parsers reject the extra sentinel byte using their existing size errors.
fn read_source_prefix(path: &std::path::Path, limit: usize) -> std::io::Result<SecretBytes> {
    SecretBytes::read_prefix(std::fs::File::open(path)?, limit)
}

#[cfg(any(windows, test))]
fn reread_revision(path: &std::path::Path, limit: usize) -> Result<[u8; 32], String> {
    let bytes = read_source_prefix(path, limit)
        .map_err(|_| "connection plan source unreadable".to_string())?;
    if bytes.len() > limit {
        return Err("connection plan source changed".into());
    }
    Ok(nextfo_service::service_session::source_revision(&bytes))
}

#[allow(clippy::too_many_arguments)]
fn run_connect(
    via_service: bool,
    landing: LandingSource,
    front_source: FrontSource,
    front_id: Option<String>,
    front_name: Option<String>,
    tun: bool,
    listen: String,
    clash_bin: Option<PathBuf>,
    wintun_dll: Option<PathBuf>,
    wintun_sha256: Option<String>,
    guard_flags: connect_guard::GuardFlags,
) -> ExitCode {
    if !tun {
        eprintln!("nextfo-cli: connect requires --tun. See --help.");
        return ExitCode::from(2);
    }
    if matches!(landing, LandingSource::Missing) {
        eprintln!(
            "nextfo-cli: connect requires --exit-file <path> (or --imported-landing with --via-service). See --help."
        );
        return ExitCode::from(2);
    }
    // Before any file is read and before any TUN / route / DNS / WFP
    // action, on every platform.
    let guard_gate = connect_guard::gate(guard_flags);
    if let connect_guard::Gate::Refuse(msg) = &guard_gate {
        eprintln!("nextfo-cli: {msg}");
        return ExitCode::from(2);
    }
    let has_front_source = !matches!(front_source, FrontSource::None);
    if (front_id.is_some() || front_name.is_some()) && !has_front_source {
        eprintln!(
            "nextfo-cli: --front-id / --front-name require --sub-file (or --stored-subscription with --via-service)."
        );
        return ExitCode::from(2);
    }
    if has_front_source && front_id.is_none() && front_name.is_none() {
        eprintln!(
            "nextfo-cli: a subscription was given without --front-id or --front-name. Use smoke --list-fronts to inspect usable fronts. Refusing to start a single-hop or direct session."
        );
        return ExitCode::from(1);
    }
    if !via_service
        && (wintun_dll.is_some()
            || wintun_sha256.is_some()
            || std::env::var_os("NEXTFO_WINTUN_DLL").is_some())
    {
        eprintln!("nextfo-cli: embedded Wintun does not accept external overrides.");
        return ExitCode::from(2);
    }
    let stored_subscription = matches!(front_source, FrontSource::Stored);
    let sub_file = match front_source {
        FrontSource::File(p) => Some(p),
        _ => None,
    };

    if via_service {
        // Before any file is read: the service opens the files itself.
        let local_only = wintun_sha256.is_some() || wintun_dll.is_some();
        let unlock_on_exit = match service_cmd::via_service_gate(&guard_gate, local_only) {
            Ok(u) => u,
            Err(msg) => {
                eprintln!("nextfo-cli: {msg}");
                return ExitCode::from(2);
            }
        };
        let _ = listen;
        let exit_file = match &landing {
            LandingSource::File(p) => Some(p.as_path()),
            _ => None,
        };
        return match service_cmd::connect_params(
            exit_file,
            sub_file.as_deref(),
            front_id,
            front_name,
            unlock_on_exit,
            clash_bin.as_deref(),
            wintun_dll.as_deref(),
        ) {
            Ok(mut params) => {
                params.stored_subscription = stored_subscription;
                service_cmd::via_connect(params)
            }
            Err(msg) => {
                eprintln!("nextfo-cli: {msg}");
                ExitCode::from(1)
            }
        };
    }

    let LandingSource::File(exit_file) = landing else {
        eprintln!("nextfo-cli: --imported-landing requires --via-service.");
        return ExitCode::from(2);
    };
    if stored_subscription {
        eprintln!("nextfo-cli: --stored-subscription requires --via-service.");
        return ExitCode::from(2);
    }
    let exit_bytes = match read_source_prefix(&exit_file, nextfo_exitfile::MAX_EXIT_FILE_BYTES) {
        Ok(bytes) => bytes,
        Err(_) => {
            eprintln!("nextfo-cli: landing file unreadable");
            return ExitCode::from(1);
        }
    };
    let file = match nextfo_exitfile::parse_bytes(&exit_bytes) {
        Ok(file) => file,
        Err(_) => {
            eprintln!("nextfo-cli: failed to parse landing file");
            return ExitCode::from(1);
        }
    };
    if !file.landing.enabled_for_connect() {
        eprintln!("nextfo-cli: {}", unsupported_landing(&file.landing.params));
        return ExitCode::from(1);
    }
    // Report parse-only protocols even on unpinned builds. Keep the pin
    // gate before subscription reads, binary resolution and network changes.
    if !ClashRsSidecar::tun_build_pinned() {
        eprintln!("nextfo-cli: TUN requires a SHA-256 pinned embedded Wintun build.");
        return ExitCode::from(1);
    }
    let sub_bytes = match sub_file
        .as_ref()
        .map(|path| read_source_prefix(path, nextfo_sub::MAX_SUBSCRIPTION_BYTES))
        .transpose()
    {
        Ok(bytes) => bytes,
        Err(_) => {
            eprintln!("nextfo-cli: subscription file unreadable");
            return ExitCode::from(1);
        }
    };
    let front = match resolve_front_copy(sub_bytes.as_deref(), front_id, front_name) {
        Ok(front) => front,
        Err((code, msg)) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(code);
        }
    };
    #[cfg(windows)]
    let revision = nextfo_session::plan::SourceRevision {
        landing: nextfo_service::service_session::source_revision(&exit_bytes),
        subscription: sub_bytes
            .as_deref()
            .map(nextfo_service::service_session::source_revision),
    };
    drop((exit_bytes, sub_bytes));
    let bin = match resolve_clash_bin(clash_bin) {
        Ok(path) => path,
        Err(msg) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(1);
        }
    };
    #[cfg(not(windows))]
    {
        let _ = (file, front, bin, listen, guard_gate);
        eprintln!("nextfo-cli: TUN inbound is only supported on Windows.");
        ExitCode::from(1)
    }

    #[cfg(windows)]
    {
        let expected = revision.clone();
        let check = Box::new(move || {
            let current = nextfo_session::plan::SourceRevision {
                landing: reread_revision(&exit_file, nextfo_exitfile::MAX_EXIT_FILE_BYTES)?,
                subscription: sub_file
                    .as_ref()
                    .map(|path| reread_revision(path, nextfo_sub::MAX_SUBSCRIPTION_BYTES))
                    .transpose()?,
            };
            if current != expected {
                return Err("connection plan source changed".into());
            }
            Ok(current)
        });
        match guard_gate {
            connect_guard::Gate::On { unlock_on_exit } => run_connect_windows_guarded(
                file,
                front,
                bin,
                listen,
                unlock_on_exit,
                (revision, check),
            ),
            _ => run_connect_windows(file, front, bin, listen, (revision, check)),
        }
    }
}

#[cfg(windows)]
type SourceBinding = (
    nextfo_session::plan::SourceRevision,
    nextfo_session::plan::SourceCheck,
);

/// `connect --tun --guard --i-understand` on Windows. The session is the
/// shared `nextfo-session` implementation (also used by the service): see
/// `nextfo_session::flow` for the order and the failure semantics.
#[cfg(windows)]
fn run_connect_windows_guarded(
    file: ExitFile,
    front: Option<ProxyNode>,
    bin: PathBuf,
    listen: String,
    unlock_on_exit: bool,
    binding: SourceBinding,
) -> ExitCode {
    use nextfo_session::first_hop_cache::{
        canonical_cache_path, default_cache_path, EmptyCache, FileHopCache, HopCache,
        MigratingFileHopCache, RealBlockPresence,
    };
    use nextfo_session::windows::{
        adapter_detector, prepare, PrepareRequest, RealGuard, WindowsTunSteps,
    };

    let mut setup_scope = Some(nextfo_dataplane::windows_helper::enter_context(
        nextfo_core::operation::OperationContext::setup(std::sync::Arc::new(|| false)),
    ));

    // S-17: canonical cache is the service run directory; the legacy
    // user-profile file is a migration/fallback source only, and the
    // run directory is never created from here.
    let mut cache: Box<dyn HopCache> = match (canonical_cache_path(), default_cache_path()) {
        (Some(primary), legacy) => Box::new(MigratingFileHopCache::new(
            FileHopCache::new_in_existing_dir(primary),
            legacy.map(FileHopCache::new),
        )),
        (None, Some(legacy)) => Box::new(FileHopCache::new(legacy)),
        (None, None) => Box::new(EmptyCache),
    };
    let prepared = match prepare(
        PrepareRequest {
            landing: &file.landing,
            front: front.as_ref(),
            control_socks: listen,
            ticket: nextfo_session::plan::PlanAuthority::default()
                .ticket()
                .expect("new plan authority"),
            revision: binding.0,
        },
        cache.as_mut(),
        &RealBlockPresence,
        &mut |line| println!("{line}"),
        &mut |line| eprintln!("nextfo-cli: {line}"),
    ) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("nextfo-cli: {e}");
            return ExitCode::from(1);
        }
    };
    let (mut steps, hop, lan, if_index) = WindowsTunSteps::new(prepared, bin, binding.1);
    let mut detector = adapter_detector(if_index);
    let notifier_owner = std::cell::RefCell::new(None::<nextfo_netwatch::windows::ChangeNotifier>);
    let mut wait = |live: &mut dyn nextfo_session::LiveLan| -> Result<(), String> {
        // Startup is complete; a long-lived session must not age the setup
        // deadline into subsequent explicit cleanup or refresh operations.
        drop(setup_scope.take());
        print_connect_banner(&file, front.as_ref());
        println!(
            "guard: ON (WFP fail-closed; on exit the block is kept unless --unlock-on-exit; LAN re-applied on network change)"
        );
        wait_for_ctrl_c_or_network(live, &notifier_owner)
    };
    let mut after_restore = |_restored: bool| {
        let quiescent = {
            let mut owner = notifier_owner.borrow_mut();
            owner
                .as_mut()
                .is_none_or(nextfo_netwatch::windows::ChangeNotifier::shutdown_once)
        };
        if quiescent {
            drop(notifier_owner.borrow_mut().take());
            Ok(())
        } else {
            Err("network-change notifications could not be safely cancelled".into())
        }
    };
    let outcome = nextfo_session::run_guarded_with_post_restore(
        &mut RealGuard,
        &mut steps,
        &mut detector,
        &mut wait,
        &hop,
        &lan,
        unlock_on_exit,
        &mut after_restore,
        &mut |line| println!("{line}"),
        &mut |line| eprintln!("nextfo-cli: {line}"),
    );
    if notifier_owner.borrow().is_some() {
        // U-13: fail-closed hold, but say so plainly and keep saying
        // it, so this is distinguishable from a hang. The notifier
        // callback ownership is unresolved, so this process must not
        // exit on its own; ending it is an operator decision, and the
        // WFP block stays installed either way until an explicit
        // unlock.
        eprintln!("nextfo-cli: stop remains pending with protection enabled; network-change notification ownership is unresolved");
        eprintln!("nextfo-cli: this process is intentionally holding, not hung. Public traffic stays blocked.");
        eprintln!("nextfo-cli: to end it, terminate this process (Ctrl+C no longer applies); the guard block remains installed.");
        eprintln!("nextfo-cli: to restore public traffic afterwards, run `nextfo-cli guard unlock --i-understand` as Administrator.");
        loop {
            std::thread::park_timeout(std::time::Duration::from_secs(60));
            eprintln!("nextfo-cli: still holding with protection enabled (notification ownership unresolved); terminate this process to end the hold, the guard block remains");
        }
    }
    ExitCode::from(outcome.exit_code())
}

/// Blocks until Ctrl+C. Meanwhile interface / address changes (read-only
/// `NotifyIpInterfaceChange` / `NotifyUnicastIpAddressChange` callbacks) are
/// debounced and the LAN is re-applied in one transaction (M5 PR-d1; this
/// resolves the PR-c deferral). If registration fails the session still
/// runs, without re-detect.
#[cfg(windows)]
fn wait_for_ctrl_c_or_network(
    live: &mut dyn nextfo_session::LiveLan,
    notifier_owner: &std::cell::RefCell<Option<nextfo_netwatch::windows::ChangeNotifier>>,
) -> Result<(), String> {
    use std::time::{Duration, Instant};
    enum Ev {
        Stop,
        Net,
    }
    let (tx, rx) = mpsc::channel::<Ev>();
    let ctrl_tx = tx.clone();
    ctrlc::set_handler(move || {
        let _ = ctrl_tx.send(Ev::Stop);
    })
    .map_err(|e| format!("failed to install Ctrl+C handler: {e}"))?;
    let net_tx = std::sync::Mutex::new(tx);
    match nextfo_netwatch::windows::ChangeNotifier::register(Box::new(move || {
        let _ = net_tx
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .send(Ev::Net);
    })) {
        Ok(n) => *notifier_owner.borrow_mut() = Some(n),
        Err(failure) => {
            let _ = failure.error;
            eprintln!("nextfo-cli: network-change notifications unavailable; the LAN exception will not follow network changes");
            *notifier_owner.borrow_mut() = failure.owner;
        }
    }
    let start = Instant::now();
    let now_ms = || start.elapsed().as_millis() as u64;
    loop {
        live.check_dataplane()?;
        let wait = live
            .deadline()
            .map(|d| Duration::from_millis(d.saturating_sub(now_ms())))
            .unwrap_or(Duration::from_millis(250))
            .min(Duration::from_millis(250));
        match rx.recv_timeout(wait) {
            Ok(Ev::Stop) => return Ok(()),
            Ok(Ev::Net) => live.network_event(now_ms()),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("failed to wait for Ctrl+C: channel closed".into())
            }
        }
        if let Some(line) = nextfo_session::describe_reapply(&live.poll(now_ms())) {
            println!("{line}");
        }
    }
}

#[cfg(windows)]
fn run_connect_windows(
    file: ExitFile,
    front: Option<ProxyNode>,
    bin: PathBuf,
    listen: String,
    binding: SourceBinding,
) -> ExitCode {
    use nextfo_session::first_hop_cache::{EmptyCache, RealBlockPresence};
    use nextfo_session::windows::{prepare, PrepareRequest, WindowsTunSteps};
    let stop = unguarded::Stop::default();
    let setup_scope = nextfo_dataplane::windows_helper::enter_context(stop.context());
    let prepared = match prepare(
        PrepareRequest {
            landing: &file.landing,
            front: front.as_ref(),
            control_socks: listen,
            ticket: nextfo_session::plan::PlanAuthority::default()
                .ticket()
                .expect("new plan authority"),
            revision: binding.0,
        },
        &mut EmptyCache,
        &RealBlockPresence,
        &mut |line| eprintln!("nextfo-cli: {line}"),
        &mut |line| eprintln!("nextfo-cli: {line}"),
    ) {
        Ok(prepared) => prepared,
        Err(error) => {
            eprintln!("nextfo-cli: {error}");
            return ExitCode::from(1);
        }
    };
    let (mut steps, _, _, _) = WindowsTunSteps::new(prepared, bin, binding.1);
    unguarded::run(&mut steps, stop, setup_scope, || {
        print_connect_banner(&file, front.as_ref())
    })
}

#[cfg(windows)]
fn print_connect_banner(file: &ExitFile, front: Option<&ProxyNode>) {
    println!(
        "mode: Windows TUN (control SOCKS is a readiness probe only; do not use it for checks)"
    );
    println!("{}", connection_summary(file, front, None));
    println!(
        "dataplane: clash-rs {} sidecar with tun.enable / route-all / dns-hijack",
        nextfo_dataplane::clashrs_config::CLASH_RS_TAG
    );
    println!("policy: DNS through the tunnel; public IPv6 unreachable; public UDP dropped (DHCP excepted)");
    println!("Press Ctrl+C to stop and restore TUN, routes, and DNS.");
}

fn resolve_front(
    sub_file: Option<PathBuf>,
    front_id: Option<String>,
    front_name: Option<String>,
) -> Result<Option<ProxyNode>, (u8, String)> {
    let Some(path) = sub_file else {
        return Ok(None);
    };
    let bytes = read_source_prefix(&path, nextfo_sub::MAX_SUBSCRIPTION_BYTES)
        .map_err(|_| (1, "subscription file unreadable".into()))?;
    resolve_front_copy(Some(&bytes), front_id, front_name)
}

fn resolve_front_copy(
    bytes: Option<&[u8]>,
    front_id: Option<String>,
    front_name: Option<String>,
) -> Result<Option<ProxyNode>, (u8, String)> {
    let Some(bytes) = bytes else {
        return Ok(None);
    };
    let text =
        std::str::from_utf8(bytes).map_err(|_| (1, "subscription file is not UTF-8".into()))?;
    let parsed = nextfo_sub::parse_subscription(text)
        .map_err(|_| (1, "failed to parse subscription file".to_string()))?;
    let (usable, _) = classify_fronts(&parsed);
    let selected = if usable.is_empty() {
        Err(nextfo_session::front::FrontError::NoUsable)
    } else {
        select_usable_front(&usable, front_id.as_deref(), front_name.as_deref())
    }
    .map_err(|e| {
        let reason = e.redacted();
        (1, format!(
            "{reason}. Use --list-fronts and select with --front-id. Refusing to start without the requested front."
        ))
    })?;
    Ok(Some(selected))
}

fn front_protocol(kind: &ProxyKind) -> String {
    kind.front_protocol_or_skip()
        .unwrap_or_else(|_| kind_type_name(kind).into())
}

fn print_front_listing(usable: &[ProxyNode], skipped: &[SkippedNode]) {
    println!("usable fronts: {}", usable.len());
    for node in usable {
        println!(
            "  id={}  name={}  protocol={}",
            node.id.as_str(),
            node.name,
            front_protocol(&node.kind)
        );
    }
    println!("skipped: {}", skipped.len());
    for item in skipped {
        let name = item.name.as_deref().unwrap_or("-");
        println!(
            "  type={}  name={}  reason={}",
            item.type_name, name, item.reason
        );
    }
    if usable.is_empty() {
        println!("链式未测，等待协调方（订阅里没有可用的前置）。");
    }
}

fn connection_summary(file: &ExitFile, front: Option<&ProxyNode>, listen: Option<&str>) -> String {
    let mut lines = Vec::new();
    if let Some(address) = listen {
        let local = address
            .parse::<std::net::SocketAddr>()
            .ok()
            .filter(|addr| addr.ip().is_loopback());
        lines.push(match local {
            Some(addr) => format!("listen: {addr}"),
            None => "listen: redacted".into(),
        });
    }
    lines.push(format!(
        "protocol: {}",
        protocol_variant(&file.landing.params)
    ));
    let check = if file.check_url.is_some() {
        "present"
    } else {
        "absent"
    };
    lines.push(format!("check_url: {check}"));
    match front {
        Some(front) => {
            lines.push(format!("front: protocol={}", kind_type_name(&front.kind)));
            lines.push("chain: front -> landing (connect-via)".into());
        }
        None => lines.push("front: none (single hop)".into()),
    }
    lines.join("\n")
}

fn unsupported_landing(params: &LandingParams) -> String {
    format!(
        "landing is parsed only and is not enabled for connect ({}). 仅解析，不作为连接验收。",
        protocol_variant(params)
    )
}

fn print_smoke_banner(listen: &str, file: &ExitFile, front: Option<&ProxyNode>) {
    println!("{}", connection_summary(file, front, Some(listen)));
    println!(
        "dataplane: clash-rs {} sidecar (process name clash-rs)",
        nextfo_dataplane::clashrs_config::CLASH_RS_TAG
    );
    println!("Press Ctrl+C to stop.");
}

fn protocol_variant(params: &LandingParams) -> String {
    match params {
        LandingParams::VlessReality { flow, .. } if flow == nextfo_core::DEFAULT_VLESS_FLOW => {
            format!("vless-reality ({})", nextfo_core::DEFAULT_VLESS_FLOW)
        }
        LandingParams::VlessReality { .. } => "vless-reality".into(),
        LandingParams::SsAead { method, .. } => format!("ss-aead ({})", method.as_str()),
        LandingParams::Hysteria2 { .. } => "hysteria2".into(),
    }
}

fn resolve_clash_bin(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        if path.is_file() {
            return Ok(path);
        }
        return Err(format!(
            "clash-rs binary not found: {} (pass --clash-bin)",
            path.display()
        ));
    }
    which_clash_rs()
        .ok_or_else(|| "clash-rs binary not found on PATH; pass --clash-bin <path>".into())
}

fn which_clash_rs() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "clash-rs.exe"
    } else {
        "clash-rs"
    };
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn wait_for_ctrl_c() -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    ctrlc::set_handler(move || {
        let _ = tx.send(());
    })
    .map_err(|e| format!("failed to install Ctrl+C handler: {e}"))?;
    rx.recv()
        .map_err(|e| format!("failed to wait for Ctrl+C: {e}"))
}

fn help_text() -> &'static str {
    "\
Nextfo command-line interface

Usage:
  nextfo-cli --help
  nextfo-cli --version
  nextfo-cli smoke --exit-file <path> --listen 127.0.0.1:17890 [--clash-bin <path>]
  nextfo-cli smoke --sub-file <path> --list-fronts
  nextfo-cli smoke --exit-file <path> --sub-file <path> --front-id <hex>
             --listen 127.0.0.1:17890 [--clash-bin <path>] [--front-name <name>]
  nextfo-cli connect --exit-file <path> --tun [--clash-bin <path>]
             [--listen 127.0.0.1:17890]
  nextfo-cli connect --exit-file <path> --tun --sub-file <path> --front-id <hex>
             [--front-name <name>] [--clash-bin <path>]
  nextfo-cli connect --exit-file <path> --tun --guard --i-understand
             [--unlock-on-exit] [same options as connect]
  nextfo-cli guard unlock --i-understand
  nextfo-cli guard emergency-unlock --i-understand
  nextfo-cli guard cleanup --i-understand
  nextfo-cli guard status
  nextfo-cli guard plan (--exit-file <path> | --first-hop-host <host>
             --first-hop-port <port>) [--first-hop-ip <ip>]... [--lan <cidr>]...
             [--tun-luid <luid>]
  nextfo-cli guard apply --i-understand <same options as plan>
  nextfo-cli guard status --via-service
  nextfo-cli guard unlock --i-understand --via-service
  nextfo-cli connect --exit-file <path> --tun --guard --i-understand --via-service
  nextfo-cli connect --imported-landing --tun --guard --i-understand --via-service
             [--stored-subscription --front-name <name>]
  nextfo-cli service install --i-understand
  nextfo-cli service uninstall --i-understand
  nextfo-cli service status
  nextfo-cli service disconnect
  nextfo-cli service retry
  nextfo-cli service import-landing <path>
  nextfo-cli service check [--egress]
  nextfo-cli service diagnose
  nextfo-cli service log-dir [--open]
  nextfo-cli service update-subscription [--url-stdin]

Options:
  -h, --help       Show this help
  -V, --version    Show version

Commands:
  smoke            Start a local SOCKS5 session through a landing file
                   (clash-rs sidecar), optionally via a front hop
                   (plugin-free SS AEAD/TCP, complete VLESS,
                   Hysteria2, or AnyTLS). --list-fronts prints usable fronts
                   (id / name / protocol) and a skipped summary (type +
                   reason), with no secrets. A requested front is never
                   downgraded to single-hop or direct. Stays in the
                   foreground until Ctrl+C, then stops the sidecar and
                   deletes the temporary profile.
  connect          Start a Windows TUN session through a landing file
                   (requires --tun and Administrator). Default is
                   single-hop; two-hop still needs --front-id or
                   --front-name. Public IPv4 goes via TUN; landing and
                   front IPs bypass via the physical NIC; DNS is hijacked
                   through the sidecar; public IPv6 is unreachable; public
                   UDP (including QUIC 443) is dropped; DHCP stays on the
                   LAN. The SHA-256 pinned sidecar embeds wintun.dll.
                   External Wintun overrides are refused. On Ctrl+C, TUN, routes, and
                   DNS are restored. If another TUN/VPN already owns the
                   default route, connect refuses and does not modify
                   Clash Verge. Without --guard, network-change monitoring
                   is required. DNS refresh failure stops the session
                   and triggers cleanup without blocking public traffic.
  connect --guard  Adds the M4 WFP guard to connect --tun (default off;
                   Administrator). Requires --i-understand; without it,
                   prints 「我知道开启后公网只能经隧道；退出后默认保持阻断，需要手动解锁」,
                   exits 2, and changes nothing. Before TUN starts it
                   blocks everything except the first hop (front in
                   two-hop, never the landing), the physical NIC's
                   private LAN subnet, and DHCP; once the TUN is up it
                   adds the TUN permit. Domains are resolved once before
                   the guard; failure means nothing starts. On Ctrl+C the
                   block is KEPT (fail-closed) and the unlock command is
                   printed; --unlock-on-exit removes it after routes and
                   DNS are restored. Any failure keeps the block and exits
                   non-zero.
  guard unlock     Emergency unlock (alias: emergency-unlock). Removes every
                   Nextfo WFP provider / sublayer / filter and turns
                   protection off. Requires --i-understand; without it,
                   prints 「我知道此时公网不再经 VPS，保护已关闭」, exits
                   non-zero, and changes nothing. Works without the
                   service, the UI, a state file, or a running dataplane.
  guard cleanup    Same deletion for recovery after a failed apply, a
                   reboot with leftover filters, or lost state. Idempotent.
                   Requires --i-understand. See docs/m4-wfp-recovery.md.
  guard status     Lists Nextfo WFP objects (Administrator). Installed
                   filters are a fail-closed block, not 'protected'.
  guard plan       Prints the fail-closed rule set (loopback, TUN, first
                   hop, DHCP permits; DNS 53 / mDNS / LLMNR / NetBIOS
                   blocked off-tunnel; current LAN subnet; public IPv6 and
                   everything else blocked) without touching WFP. First-hop
                   address and port are redacted. Domains need
                   --first-hop-ip; the guard never resolves names.
  guard apply      Installs that rule set as persistent WFP filters in one
                   transaction (Administrator). Cuts public traffic except
                   the first hop. Requires --i-understand; without it,
                   prints 「我知道应用后公网将被阻断，只放行第一跳、局域网和隧道」,
                   exits 2, and changes nothing. On error the transaction
                   is aborted; an already installed Nextfo policy is kept
                   (fail-closed), only a failed first install runs cleanup.
                   --lan accepts only private / CGNAT / link-local IPv4 and
                   ULA / link-local IPv6 subnets. connect --guard uses
                   the same engine.
  service install  Registers and starts the NextfoGuard Windows service
                   (LocalSystem, auto-start, after BFE; Administrator).
                   Requires --i-understand; without it exits 2 and changes
                   nothing. The service serves \\\\.\\pipe\\NextfoGuard (local
                   clients only; SYSTEM, Administrators and the interactive
                   user).
  service uninstall
                   Stops and deletes the service (--i-understand). Stopping
                   the service never unlocks the WFP guard; uninstall clears
                   it once the SCM deletion succeeds.
  service status   Shows whether the service is installed and running.
  service disconnect
                   Asks the service to stop its session; the block stays.
  service retry    Asks the service to reconnect with the last connect's
                   parameters (files read again, as you). Reusing
                   --unlock-on-exit needs an elevated prompt.
  service import-landing
                   Validates an exit file (read by the service as you,
                   with the usual owner / reparse checks) and stores a copy
                   in your protected per-user config under
                   %ProgramData%\\Nextfo\\config. Prints only the protocol
                   family. A subscription is refused: the landing comes
                   only from an exit file, fronts only from a subscription.
  service check    Read-only check through the service: service, guard,
                   session, first hop (enums only). --egress also probes
                   the landing's check_url, only through a running session
                   behind the block; prints match / differs / ... and a
                   country code, never an address.
  service update-subscription
                   The service fetches your front subscription (https) and
                   stores it with its URL in your protected per-user
                   config. --url-stdin reads a new URL from stdin (never
                   pass it as an argument); without it the stored URL is
                   used. The URL is never printed. Fetched through the
                   tunnel while a session runs, directly when no Nextfo
                   block is installed; refused while the block is
                   installed without a session (no permit is opened).
  service log-dir  Prints the service audit log directory; --open opens it
                   in Explorer (this process opens it, not the service).
  --via-service    On guard status, guard unlock and connect: send the
                   request to the service over the pipe instead of doing it
                   in this process. guard unlock --via-service still needs
                   --i-understand (sent as the explicit confirm field).
                   connect --via-service runs the session inside the
                   service; its --clash-bin must be under
                   Program Files (default C:\\Program Files\\Nextfo\\) or
                   registered by an admin in %ProgramData%\\Nextfo\\service.json.

`guard status --via-service` also prints the resident UI state
(unprotected / connecting / protected / blocked with a reason) and a
revision number; UIs poll it.
"
}

// Report the policy of the linked data plane, even when Cargo enabled it
// through feature unification. This does not query a running service.
const fn version_text() -> &'static str {
    if !ClashRsSidecar::restricted_tun_build() {
        concat!("nextfo-cli ", env!("CARGO_PKG_VERSION"), " (Nextfo)")
    } else if ClashRsSidecar::tun_build_pinned() {
        concat!(
            "nextfo-cli ",
            env!("CARGO_PKG_VERSION"),
            " (Nextfo) [restricted-sidecar candidate, TUN pinned]"
        )
    } else {
        concat!(
            "nextfo-cli ",
            env!("CARGO_PKG_VERSION"),
            " (Nextfo) [restricted-sidecar candidate, TUN unpinned]"
        )
    }
}

#[derive(Parser, Debug)]
#[command(
    name = "nextfo-cli",
    version = version_text(),
    about = "Nextfo command-line interface",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Start a local SOCKS5 smoke session, or list usable front hops.
    Smoke {
        /// Path to a landing file (keep this file outside the repository).
        /// Required unless --list-fronts is used.
        #[arg(long)]
        exit_file: Option<PathBuf>,
        /// Path to a local subscription copy (keep this file outside the repository).
        #[arg(long)]
        sub_file: Option<PathBuf>,
        /// NodeId (32-char hex) of a usable front hop.
        #[arg(long)]
        front_id: Option<String>,
        /// Name of a usable front hop (must be unique).
        #[arg(long)]
        front_name: Option<String>,
        /// List usable fronts and a skipped summary, then exit.
        #[arg(long)]
        list_fronts: bool,
        /// SOCKS5 listen address. Must be 127.0.0.1 with a non-zero port.
        #[arg(long, default_value = "127.0.0.1:17890")]
        listen: String,
        /// Path to a clash-rs binary built outside the repository. If omitted,
        /// `clash-rs` is looked up on PATH.
        #[arg(long)]
        clash_bin: Option<PathBuf>,
    },
    /// Start a Windows TUN session through a landing file (Administrator required).
    Connect {
        /// Path to a landing file (keep this file outside the repository).
        /// Required unless --imported-landing.
        #[arg(long)]
        exit_file: Option<PathBuf>,
        /// With --via-service: use the landing stored by
        /// `service import-landing` instead of --exit-file.
        #[arg(long, requires = "via_service", conflicts_with = "exit_file")]
        imported_landing: bool,
        /// Path to a local subscription copy (keep this file outside the repository).
        #[arg(long)]
        sub_file: Option<PathBuf>,
        /// With --via-service: take the front from the subscription stored
        /// by `service update-subscription` instead of --sub-file.
        #[arg(long, requires = "via_service", conflicts_with = "sub_file")]
        stored_subscription: bool,
        /// NodeId (32-char hex) of a usable front hop.
        #[arg(long)]
        front_id: Option<String>,
        /// Name of a usable front hop (must be unique).
        #[arg(long)]
        front_name: Option<String>,
        /// Enable the TUN inbound (required).
        #[arg(long)]
        tun: bool,
        /// Loopback SOCKS used only as a sidecar readiness probe.
        #[arg(long, default_value = "127.0.0.1:17890")]
        listen: String,
        /// Path to a clash-rs binary built outside the repository. If omitted,
        /// `clash-rs` is looked up on PATH.
        #[arg(long)]
        clash_bin: Option<PathBuf>,
        /// Legacy override, refused with embedded Wintun.
        #[arg(long)]
        wintun_dll: Option<PathBuf>,
        /// Legacy override, refused with embedded Wintun.
        #[arg(long)]
        wintun_sha256: Option<String>,
        /// Also install the M4 WFP guard (fail-closed): before TUN starts,
        /// then with the TUN permit. Default off. Requires --i-understand.
        #[arg(long)]
        guard: bool,
        /// Acknowledge (with --guard): 我知道开启后公网只能经隧道；退出后默认保持阻断，需要手动解锁
        #[arg(long)]
        i_understand: bool,
        /// With --guard: remove the WFP block on a normal exit, after routes
        /// and DNS were restored. Default: keep the block (fail-closed).
        #[arg(long)]
        unlock_on_exit: bool,
        /// Ask the NextfoGuard service to run the guarded session (requires
        /// --guard --i-understand).
        #[arg(long)]
        via_service: bool,
    },
    /// WFP guard: emergency unlock / cleanup, status, plan, apply.
    Guard {
        #[command(subcommand)]
        action: guard_cmd::GuardCommand,
    },
    /// NextfoGuard Windows service: install, uninstall, status, disconnect.
    Service {
        #[command(subcommand)]
        action: service_cmd::ServiceCommand,
    },
}

#[cfg(test)]
mod tests {
    use super::{
        classify_fronts, front_protocol, front_skip_reason, help_text, protocol_variant,
        version_text,
    };
    use nextfo_core::{LandingParams, Secret, SsMethod};
    use nextfo_dataplane::clashrs_config::{is_allowed_front_ss_cipher, FRONT_SS_CIPHERS};
    use nextfo_dataplane::{render_clash_rs_config, ChainConfig, Inbound};
    use nextfo_sub::parse_path;
    use std::path::PathBuf;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    #[test]
    fn version_reports_linked_tun_policy_and_pin_without_opening_a_session() {
        let text = version_text();
        let restricted = super::ClashRsSidecar::restricted_tun_build();
        if cfg!(all(windows, feature = "restricted-sidecar")) {
            assert!(
                restricted,
                "CLI must forward its feature to the linked data plane"
            );
        }
        if restricted {
            assert!(text.contains("restricted-sidecar candidate"));
            let pinned = super::ClashRsSidecar::tun_build_pinned();
            assert_eq!(text.contains("TUN pinned"), pinned);
            assert_eq!(text.contains("TUN unpinned"), !pinned);
        } else {
            assert_eq!(
                text,
                format!("nextfo-cli {} (Nextfo)", env!("CARGO_PKG_VERSION"))
            );
        }
    }

    #[test]
    fn help_and_version_mention_nextfo() {
        assert!(help_text().contains("Nextfo"));
        assert!(help_text().contains("smoke"));
        assert!(help_text().contains("list-fronts"));
        assert!(help_text().contains("front-id"));
        assert!(version_text().contains("Nextfo"));
        assert!(version_text().contains("0.1.0"));
    }

    #[test]
    fn reread_revision_hashes_exact_input_and_rejects_overflow() {
        let path = fixtures().join("sub/clash-ss-plugin.yaml");
        let bytes = std::fs::read(&path).unwrap();
        let expected = nextfo_service::service_session::source_revision(&bytes);
        assert_eq!(
            super::reread_revision(&path, bytes.len()).unwrap(),
            expected
        );
        assert_eq!(
            super::reread_revision(&path, bytes.len() - 1).unwrap_err(),
            "connection plan source changed"
        );
    }

    #[test]
    fn connection_summary_only_exposes_protocol_hops_and_local_listener() {
        let mut file =
            nextfo_exitfile::parse_path(&fixtures().join("exit/ss-aead-no-checkurl.yaml")).unwrap();
        file.landing.name = "private-landing".into();
        file.landing.server = "<EGRESS>".into();
        file.landing.port = 45123;
        file.landing.params = LandingParams::SsAead {
            method: SsMethod::Aes256Gcm,
            password: Secret::new("private-landing-key"),
        };
        let front = nextfo_core::ProxyNode {
            id: nextfo_core::NodeId::from_hex("abcdefab".repeat(4)),
            name: "private-front".into(),
            server: "front.invalid".into(),
            port: 45234,
            kind: nextfo_core::ProxyKind::Shadowsocks {
                method: "aes-128-gcm".into(),
                password: Secret::new("private-front-key"),
            },
        };
        for listen in [None, Some("127.0.0.1:17890")] {
            for node in [None, Some(&front)] {
                for check in [
                    None,
                    Some(Secret::new("https://check.invalid/?token=private-check")),
                ] {
                    file.check_url = check;
                    let text = super::connection_summary(&file, node, listen);
                    for private in [
                        "private-",
                        "<EGRESS>",
                        "45123",
                        front.id.as_str(),
                        "front.invalid",
                        "45234",
                        "check.invalid",
                    ] {
                        assert!(!text.contains(private));
                    }
                    assert!(text.contains("protocol: ss-aead"));
                    assert!(text.contains(if file.check_url.is_some() {
                        "check_url: present"
                    } else {
                        "check_url: absent"
                    }));
                    assert_eq!(text.contains("127.0.0.1:17890"), listen.is_some());
                    assert_eq!(text.contains("single hop"), node.is_none());
                    assert_eq!(text.contains("front -> landing"), node.is_some());
                    assert_eq!(text.contains("front: protocol=ss"), node.is_some());
                }
            }
        }
        for listen in ["private-listener", "<EGRESS>:45123", "0.0.0.0:45123"] {
            assert!(!super::connection_summary(&file, None, Some(listen)).contains(listen));
        }
    }

    #[test]
    fn connection_selection_error_does_not_repeat_selectors_or_candidates() {
        let bytes = std::fs::read(fixtures().join("sub/clash-ss-plugin.yaml")).unwrap();
        for (id, name) in [
            (Some("private-id".into()), None),
            (None, Some("private-name".into())),
        ] {
            let (code, message) = super::resolve_front_copy(Some(&bytes), id, name).unwrap_err();
            assert_eq!(code, 1);
            assert!(!message.contains("private-"));
            assert!(message.contains("no usable") && message.contains("--list-fronts"));
        }
    }

    #[test]
    fn connection_refuses_unusable_and_ambiguous_fronts_without_listing() {
        let skipped = b"proxies:\n - {name: private-skipped, type: wireguard, server: front.invalid, port: 45123}";
        let ambiguous = b"proxies:\n - {name: private-duplicate, type: ss, server: front.invalid, port: 45123, cipher: aes-128-gcm, password: private-key}\n - {name: private-duplicate, type: ss, server: front.invalid, port: 45234, cipher: aes-128-gcm, password: private-key}";
        for (bytes, reason) in [
            (skipped.as_slice(), "no usable"),
            (ambiguous.as_slice(), "ambiguous"),
        ] {
            let (code, message) =
                super::resolve_front_copy(Some(bytes), None, Some("private-duplicate".into()))
                    .unwrap_err();
            assert_eq!(code, 1);
            assert!(message.contains(reason));
            assert!(message.contains("--list-fronts") && message.contains("--front-id"));
            assert!(!message.contains("private-"));
            let parsed =
                nextfo_sub::parse_subscription(std::str::from_utf8(bytes).unwrap()).unwrap();
            assert!(parsed
                .nodes
                .iter()
                .all(|node| !message.contains(node.id.as_str())));
        }
    }

    #[test]
    fn protocol_variant_has_no_secrets() {
        let mut vless = LandingParams::VlessReality {
            uuid: Secret::new("00000000-0000-4000-8000-000000000003"),
            flow: "xtls-rprx-vision".into(),
            reality: nextfo_core::RealityParams {
                public_key: Secret::new("BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"),
                short_id: "01".into(),
                server_name: "example.com".into(),
            },
        };
        let text = protocol_variant(&vless);
        assert_eq!(text, "vless-reality (xtls-rprx-vision)");
        assert!(!text.contains("00000000"));
        assert!(!text.contains("BBBB"));
        assert!(!text.contains("01"));
        if let LandingParams::VlessReality { flow, .. } = &mut vless {
            *flow = "private-flow".into();
        }
        assert_eq!(protocol_variant(&vless), "vless-reality");
        assert!(!super::unsupported_landing(&vless).contains("private-flow"));

        let ss = LandingParams::SsAead {
            method: SsMethod::Aes256Gcm,
            password: Secret::new("example-password-not-real"),
        };
        let text = protocol_variant(&ss);
        assert_eq!(text, "ss-aead (aes-256-gcm)");
        assert!(!text.contains("example-password-not-real"));
    }

    #[test]
    fn classify_fronts_keeps_plugin_free_ss_and_skips_others() {
        let parsed = parse_path(&fixtures().join("sub/clash-ss-plugin.yaml")).unwrap();
        let (usable, skipped) = classify_fronts(&parsed);
        assert_eq!(usable.len(), 1);
        assert_eq!(usable[0].name, "ss-plain");
        assert!(front_skip_reason(&usable[0].kind).is_none());
        assert!(skipped.iter().any(|s| s.name.as_deref() == Some("ss-obfs")));
        assert!(skipped.iter().any(|s| s.name.as_deref() == Some("ss-ws")));
        let vless = skipped
            .iter()
            .find(|s| s.name.as_deref() == Some("vless-incomplete"))
            .unwrap();
        assert_eq!(vless.type_name, "vless");
        assert!(
            vless.reason.contains("supported front combination")
                || vless.reason.contains("missing"),
            "unexpected reason: {}",
            vless.reason
        );
        for item in &skipped {
            assert!(!item.reason.contains("example-password"));
            assert!(!item.reason.contains("00000000"));
        }
        assert_eq!(front_protocol(&usable[0].kind), "ss-aead (aes-256-gcm)");
    }

    #[test]
    fn classify_fronts_keeps_complete_vless_and_skips_hysteria2() {
        let parsed = parse_path(&fixtures().join("sub/clash-vless-hy2-fronts.yaml")).unwrap();
        let (usable, skipped) = classify_fronts(&parsed);
        let labels: Vec<String> = usable.iter().map(|n| front_protocol(&n.kind)).collect();
        assert!(labels.contains(&"vless (tcp+tls)".into()), "{labels:?}");
        assert!(labels.contains(&"vless (tcp+reality)".into()), "{labels:?}");
        assert!(labels.contains(&"vless (ws+tls)".into()), "{labels:?}");
        assert!(labels.contains(&"vless (grpc+tls)".into()), "{labels:?}");
        // Hysteria2 nodes are parsed but never usable fronts: the pinned
        // clash-rs build cannot relay TCP through them.
        assert!(!labels.iter().any(|s| s == "hysteria2"), "{labels:?}");
        assert!(skipped.iter().any(|s| s
            .reason
            .contains("does not support hysteria2 as a TCP-relay front")));
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("unsupported vless network: xhttp")));
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("vless ws missing path")));
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("unsupported vless flow")));
        for item in &skipped {
            assert!(!item.reason.contains("example-password"));
            assert!(!item.reason.contains("00000000"));
            assert!(!item.reason.contains("AAAAAAAAAAAAAAAA"));
        }
    }

    #[test]
    fn classify_fronts_keeps_complete_anytls_and_skips_incomplete() {
        let parsed = parse_path(&fixtures().join("sub/clash-anytls-fronts.yaml")).unwrap();
        let (usable, skipped) = classify_fronts(&parsed);
        let labels: Vec<String> = usable.iter().map(|n| front_protocol(&n.kind)).collect();
        assert_eq!(
            labels.iter().filter(|s| *s == "anytls").count(),
            4,
            "{labels:?}"
        );
        assert_eq!(usable.len(), 4);
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("missing password")));
        assert!(skipped.iter().any(|s| s.reason.contains("missing server")));
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("missing or invalid port")));
        assert!(skipped.iter().any(|s| s.reason.contains("mTLS")));
        assert!(skipped.iter().any(|s| s.reason.contains("missing name")));
        for item in &skipped {
            assert!(!item.reason.contains("example-password"));
            assert!(!item.reason.contains("example-client"));
        }
        assert_eq!(front_protocol(&usable[0].kind), "anytls");
    }

    #[test]
    fn chain_yaml_has_connect_via_only_with_front() {
        let landing =
            nextfo_exitfile::parse_path(&fixtures().join("exit/vless-reality-vision.yaml"))
                .unwrap()
                .landing;
        let parsed = parse_path(&fixtures().join("sub/clash-ss-and-wireguard.yaml")).unwrap();
        let (usable, _) = classify_fronts(&parsed);
        let single = render_clash_rs_config(&ChainConfig {
            landing: landing.clone(),
            front: None,
            inbound: Inbound::Socks {
                listen: "127.0.0.1:17890".into(),
            },
        })
        .unwrap();
        assert!(!single.contains("connect-via"));
        let chained = render_clash_rs_config(&ChainConfig {
            landing,
            front: Some(usable[0].clone()),
            inbound: Inbound::Socks {
                listen: "127.0.0.1:17890".into(),
            },
        })
        .unwrap();
        assert!(chained.contains("connect-via: nextfo-front"));
        assert!(chained.contains("type: ss"));
        assert!(!chained.contains("dialer-proxy"));
    }

    #[test]
    fn anytls_chain_yaml_uses_connect_via_on_landing_only() {
        let landing =
            nextfo_exitfile::parse_path(&fixtures().join("exit/ss-aead-no-checkurl.yaml"))
                .unwrap()
                .landing;
        let parsed = parse_path(&fixtures().join("sub/clash-anytls-fronts.yaml")).unwrap();
        let (usable, _) = classify_fronts(&parsed);
        let front = usable
            .iter()
            .find(|n| n.name == "anytls-plain")
            .unwrap()
            .clone();
        let chained = render_clash_rs_config(&ChainConfig {
            landing,
            front: Some(front),
            inbound: Inbound::Socks {
                listen: "127.0.0.1:17890".into(),
            },
        })
        .unwrap();
        assert!(chained.contains("type: anytls"));
        assert!(chained.contains("connect-via: nextfo-front"));
        assert!(!chained.contains("dialer-proxy"));
        assert!(!chained.contains("client-fingerprint"));
        assert!(!chained.contains("fingerprint"));
        assert!(!chained.contains("idle-session"));
    }

    #[test]
    fn front_cipher_list_is_the_dataplane_list() {
        for cipher in FRONT_SS_CIPHERS {
            assert!(is_allowed_front_ss_cipher(cipher));
        }
        assert!(!is_allowed_front_ss_cipher("rc4-md5"));
    }
}
