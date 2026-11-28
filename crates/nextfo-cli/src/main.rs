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
mod first_hop_cache;
mod guard_cmd;
mod service_cmd;

#[cfg(windows)]
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;

use clap::{Parser, Subcommand};
use nextfo_core::{LandingParams, ProxyKind, ProxyNode};
use nextfo_dataplane::clashrs_config::is_allowed_front_ss_cipher;
#[cfg(windows)]
use nextfo_dataplane::route_exceptions::{classify_host, HostLiteral};
use nextfo_dataplane::wintun::{resolve_wintun_path, verify_wintun_dll};
use nextfo_dataplane::{ChainConfig, ClashRsSidecar, Dataplane, Inbound};
use nextfo_exitfile::ExitFile;
use nextfo_sub::{ParseResult, SkippedNode};

const VERSION: &str = env!("CARGO_PKG_VERSION");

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
            sub_file,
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
            exit_file,
            sub_file,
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
        Err(e) => {
            eprintln!("nextfo-cli: failed to parse landing file: {e}");
            return ExitCode::from(1);
        }
    };

    if !file.landing.enabled_for_connect() {
        eprintln!(
            "nextfo-cli: landing '{}' is parsed only and is not enabled for connect ({}). 仅解析，不作为连接验收。",
            file.landing.name,
            protocol_variant(&file.landing.params)
        );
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

#[allow(clippy::too_many_arguments)]
fn run_connect(
    via_service: bool,
    exit_file: PathBuf,
    sub_file: Option<PathBuf>,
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
    // Before any file is read and before any TUN / route / DNS / WFP
    // action, on every platform.
    let guard_gate = connect_guard::gate(guard_flags);
    if let connect_guard::Gate::Refuse(msg) = &guard_gate {
        eprintln!("nextfo-cli: {msg}");
        return ExitCode::from(2);
    }
    if (front_id.is_some() || front_name.is_some()) && sub_file.is_none() {
        eprintln!("nextfo-cli: --front-id / --front-name require --sub-file.");
        return ExitCode::from(2);
    }
    if sub_file.is_some() && front_id.is_none() && front_name.is_none() {
        eprintln!(
            "nextfo-cli: --sub-file was given without --front-id or --front-name. Use smoke --list-fronts to inspect usable fronts. Refusing to start a single-hop or direct session."
        );
        return ExitCode::from(1);
    }

    if via_service {
        // Before any file is read: the service opens the files itself.
        let local_only = clash_bin.is_some() || wintun_dll.is_some() || wintun_sha256.is_some();
        let unlock_on_exit = match service_cmd::via_service_gate(&guard_gate, local_only) {
            Ok(u) => u,
            Err(msg) => {
                eprintln!("nextfo-cli: {msg}");
                return ExitCode::from(2);
            }
        };
        let _ = listen;
        return match service_cmd::connect_params(
            &exit_file,
            sub_file.as_deref(),
            front_id,
            front_name,
            unlock_on_exit,
        ) {
            Ok(params) => service_cmd::via_connect(params),
            Err(msg) => {
                eprintln!("nextfo-cli: {msg}");
                ExitCode::from(1)
            }
        };
    }

    let file = match nextfo_exitfile::parse_path(&exit_file) {
        Ok(file) => file,
        Err(e) => {
            eprintln!("nextfo-cli: failed to parse landing file: {e}");
            return ExitCode::from(1);
        }
    };
    if !file.landing.enabled_for_connect() {
        eprintln!(
            "nextfo-cli: landing '{}' is parsed only and is not enabled for connect ({}). 仅解析，不作为连接验收。",
            file.landing.name,
            protocol_variant(&file.landing.params)
        );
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
    let Some(dll) = resolve_wintun_path(wintun_dll) else {
        eprintln!(
            "nextfo-cli: {}",
            nextfo_dataplane::wintun::WintunError::MissingPath
        );
        return ExitCode::from(1);
    };
    if let Err(e) = verify_wintun_dll(&dll, wintun_sha256.as_deref()) {
        eprintln!("nextfo-cli: {e}");
        return ExitCode::from(1);
    }

    #[cfg(not(windows))]
    {
        let _ = (file, front, bin, dll, listen, guard_gate);
        eprintln!("nextfo-cli: TUN inbound is only supported on Windows.");
        ExitCode::from(1)
    }

    #[cfg(windows)]
    {
        match guard_gate {
            connect_guard::Gate::On { unlock_on_exit } => {
                run_connect_windows_guarded(file, front, bin, dll, listen, unlock_on_exit)
            }
            _ => run_connect_windows(file, front, bin, dll, listen),
        }
    }
}

/// `connect --tun --guard --i-understand` on Windows: see `connect_guard`
/// for the order and the failure semantics.
#[cfg(windows)]
fn run_connect_windows_guarded(
    file: ExitFile,
    front: Option<ProxyNode>,
    bin: PathBuf,
    dll: PathBuf,
    listen: String,
    unlock_on_exit: bool,
) -> ExitCode {
    use connect_guard::{
        first_hop_input, pin_front, pin_landing, run_guarded, select_lan, AdapterLan, RealGuard,
        StaticLan, TunSteps,
    };
    use first_hop_cache::{
        resolution_failed_hint, resolve_with_cache, EmptyCache, FileHopCache, HopCache,
        RealBlockPresence,
    };
    use nextfo_dataplane::clashrs_config::TUN_ADAPTER_NAME;
    use nextfo_dataplane::tun_windows::{
        begin_tun_session, preflight_default_route, resolve_before_tun, tun_adapter_luid,
        PhysicalNic, WindowsTunGuard,
    };

    let nic = match preflight_default_route() {
        Ok(nic) => nic,
        Err(e) => {
            eprintln!("nextfo-cli: {e}");
            return ExitCode::from(1);
        }
    };

    // Resolve once, before the guard is applied; any failure: do not start,
    // unless a kept Nextfo block is present and a per-host cache hit exists.
    let mut cache: Box<dyn HopCache> = match FileHopCache::from_default_path() {
        Some(c) => Box::new(c),
        None => Box::new(EmptyCache),
    };
    let block = RealBlockPresence;
    let mut resolve = |host: &str| -> Result<Vec<std::net::IpAddr>, String> {
        resolve_host_quietly(host, resolve_before_tun)
    };
    let landing_resolved = match resolve_with_cache(
        &file.landing.server,
        &mut resolve,
        cache.as_mut(),
        &block,
        &mut |line| println!("{line}"),
        &mut |line| eprintln!("nextfo-cli: {line}"),
    ) {
        Ok(hop) => hop.addrs,
        Err(e) => {
            eprintln!("nextfo-cli: {e}");
            eprintln!("nextfo-cli: {}", resolution_failed_hint());
            return ExitCode::from(1);
        }
    };
    let front_resolved = match &front {
        Some(node) => match resolve_with_cache(
            &node.server,
            &mut resolve,
            cache.as_mut(),
            &block,
            &mut |line| println!("{line}"),
            &mut |line| eprintln!("nextfo-cli: {line}"),
        ) {
            Ok(hop) => hop.addrs,
            Err(e) => {
                eprintln!("nextfo-cli: {e}");
                eprintln!("nextfo-cli: {}", resolution_failed_hint());
                return ExitCode::from(1);
            }
        },
        None => Vec::new(),
    };

    // M5 PR-c: the actual prefixes of the default-route physical adapter
    // from GetAdaptersAddresses; the preflight snapshot is the fallback.
    let lan = match nextfo_netwatch::windows::enumerate_adapters() {
        Ok(adapters) => select_lan(&AdapterLan {
            adapters,
            tun_name: nextfo_dataplane::clashrs_config::TUN_ADAPTER_NAME.to_string(),
            only_if_index: Some(nic.index),
        }),
        Err(e) => {
            eprintln!(
                "nextfo-cli: adapter enumeration failed ({e}); using the preflight NIC subnets"
            );
            select_lan(&StaticLan(nic.subnets.clone()))
        }
    };
    println!(
        "guard: LAN exception from the physical NIC: {} prefix(es) accepted, {} skipped (not private or too broad)",
        lan.accepted.len(),
        lan.skipped
    );
    let hop = first_hop_input(
        &file.landing,
        &landing_resolved,
        front.as_ref().map(|f| (f, front_resolved.as_slice())),
    );

    // clash-rs must not need system DNS for the hops once the guard is on.
    let mut landing = file.landing.clone();
    pin_landing(&mut landing, &landing_resolved);
    let mut pinned_front = front.clone();
    if let Some(f) = pinned_front.as_mut() {
        pin_front(f, &front_resolved);
    }
    let chain = ChainConfig {
        landing,
        front: pinned_front,
        inbound: Inbound::Tun {
            control_socks: listen,
        },
    };

    struct Steps<'a> {
        nic: Option<PhysicalNic>,
        file: &'a ExitFile,
        front: Option<&'a ProxyNode>,
        landing_resolved: &'a [IpAddr],
        front_resolved: &'a [IpAddr],
        chain: ChainConfig,
        dataplane: ClashRsSidecar,
        routes: Option<WindowsTunGuard>,
        running: bool,
    }

    impl TunSteps for Steps<'_> {
        fn start_tun(&mut self) -> Result<u64, String> {
            let nic = self
                .nic
                .take()
                .ok_or_else(|| "TUN session already started".to_string())?;
            let routes = begin_tun_session(
                nic,
                &self.file.landing.server,
                self.landing_resolved,
                self.front.map(|f| f.server.as_str()),
                self.front_resolved,
            )
            .map_err(|e| e.to_string())?;
            self.routes = Some(routes);
            self.dataplane
                .start(&self.chain)
                .map_err(|e| e.to_string())?;
            self.running = true;
            tun_adapter_luid(TUN_ADAPTER_NAME, std::time::Duration::from_secs(15))
                .map_err(|e| e.to_string())
        }

        fn finish_setup(&mut self) -> Result<(), String> {
            match self.routes.as_mut() {
                Some(r) => r
                    .apply_physical_dns_hijack_target()
                    .map_err(|e| e.to_string()),
                None => Err("routes were not set up".into()),
            }
        }

        fn wait(&mut self) -> Result<(), String> {
            print_connect_banner(self.file, self.front);
            println!(
                "guard: ON (WFP fail-closed; on exit the block is kept unless --unlock-on-exit)"
            );
            wait_for_ctrl_c()
        }

        fn restore(&mut self) -> Result<(), String> {
            let mut errors = Vec::new();
            if self.running {
                self.running = false;
                if let Err(e) = self.dataplane.stop() {
                    errors.push(e.to_string());
                }
            }
            if let Some(routes) = self.routes.as_mut() {
                if let Err(e) = routes.restore() {
                    errors.push(e.to_string());
                }
            }
            if errors.is_empty() {
                Ok(())
            } else {
                Err(errors.join("; "))
            }
        }
    }

    let mut dataplane = ClashRsSidecar::new(bin);
    dataplane.set_wintun_dll(dll);
    let mut steps = Steps {
        nic: Some(nic),
        file: &file,
        front: front.as_ref(),
        landing_resolved: &landing_resolved,
        front_resolved: &front_resolved,
        chain,
        dataplane,
        routes: None,
        running: false,
    };
    let outcome = run_guarded(
        &mut RealGuard,
        &mut steps,
        &hop,
        &lan,
        unlock_on_exit,
        &mut |line| println!("{line}"),
        &mut |line| eprintln!("nextfo-cli: {line}"),
    );
    ExitCode::from(outcome.exit_code())
}

