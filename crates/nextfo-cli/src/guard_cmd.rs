//! `nextfo-cli guard …`: emergency unlock / cleanup first, then status,
//! plan, and apply for the M4 user-mode WFP guard.
//!
//! The acknowledgement for `unlock` / `emergency-unlock` / `cleanup` /
//! `apply` is checked before any WFP call (and, for `apply`, before the
//! landing file is even read) on every platform. `connect --tun --guard`
//! (see `connect_guard`) drives the same engine during a TUN session.

use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;

use crate::connect_guard::{front_transport, landing_transport};
use clap::{Args, Subcommand, ValueEnum};
use nextfo_guard::{
    audit_lines, build_policy, generate_rules, FirstHopInput, GuardError, GuardInput, GuardPolicy,
    HopRole, Prefix, Redaction, Transport, TunPermit,
};

#[derive(Subcommand, Debug)]
pub(crate) enum GuardCommand {
    /// Emergency unlock: remove every Nextfo WFP object; protection is off.
    /// Requires --i-understand. Alias: emergency-unlock.
    #[command(visible_alias = "emergency-unlock")]
    Unlock {
        /// Acknowledge: 我知道此时公网不再经 VPS，保护已关闭
        #[arg(long)]
        i_understand: bool,
        /// Ask the NextfoGuard service over \\.\pipe\NextfoGuard instead
        /// of calling WFP from this process.
        #[arg(long)]
        via_service: bool,
    },
    /// Restore the session, release protection and verify removal via the service.
    Release {
        /// Confirm that public traffic will no longer be forced through the VPS.
        #[arg(long, required = true)]
        i_understand: bool,
        /// Use the service. This operation has no direct WFP path.
        #[arg(long, required = true)]
        via_service: bool,
    },
    /// Recovery: remove every Nextfo WFP object after a failed apply, a
    /// reboot, or lost state. Idempotent. Requires --i-understand.
    Cleanup {
        /// Acknowledge: 我知道此时公网不再经 VPS，保护已关闭
        #[arg(long)]
        i_understand: bool,
    },
    /// G-3 orphan recovery: clean exact-match TUN leftovers (hijack-pair
    /// DNS reset to DHCP, split-default routes, IPv6 block route) after
    /// the owning process died. Does not remove WFP filters; run
    /// `guard unlock` separately to release the block. Administrator.
    /// Requires --i-understand.
    RecoverOrphaned {
        /// Acknowledge: 我知道这会重置被劫持的 DNS 并删除残留路由
        #[arg(long)]
        i_understand: bool,
    },
    /// Show Nextfo WFP provider / sublayer / filters (Administrator), or
    /// ask the NextfoGuard service with --via-service.
    Status {
        /// Ask the NextfoGuard service over \\.\pipe\NextfoGuard.
        #[arg(long)]
        via_service: bool,
    },
    /// Print the fail-closed rule set without touching WFP.
    Plan(GuardInputArgs),
    /// Install the rule set as persistent WFP filters (Administrator).
    /// Cuts public traffic except the first hop. Requires --i-understand.
    /// For a TUN session use `connect --tun --guard` instead.
    Apply {
        /// Acknowledge: 我知道应用后公网将被阻断，只放行第一跳、局域网和隧道
        #[arg(long)]
        i_understand: bool,
        #[command(flatten)]
        args: GuardInputArgs,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum TransportArg {
    Tcp,
    Udp,
    TcpUdp,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub(crate) enum RoleArg {
    Landing,
    Front,
}

#[derive(Args, Debug)]
pub(crate) struct GuardInputArgs {
    /// Landing file; its server/port is the first hop unless a front is selected.
    #[arg(long)]
    exit_file: Option<PathBuf>,
    /// Local subscription copy (with --front-id / --front-name for two-hop).
    #[arg(long)]
    sub_file: Option<PathBuf>,
    /// NodeId (32-char hex) of the front hop (two-hop only).
    #[arg(long)]
    front_id: Option<String>,
    /// Name of the front hop (two-hop only, must be unique).
    #[arg(long)]
    front_name: Option<String>,
    /// First-hop host when no --exit-file is given (IP or domain).
    #[arg(long)]
    first_hop_host: Option<String>,
    /// First-hop port when no --exit-file is given.
    #[arg(long)]
    first_hop_port: Option<u16>,
    /// Role of a manual first hop.
    #[arg(long, value_enum, default_value = "landing")]
    first_hop_role: RoleArg,
    /// Pre-resolved first-hop address (repeatable). Required when the host
    /// is a domain; the guard never resolves names itself.
    #[arg(long = "first-hop-ip")]
    first_hop_ip: Vec<IpAddr>,
    /// Override the first-hop transport.
    #[arg(long, value_enum)]
    first_hop_proto: Option<TransportArg>,
    /// LUID of the M3 TUN adapter. Without it no TUN permit is installed and
    /// public traffic stays blocked until apply is re-run with it.
    #[arg(long)]
    tun_luid: Option<u64>,
    /// Current physical NIC subnet (repeatable), e.g. 192.168.1.0/24.
    #[arg(long = "lan")]
    lan: Vec<String>,
}

pub(crate) fn run(cmd: GuardCommand) -> ExitCode {
    match cmd {
        GuardCommand::Unlock {
            i_understand,
            via_service: true,
        } => crate::service_cmd::via_unlock(i_understand),
        GuardCommand::Unlock { i_understand, .. } => run_unlock(i_understand),
        GuardCommand::Release {
            i_understand,
            via_service,
        } => crate::service_cmd::via_release(i_understand, via_service),
        GuardCommand::Cleanup { i_understand } => run_cleanup(i_understand),
        GuardCommand::RecoverOrphaned { i_understand } => run_recover_orphaned(i_understand),
        GuardCommand::Status { via_service: true } => crate::service_cmd::via_status(),
        GuardCommand::Status { .. } => run_status(),
        GuardCommand::Plan(args) => run_plan(args),
        GuardCommand::Apply { i_understand, args } => run_apply(i_understand, args),
    }
}

fn report_error(e: &GuardError) -> ExitCode {
    eprintln!("nextfo-cli: {e}");
    match e {
        GuardError::AckRequired | GuardError::ApplyAckRequired => ExitCode::from(2),
        _ => ExitCode::from(1),
    }
}

fn run_unlock(i_understand: bool) -> ExitCode {
    match nextfo_guard::emergency_unlock(i_understand) {
        Ok(report) => {
            println!("emergency unlock: {report}");
            println!("protection is OFF: public traffic is no longer forced through the VPS.");
            ExitCode::SUCCESS
        }
        Err(e) => report_error(&e),
    }
}

fn run_cleanup(i_understand: bool) -> ExitCode {
    match nextfo_guard::cleanup_acknowledged(i_understand) {
        Ok(report) => {
            println!("cleanup: {report}");
            println!("protection is OFF: no Nextfo WFP filter remains.");
            ExitCode::SUCCESS
        }
        Err(e) => report_error(&e),
    }
}

fn run_recover_orphaned(i_understand: bool) -> ExitCode {
    if !i_understand {
        eprintln!(
            "nextfo-cli: recover-orphaned resets hijacked DNS to DHCP and deletes leftover split/IPv6-block routes. Re-run with --i-understand."
        );
        return ExitCode::from(2);
    }
    #[cfg(windows)]
    {
        match nextfo_dataplane::tun_windows::recover_orphaned_tun_state() {
            Ok(report) => {
                println!(
                    "orphan recovery: DNS reset on {} interface(s), split defaults cleaned: {}, IPv6 block cleaned: {}",
                    report.dns_reset_interfaces.len(),
                    report.split_defaults_cleaned,
                    report.ipv6_block_cleaned
                );
                println!(
                    "WFP filters were not touched; the block stays until `guard unlock --i-understand`."
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("nextfo-cli: orphan recovery incomplete: {e}");
                ExitCode::from(1)
            }
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("nextfo-cli: recover-orphaned is Windows-only.");
        ExitCode::from(1)
    }
}

fn run_status() -> ExitCode {
    match nextfo_guard::status() {
        Ok(status) => {
            println!("{status}");
            ExitCode::SUCCESS
        }
        Err(e) => report_error(&e),
    }
}

fn run_plan(args: GuardInputArgs) -> ExitCode {
    let policy = match policy_from_args(&args) {
        Ok(p) => p,
        Err((code, msg)) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(code);
        }
    };
    print_plan(&policy);
    println!("plan only: nothing was installed.");
    ExitCode::SUCCESS
}

fn run_apply(i_understand: bool, args: GuardInputArgs) -> ExitCode {
    // Before parsing inputs and before any WFP call, on every platform.
    if let Err(e) = nextfo_guard::require_apply_acknowledgement(i_understand) {
        return report_error(&GuardError::from(e));
    }
    let policy = match policy_from_args(&args) {
        Ok(p) => p,
        Err((code, msg)) => {
            eprintln!("nextfo-cli: {msg}");
            return ExitCode::from(code);
        }
    };
    print_plan(&policy);
    println!(
        "installing persistent WFP filters (survive exit and reboot). Recover with: nextfo-cli guard unlock --i-understand"
    );
    match nextfo_guard::apply_acknowledged(&policy, i_understand) {
        Ok(report) => {
            println!(
                "applied {} filter(s); replaced: {}",
                report.filters_added, report.replaced
            );
            println!("guard is a fail-closed block; it does not by itself mean the tunnel is up.");
            ExitCode::SUCCESS
        }
        Err(e) => report_error(&e),
    }
}

fn print_plan(policy: &GuardPolicy) {
    println!(
        "first hop: {} ({}), {} address(es), transport {} (addresses and port not printed)",
        policy.role.as_str(),
        match policy.role {
            HopRole::Landing => "single-hop",
            HopRole::Front => "two-hop, explicitly selected",
        },
        policy.first_hop_addrs.len(),
        policy.transport.as_str()
    );
    match policy.tun {
        TunPermit::Luid(_) => println!("tun: permit by LUID"),
        TunPermit::Pending => println!(
            "tun: pending (no TUN permit; public traffic stays blocked until apply is re-run with --tun-luid)"
        ),
    }
    for line in audit_lines(&generate_rules(policy), Redaction::FirstHop) {
        println!("  {line}");
    }
}

fn policy_from_args(args: &GuardInputArgs) -> Result<GuardPolicy, (u8, String)> {
    let mut lan = Vec::new();
    for text in &args.lan {
        lan.push(text.parse::<Prefix>().map_err(|e| (2, e.to_string()))?);
    }

    let mut first_hop = if let Some(exit_file) = &args.exit_file {
        if args.first_hop_host.is_some() || args.first_hop_port.is_some() {
            return Err((
                2,
                "use either --exit-file or --first-hop-host/--first-hop-port, not both".into(),
            ));
        }
        if (args.front_id.is_some() || args.front_name.is_some()) && args.sub_file.is_none() {
            return Err((2, "--front-id / --front-name require --sub-file.".into()));
        }
        if args.sub_file.is_some() && args.front_id.is_none() && args.front_name.is_none() {
            return Err((
                1,
                "--sub-file was given without --front-id or --front-name. Two-hop must be selected explicitly.".into(),
            ));
        }
        let file = nextfo_exitfile::parse_path(exit_file)
            .map_err(|_| (1, "failed to parse landing file".to_string()))?;
        if !file.landing.enabled_for_connect() {
            return Err((1, crate::unsupported_landing(&file.landing.params)));
        }
        match crate::resolve_front(
            args.sub_file.clone(),
            args.front_id.clone(),
            args.front_name.clone(),
        )? {
            Some(node) => FirstHopInput {
                role: HopRole::Front,
                host: node.server.clone(),
                resolved: Vec::new(),
                port: node.port,
                transport: front_transport(&node.kind),
            },
            None => FirstHopInput {
                role: HopRole::Landing,
                host: file.landing.server.clone(),
                resolved: Vec::new(),
                port: file.landing.port,
                transport: landing_transport(&file.landing.params),
            },
        }
    } else {
        if args.sub_file.is_some() || args.front_id.is_some() || args.front_name.is_some() {
            return Err((
                2,
                "--sub-file / --front-id / --front-name require --exit-file.".into(),
            ));
        }
        let (Some(host), Some(port)) = (&args.first_hop_host, args.first_hop_port) else {
            return Err((
                2,
                "give --exit-file, or both --first-hop-host and --first-hop-port. See guard plan --help.".into(),
            ));
        };
        FirstHopInput {
            role: match args.first_hop_role {
                RoleArg::Landing => HopRole::Landing,
                RoleArg::Front => HopRole::Front,
            },
            host: host.clone(),
            resolved: Vec::new(),
            port,
            transport: Transport::Tcp,
        }
    };
    first_hop.resolved = args.first_hop_ip.clone();
    if let Some(t) = args.first_hop_proto {
        first_hop.transport = match t {
            TransportArg::Tcp => Transport::Tcp,
            TransportArg::Udp => Transport::Udp,
            TransportArg::TcpUdp => Transport::TcpUdp,
        };
    }

    build_policy(&GuardInput {
        first_hop,
        tun_luid: args.tun_luid,
        lan,
        extra_lan: Vec::new(),
    })
    .map_err(|e| (1, e.to_string()))
}