#[cfg(windows)]
fn run_connect_windows(
    file: ExitFile,
    front: Option<ProxyNode>,
    bin: PathBuf,
    dll: PathBuf,
    listen: String,
) -> ExitCode {
    use nextfo_dataplane::tun_windows::{
        begin_tun_session, preflight_default_route, resolve_before_tun,
    };

    let nic = match preflight_default_route() {
        Ok(nic) => nic,
        Err(e) => {
            eprintln!("nextfo-cli: {e}");
            return ExitCode::from(1);
        }
    };

    let landing_resolved = match resolve_host_quietly(&file.landing.server, resolve_before_tun) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("nextfo-cli: {e}");
            return ExitCode::from(1);
        }
    };
    let front_resolved = match &front {
        Some(node) => match resolve_host_quietly(&node.server, resolve_before_tun) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("nextfo-cli: {e}");
                return ExitCode::from(1);
            }
        },
        None => Vec::new(),
    };

    let mut guard = match begin_tun_session(
        nic,
        &file.landing.server,
        &landing_resolved,
        front.as_ref().map(|f| f.server.as_str()),
        &front_resolved,
    ) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("nextfo-cli: {e}");
            return ExitCode::from(1);
        }
    };

    let chain = ChainConfig {
        landing: file.landing.clone(),
        front: front.clone(),
        inbound: Inbound::Tun {
            control_socks: listen.clone(),
        },
    };

    let mut dataplane = ClashRsSidecar::new(bin);
    dataplane.set_wintun_dll(dll);
    if let Err(e) = dataplane.start(&chain) {
        eprintln!("nextfo-cli: {e}");
        if let Err(rest) = guard.restore() {
            eprintln!("nextfo-cli: failed to restore routes/DNS after a start error: {rest}");
        }
        return ExitCode::from(1);
    }
    if let Err(e) = guard.apply_physical_dns_hijack_target() {
        eprintln!("nextfo-cli: {e}");
        let _ = dataplane.stop();
        if let Err(rest) = guard.restore() {
            eprintln!("nextfo-cli: failed to restore routes/DNS: {rest}");
        }
        return ExitCode::from(1);
    }

    print_connect_banner(&file, front.as_ref());
    let code = match wait_for_ctrl_c() {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("nextfo-cli: {msg}");
            ExitCode::from(1)
        }
    };
    if let Err(e) = dataplane.stop() {
        eprintln!("nextfo-cli: {e}");
        if let Err(rest) = guard.restore() {
            eprintln!("nextfo-cli: failed to restore routes/DNS: {rest}");
        }
        return ExitCode::from(1);
    }
    if let Err(e) = guard.restore() {
        eprintln!("nextfo-cli: failed to restore routes and DNS: {e}");
        return ExitCode::from(1);
    }
    println!("stopped; TUN, routes, and DNS restored; temporary clash-rs profile deleted.");
    code
}

#[cfg(windows)]
fn resolve_host_quietly(
    host: &str,
    resolve: fn(&str) -> Result<Vec<IpAddr>, nextfo_dataplane::tun_windows::TunSessionError>,
) -> Result<Vec<IpAddr>, String> {
    match classify_host(host) {
        HostLiteral::Literal(ip) => Ok(vec![ip]),
        HostLiteral::Domain(_) => {
            eprintln!(
                "nextfo-cli: resolving a landing or front host before TUN is up (address not printed)."
            );
            resolve(host).map_err(|e| e.to_string())
        }
    }
}

#[cfg(windows)]
fn print_connect_banner(file: &ExitFile, front: Option<&ProxyNode>) {
    println!(
        "mode: Windows TUN (control SOCKS is a readiness probe only; do not use it for checks)"
    );
    println!("landing name: {}", file.landing.name);
    println!("protocol: {}", protocol_variant(&file.landing.params));
    match front {
        Some(front) => {
            println!(
                "front: id={} name={} protocol={}",
                front.id.as_str(),
                front.name,
                front_protocol(&front.kind)
            );
            println!("chain: front -> landing (connect-via), single-hop is not used");
        }
        None => println!("front: none (single hop, the default)"),
    }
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
    let parsed = nextfo_sub::parse_path(&path)
        .map_err(|e| (1, format!("failed to parse subscription file: {e}")))?;
    let (usable, skipped) = classify_fronts(&parsed);
    if usable.is_empty() {
        print_front_listing(&usable, &skipped);
        return Err((
            1,
            "no usable front hop in the subscription. 链式未测，等待协调方。".into(),
        ));
    }
    let selected = select_usable_front(&usable, front_id.as_deref(), front_name.as_deref())?;
    Ok(Some(selected))
}

fn select_usable_front(
    usable: &[ProxyNode],
    front_id: Option<&str>,
    front_name: Option<&str>,
) -> Result<ProxyNode, (u8, String)> {
    let by_id = if let Some(id) = front_id {
        let want = id.trim().to_ascii_lowercase();
        let matches: Vec<&ProxyNode> = usable.iter().filter(|n| n.id.as_str() == want).collect();
        if matches.is_empty() {
            return Err((
                1,
                format!(
                    "no usable front has id {want}. Use --list-fronts. Refusing to start without the requested front."
                ),
            ));
        }
        Some(matches[0].clone())
    } else {
        None
    };
    let by_name = if let Some(name) = front_name {
        let matches: Vec<&ProxyNode> = usable.iter().filter(|n| n.name == name).collect();
        if matches.is_empty() {
            return Err((
                1,
                format!(
                    "no usable front has name '{name}'. Use --list-fronts. Refusing to start without the requested front."
                ),
            ));
        }
        if matches.len() > 1 {
            let ids: Vec<&str> = matches.iter().map(|n| n.id.as_str()).collect();
            return Err((
                1,
                format!(
                    "name '{name}' is ambiguous (ids: {}). Use --front-id.",
                    ids.join(", ")
                ),
            ));
        }
        Some(matches[0].clone())
    } else {
        None
    };
    match (by_id, by_name) {
        (Some(a), Some(b)) if a.id != b.id => Err((
            1,
            "--front-id and --front-name refer to different nodes.".into(),
        )),
        (Some(a), _) => Ok(a),
        (None, Some(b)) => Ok(b),
        (None, None) => unreachable!("caller requires a front selector"),
    }
}

fn classify_fronts(parsed: &ParseResult) -> (Vec<ProxyNode>, Vec<SkippedNode>) {
    let mut usable = Vec::new();
    let mut skipped = parsed.skipped.clone();
    for node in &parsed.nodes {
        match front_skip_reason(&node.kind) {
            None => usable.push(node.clone()),
            Some(reason) => skipped.push(SkippedNode {
                name: Some(node.name.clone()),
                type_name: kind_type_name(&node.kind).into(),
                reason,
            }),
        }
    }
    (usable, skipped)
}

fn front_skip_reason(kind: &ProxyKind) -> Option<String> {
    match kind {
        ProxyKind::Shadowsocks { method, .. } => {
            if is_allowed_front_ss_cipher(method) {
                None
            } else {
                Some("unsupported shadowsocks cipher as a front hop".into())
            }
        }
        other => other.front_protocol_or_skip().err(),
    }
}

fn kind_type_name(kind: &ProxyKind) -> &'static str {
    match kind {
        ProxyKind::Shadowsocks { .. } => "ss",
        ProxyKind::Vmess { .. } => "vmess",
        ProxyKind::Vless { .. } => "vless",
        ProxyKind::Trojan { .. } => "trojan",
        ProxyKind::Hysteria2 { .. } => "hysteria2",
        ProxyKind::Anytls { .. } => "anytls",
    }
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

fn print_smoke_banner(listen: &str, file: &ExitFile, front: Option<&ProxyNode>) {
    let check = match &file.check_url {
        Some(_) => "present",
        None => "absent",
    };
    println!("listen: {listen}");
    println!("landing name: {}", file.landing.name);
    println!("landing server: {}", file.landing.server);
    println!("protocol: {}", protocol_variant(&file.landing.params));
    println!("check_url: {check}");
    match front {
        Some(front) => {
            println!(
                "front: id={} name={} protocol={}",
                front.id.as_str(),
                front.name,
                front_protocol(&front.kind)
            );
            println!("chain: front -> landing (connect-via)");
        }
        None => println!("front: none (single hop)"),
    }
    println!(
        "dataplane: clash-rs {} sidecar (process name clash-rs)",
        nextfo_dataplane::clashrs_config::CLASH_RS_TAG
    );
    println!("Press Ctrl+C to stop.");
}

fn protocol_variant(params: &LandingParams) -> String {
    match params {
        LandingParams::VlessReality { flow, .. } => format!("vless-reality ({flow})"),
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
             [--wintun-dll <path>] [--listen 127.0.0.1:17890]
  nextfo-cli connect --exit-file <path> --tun --sub-file <path> --front-id <hex>
             [--front-name <name>] [--clash-bin <path>] [--wintun-dll <path>]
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
  nextfo-cli service install --i-understand
  nextfo-cli service uninstall --i-understand
  nextfo-cli service status
  nextfo-cli service disconnect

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
                   LAN. wintun.dll is loaded from --wintun-dll or
                   NEXTFO_WINTUN_DLL after a SHA-256 check (official
                   0.14.1 amd64 by default). On Ctrl+C, TUN, routes, and
                   DNS are restored. If another TUN/VPN already owns the
                   default route, connect refuses and does not modify
                   Clash Verge.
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
                   or removing the service never unlocks the WFP guard.
  service status   Shows whether the service is installed and running.
  service disconnect
                   Asks the service to stop its session; the block stays.
  --via-service    On guard status, guard unlock and connect: send the
                   request to the service over the pipe instead of doing it
                   in this process. guard unlock --via-service still needs
                   --i-understand (sent as the explicit confirm field).
                   Service-managed connect sessions are not in this build
                   yet; the service answers unsupported.

This command does not implement import / up / down or the protection
state machine.
"
}

fn version_text() -> String {
    format!("nextfo-cli {VERSION} (Nextfo)")
}

#[derive(Parser, Debug)]
#[command(
    name = "nextfo-cli",
    version = concat!("nextfo-cli ", env!("CARGO_PKG_VERSION"), " (Nextfo)"),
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
        #[arg(long)]
        exit_file: PathBuf,
        /// Path to a local subscription copy (keep this file outside the repository).
        #[arg(long)]
        sub_file: Option<PathBuf>,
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
        /// Path to an official wintun.dll (verified by SHA-256 before load).
        #[arg(long)]
        wintun_dll: Option<PathBuf>,
        /// Expected SHA-256 of wintun.dll (default: official 0.14.1 amd64).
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
        /// --guard --i-understand). Not available in this build's service
        /// yet: it answers `unsupported`.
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
    fn help_and_version_mention_nextfo() {
        assert!(help_text().contains("Nextfo"));
        assert!(help_text().contains("smoke"));
        assert!(help_text().contains("list-fronts"));
        assert!(help_text().contains("front-id"));
        assert!(version_text().contains("Nextfo"));
        assert!(version_text().contains("0.1.0"));
    }

    #[test]
    fn protocol_variant_has_no_secrets() {
        let vless = LandingParams::VlessReality {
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
    fn classify_fronts_keeps_complete_vless_and_hysteria2() {
        let parsed = parse_path(&fixtures().join("sub/clash-vless-hy2-fronts.yaml")).unwrap();
        let (usable, skipped) = classify_fronts(&parsed);
        let labels: Vec<String> = usable.iter().map(|n| front_protocol(&n.kind)).collect();
        assert!(labels.contains(&"vless (tcp+tls)".into()), "{labels:?}");
        assert!(labels.contains(&"vless (tcp+reality)".into()), "{labels:?}");
        assert!(labels.contains(&"vless (ws+tls)".into()), "{labels:?}");
        assert!(labels.contains(&"vless (grpc+tls)".into()), "{labels:?}");
        assert_eq!(labels.iter().filter(|s| *s == "hysteria2").count(), 2);
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("unsupported vless network: xhttp")));
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("vless ws missing path")));
        assert!(skipped
            .iter()
            .any(|s| s.reason.contains("unsupported hysteria2 obfs")));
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
        assert!(!chained.contains("154.64.228.17"));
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
        assert!(!chained.contains("154.64.228.17"));
    }

    #[test]
    fn front_cipher_list_is_the_dataplane_list() {
        for cipher in FRONT_SS_CIPHERS {
            assert!(is_allowed_front_ss_cipher(cipher));
        }
        assert!(!is_allowed_front_ss_cipher("rc4-md5"));
    }
}
