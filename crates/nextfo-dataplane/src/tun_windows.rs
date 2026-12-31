//! Windows TUN preflight, route/DNS snapshot, exceptions, and restore.
//!
//! Nextfo owns Windows route and DNS recovery and the landing/front
//! bypass routes. This module always attempts restore
//! on [`WindowsTunGuard::restore`] and on drop.
//!
//! Addresses are not written to logs. Failures name the *kind* of route
//! (landing / front / LAN / IPv6 block) rather than the destination.

#![cfg(windows)]

use nextfo_core::operation::{Clock, OperationFailure, Stage, SystemClock};
use std::net::IpAddr;
use std::process::Output;
#[cfg(test)]
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use crate::route_exceptions::{
    build_route_exceptions, ExceptionKind, ExceptionRequest, RouteException,
};

/// Why TUN cannot start, or why a route/DNS step failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TunSessionError {
    /// The process is not running as Administrator.
    NotAdministrator,
    /// Another TUN/VPN adapter already owns the default route.
    OtherTunOwnsDefault(String),
    /// No usable physical default route was found.
    NoPhysicalDefault(String),
    /// A snapshot proved the physical interface or selected route changed.
    AdapterChanged,
    /// DNS inventory failed before any mutation on this pass.
    DnsSnapshotUnavailable,
    /// NRPT rules with explicit name servers are present (G-12):
    /// namespace-scoped DNS bypasses the per-NIC hijack, so starting
    /// would leak those namespaces off-tunnel.
    NrptDnsPresent,
    /// A helper command failed.
    Command(String),
    /// Building the exception list failed.
    Exceptions(String),
}

impl std::fmt::Display for TunSessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TunSessionError::NotAdministrator => write!(
                f,
                "Windows TUN requires an elevated Administrator process. \
                 Re-run from an elevated prompt. Nothing was changed."
            ),
            TunSessionError::OtherTunOwnsDefault(why) => write!(
                f,
                "refusing to start TUN: another TUN/VPN adapter already owns \
                 the default route ({why}). Disable that adapter first. \
                 Nextfo will not modify or restart Clash Verge or any other VPN."
            ),
            TunSessionError::NoPhysicalDefault(why) => {
                write!(f, "cannot locate the physical default route: {why}")
            }
            TunSessionError::AdapterChanged => f.write_str("physical adapter identity changed"),
            TunSessionError::DnsSnapshotUnavailable => {
                f.write_str("DNS adapter snapshot unavailable")
            }
            TunSessionError::NrptDnsPresent => f.write_str(
                "NRPT DNS rules with explicit name servers are present;                  namespace-scoped DNS would bypass the tunnel. Remove or                  disable those NRPT rules first. Nothing was changed.",
            ),
            TunSessionError::Command(why) => write!(f, "{why}"),
            TunSessionError::Exceptions(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for TunSessionError {}

/// Runs an external helper (`powershell`, `netsh`, `route`). The real one is
/// [`SystemRunner`]; tests use a fake so they never touch the routing table,
/// DNS settings or adapters of the machine running them.
pub trait Runner: Send + Sync {
    /// Fakes already report the DNS mode in their synthetic snapshots.
    fn classify_dns(&self, _nic: &mut PhysicalNic) -> Result<(), TunSessionError> {
        Ok(())
    }
    /// Real writes require an independent readback before releasing ownership.
    fn verify_dns(&self, _nic: &PhysicalNic) -> Result<(), TunSessionError> {
        Ok(())
    }
    /// Runs `program` with `args` and returns its output.
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Output>;
}

/// Runs the real commands.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

mod journal;
#[path = "restore_dns.rs"]
mod restore_dns;
pub use journal::{replay_recovery, replay_recovery_authenticated, RecoveryWriter};
impl Runner for SystemRunner {
    fn classify_dns(&self, nic: &mut PhysicalNic) -> Result<(), TunSessionError> {
        restore_dns::classify(nic)
    }
    fn verify_dns(&self, nic: &PhysicalNic) -> Result<(), TunSessionError> {
        let now = read_physical_nic_with(self, nic.index, nic.alias.as_str())
            .map_err(|_| TunSessionError::DnsSnapshotUnavailable)?;
        restore_dns::verify(nic, &now)
    }
    fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Output> {
        crate::windows_helper::run(program, args)
    }
}

/// Decodes console output: UTF-8 when it is valid UTF-8 (our PowerShell
/// scripts switch their output to UTF-8), otherwise the console OEM code
/// page (e.g. 936 on a Chinese system, where `netsh` / `route` write GBK).
pub fn decode_console(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => decode_oem(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned()),
    }
}

fn decode_oem(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP};
    if bytes.is_empty() {
        return Some(String::new());
    }
    let len = i32::try_from(bytes.len()).ok()?;
    // SAFETY: the pointers and lengths describe valid buffers for the
    // duration of each call; the first call only measures.
    unsafe {
        let needed = MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, std::ptr::null_mut(), 0);
        if needed <= 0 {
            return None;
        }
        let mut wide = vec![0u16; needed as usize];
        let written =
            MultiByteToWideChar(CP_OEMCP, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), needed);
        if written <= 0 {
            return None;
        }
        wide.truncate(written as usize);
        Some(String::from_utf16_lossy(&wide))
    }
}

/// Fixed-category failure text for a helper process (G-36): exit code
/// only. Raw stdout/stderr never enters errors or logs — PowerShell
/// error text can carry adapter aliases/GUIDs, DNS servers, paths, and
/// other machine-identifying detail that redaction lists cannot
/// reliably enumerate.
fn helper_failure(output: &Output) -> String {
    match output.status.code() {
        Some(code) => format!("exit code {code}"),
        None => "no exit code".into(),
    }
}

/// IPv6 DNS hijack target: Cloudflare anycast, the IPv6 counterpart of
/// the IPv4 target 1.1.1.1. Inside `2000::/3`, so queries to it are
/// unreachable while the session's IPv6 block route is installed.
const IPV6_DNS_HIJACK_TARGET: IpAddr = IpAddr::V6(std::net::Ipv6Addr::new(
    0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111,
));

/// Prefix that makes Windows PowerShell write its output as UTF-8.
const PS_UTF8: &str = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n";

fn ps_args(script: &str) -> [&str; 4] {
    ["-NoProfile", "-NonInteractive", "-Command", script]
}

/// Snapshot of the physical NIC used to restore state.
#[derive(Debug, Clone)]
pub struct PhysicalNic {
    /// Interface index.
    pub index: u32,
    /// Stable adapter GUID, in addition to the reusable interface index.
    pub identity: String,
    /// Interface alias (display only: commands address the NIC by
    /// `index`, because non-ASCII aliases such as 「以太网」 broke `netsh`).
    pub alias: String,
    /// IPv4 gateway used for host bypass routes.
    pub gateway_v4: Option<IpAddr>,
    /// IPv4/IPv6 subnets currently assigned to the NIC.
    pub subnets: Vec<(IpAddr, u8)>,
    /// IPv4 DNS servers, or empty when the NIC uses DHCP DNS.
    pub dns_v4: Vec<IpAddr>,
    /// True when IPv4 DNS was DHCP-assigned.
    pub dns_v4_dhcp: bool,
    /// IPv6 DNS servers, or empty when the NIC uses DHCPv6/RA DNS.
    pub dns_v6: Vec<IpAddr>,
    /// True when IPv6 DNS was DHCPv6/RA-assigned.
    pub dns_v6_dhcp: bool,
}

/// Live default-route row used for preflight.
#[derive(Debug, Clone)]
pub struct DefaultRouteRow {
    /// Adapter reports HardwareInterface=true. Virtual-switch host
    /// NICs report false and are still DNS-hijacked (G-12); only the
    /// primary egress selection requires a physical adapter.
    pub physical: bool,
    /// False when the adapter lookup for this route failed (G-11): the
    /// row cannot be classified physical/virtual, so DNS coverage must
    /// refuse instead of silently skipping it.
    pub adapter_known: bool,
    /// Sum of route and interface metrics.
    pub metric: u64,
    /// Destination prefix (`0.0.0.0/0`, `0.0.0.0/1`, or `128.0.0.0/1`).
    pub destination: String,
    /// Interface index.
    pub if_index: u32,
    /// Interface alias.
    pub alias: String,
    /// Interface description (driver).
    pub description: String,
    /// `MediaType` / ifType string from Get-NetAdapter.
    pub media_type: String,
}

/// Guard that restores routes and DNS when dropped.
pub struct WindowsTunGuard {
    runner: Arc<dyn Runner>,
    recovery: Option<journal::Journal>,
    nic: PhysicalNic,
    /// Other physical NICs holding an IPv4 default route, snapshotted
    /// when DNS is hijacked so their DNS is hijacked and restored too.
    /// Empty until the first DNS hijack (single-NIC setups stay empty).
    extra_dns_nics: Vec<PhysicalNic>,
    added: Vec<AddedRoute>,
    dns_changed: bool,
    /// Number of NICs in [primary, extras...] with both writes confirmed.
    /// The first unfinished NIC may have changed even on a helper error.
    dns_applied_prefix: usize,
    // A partial restore invalidates any claim that the prefix is still applied.
    dns_restore_pending: bool,
    restored: bool,
    /// True once route setup ran (even if it failed partway): the TUN
    /// session may have left clash-rs split-default routes behind, so
    /// restore must attempt their verified cleanup.
    routes_applied: bool,
    /// True once the split-default cleanup confirmed both destinations
    /// absent or removed.
    split_defaults_cleaned: bool,
}

#[derive(Debug, Clone)]
struct AddedRoute {
    identity: RouteIdentity,
    purpose: RoutePurpose,
    ownership: RouteOwnership,
}

/// Route keys are typed so generated PowerShell never interpolates an
/// unvalidated host/alias. ActiveStore, metric 1 and NetMgmt are fixed.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RouteIdentity {
    destination: IpAddr,
    prefix: u8,
    interface: u32,
    next_hop: IpAddr,
}

fn ipv6_block() -> RouteIdentity {
    RouteIdentity {
        destination: IpAddr::V6(std::net::Ipv6Addr::new(0x2000, 0, 0, 0, 0, 0, 0, 0)),
        prefix: 3,
        interface: 1,
        next_hop: IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
    }
}

impl std::fmt::Debug for RouteIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RouteIdentity(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy)]
enum RoutePurpose {
    Bypass(ExceptionKind),
    Ipv6Block,
}

impl RoutePurpose {
    fn label(self) -> &'static str {
        match self {
            Self::Bypass(ExceptionKind::Landing) => "landing bypass",
            Self::Bypass(ExceptionKind::Front) => "front bypass",
            Self::Bypass(ExceptionKind::Lan) => "LAN bypass",
            Self::Ipv6Block => "IPv6 unreachability",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum RouteOwnership {
    /// A controlled helper receipt confirmed this invocation created it.
    Created,
    /// The write result is unknown. Presence alone is not ownership proof.
    Uncertain,
}

/// Returns true when the current process token is elevated.
pub fn is_administrator() -> bool {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation: TOKEN_ELEVATION = std::mem::zeroed();
        let mut length = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of_val(&elevation) as u32,
            &mut length,
        ) != 0;
        CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Looks at the current 0/0 and split-default routes and refuses if a
/// TUN/VPN adapter already owns them.
pub fn preflight_default_route() -> Result<PhysicalNic, TunSessionError> {
    if !is_administrator() {
        return Err(TunSessionError::NotAdministrator);
    }
    let rows = list_default_routes()?;
    for row in &rows {
        if is_foreign_tun_adapter(row) {
            return Err(TunSessionError::OtherTunOwnsDefault(format!(
                "interface '{}' ({}) holds {}",
                row.alias, row.description, row.destination
            )));
        }
    }
    let default = select_physical_default(&rows).ok_or_else(|| {
        TunSessionError::NoPhysicalDefault("no IPv4 default route (0.0.0.0/0)".into())
    })?;
    if is_foreign_tun_adapter(default) {
        return Err(TunSessionError::OtherTunOwnsDefault(format!(
            "interface '{}' ({}) holds 0.0.0.0/0",
            default.alias, default.description
        )));
    }
    read_physical_nic(default.if_index, &default.alias)
}

fn select_physical_default(rows: &[DefaultRouteRow]) -> Option<&DefaultRouteRow> {
    rows.iter()
        .filter(|r| r.destination == "0.0.0.0/0" && r.physical && !is_foreign_tun_adapter(r))
        .min_by_key(|r| (r.metric, r.if_index))
}

/// Re-read the selected physical route while allowing only our own TUN's
/// split-default rows. A new physical default or foreign tunnel invalidates setup.
pub fn read_selected_physical_nic(index: u32, alias: &str) -> Result<PhysicalNic, TunSessionError> {
    let rows = list_default_routes()?;
    if select_physical_default(&rows).is_some_and(|r| r.if_index != index)
        || rows.iter().any(|r| {
            is_foreign_tun_adapter(r)
                && !r
                    .alias
                    .eq_ignore_ascii_case(crate::clashrs_config::TUN_ADAPTER_NAME)
        })
    {
        return Err(TunSessionError::AdapterChanged);
    }
    if select_physical_default(&rows).is_none() {
        return Err(TunSessionError::NoPhysicalDefault(
            "connection plan physical route unavailable".into(),
        ));
    }
    read_physical_nic(index, alias)
}

/// True when the adapter looks like a TUN/VPN rather than a physical NIC.
pub fn is_foreign_tun_adapter(row: &DefaultRouteRow) -> bool {
    let blob = format!(
        "{} {} {}",
        row.alias.to_ascii_lowercase(),
        row.description.to_ascii_lowercase(),
        row.media_type.to_ascii_lowercase()
    );
    const NEEDLES: &[&str] = &[
        "wintun",
        "wireguard",
        "clash",
        "meta",
        "tun",
        "tap-windows",
        "tap-win",
        "cloudflare",
        "warp",
        "openvpn",
        "tailscale",
        "zerotier",
        "nordlynx",
        "softether",
        "sing-box",
        "mihomo",
    ];
    if NEEDLES.iter().any(|n| blob.contains(n)) {
        return true;
    }
    // IANA ifType 131 is tunnelling; Get-NetAdapter MediaType may say "Tunnel".
    blob.contains("tunnel")
}

/// Resolves `host` with the system resolver. Must be called before TUN is up.
///
/// The addresses themselves are not formatted into the error string.
pub fn resolve_before_tun(host: &str) -> Result<Vec<IpAddr>, TunSessionError> {
    crate::windows_dns::resolve(host).map_err(|e| TunSessionError::Command(e.to_string()))
}

/// Interval between two TUN adapter probes.
pub const TUN_PROBE_INTERVAL: Duration = Duration::from_millis(500);

/// After clash-rs reported the TUN ready: the LUID of the Nextfo TUN
/// adapter (`name`, see `clashrs_config::TUN_ADAPTER_NAME`), polled for up
/// to `timeout`. Used for the WFP guard's TUN permit. Read-only.
///
/// One probe returns the adapter count, the LUID, and the operational
/// state together, so the LUID can never come from a different adapter
/// than the one the readiness probe saw: exactly one same-named adapter
/// that is operational supplies a LUID. A missing, duplicated, or
/// not-yet-up adapter is not an error, it just means "poll again".
/// Only the timeout (or failing to start PowerShell at all) is an error.
pub fn tun_adapter_luid(name: &str, timeout: Duration) -> Result<u64, TunSessionError> {
    tun_adapter_luid_with(
        &SystemRunner,
        name,
        timeout,
        TUN_PROBE_INTERVAL,
        &SystemClock,
    )
}

fn tun_adapter_luid_with(
    runner: &dyn Runner,
    name: &str,
    timeout: Duration,
    interval: Duration,
    clock: &dyn Clock,
) -> Result<u64, TunSessionError> {
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(TunSessionError::Command("invalid TUN adapter name".into()));
    }
    let script = format!(
        "{PS_UTF8}$ErrorActionPreference = 'Stop'\n\
         try {{\n\
           $adapters = @(Get-NetAdapter -Name '{name}' -IncludeHidden -ErrorAction Stop)\n\
           if ($adapters.Count -eq 1) {{\n\
             $a = $adapters[0]\n\
             $up = ([int]$a.InterfaceOperationalStatus -eq 1)\n\
             @{{ count = 1; luid = [string]$a.NetLuid; up = $up }} | ConvertTo-Json -Compress\n\
           }} else {{\n\
             @{{ count = $adapters.Count; luid = $null; up = $false }} | ConvertTo-Json -Compress\n\
           }}\n\
         }} catch {{\n\
           @{{ count = 0; luid = $null; up = $false }} | ConvertTo-Json -Compress\n\
         }}\n\
         exit 0"
    );
    let stage = Stage::new(crate::windows_helper::current_context(), timeout, clock);
    loop {
        let timeout_error = || {
            TunSessionError::Command(format!(
                "the Nextfo TUN adapter did not appear within {} s; cannot add the WFP TUN permit",
                timeout.as_secs()
            ))
        };
        if let Err(error) = stage.remaining() {
            return Err(if error == OperationFailure::Cancelled {
                TunSessionError::Command("TUN readiness cancelled".into())
            } else {
                timeout_error()
            });
        }
        let result = {
            let _stage = crate::windows_helper::enter_context(stage.context().clone());
            runner.run("powershell", &ps_args(&script))
        };
        if let Err(error) = stage.remaining() {
            return Err(if error == OperationFailure::Cancelled {
                TunSessionError::Command("TUN readiness cancelled".into())
            } else {
                timeout_error()
            });
        }
        let output = result.map_err(|_| {
            TunSessionError::Command("failed to spawn PowerShell readiness helper".into())
        })?;
        if output.status.success() {
            if let Some(luid) = parse_luid_probe(&decode_console(&output.stdout)) {
                return Ok(luid);
            }
        }
        // On expiry, the next iteration returns the fixed timeout category.
        let _ = stage.pause(interval);
    }
}
/// Waits for a usable Nextfo TUN, not merely an adapter LUID or SOCKS listener.
/// The child is checked before every read-only probe; no DNS setting is changed.
pub fn wait_tun_ready(
    timeout: Duration,
    child_alive: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), TunSessionError> {
    wait_tun_ready_with(
        &SystemRunner,
        timeout,
        TUN_PROBE_INTERVAL,
        &SystemClock,
        child_alive,
    )
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct TunReadiness {
    up: bool,
    address: bool,
    lower_route: bool,
    upper_route: bool,
}

impl TunReadiness {
    fn ready(&self) -> bool {
        self.up && self.address && self.lower_route && self.upper_route
    }
}

#[derive(Default)]
struct ReadinessProgress {
    probes: u32,
    snapshot: Option<TunReadiness>,
    helper: &'static str,
    late: bool,
    counts: [u32; 6],
    recorded: Option<RecordedReadiness>,
}

struct RecordedReadiness {
    probe: u32,
    elapsed: Duration,
    late: bool,
    snapshot: TunReadiness,
}

impl ReadinessProgress {
    fn begin_probe(&mut self) {
        self.probes = self.probes.saturating_add(1);
    }

    fn current_ready(&self) -> bool {
        // Payload-only predicate; the caller retains deadline and child admission checks.
        self.snapshot.is_some_and(|s| s.ready())
    }

    fn observe(&mut self, result: &std::io::Result<Output>, late: bool, elapsed: Duration) {
        self.snapshot = None;
        self.late = late;
        self.helper = match result {
            Ok(output) if !output.status.success() => "exit_failure",
            Ok(output) => match serde_json::from_slice::<TunReadiness>(&output.stdout) {
                Ok(snapshot) => {
                    self.snapshot = Some(snapshot);
                    "snapshot"
                }
                Err(_) => "invalid_output",
            },
            Err(error) if error.kind() == std::io::ErrorKind::TimedOut => "timeout",
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => "cancelled",
            Err(_) => "io_failure",
        };
        let index = match self.helper {
            "snapshot" => 0,
            "exit_failure" => 1,
            "invalid_output" => 2,
            "timeout" => 3,
            "cancelled" => 4,
            _ => 5,
        };
        self.counts[index] = self.counts[index].saturating_add(1);
        if let Some(snapshot) = self.snapshot {
            self.recorded = Some(RecordedReadiness {
                probe: self.probes,
                elapsed,
                late,
                snapshot,
            });
        }
    }

    fn failure(&self, failure: OperationFailure, elapsed: Duration) -> TunSessionError {
        let reason = if failure == OperationFailure::Cancelled {
            "cancelled"
        } else {
            "timeout"
        };
        let flag = |value: Option<bool>| match value {
            Some(true) => "true",
            Some(false) => "false",
            None => "unknown",
        };
        let recorded = self.recorded.as_ref();
        let number =
            |value: Option<u128>| value.map_or_else(|| "unknown".into(), |n| n.to_string());
        TunSessionError::Command(format!(
            "Nextfo TUN readiness {reason}; probes={}; elapsed_ms={}; helper={}; late={}; up={}; address={}; lower_route={}; upper_route={}; evidence_version=2; count_snapshot={}; count_exit_failure={}; count_invalid_output={}; count_timeout={}; count_cancelled={}; count_io_failure={}; recorded={}; recorded_probe={}; recorded_elapsed_ms={}; recorded_age_ms={}; recorded_late={}; recorded_up={}; recorded_address={}; recorded_lower_route={}; recorded_upper_route={}; physical DNS was not changed",
            self.probes,
            elapsed.as_millis(),
            if self.helper.is_empty() { "not_run" } else { self.helper },
            self.late,
            flag(self.snapshot.map(|s| s.up)),
            flag(self.snapshot.map(|s| s.address)),
            flag(self.snapshot.map(|s| s.lower_route)),
            flag(self.snapshot.map(|s| s.upper_route)),
            self.counts[0],
            self.counts[1],
            self.counts[2],
            self.counts[3],
            self.counts[4],
            self.counts[5],
            if recorded.is_some() { "recorded" } else { "none" },
            number(recorded.map(|r| u128::from(r.probe))),
            number(recorded.map(|r| r.elapsed.as_millis())),
            number(recorded.map(|r| elapsed.saturating_sub(r.elapsed).as_millis())),
            flag(recorded.map(|r| r.late)),
            flag(recorded.map(|r| r.snapshot.up)),
            flag(recorded.map(|r| r.snapshot.address)),
            flag(recorded.map(|r| r.snapshot.lower_route)),
            flag(recorded.map(|r| r.snapshot.upper_route)),
        ))
    }
}

fn wait_tun_ready_with(
    runner: &dyn Runner,
    timeout: Duration,
    interval: Duration,
    clock: &dyn Clock,
    child_alive: &mut dyn FnMut() -> Result<(), String>,
) -> Result<(), TunSessionError> {
    use crate::clashrs_config::{TUN_ADAPTER_NAME, TUN_GATEWAY};
    let (gateway, prefix) = TUN_GATEWAY.split_once('/').expect("fixed TUN prefix");
    // Only booleans leave PowerShell. Never return addresses, routing tables,
    // descriptions, or helper exception text to the caller or a log.
    let script = format!(
        r#"{PS_UTF8}
$ErrorActionPreference = 'Stop'
$up = $false; $address = $false; $lower = $false; $upper = $false
try {{
  $adapters = @(Get-NetAdapter -Name '{TUN_ADAPTER_NAME}' -IncludeHidden -ErrorAction Stop)
  if ($adapters.Count -eq 1 -and $adapters[0].Name -ceq '{TUN_ADAPTER_NAME}') {{
    $a = $adapters[0]
    $up = ([int]$a.InterfaceOperationalStatus -eq 1)
    $address = @(Get-NetIPAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue |
      Where-Object {{ $_.IPAddress -eq '{gateway}' -and $_.PrefixLength -eq {prefix} -and $_.AddressState -eq 'Preferred' }}).Count -gt 0
    $routes = @(Get-NetRoute -InterfaceIndex $a.ifIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue)
    $lower = @($routes | Where-Object {{ $_.DestinationPrefix -eq '0.0.0.0/1' -and ($_.NextHop -eq '{gateway}' -or $_.NextHop -eq '0.0.0.0') }}).Count -gt 0
    $upper = @($routes | Where-Object {{ $_.DestinationPrefix -eq '128.0.0.0/1' -and ($_.NextHop -eq '{gateway}' -or $_.NextHop -eq '0.0.0.0') }}).Count -gt 0
  }}
}} catch {{ }}
@{{ up = $up; address = $address; lowerRoute = $lower; upperRoute = $upper }} | ConvertTo-Json -Compress
exit 0
"#
    );
    let started = clock.now();
    let stage = Stage::new(crate::windows_helper::current_context(), timeout, clock);
    let check_budget = |progress: &ReadinessProgress| {
        stage.remaining().map(|_| ()).map_err(|error| {
            progress.failure(error, clock.now().saturating_duration_since(started))
        })
    };
    let mut progress = ReadinessProgress::default();
    loop {
        check_budget(&progress)?;
        child_alive().map_err(|_| {
            TunSessionError::Command(
                "clash-rs exited or could not be inspected before the TUN was ready".into(),
            )
        })?;
        check_budget(&progress)?;
        progress.begin_probe();
        let result = {
            let _stage = crate::windows_helper::enter_context(stage.context().clone());
            runner.run("powershell", &ps_args(&script))
        };
        // A late snapshot may explain a rejected probe, but never makes it ready.
        progress.observe(
            &result,
            clock.now() >= stage.context().deadline(),
            clock.now().saturating_duration_since(started),
        );
        check_budget(&progress)?;
        let output = result
            .map_err(|_| TunSessionError::Command("cannot inspect Nextfo TUN readiness".into()))?;
        if output.status.success() && progress.current_ready() {
            // Do not accept a snapshot after the child exited during the probe.
            child_alive().map_err(|_| {
                TunSessionError::Command(
                    "clash-rs exited or could not be inspected before the TUN was ready".into(),
                )
            })?;
            check_budget(&progress)?;
            return Ok(());
        }
        let _ = stage.pause(interval);
    }
}

/// G-17 live path observation: one read-only snapshot of the TUN
/// adapter, its gateway address, both split-default routes on it, and
/// whether the egress interface still holds the exact DNS hijack pair.
/// Only booleans leave PowerShell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TunPathObservation {
    pub adapter_up: bool,
    pub gateway_address: bool,
    pub lower_split: bool,
    pub upper_split: bool,
    pub dns_hijack_intact: bool,
}

impl TunPathObservation {
    /// Path intact; DNS only counts when the session applied the hijack.
    pub fn intact(&self, dns_applied: bool) -> bool {
        self.adapter_up
            && self.gateway_address
            && self.lower_split
            && self.upper_split
            && (!dns_applied || self.dns_hijack_intact)
    }
}

pub fn probe_tun_path(egress_index: u32) -> Result<TunPathObservation, TunSessionError> {
    probe_tun_path_with(&SystemRunner, egress_index)
}

fn probe_tun_path_with(
    runner: &dyn Runner,
    egress_index: u32,
) -> Result<TunPathObservation, TunSessionError> {
    use crate::clashrs_config::{TUN_ADAPTER_NAME, TUN_GATEWAY};
    let (gateway, prefix) = TUN_GATEWAY.split_once('/').expect("fixed TUN prefix");
    let script = format!(
        r#"{PS_UTF8}
$ErrorActionPreference = 'Stop'
# nextfo-tun-path-probe
$up = $false; $address = $false; $lower = $false; $upper = $false; $dns = $false
try {{
  $adapters = @(Get-NetAdapter -Name '{TUN_ADAPTER_NAME}' -IncludeHidden -ErrorAction Stop)
  if ($adapters.Count -eq 1 -and $adapters[0].Name -ceq '{TUN_ADAPTER_NAME}') {{
    $a = $adapters[0]
    $up = ([int]$a.InterfaceOperationalStatus -eq 1)
    $address = @(Get-NetIPAddress -InterfaceIndex $a.ifIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue |
      Where-Object {{ $_.IPAddress -eq '{gateway}' -and $_.PrefixLength -eq {prefix} -and $_.AddressState -eq 'Preferred' }}).Count -gt 0
    $routes = @(Get-NetRoute -InterfaceIndex $a.ifIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue)
    $lower = @($routes | Where-Object {{ $_.DestinationPrefix -eq '0.0.0.0/1' -and ($_.NextHop -eq '{gateway}' -or $_.NextHop -eq '0.0.0.0') }}).Count -gt 0
    $upper = @($routes | Where-Object {{ $_.DestinationPrefix -eq '128.0.0.0/1' -and ($_.NextHop -eq '{gateway}' -or $_.NextHop -eq '0.0.0.0') }}).Count -gt 0
  }}
  $v4 = Get-DnsClientServerAddress -InterfaceIndex {egress_index} -AddressFamily IPv4 -ErrorAction SilentlyContinue
  $v6 = Get-DnsClientServerAddress -InterfaceIndex {egress_index} -AddressFamily IPv6 -ErrorAction SilentlyContinue
  $dns = ($v4 -and @($v4.ServerAddresses).Count -eq 1 -and $v4.ServerAddresses[0] -eq '1.1.1.1' -and
          $v6 -and @($v6.ServerAddresses).Count -eq 1 -and $v6.ServerAddresses[0] -eq '{IPV6_DNS_HIJACK_TARGET}')
}} catch {{ }}
@{{ up = $up; address = $address; lowerRoute = $lower; upperRoute = $upper; dnsHijack = $dns }} | ConvertTo-Json -Compress
exit 0
"#
    );
    let output = runner
        .run("powershell", &ps_args(&script))
        .map_err(|_| TunSessionError::Command("cannot inspect Nextfo TUN path".into()))?;
    if !output.status.success() {
        return Err(TunSessionError::Command(
            "cannot inspect Nextfo TUN path".into(),
        ));
    }
    parse_tun_path_probe(&decode_console(&output.stdout))
        .ok_or_else(|| TunSessionError::Command("cannot inspect Nextfo TUN path".into()))
}

fn parse_tun_path_probe(text: &str) -> Option<TunPathObservation> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Probe {
        up: bool,
        address: bool,
        lower_route: bool,
        upper_route: bool,
        dns_hijack: bool,
    }
    let probe: Probe = serde_json::from_str(text.trim()).ok()?;
    Some(TunPathObservation {
        adapter_up: probe.up,
        gateway_address: probe.address,
        lower_split: probe.lower_route,
        upper_split: probe.upper_route,
        dns_hijack_intact: probe.dns_hijack,
    })
}

/// Accepts a LUID probe only when exactly one same-named adapter exists
/// and it is operational. Anything else (missing, duplicated, down,
/// malformed) means "poll again", never a LUID.
fn parse_luid_probe(text: &str) -> Option<u64> {
    #[derive(serde::Deserialize)]
    struct Probe {
        count: u32,
        luid: Option<String>,
        up: bool,
    }
    let probe: Probe = serde_json::from_str(text.trim()).ok()?;
    if probe.count != 1 || !probe.up {
        return None;
    }
    probe.luid?.trim().parse::<u64>().ok().filter(|v| *v != 0)
}

/// Snapshots DNS, adds landing/front/LAN bypass routes and IPv6 unreachability.
pub fn begin_tun_session(
    nic: PhysicalNic,
    landing_host: &str,
    landing_resolved: &[IpAddr],
    front_host: Option<&str>,
    front_resolved: &[IpAddr],
) -> Result<WindowsTunGuard, TunSessionError> {
    begin_tun_session_with(
        WindowsTunGuard::new(nic),
        landing_host,
        landing_resolved,
        front_host,
        front_resolved,
    )
}

/// [`begin_tun_session`] over a caller-built owner, so tests can inject a
/// fake runner. On setup failure the rollback restore still runs, and its
/// error is reported together with the setup error (P1-7): discarding it
/// hid exactly the state the caller most needs to know about — routes or
/// DNS that may still be installed with no owner left to retry.
fn begin_tun_session_with(
    mut guard: WindowsTunGuard,
    landing_host: &str,
    landing_resolved: &[IpAddr],
    front_host: Option<&str>,
    front_resolved: &[IpAddr],
) -> Result<WindowsTunGuard, TunSessionError> {
    if let Err(e) = guard.apply_routes(landing_host, landing_resolved, front_host, front_resolved) {
        return Err(match guard.restore() {
            Ok(()) => e,
            Err(rest) => TunSessionError::Command(format!(
                "{e}; rollback restore also failed: {rest}; routes/DNS may                  still be installed and this wrapper keeps no owner to retry"
            )),
        });
    }
    Ok(guard)
}

impl WindowsTunGuard {
    /// Creates a recovery owner before any routing or DNS side effect.
    pub fn new(nic: PhysicalNic) -> Self {
        Self {
            runner: Arc::new(SystemRunner),
            recovery: None,
            nic,
            extra_dns_nics: Vec::new(),
            added: Vec::new(),
            dns_changed: false,
            dns_applied_prefix: 0,
            dns_restore_pending: false,
            restored: false,
            routes_applied: false,
            split_defaults_cleaned: false,
        }
    }

    /// Applies setup while the caller already holds this owner. Failure
    /// leaves the ledger in this object instead of dropping a local guard.
    pub fn apply_routes(
        &mut self,
        landing_host: &str,
        landing_resolved: &[IpAddr],
        front_host: Option<&str>,
        front_resolved: &[IpAddr],
    ) -> Result<(), TunSessionError> {
        let exceptions = build_route_exceptions(ExceptionRequest {
            landing_host,
            landing_resolved,
            front_host,
            front_resolved,
            lan_subnets: &self.nic.subnets,
        })
        .map_err(|e| TunSessionError::Exceptions(e.to_string()))?;
        self.apply_planned_routes(&exceptions)
    }

    /// Applies the already validated plan's exact bypass list.
    pub fn apply_planned_routes(
        &mut self,
        exceptions: &[RouteException],
    ) -> Result<(), TunSessionError> {
        // Keep legacy cleanup timing for non-journaled callers. The service
        // checks for existing split defaults before admitting a child.
        if self.recovery.is_none() {
            self.routes_applied = true;
        }
        self.add_exceptions(exceptions)?;
        self.add_ipv6_unreachability()?;
        if !self.routes_applied {
            journal::check_splits(self.runner.as_ref())?;
            self.routes_applied = true;
            if let Err(error) = self.checkpoint() {
                self.routes_applied = false;
                return Err(error);
            }
        }
        Ok(())
    }

    /// Whether split-default cleanup is still owed: routes were applied
    /// (so the sidecar may have installed its split defaults) and the
    /// verified cleanup has not confirmed both destinations gone (G-6).
    fn split_cleanup_pending(&self) -> bool {
        self.routes_applied && !self.split_defaults_cleaned
    }

    /// Whether this owner still has known or uncertain mutations to restore.
    pub fn has_cleanup_resources(&self) -> bool {
        self.dns_changed
            || !self.added.is_empty()
            || self.split_cleanup_pending()
            || self.retirement_pending()
    }

    /// Ledger facts only, not current system state. The routes flag
    /// covers ledger routes and the owed split-default cleanup alike:
    /// both are route-restoration work this owner still owes.
    pub fn pending_steps(&self) -> (bool, bool) {
        (
            !self.added.is_empty()
                || self.split_cleanup_pending()
                || (!self.dns_changed && self.retirement_pending()),
            self.dns_changed,
        )
    }

    /// Physical NIC discovered at preflight.
    pub fn nic(&self) -> &PhysicalNic {
        &self.nic
    }

    /// After TUN is up: point the physical NIC DNS at 1.1.1.1 so queries
    /// follow the split default into TUN and are hijacked. Restored on stop.
    pub fn apply_physical_dns_hijack_target(&mut self) -> Result<(), TunSessionError> {
        self.apply_planned_dns(crate::TunnelDnsPolicy::default())
    }
    pub fn apply_planned_dns(
        &mut self,
        policy: crate::TunnelDnsPolicy,
    ) -> Result<(), TunSessionError> {
        // Snapshot every other physical NIC holding an IPv4 default route
        // BEFORE mutating anything: with two live NICs, hijacking only
        // the primary NIC leaves the second NIC's DNS resolvable
        // off-tunnel (in the unguarded mode the WFP block does not cover
        // it). A snapshot failure refuses visibly instead of starting
        // with a known DNS leak. Bypass routes stay on the primary NIC
        // only: host bypass needs the one egress gateway, and every
        // NIC's LAN prefixes already have interface routes (the WFP LAN
        // permit is policy-side, not route-side).
        //
        // The snapshot is recorded in `extra_dns_nics` before the first
        // hijack write (G-4): if a later NIC's write fails, the NICs
        // already hijacked must still be in the restore ledger, or
        // restore() would report success while leaving them hijacked.
        // A retry after a partial failure reuses the recorded snapshot
        // instead of re-reading it, so an already-hijacked NIC's current
        // hijack target is never mistaken for its original DNS.
        //
        // Re-invoking after a successful hijack picks up a NIC that
        // appeared mid-session (P1-6): newly seen default-route NICs
        // are snapshotted, recorded, and hijacked the same way. The
        // session refresh path is the intended caller; until it calls
        // this, a mid-session NIC is covered only on the next apply.
        if self.dns_restore_pending {
            return Err(TunSessionError::Command(
                "DNS restoration incomplete".into(),
            ));
        }
        let inventory =
            snapshot_other_default_nics(self.runner.as_ref(), self.nic.index).map_err(|err| {
                match err {
                    TunSessionError::Command(_) => TunSessionError::DnsSnapshotUnavailable,
                    other => other,
                }
            })?;
        // Reject moved identities and ambiguous batches before appending
        // anything. A moved NIC could already carry our hijack targets.
        for (i, nic) in inventory.iter().enumerate() {
            if std::iter::once(&self.nic)
                .chain(&self.extra_dns_nics)
                .chain(&inventory[..i])
                .any(|other| other.index != nic.index && same_adapter(other, nic))
            {
                return Err(TunSessionError::Command(
                    "physical adapter index changed".into(),
                ));
            }
        }
        for (position, saved) in self.extra_dns_nics.iter().enumerate() {
            match inventory.iter().find(|nic| nic.index == saved.index) {
                Some(nic) if !same_adapter(saved, nic) => {
                    return Err(TunSessionError::Command(
                        "physical adapter identity changed".into(),
                    ));
                }
                None if position + 1 >= self.dns_applied_prefix => {
                    return Err(TunSessionError::Command(
                        "pending DNS adapter unavailable".into(),
                    ));
                }
                _ => {}
            }
        }
        for nic in inventory {
            if !self
                .extra_dns_nics
                .iter()
                .any(|saved| saved.index == nic.index)
            {
                self.extra_dns_nics.push(nic);
            }
        }
        // Keep the original snapshots. Never advance over an ambiguous
        // write, and never replay the already completed NICs on retry.
        if self.recovery.is_some() {
            return self.apply_journaled_dns(policy);
        }
        let nics = std::iter::once(&self.nic).chain(&self.extra_dns_nics);
        for nic in nics.skip(self.dns_applied_prefix) {
            self.dns_changed = true;
            self.restored = false;
            self.hijack_one_dns(nic, policy.physical_target())?;
            self.dns_applied_prefix += 1;
        }
        Ok(())
    }

    /// Points one NIC's IPv4 and IPv6 DNS at the hijack targets. The
    /// IPv6 target is a public anycast address inside `2000::/3`, so
    /// IPv6 DNS queries hit the loopback unreachability route (and the
    /// WFP port-53 block when the guard is on) instead of a LAN
    /// resolver; resolution falls back to the hijacked IPv4 path.
    /// Whether `Set-DnsClientServerAddress` scopes a static write to
    /// the address family of the given servers is unverified on a live
    /// machine (P1-6).
    fn hijack_one_dns(&self, nic: &PhysicalNic, hijack_v4: IpAddr) -> Result<(), TunSessionError> {
        self.set_nic_dns(nic, DnsTarget::Static(&[hijack_v4]))?;
        self.set_nic_dns(nic, DnsTarget::Static(&[IPV6_DNS_HIJACK_TARGET]))?;
        // G-12: read back both families before counting this NIC as
        // hijacked. A write that silently scoped to one family (the
        // unverified Set-DnsClientServerAddress family behaviour) or
        // was overridden must fail here, not report success. Coverage
        // is every known adapter holding an IPv4 or IPv6 default
        // route except foreign TUNs and our own TUN (virtual-switch
        // host NICs included; identity is pinned by index + GUID).
        // NRPT rules with name servers refuse the apply before any
        // write. Residual: an adapter that gains a default route and
        // DNS between refreshes, and the unverified family scoping of
        // Set-DnsClientServerAddress itself (read-back above is the
        // check).
        let mut expected = nic.clone();
        expected.dns_v4 = vec![hijack_v4];
        expected.dns_v4_dhcp = false;
        expected.dns_v6 = vec![IPV6_DNS_HIJACK_TARGET];
        expected.dns_v6_dhcp = false;
        self.runner.verify_dns(&expected)
    }

    fn set_nic_dns(&self, nic: &PhysicalNic, target: DnsTarget<'_>) -> Result<(), TunSessionError> {
        let index = nic.index;
        set_recorded_dns(self.runner.as_ref(), nic, target).map_err(|detail| {
            TunSessionError::Command(format!(
                "failed to set physical NIC DNS to the hijack target (interface index {index}): {detail}"
            ))
        })
    }

    /// Restore independent steps even after failures. A failed journal
    /// retirement pauses changes until the smaller record is durable.
    pub fn restore(&mut self) -> Result<(), TunSessionError> {
        let _cleanup = crate::windows_helper::enter_cleanup();
        if self.restored {
            return Ok(());
        }
        if self.retirement_pending() {
            self.commit_retirement()?;
        }
        let mut errors = Vec::new();

        if self.dns_changed {
            let restored = if self.recovery.is_some() {
                self.restore_journaled_dns()
            } else {
                self.restore_dns()
            };
            match restored {
                Ok(()) => {
                    self.dns_changed = false;
                    self.dns_applied_prefix = 0;
                    self.dns_restore_pending = false;
                    self.extra_dns_nics.clear();
                }
                Err(e) => {
                    self.dns_restore_pending = true;
                    if self.retirement_pending() {
                        return Err(e);
                    }
                    errors.push(e.to_string());
                }
            }
        }
        let runner = Arc::clone(&self.runner);
        let mut i = 0;
        while i < self.added.len() {
            let added = &self.added[i];
            let result = if self.recovery.is_some() {
                journal::restore_exact(
                    runner.as_ref(),
                    &self.nic.identity,
                    &added.identity,
                    added.ownership,
                )
            } else {
                restore_route(runner.as_ref(), &added.identity, added.ownership)
            };
            match result {
                Ok(()) => {
                    self.added.remove(i);
                    self.commit_retirement()?;
                }
                Err(error) => {
                    errors.push(format!(
                        "failed to restore {} route: {error}",
                        added.purpose.label()
                    ));
                    i += 1;
                }
            }
        }
        // Never delete split defaults by destination alone. They are
        // installed by the sidecar, not owned by this route ledger, so
        // they get their own verified cleanup: only a row matching the
        // exact key (split destination + TUN interface + TUN gateway)
        // is deleted, and only once the ledger above is attempted.
        // Clash-rs does not restore them on Windows, so without this
        // step a normal stop would leave a blackhole behind.
        if self.split_cleanup_pending() {
            match cleanup_split_defaults(runner.as_ref()) {
                Ok(()) => {
                    self.split_defaults_cleaned = true;
                    self.commit_retirement()?;
                }
                Err(error) => errors.push(format!("split-default cleanup failed: {error}")),
            }
        }
        self.restored = errors.is_empty()
            && !self.dns_changed
            && self.added.is_empty()
            && !self.split_cleanup_pending();

        if errors.is_empty() {
            Ok(())
        } else {
            Err(TunSessionError::Command(errors.join("; ")))
        }
    }

    fn add_exceptions(&mut self, list: &[RouteException]) -> Result<(), TunSessionError> {
        let Some(gateway) = self.nic.gateway_v4 else {
            // Host /32 routes need a gateway. LAN prefixes already exist on
            // the NIC, so we only fail if we actually need to add a host route.
            if list
                .iter()
                .any(|e| e.kind != ExceptionKind::Lan && e.addr.is_ipv4())
            {
                return Err(TunSessionError::NoPhysicalDefault(
                    "physical NIC has no IPv4 gateway; cannot install host bypass routes".into(),
                ));
            }
            return Ok(());
        };
        let gw = match gateway {
            IpAddr::V4(v) => IpAddr::V4(v),
            IpAddr::V6(_) => {
                return Err(TunSessionError::NoPhysicalDefault(
                    "IPv4 gateway was expected for IPv4 bypass routes".into(),
                ));
            }
        };
        for item in list {
            // LAN prefixes already have interface routes; do not replace them.
            if item.kind == ExceptionKind::Lan {
                continue;
            }
            if item.addr.is_ipv6() {
                // IPv6 host bypass is not required for the IPv4-only default
                // path; skip rather than invent a v6 gateway.
                continue;
            }
            if item.prefix_len != 32 {
                return Err(TunSessionError::Command(
                    "IPv4 bypass route must be a host route".into(),
                ));
            }
            self.ensure_route(
                RouteIdentity {
                    destination: item.addr,
                    prefix: 32,
                    interface: self.nic.index,
                    next_hop: gw,
                },
                RoutePurpose::Bypass(item.kind),
            )?;
        }
        Ok(())
    }

    fn add_ipv6_unreachability(&mut self) -> Result<(), TunSessionError> {
        // Global unicast IPv6 (2000::/3) via loopback, so public IPv6 is
        // unreachable without taking over the TUN. Link-local / ULA remain.
        //
        // UNVERIFIED (G-2): the exact-key receipt compares NextHop
        // against `::` (Ipv6Addr::UNSPECIFIED). What `Get-NetRoute`
        // actually reports as NextHop for a loopback route (`::`,
        // `::1`, or empty) has never been confirmed on a live machine.
        // If it reports something else, `Ensure` will never see the
        // route as preexisting and every setup may report a duplicate
        // instead of reusing it. Do NOT loosen this comparison without
        // live `Get-NetRoute` evidence.
        self.ensure_route(ipv6_block(), RoutePurpose::Ipv6Block)
    }

    fn ensure_route(
        &mut self,
        identity: RouteIdentity,
        purpose: RoutePurpose,
    ) -> Result<(), TunSessionError> {
        if let Some(existing) = self.added.iter().find(|route| route.identity == identity) {
            // Landing and front may share one address while using different
            // ports. The routing key is identical; reuse confirmed creation
            // and retain its first purpose label instead of owning it twice.
            return match existing.ownership {
                RouteOwnership::Created => Ok(()),
                RouteOwnership::Uncertain => Err(TunSessionError::Command(
                    "route setup already has a pending ownership record".into(),
                )),
            };
        }
        self.restored = false;
        self.added.push(AddedRoute {
            identity: identity.clone(),
            purpose,
            ownership: RouteOwnership::Uncertain,
        });
        if let Err(error) = self.checkpoint() {
            self.added.pop();
            return Err(error);
        }
        let script = if self.recovery.is_some() {
            journal::checked_route(&self.nic.identity, &identity, RouteAction::Ensure)
        } else {
            route_script(&identity, RouteAction::Ensure)
        };
        match route_receipt(self.runner.as_ref(), &script) {
            Ok(RouteReceipt::Created) => {
                self.added.last_mut().expect("pending route").ownership = RouteOwnership::Created;
                self.checkpoint()
            }
            Ok(RouteReceipt::Preexisting) => {
                self.added.pop();
                self.checkpoint()
            }
            _ => Err(TunSessionError::Command(
                self.unconfirmed_route_detail(purpose),
            )),
        }
    }

    /// Error detail for an unconfirmed route setup. For the IPv6 block
    /// route this appends a NextHop shape diagnostic (G-2): the
    /// exact-key receipt compares NextHop against `::`, a form never
    /// confirmed on a live machine, so a shape mismatch must be
    /// distinguishable from a helper failure in the reported error
    /// instead of hiding behind the generic unconfirmed message. The
    /// comparison itself is NOT loosened: only the observed shapes
    /// (counts of `::`, `::1`, and anything else) are reported, never
    /// an address, and ownership is still never inferred.
    fn unconfirmed_route_detail(&self, purpose: RoutePurpose) -> String {
        let base = "route setup result is unconfirmed; no ownership inferred from presence or helper error text";
        if !matches!(purpose, RoutePurpose::Ipv6Block) {
            return base.into();
        }
        match ipv6_block_nexthop_shapes(self.runner.as_ref()) {
            Some(shapes) => format!(
                "{base}; IPv6 block diagnostic: {shapes} (NextHop form for the                  loopback route is unverified on a live machine, G-2; the                  exact-key comparison was not loosened)"
            ),
            None => format!(
                "{base}; IPv6 block diagnostic unavailable (NextHop form for                  the loopback route is unverified on a live machine, G-2)"
            ),
        }
    }

    fn restore_dns(&self) -> Result<(), TunSessionError> {
        // Restore every NIC whose DNS was hijacked, not just the primary:
        // a failure on one NIC must not skip the rest.
        let mut errors = Vec::new();
        // Never restore an untouched trailing NIC after an earlier write failed.
        for nic in std::iter::once(&self.nic)
            .chain(&self.extra_dns_nics)
            .take(self.dns_applied_prefix + 1)
        {
            if let Err(e) = restore_one_dns(self.runner.as_ref(), nic)
                .and_then(|()| self.runner.verify_dns(nic))
            {
                errors.push(e.to_string());
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(TunSessionError::Command(errors.join("; ")))
        }
    }
}

/// Restores one NIC's DNS from its own snapshot, both families.
///
/// `Set-DnsClientServerAddress -ResetServerAddresses` is treated as
/// resetting both families (unverified on a live machine, P1-6), so
/// when either family was DHCP-assigned the reset runs first and any
/// static family is written back after it; two static families are
/// written without a reset. The NIC's own static servers are redacted
/// from helper output either way.
fn restore_one_dns(runner: &dyn Runner, nic: &PhysicalNic) -> Result<(), TunSessionError> {
    let idx = nic.index;
    let fail = |detail: String| {
        TunSessionError::Command(format!(
            "failed to restore physical NIC DNS (interface index {idx}): {detail}"
        ))
    };
    let v4_dhcp = nic.dns_v4_dhcp || nic.dns_v4.is_empty();
    let v6_dhcp = nic.dns_v6_dhcp || nic.dns_v6.is_empty();
    if v4_dhcp || v6_dhcp {
        set_recorded_dns(runner, nic, DnsTarget::Dhcp).map_err(|detail| {
            TunSessionError::Command(format!(
                "failed to restore physical NIC DNS to DHCP (interface index {idx}): {detail}"
            ))
        })?;
    }
    if !v4_dhcp {
        set_recorded_dns(runner, nic, DnsTarget::Static(&nic.dns_v4)).map_err(fail)?;
    }
    if !v6_dhcp {
        set_recorded_dns(runner, nic, DnsTarget::Static(&nic.dns_v6)).map_err(fail)?;
    }
    Ok(())
}

/// What to set the DNS servers of an interface to (one family per
/// static write; the family follows the given addresses).
enum DnsTarget<'a> {
    /// Back to DHCP-assigned servers.
    Dhcp,
    /// These servers, in order.
    Static(&'a [IpAddr]),
}

fn same_adapter(a: &PhysicalNic, b: &PhysicalNic) -> bool {
    fn bare(id: &str) -> &str {
        id.strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .unwrap_or(id)
    }
    bare(&a.identity).eq_ignore_ascii_case(bare(&b.identity))
}

/// The saved GUID travels as bounded decimal bytes, never PowerShell syntax.
/// Check the current hardware identity in the same helper as every write.
/// This narrows the index reuse race but is not an atomic OS operation.
fn set_recorded_dns(
    runner: &dyn Runner,
    nic: &PhysicalNic,
    target: DnsTarget<'_>,
) -> Result<(), String> {
    let index = nic.index;
    let identity = nic.identity.as_bytes();
    if index == 0
        || identity.is_empty()
        || identity.len() > 38
        || !identity
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'{' | b'}'))
    {
        return Err("invalid physical adapter identity".into());
    }
    let bytes = identity
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let action = dns_action(&target);
    let script = format!(
        r#"{PS_UTF8}$ErrorActionPreference = 'Stop'
try {{
  $text = [Text.Encoding]::ASCII.GetString([byte[]]@({bytes}))
  $shape = if ($text.Length -eq 38) {{ 'B' }} else {{ 'D' }}
  $expected = [guid]::ParseExact($text, $shape)
  $adapters = @(Get-NetAdapter -InterfaceIndex {index} -IncludeHidden -ErrorAction Stop)
  if ($adapters.Count -ne 1 -or
      $adapters[0].InterfaceIndex -ne {index} -or $expected -eq [guid]::Empty -or
      [guid]($adapters[0].InterfaceGuid) -ne $expected) {{ exit 2 }}
  Set-DnsClientServerAddress -InterfaceIndex {index} {action}
  exit 0
}} catch {{ exit 1 }}"#
    );
    let output = runner
        .run("powershell", &ps_args(&script))
        .map_err(|_| "physical DNS helper result unavailable".to_string())?;
    // Helpers may echo the command line, adapter GUID or DNS servers.
    if output.status.success() {
        Ok(())
    } else {
        Err("physical DNS write or identity check failed".into())
    }
}

fn dns_action(target: &DnsTarget<'_>) -> String {
    match target {
        DnsTarget::Dhcp => "-ResetServerAddresses".to_string(),
        DnsTarget::Static(servers) => {
            let list = servers
                .iter()
                .map(|s| format!("'{s}'"))
                .collect::<Vec<_>>()
                .join(",");
            format!("-ServerAddresses @({list})")
        }
    }
}

fn dns_script(if_index: u32, target: &DnsTarget<'_>) -> String {
    let action = dns_action(target);
    format!(
        "{PS_UTF8}$ErrorActionPreference = 'Stop'\n\
         try {{\n\
           Set-DnsClientServerAddress -InterfaceIndex {if_index} {action}\n\
           exit 0\n\
         }} catch {{\n\
           [Console]::Out.Write($_.Exception.Message)\n\
           exit 1\n\
         }}"
    )
}

/// Sets the DNS servers of interface `if_index`. On failure returns a
/// fixed-category message with the exit code only (G-36).
fn set_dns(runner: &dyn Runner, if_index: u32, target: DnsTarget<'_>) -> Result<(), String> {
    let script = dns_script(if_index, &target);
    let output = runner
        .run("powershell", &ps_args(&script))
        .map_err(|_| "physical DNS helper result unavailable".to_string())?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "physical DNS helper failed ({})",
        helper_failure(&output)
    ))
}

impl Drop for WindowsTunGuard {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn list_default_routes() -> Result<Vec<DefaultRouteRow>, TunSessionError> {
    list_default_routes_with(&SystemRunner)
}

fn list_default_routes_with(runner: &dyn Runner) -> Result<Vec<DefaultRouteRow>, TunSessionError> {
    Ok(list_routes_and_nrpt_with(runner)?.0)
}

/// Default-route rows plus NRPT name-server state (`present`,
/// `absent`, or `unknown` when detection failed; G-12). A bare-array
/// listing (test fixtures) reports `absent`.
fn list_routes_and_nrpt_with(
    runner: &dyn Runner,
) -> Result<(Vec<DefaultRouteRow>, String), TunSessionError> {
    let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Stop'
$rows = Get-NetRoute -ErrorAction Stop |
  Where-Object { $_.DestinationPrefix -in @('0.0.0.0/0','0.0.0.0/1','128.0.0.0/1','::/0') } |
  Sort-Object { $_.RouteMetric + $_.InterfaceMetric }
$out = foreach ($r in $rows) {
  $a = Get-NetAdapter -InterfaceIndex $r.InterfaceIndex -ErrorAction SilentlyContinue
  [pscustomobject]@{
    adapterKnown = [bool]$a
    physical = [bool]($a -and $a.HardwareInterface)
    metric = [long]$r.RouteMetric + [long]$r.InterfaceMetric
    destination = $r.DestinationPrefix
    ifIndex = $r.InterfaceIndex
    alias = $r.InterfaceAlias
    description = $(if ($a) { $a.InterfaceDescription } else { '' })
    mediaType = $(if ($a) { [string]$a.MediaType } else { '' })
  }
}
# NRPT rules with explicit name servers bypass per-NIC DNS (G-12).
# Detection failure is reported as 'unknown', never as 'absent'.
$nrpt = 'absent'
try {
  if (@(Get-DnsClientNrptRule -ErrorAction Stop | Where-Object { $_.NameServers }).Count -gt 0) { $nrpt = 'present' }
} catch { $nrpt = 'unknown' }
[pscustomobject]@{ routes = @($out); nrpt = $nrpt } | ConvertTo-Json -Compress -Depth 4
# Explicit success: a silenced error above (e.g. Get-NetAdapter for a
# route on a non-adapter interface) must not leak into the exit code.
exit 0
"#;
    let text = powershell(runner, script)?;
    parse_routes_and_nrpt_json(&text)
}

fn parse_routes_and_nrpt_json(
    text: &str,
) -> Result<(Vec<DefaultRouteRow>, String), TunSessionError> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok((Vec::new(), "absent".into()));
    }
    if trimmed.starts_with('[') {
        return Ok((parse_rows_serde(trimmed)?, "absent".into()));
    }
    #[derive(serde::Deserialize)]
    struct Listing {
        routes: Vec<serde_json::Value>,
        nrpt: String,
    }
    // G-36: serde errors can echo helper output values; fixed category.
    let listing: Listing = serde_json::from_str(trimmed)
        .map_err(|_| TunSessionError::Command("failed to parse default-route listing".into()))?;
    let routes_json = serde_json::to_string(&listing.routes)
        .map_err(|_| TunSessionError::Command("failed to parse default-route listing".into()))?;
    Ok((parse_rows_serde(&routes_json)?, listing.nrpt))
}

fn default_true() -> bool {
    true
}

fn parse_rows_serde(trimmed: &str) -> Result<Vec<DefaultRouteRow>, TunSessionError> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Row {
        #[serde(default)]
        physical: bool,
        #[serde(default = "default_true")]
        adapter_known: bool,
        #[serde(default)]
        metric: u64,
        destination: String,
        if_index: u32,
        alias: String,
        description: String,
        media_type: Option<String>,
    }
    // G-36: serde errors can echo helper output values; fixed category.
    let rows: Vec<Row> = serde_json::from_str(trimmed)
        .map_err(|_| TunSessionError::Command("failed to parse default-route listing".into()))?;
    Ok(rows
        .into_iter()
        .map(|r| DefaultRouteRow {
            physical: r.physical,
            adapter_known: r.adapter_known,
            metric: r.metric,
            destination: r.destination,
            if_index: r.if_index,
            alias: r.alias,
            description: r.description,
            media_type: r.media_type.unwrap_or_default(),
        })
        .collect())
}

pub fn read_physical_nic(index: u32, alias: &str) -> Result<PhysicalNic, TunSessionError> {
    read_physical_nic_with(&SystemRunner, index, alias)
}

/// Snapshots every adapter other than `primary_index` that holds an
/// IPv4 or IPv6 default route, so the DNS hijack/restore can cover
/// all of them (G-12: IPv6-only and virtual-switch host NICs
/// included; foreign TUNs and our own TUN excluded). NRPT rules with
/// explicit name servers refuse the snapshot: namespace DNS would
/// bypass the hijack. Read-only; any snapshot failure is an error,
/// so a multi-NIC machine never starts with a known DNS leak.
fn snapshot_other_default_nics(
    runner: &dyn Runner,
    primary_index: u32,
) -> Result<Vec<PhysicalNic>, TunSessionError> {
    let (rows, nrpt) = list_routes_and_nrpt_with(runner)?;
    match nrpt.as_str() {
        "absent" => {}
        "present" => return Err(TunSessionError::NrptDnsPresent),
        // Detection failed: do not claim coverage we cannot prove.
        _ => return Err(TunSessionError::DnsSnapshotUnavailable),
    }
    let mut nics = Vec::new();
    for row in rows {
        let is_default = row.destination == "0.0.0.0/0" || row.destination == "::/0";
        if is_default && !row.adapter_known && row.if_index != primary_index {
            // G-11: an unclassifiable default-route interface might be
            // a second NIC whose DNS would stay unhijacked.
            return Err(TunSessionError::DnsSnapshotUnavailable);
        }
        if !is_default
            || row.if_index == primary_index
            || is_foreign_tun_adapter(&row)
            || row
                .alias
                .eq_ignore_ascii_case(crate::clashrs_config::TUN_ADAPTER_NAME)
            || nics.iter().any(|n: &PhysicalNic| n.index == row.if_index)
        {
            continue;
        }
        nics.push(read_physical_nic_with(
            runner,
            row.if_index,
            row.alias.as_str(),
        )?);
    }
    Ok(nics)
}

fn read_physical_nic_with<'a>(
    runner: &dyn Runner,
    index: u32,
    alias: impl Into<Option<&'a str>>,
) -> Result<PhysicalNic, TunSessionError> {
    let script = format!(
        r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$ErrorActionPreference = 'Stop'
$idx = {index}
$adapter = Get-NetAdapter -InterfaceIndex $idx -ErrorAction Stop
if ($adapter.Status -ne 'Up') {{ throw 'physical_adapter_unavailable' }}
$addrs = Get-NetIPAddress -InterfaceIndex $idx -ErrorAction SilentlyContinue |
  Where-Object {{ $_.AddressFamily -in @('IPv4','IPv6') -and $_.PrefixOrigin -ne 'WellKnown' }} |
  ForEach-Object {{ '{{0}}/{{1}}' -f $_.IPAddress, $_.PrefixLength }}
$cfg = Get-NetIPConfiguration -InterfaceIndex $idx -ErrorAction SilentlyContinue
$gw = $null
if ($cfg -and $cfg.IPv4DefaultGateway) {{
  $gw = $cfg.IPv4DefaultGateway.NextHop
}}
$dns = Get-DnsClientServerAddress -InterfaceIndex $idx -AddressFamily IPv4 -ErrorAction Stop
$dnsAddrs = @()
if ($dns) {{ $dnsAddrs = @($dns.ServerAddresses) }}
$dns6 = Get-DnsClientServerAddress -InterfaceIndex $idx -AddressFamily IPv6 -ErrorAction Stop
$dns6Addrs = @()
if ($dns6) {{ $dns6Addrs = @($dns6.ServerAddresses) }}
[pscustomobject]@{{
  identity = [string]$adapter.InterfaceGuid
  alias = [string]$adapter.Name
  gateway = $gw
  subnets = @($addrs)
  dns = @($dnsAddrs)
  dns6 = @($dns6Addrs)
}} | ConvertTo-Json -Compress
# Explicit success: silenced lookups above must not leak into the exit code.
exit 0
"#
    );
    let text = powershell(runner, &script)?;
    let mut nic = parse_nic_json(index, alias, text.trim())?;
    runner.classify_dns(&mut nic)?;
    Ok(nic)
}

fn parse_nic_json<'a>(
    index: u32,
    alias: impl Into<Option<&'a str>>,
    trimmed: &str,
) -> Result<PhysicalNic, TunSessionError> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Nic {
        identity: String,
        alias: String,
        gateway: Option<String>,
        subnets: Vec<String>,
        dns: Vec<std::net::Ipv4Addr>,
        dhcp_dns: Option<bool>,
        dns6: Vec<std::net::Ipv6Addr>,
        #[serde(default)]
        dhcp_dns6: Option<bool>,
    }
    let nic: Nic = serde_json::from_str(trimmed)
        .map_err(|_| TunSessionError::Command("failed to parse physical NIC snapshot".into()))?;
    if nic.identity.trim().is_empty() || alias.into().is_some_and(|alias| nic.alias != alias) {
        return Err(TunSessionError::AdapterChanged);
    }
    let gateway_v4 = match nic.gateway {
        Some(s) if !s.is_empty() => Some(s.parse::<IpAddr>().map_err(|_| {
            TunSessionError::Command("physical NIC gateway is not an IP address".into())
        })?),
        _ => None,
    };
    let mut subnets = Vec::new();
    for item in nic.subnets {
        if let Some((a, l)) = item.split_once('/') {
            let addr: IpAddr = a.parse().map_err(|_| {
                TunSessionError::Command("physical NIC subnet is not an IP address".into())
            })?;
            // Skip loopback / link-local IPv6 from the LAN exception list? Keep
            // link-local IPv6 out; keep IPv4 link-local if present.
            if matches!(addr, IpAddr::V6(v) if v.is_unicast_link_local() || v.is_loopback()) {
                continue;
            }
            if matches!(addr, IpAddr::V4(v) if v.is_loopback()) {
                continue;
            }
            let prefix_len: u8 = l.parse().map_err(|_| {
                TunSessionError::Command("physical NIC prefix length is invalid".into())
            })?;
            subnets.push((addr, prefix_len));
        }
    }
    // The snapshot is the restore source. Never shorten a list on a parse error.
    let dns_v4 = nic.dns.into_iter().map(IpAddr::V4).collect();
    let dns_v6 = nic.dns6.into_iter().map(IpAddr::V6).collect();
    // Fixture modes only. Production replaces these with per-family DNS settings.
    let dns_v4_dhcp = nic.dhcp_dns.unwrap_or(true);
    let dns_v6_dhcp = nic.dhcp_dns6.unwrap_or(true);
    subnets.sort();
    subnets.dedup();
    Ok(PhysicalNic {
        index,
        identity: nic.identity,
        alias: nic.alias,
        gateway_v4,
        subnets,
        dns_v4,
        dns_v4_dhcp,
        dns_v6,
        dns_v6_dhcp,
    })
}

#[derive(Clone, Copy)]
enum RouteAction {
    Ensure,
    Inspect,
    RemoveOwned,
}

#[derive(serde::Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum RouteReceipt {
    Created,
    Preexisting,
    Removed,
    Absent,
    Present,
    Conflict,
}

fn route_receipt(runner: &dyn Runner, script: &str) -> Result<RouteReceipt, &'static str> {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Receipt {
        state: RouteReceipt,
    }
    let output = runner
        .run("powershell", &ps_args(script))
        .map_err(|_| "route helper result unavailable")?;
    if !output.status.success() {
        return Err("route helper failed; result unconfirmed");
    }
    serde_json::from_slice::<Receipt>(&output.stdout)
        .map(|receipt| receipt.state)
        .map_err(|_| "route helper reply invalid; result unconfirmed")
}

/// Every script queries only the active store of one address family and
/// matches the full destination/interface/next-hop key. No localized OS
/// success/error text is interpreted as evidence of ownership or absence.
fn route_script(route: &RouteIdentity, action: RouteAction) -> String {
    route_script_checked(route, action, "")
}

fn route_script_checked(route: &RouteIdentity, action: RouteAction, check: &str) -> String {
    let family = if route.destination.is_ipv4() {
        "IPv4"
    } else {
        "IPv6"
    };
    let header = format!(
        r#"{PS_UTF8}$ErrorActionPreference = 'Stop'
$destination = '{}/{}'
$interface = {}
$nextHop = '{}'
function Read-ExactRoute {{
  @(Get-NetRoute -AddressFamily {family} -PolicyStore ActiveStore -ErrorAction Stop |
    Where-Object {{ $_.DestinationPrefix -eq $destination -and $_.InterfaceIndex -eq $interface -and $_.NextHop -eq $nextHop }})
}}
$rows = @(Read-ExactRoute)
{check}
"#,
        route.destination, route.prefix, route.interface, route.next_hop
    );
    let body = match action {
        RouteAction::Ensure => {
            r#"if ($rows.Count -ne 0) {
  [Console]::Out.Write('{"state":"preexisting"}')
  exit 0
}
New-NetRoute -DestinationPrefix $destination -InterfaceIndex $interface -NextHop $nextHop -RouteMetric 1 -Protocol NetMgmt -PolicyStore ActiveStore -ErrorAction Stop | Out-Null
[Console]::Out.Write('{"state":"created"}')
exit 0"#
        }
        RouteAction::Inspect => {
            r#"if ($rows.Count -eq 0) {
  [Console]::Out.Write('{"state":"absent"}')
} else {
  [Console]::Out.Write('{"state":"present"}')
}
exit 0"#
        }
        RouteAction::RemoveOwned => {
            r#"if ($rows.Count -eq 0) {
  [Console]::Out.Write('{"state":"absent"}')
  exit 0
}
if ($rows.Count -ne 1 -or $rows[0].RouteMetric -ne 1 -or [string]$rows[0].Protocol -ne 'NetMgmt') {
  [Console]::Out.Write('{"state":"conflict"}')
  exit 0
}
$rows[0] | Remove-NetRoute -Confirm:$false -ErrorAction Stop
if (@(Read-ExactRoute).Count -ne 0) {
  [Console]::Out.Write('{"state":"conflict"}')
  exit 0
}
[Console]::Out.Write('{"state":"removed"}')
exit 0"#
        }
    };
    header + body
}

/// Removes clash-rs split-default routes (`0.0.0.0/1`, `128.0.0.0/1`)
/// left on the Nextfo TUN adapter. A row is deleted only when it matches
/// the exact key: the split destination, the TUN adapter's interface
/// index, and the TUN gateway as next hop. Adapter identity must be
/// unambiguous, exactly as in the LUID and readiness probes: precisely
/// one same-named adapter. With zero or duplicate same-named adapters
/// (renamed or stale adapter), nothing is deleted and the routes are
/// queried independently: `absent` is reported only when no
/// split-destination row via the TUN gateway exists on any interface,
/// otherwise `conflict`. The same independent check applies when the
/// single adapter has no exact-key row but such a row sits on another
/// interface. Duplicates or conflicting rows are left alone and the
/// cleanup reports an error (fail-closed: the caller keeps the block).
/// The script never interprets localized helper text: only the JSON
/// states it emits count as evidence.
pub(super) fn cleanup_split_defaults(runner: &dyn Runner) -> Result<(), String> {
    use crate::clashrs_config::{TUN_ADAPTER_NAME, TUN_GATEWAY};
    let (gateway, _) = TUN_GATEWAY.split_once('/').expect("fixed TUN prefix");
    let script = format!(
        "{PS_UTF8}$ErrorActionPreference = 'Stop'\n\
         # nextfo-split-default-cleanup\n\
         $adapters = @(Get-NetAdapter -Name '{TUN_ADAPTER_NAME}' -IncludeHidden -ErrorAction SilentlyContinue)\n\
         function Get-SplitRows {{\n\
           param([string]$destination)\n\
           @(Get-NetRoute -AddressFamily IPv4 -PolicyStore ActiveStore -ErrorAction Stop |\n\
             Where-Object {{ $_.DestinationPrefix -eq $destination -and $_.NextHop -eq '{gateway}' }})\n\
         }}\n\
         function Remove-SplitDefault {{\n\
           param([string]$destination)\n\
           # On-link alone does not establish ownership. Leave it pending, never remove it.\n\
           $onLink = @(Get-NetRoute -AddressFamily IPv4 -PolicyStore ActiveStore -ErrorAction Stop | Where-Object {{ $_.DestinationPrefix -eq $destination -and $_.NextHop -eq '0.0.0.0' -and $_.InterfaceAlias -eq '{TUN_ADAPTER_NAME}' }})\n\
           if ($onLink.Count -ne 0) {{ return 'conflict' }}\n\
           if ($adapters.Count -ne 1) {{\n\
             if (@(Get-SplitRows $destination).Count -eq 0) {{ return 'absent' }}\n\
             return 'conflict'\n\
           }}\n\
           $rows = @(Get-SplitRows $destination |\n\
             Where-Object {{ $_.InterfaceIndex -eq $adapters[0].ifIndex }})\n\
           if ($rows.Count -eq 0) {{\n\
             if (@(Get-SplitRows $destination).Count -eq 0) {{ return 'absent' }}\n\
             return 'conflict'\n\
           }}\n\
           if ($rows.Count -ne 1) {{ return 'conflict' }}\n\
           $rows[0] | Remove-NetRoute -Confirm:$false -ErrorAction Stop\n\
           # G-13: re-check every interface, not just the TUN adapter:\n\
           # a duplicate row elsewhere still blackholes or bypasses.\n\
           $left = @(Get-SplitRows $destination)\n\
           if ($left.Count -eq 0) {{ return 'removed' }}\n\
           return 'conflict'\n\
         }}\n\
         $lower = Remove-SplitDefault '0.0.0.0/1'\n\
         $upper = Remove-SplitDefault '128.0.0.0/1'\n\
         @{{ lower = $lower; upper = $upper }} | ConvertTo-Json -Compress\n\
         exit 0"
    );
    let output = runner
        .run("powershell", &ps_args(&script))
        .map_err(|_| "split-default cleanup helper result unavailable".to_string())?;
    if !output.status.success() {
        return Err("split-default cleanup helper failed; result unconfirmed".into());
    }
    #[derive(serde::Deserialize)]
    struct Cleanup {
        lower: String,
        upper: String,
    }
    let cleanup: Cleanup = serde_json::from_slice(&output.stdout)
        .map_err(|_| "split-default cleanup reply invalid; result unconfirmed".to_string())?;
    for state in [&cleanup.lower, &cleanup.upper] {
        match state.as_str() {
            "absent" | "removed" => {}
            "conflict" => {
                return Err("a conflicting split-default route remains; it was not deleted".into())
            }
            _ => return Err("split-default cleanup reply invalid; result unconfirmed".into()),
        }
    }
    Ok(())
}

/// Counts the NextHop shapes of `2000::/3` rows on the loopback
/// interface (index 1): how many report `::`, how many `::1`, how many
/// anything else. Read-only; `None` when the probe itself fails. Only
/// shape counts leave PowerShell, never an address.
fn ipv6_block_nexthop_shapes(runner: &dyn Runner) -> Option<String> {
    let script = format!(
        "{PS_UTF8}$ErrorActionPreference = 'Stop'\n\
         # nextfo-ipv6-block-nexthop-shapes\n\
         $rows = @(Get-NetRoute -AddressFamily IPv6 -PolicyStore ActiveStore -ErrorAction Stop |\n\
           Where-Object {{ $_.DestinationPrefix -eq '2000::/3' -and $_.InterfaceIndex -eq 1 }})\n\
         $unspecified = @($rows | Where-Object {{ $_.NextHop -eq '::' }}).Count\n\
         $loopback = @($rows | Where-Object {{ $_.NextHop -eq '::1' }}).Count\n\
         $other = $rows.Count - $unspecified - $loopback\n\
         @{{ rows = $rows.Count; unspecified = $unspecified; loopback = $loopback; other = $other }} | ConvertTo-Json -Compress\n\
         exit 0"
    );
    let output = runner.run("powershell", &ps_args(&script)).ok()?;
    if !output.status.success() {
        return None;
    }
    #[derive(serde::Deserialize)]
    struct Shapes {
        rows: u32,
        unspecified: u32,
        loopback: u32,
        other: u32,
    }
    let shapes: Shapes = serde_json::from_slice(&output.stdout).ok()?;
    Some(format!(
        "2000::/3 loopback rows={}, NextHop '::'={}, '::1'={}, other={}",
        shapes.rows, shapes.unspecified, shapes.loopback, shapes.other
    ))
}

/// What [`recover_orphaned_tun_state`] found and cleaned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanRecoveryReport {
    /// Interface indices whose DNS was reset to DHCP because both
    /// families exactly matched the hijack targets.
    pub dns_reset_interfaces: Vec<u32>,
    /// The split-default cleanup confirmed both destinations gone.
    pub split_defaults_cleaned: bool,
    /// The IPv6 block route was removed, or was already absent.
    pub ipv6_block_cleaned: bool,
}

/// Independent recovery for TUN state orphaned by process death (G-3):
/// no [`WindowsTunGuard`] owner or ledger survives, so only leftovers
/// identifiable by exact match are cleaned, and everything else is
/// left alone:
///
/// - DNS is reset to DHCP only on interfaces whose IPv4 servers are
///   exactly `[1.1.1.1]` AND whose IPv6 servers are exactly the IPv6
///   hijack target — the pair this module writes. A user-configured
///   single-family 1.1.1.1 is not touched. The original static servers
///   are unrecoverable without the snapshot; DHCP is the documented
///   fallback.
/// - Split-default routes go through the same verified exact-key
///   cleanup as session restore.
/// - The IPv6 block route is removed only on the exact key with
///   metric 1 / NetMgmt ownership markers (`RemoveOwned` semantics).
/// - Landing/front bypass host routes are NOT touched: without the
///   ledger their ownership cannot be proven, and deleting by shape
///   could remove a user's own route. They point at the old gateway
///   and are inert once the block is unlocked; remove them by hand if
///   the gateway is gone (see the M3 policy doc).
///
/// Every step is attempted; failures are aggregated. Wired as
/// `nextfo-cli guard recover-orphaned --i-understand` (Administrator)
/// and run by the service after a pending journal replay; unlock alone
/// never restores DNS/routes.
pub fn recover_orphaned_tun_state() -> Result<OrphanRecoveryReport, TunSessionError> {
    recover_orphaned_tun_state_with(&SystemRunner)
}

fn recover_orphaned_tun_state_with(
    runner: &dyn Runner,
) -> Result<OrphanRecoveryReport, TunSessionError> {
    let _cleanup = crate::windows_helper::enter_cleanup();
    let mut errors = Vec::new();
    let mut report = OrphanRecoveryReport {
        dns_reset_interfaces: Vec::new(),
        split_defaults_cleaned: false,
        ipv6_block_cleaned: false,
    };
    match orphaned_dns_interfaces(runner) {
        Ok(indices) => {
            for index in indices {
                match set_dns(runner, index, DnsTarget::Dhcp) {
                    Ok(()) => report.dns_reset_interfaces.push(index),
                    Err(detail) => errors.push(format!(
                        "failed to reset orphaned DNS (interface index {index}): {detail}"
                    )),
                }
            }
        }
        Err(e) => errors.push(e.to_string()),
    }
    match cleanup_split_defaults(runner) {
        Ok(()) => report.split_defaults_cleaned = true,
        Err(e) => errors.push(format!("split-default cleanup failed: {e}")),
    }
    let ipv6_block = RouteIdentity {
        destination: IpAddr::V6(std::net::Ipv6Addr::new(0x2000, 0, 0, 0, 0, 0, 0, 0)),
        prefix: 3,
        interface: 1,
        next_hop: IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED),
    };
    match restore_route(runner, &ipv6_block, RouteOwnership::Created) {
        Ok(()) => report.ipv6_block_cleaned = true,
        Err(e) => errors.push(format!("IPv6 block route cleanup failed: {e}")),
    }
    if errors.is_empty() {
        Ok(report)
    } else {
        Err(TunSessionError::Command(errors.join("; ")))
    }
}

/// Interface indices whose DNS exactly matches the hijack pair this
/// module writes: IPv4 `[1.1.1.1]` and IPv6 `[IPV6_DNS_HIJACK_TARGET]`.
/// Read-only. Only indices leave PowerShell, never server addresses
/// beyond the fixed targets already in the script.
fn orphaned_dns_interfaces(runner: &dyn Runner) -> Result<Vec<u32>, TunSessionError> {
    let script = format!(
        "{PS_UTF8}$ErrorActionPreference = 'Stop'\n\
         # nextfo-orphaned-dns-interfaces\n\
         $out = @()\n\
         foreach ($row in @(Get-DnsClientServerAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue)) {{\n\
           if (@($row.ServerAddresses).Count -eq 1 -and $row.ServerAddresses[0] -eq '1.1.1.1') {{\n\
             $v6 = Get-DnsClientServerAddress -InterfaceIndex $row.InterfaceIndex -AddressFamily IPv6 -ErrorAction SilentlyContinue\n\
             if ($v6 -and @($v6.ServerAddresses).Count -eq 1 -and $v6.ServerAddresses[0] -eq '{IPV6_DNS_HIJACK_TARGET}') {{\n\
               $out += [int]$row.InterfaceIndex\n\
             }}\n\
           }}\n\
         }}\n\
         ConvertTo-Json -Compress -InputObject @($out)\n\
         exit 0"
    );
    let text = powershell(runner, &script)?;
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    serde_json::from_str::<Vec<u32>>(trimmed)
        .map_err(|_| TunSessionError::Command("failed to parse orphaned DNS listing".into()))
}

fn restore_route(
    runner: &dyn Runner,
    route: &RouteIdentity,
    ownership: RouteOwnership,
) -> Result<(), &'static str> {
    let action = match ownership {
        RouteOwnership::Created => RouteAction::RemoveOwned,
        RouteOwnership::Uncertain => RouteAction::Inspect,
    };
    accept_restoration(
        ownership,
        route_receipt(runner, &route_script(route, action))?,
    )
}

fn accept_restoration(
    ownership: RouteOwnership,
    receipt: RouteReceipt,
) -> Result<(), &'static str> {
    match (ownership, receipt) {
        (_, RouteReceipt::Absent) | (RouteOwnership::Created, RouteReceipt::Removed) => Ok(()),
        (RouteOwnership::Uncertain, _) => {
            Err("route ownership is unconfirmed; no route was deleted")
        }
        _ => Err("owned route cleanup is unconfirmed or conflicts with current metadata"),
    }
}

/// Runs a data-producing PowerShell script (not a probe: a non-zero exit is
/// a real failure here; probes use [`tun_adapter_luid_with`]-style polling).
fn powershell(runner: &dyn Runner, script: &str) -> Result<String, TunSessionError> {
    let output = runner
        .run("powershell", &ps_args(script))
        .map_err(|_| TunSessionError::Command("failed to spawn PowerShell".into()))?;
    if !output.status.success() {
        return Err(TunSessionError::Command(format!(
            "a PowerShell preflight command failed ({})",
            helper_failure(&output)
        )));
    }
    Ok(decode_console(&output.stdout))
}

#[cfg(test)]
mod journal_tests;

#[cfg(test)]
#[path = "tun_recovery_tests.rs"]
mod recovery_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn physical_snapshot_requires_adapter_identity_and_matching_alias() {
        let json = r#"{"identity":"fixture-guid","alias":"fixture","gateway":"192.0.2.1","subnets":[],"dns":[],"dns6":[],"dhcpDns":true}"#;
        assert_eq!(
            parse_nic_json(12, "fixture", json).unwrap().identity,
            "fixture-guid"
        );
        assert!(parse_nic_json(12, "other", json).is_err());
        assert!(parse_nic_json(12, "fixture", &json.replace("fixture-guid", "")).is_err());
        assert!(parse_nic_json(
            12,
            "fixture",
            &json.replace("\"identity\":\"fixture-guid\",", "")
        )
        .is_err());
    }
    #[test]
    fn dns_snapshot_rejects_partial_and_wrong_family_lists() {
        let mut sample = serde_json::json!({
            "identity": "synthetic", "alias": "fake", "subnets": [],
            "dns": ["192.0.2.8", "192.0.2.4"], "dns6": ["2001:db8::8", "2001:db8::4"]
        });
        let parse = |value: &serde_json::Value| parse_nic_json(5, "fake", &value.to_string());
        let nic = parse(&sample).unwrap();
        assert_eq!(
            nic.dns_v4.iter().map(IpAddr::to_string).collect::<Vec<_>>(),
            ["192.0.2.8", "192.0.2.4"]
        );
        assert_eq!(
            nic.dns_v6.iter().map(IpAddr::to_string).collect::<Vec<_>>(),
            ["2001:db8::8", "2001:db8::4"]
        );
        for (family, bad) in [
            ("dns6", "fe80::53%5"),
            ("dns", "bad"),
            ("dns", "::1"),
            ("dns6", "192.0.2.4"),
        ] {
            let mut broken = sample.clone();
            broken[family][1] = bad.into();
            assert!(parse(&broken).is_err());
        }
        sample.as_object_mut().unwrap().remove("dns6");
        assert!(parse(&sample).is_err());
    }
    include!("readiness_fault_tests.rs");
    use std::collections::VecDeque;
    use std::os::windows::process::ExitStatusExt;
    use std::process::ExitStatus;
    use std::sync::Mutex;

    /// Scripted fake: returns queued outputs in order (then a default
    /// success) and records every call. Never runs anything.
    #[derive(Default)]
    struct FakeRunner {
        queue: Mutex<VecDeque<Output>>,
        calls: Mutex<Vec<(String, Vec<String>)>>,
    }

    impl FakeRunner {
        fn push(&self, code: u32, stdout: &[u8], stderr: &[u8]) {
            self.queue
                .lock()
                .unwrap()
                .push_back(out(code, stdout, stderr));
        }
        fn calls(&self) -> Vec<(String, Vec<String>)> {
            self.calls.lock().unwrap().clone()
        }
    }

    fn out(code: u32, stdout: &[u8], stderr: &[u8]) -> Output {
        Output {
            status: ExitStatus::from_raw(code),
            stdout: stdout.to_vec(),
            stderr: stderr.to_vec(),
        }
    }

    impl Runner for FakeRunner {
        fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Output> {
            self.calls.lock().unwrap().push((
                program.to_string(),
                args.iter().map(|a| a.to_string()).collect(),
            ));
            Ok(self
                .queue
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| out(0, b"", b"")))
        }
    }

    struct SpawnFails;
    impl Runner for SpawnFails {
        fn run(&self, _: &str, _: &[&str]) -> std::io::Result<Output> {
            Err(std::io::Error::from(std::io::ErrorKind::NotFound))
        }
    }

    fn no_sleep() -> crate::test_clock::TestClock {
        crate::test_clock::TestClock::default()
    }

    fn readiness(up: bool, address: bool, lower: bool, upper: bool) -> Vec<u8> {
        format!(r#"{{"up":{up},"address":{address},"lowerRoute":{lower},"upperRoute":{upper}}}"#)
            .into_bytes()
    }

    #[test]
    fn readiness_requires_operational_address_and_both_routes() {
        let fake = FakeRunner::default();
        // A visible-but-down adapter, absent address, and each missing split
        // route must all remain unready, even if SOCKS/LUID already exists.
        for state in [
            (false, true, true, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, false),
            (true, true, true, true),
        ] {
            fake.push(0, &readiness(state.0, state.1, state.2, state.3), b"");
        }
        let slept = Mutex::new(0);
        let mut checks = 0;
        wait_tun_ready_with(
            &fake,
            Duration::from_secs(5),
            Duration::from_secs(1),
            &crate::test_clock::TestClock::new(|d: Duration| {
                *slept.lock().unwrap() += d.as_millis()
            }),
            &mut || {
                checks += 1;
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(fake.calls().len(), 5);
        assert_eq!(*slept.lock().unwrap(), 4000);
        assert_eq!(checks, 6, "check the child again after the ready snapshot");
        let script = &fake.calls()[0].1[3];
        assert!(script.contains("InterfaceOperationalStatus"));
        assert!(script.contains(".Name -ceq 'nextfo'"));
        assert!(script.contains("PrefixLength -eq 24"));
        assert_eq!(script.matches("$_.NextHop -eq '198.18.0.1'").count(), 2);
        assert_eq!(script.matches("$_.NextHop -eq '0.0.0.0'").count(), 2);
        assert!(!script.contains("InterfaceDescription"));
    }

    #[test]
    fn readiness_child_failure_aborts_before_any_probe_or_sleep() {
        let fake = FakeRunner::default();
        let error = wait_tun_ready_with(
            &fake,
            Duration::from_secs(2),
            Duration::from_secs(1),
            &crate::test_clock::TestClock::new(|_| panic!("must not sleep")),
            &mut || Err("sensitive helper text".into()),
        )
        .unwrap_err()
        .to_string();
        assert!(fake.calls().is_empty());
        assert!(!error.contains("sensitive"));
        assert!(error.contains("clash-rs exited"));
    }

    #[test]
    fn readiness_rejects_child_exit_during_successful_probe() {
        let fake = FakeRunner::default();
        fake.push(0, &readiness(true, true, true, true), b"");
        let mut checks = 0;
        let result = wait_tun_ready_with(
            &fake,
            Duration::from_secs(1),
            Duration::from_secs(1),
            &no_sleep(),
            &mut || {
                checks += 1;
                if checks == 1 {
                    Ok(())
                } else {
                    Err("exited".into())
                }
            },
        );
        assert!(result.is_err());
        assert_eq!(checks, 2);
    }

    #[test]
    fn readiness_timeout_is_fixed_and_does_not_include_helper_output() {
        let fake = FakeRunner::default();
        fake.push(1, b"sensitive stdout", b"sensitive stderr");
        fake.push(0, b"{invalid json}", b"");
        let error = wait_tun_ready_with(
            &fake,
            Duration::from_secs(1),
            Duration::from_secs(1),
            &no_sleep(),
            &mut || Ok(()),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("physical DNS was not changed"));
        assert!(!error.contains("sensitive"));
        assert!(!error.contains("invalid json"));
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn luid_probe_keeps_polling_while_the_adapter_is_missing() {
        let fake = FakeRunner::default();
        // Get-NetAdapter for a missing adapter: exit 1, empty output.
        for _ in 0..4 {
            fake.push(1, b"", b"");
        }
        fake.push(
            0,
            br#"{"count":1,"luid":"1689399632855040","up":true}"#,
            b"",
        );
        let slept = Mutex::new(0u32);
        let luid = tun_adapter_luid_with(
            &fake,
            "nextfo",
            Duration::from_secs(15),
            Duration::from_millis(500),
            &crate::test_clock::TestClock::new(|d: Duration| {
                *slept.lock().unwrap() += d.as_millis() as u32
            }),
        )
        .unwrap();
        assert_eq!(luid, 1_689_399_632_855_040);
        let calls = fake.calls();
        assert_eq!(calls.len(), 5);
        assert_eq!(*slept.lock().unwrap(), 2000);
        for (prog, args) in &calls {
            assert_eq!(prog, "powershell");
            let script = args.last().unwrap();
            assert!(script.contains("Get-NetAdapter -Name 'nextfo'"));
            assert!(script.contains("Count -eq 1"), "probe requires uniqueness");
            assert!(
                script.contains("InterfaceOperationalStatus"),
                "probe requires an operational adapter"
            );
            assert!(script.contains("exit 0"), "probe exits 0 when not found");
            assert!(script.contains("catch"));
        }
    }

    #[test]
    fn luid_probe_errors_only_after_the_timeout() {
        let fake = FakeRunner::default();
        for _ in 0..100 {
            fake.push(1, b"", "Get-NetAdapter : 没有找到".as_bytes());
        }
        let err = tun_adapter_luid_with(
            &fake,
            "nextfo",
            Duration::from_secs(2),
            Duration::from_millis(500),
            &no_sleep(),
        )
        .unwrap_err()
        .to_string();
        // No probe is admitted at the absolute deadline itself.
        assert_eq!(fake.calls().len(), 4);
        assert!(err.contains("did not appear within 2 s"), "{err}");
        assert!(
            !err.contains("没有找到"),
            "raw helper stderr must not escape: {err}"
        );
        assert!(!err.contains("preflight command failed"), "{err}");

        // Empty output with exit 0 (the fixed script) also keeps polling.
        let fake = FakeRunner::default();
        let err = tun_adapter_luid_with(
            &fake,
            "nextfo",
            Duration::from_secs(1),
            Duration::from_millis(500),
            &no_sleep(),
        )
        .unwrap_err()
        .to_string();
        assert_eq!(fake.calls().len(), 2);
        assert!(err.contains("did not appear"), "{err}");
    }

    #[test]
    fn luid_probe_fails_fast_on_bad_name_or_missing_powershell() {
        let fake = FakeRunner::default();
        assert!(tun_adapter_luid_with(
            &fake,
            "bad'name",
            Duration::from_secs(1),
            TUN_PROBE_INTERVAL,
            &no_sleep()
        )
        .is_err());
        assert!(fake.calls().is_empty());
        let err = tun_adapter_luid_with(
            &SpawnFails,
            "nextfo",
            Duration::from_secs(15),
            TUN_PROBE_INTERVAL,
            &no_sleep(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("failed to spawn PowerShell"), "{err}");
    }

    fn guard_with(fake: Arc<FakeRunner>, nic: PhysicalNic) -> WindowsTunGuard {
        WindowsTunGuard {
            runner: fake,
            recovery: None,
            nic,
            extra_dns_nics: Vec::new(),
            added: Vec::new(),
            dns_changed: false,
            dns_applied_prefix: 0,
            dns_restore_pending: false,
            restored: false,
            routes_applied: false,
            split_defaults_cleaned: false,
        }
    }

    struct TimedRunner {
        clock: Arc<crate::test_clock::TestClock>,
        outputs: FakeRunner,
        costs: Mutex<std::collections::VecDeque<Duration>>,
        remaining: Mutex<Vec<Duration>>,
    }
    #[test]
    fn zero_readiness_budget_does_not_start_a_probe() {
        let runner = FakeRunner::default();
        let clock = crate::test_clock::TestClock::default();
        assert!(wait_tun_ready_with(
            &runner,
            Duration::ZERO,
            TUN_PROBE_INTERVAL,
            &clock,
            &mut || panic!("child probe after deadline")
        )
        .is_err());
        assert!(tun_adapter_luid_with(
            &runner,
            "nextfo",
            Duration::ZERO,
            TUN_PROBE_INTERVAL,
            &clock
        )
        .is_err());
        assert!(runner.calls().is_empty());
    }
    #[test]
    fn failed_luid_probe_cannot_supply_successful_evidence() {
        let runner = FakeRunner::default();
        runner.push(1, b"123", b"sensitive helper stderr");
        runner.push(0, br#"{"count":1,"luid":"456","up":true}"#, b"");
        assert_eq!(
            tun_adapter_luid_with(
                &runner,
                "nextfo",
                Duration::from_secs(1),
                TUN_PROBE_INTERVAL,
                &no_sleep()
            )
            .unwrap(),
            456
        );
        assert_eq!(runner.calls().len(), 2);
    }
    impl Runner for TimedRunner {
        fn run(&self, program: &str, args: &[&str]) -> std::io::Result<Output> {
            let context = crate::windows_helper::current_context();
            self.remaining
                .lock()
                .unwrap()
                .push(context.remaining_at(self.clock.now()).unwrap());
            self.clock
                .advance(self.costs.lock().unwrap().pop_front().unwrap_or_default());
            self.outputs.run(program, args)
        }
    }
    #[test]
    fn readiness_rejects_late_success_and_child_checks_cannot_admit_a_late_probe() {
        let clock = Arc::new(crate::test_clock::TestClock::default());
        let runner = TimedRunner {
            clock: clock.clone(),
            outputs: FakeRunner::default(),
            costs: Mutex::new([Duration::from_secs(2)].into()),
            remaining: Mutex::new(Vec::new()),
        };
        runner
            .outputs
            .push(0, &readiness(true, true, true, true), b"");
        assert!(wait_tun_ready_with(
            &runner,
            Duration::from_secs(1),
            TUN_PROBE_INTERVAL,
            clock.as_ref(),
            &mut || Ok(())
        )
        .is_err());
        assert_eq!(runner.outputs.calls().len(), 1);

        let clock = crate::test_clock::TestClock::default();
        let runner = FakeRunner::default();
        assert!(wait_tun_ready_with(
            &runner,
            Duration::from_secs(1),
            TUN_PROBE_INTERVAL,
            &clock,
            &mut || {
                clock.advance(Duration::from_secs(2));
                Ok(())
            }
        )
        .is_err());
        assert!(runner.calls().is_empty());
    }
    #[test]
    fn luid_helper_receives_stage_remaining_instead_of_a_fresh_ten_seconds() {
        let clock = Arc::new(crate::test_clock::TestClock::default());
        let runner = TimedRunner {
            clock: clock.clone(),
            outputs: FakeRunner::default(),
            costs: Mutex::new(
                [
                    Duration::from_secs(9),
                    Duration::from_secs(4),
                    Duration::ZERO,
                ]
                .into(),
            ),
            remaining: Mutex::new(Vec::new()),
        };
        runner.outputs.push(0, b"", b"");
        runner.outputs.push(0, b"", b"");
        runner
            .outputs
            .push(0, br#"{"count":1,"luid":"123","up":true}"#, b"");
        assert_eq!(
            tun_adapter_luid_with(
                &runner,
                "nextfo",
                Duration::from_secs(15),
                TUN_PROBE_INTERVAL,
                clock.as_ref()
            )
            .unwrap(),
            123
        );
        assert_eq!(
            *runner.remaining.lock().unwrap(),
            [
                Duration::from_secs(15),
                Duration::from_millis(5500),
                Duration::from_secs(1)
            ]
        );
    }
    #[test]
    fn stop_during_child_check_prevents_the_helper_from_starting() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let stop = Arc::new(AtomicBool::new(false));
        let observed = stop.clone();
        let _scope =
            crate::windows_helper::enter_context(nextfo_core::operation::OperationContext::setup(
                Arc::new(move || observed.load(Ordering::SeqCst)),
            ));
        let runner = FakeRunner::default();
        let clock = crate::test_clock::TestClock::default();
        assert!(wait_tun_ready_with(
            &runner,
            Duration::from_secs(1),
            TUN_PROBE_INTERVAL,
            &clock,
            &mut || {
                stop.store(true, Ordering::SeqCst);
                Ok(())
            }
        )
        .is_err());
        assert!(runner.calls().is_empty());
    }

    fn chinese_nic(dhcp: bool, dns: Vec<IpAddr>) -> PhysicalNic {
        PhysicalNic {
            identity: "fixture-adapter-guid".into(),
            index: 12,
            alias: "以太网".into(),
            gateway_v4: Some("192.168.1.1".parse().unwrap()),
            subnets: vec![("192.168.1.20".parse().unwrap(), 24)],
            dns_v4: dns,
            dns_v4_dhcp: dhcp,
            dns_v6: Vec::new(),
            dns_v6_dhcp: true,
        }
    }

    fn script_of(call: &(String, Vec<String>)) -> &str {
        assert_eq!(call.0, "powershell");
        call.1.last().unwrap()
    }

    #[test]
    fn dns_hijack_and_dhcp_restore_use_the_interface_index() {
        let fake = Arc::new(FakeRunner::default());
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        g.apply_physical_dns_hijack_target().unwrap();
        g.restore().unwrap();
        let calls = fake.calls();
        let apply = script_of(&calls[1]);
        assert!(
            apply.contains(
                "Set-DnsClientServerAddress -InterfaceIndex 12 -ServerAddresses @('1.1.1.1')"
            ),
            "{apply}"
        );
        let apply6 = script_of(&calls[2]);
        assert!(
            apply6.contains(
                "Set-DnsClientServerAddress -InterfaceIndex 12 -ServerAddresses @('2606:4700:4700::1111')"
            ),
            "IPv6 DNS hijacked too: {apply6}"
        );
        let restore = script_of(&calls[3]);
        assert!(
            restore.contains("Set-DnsClientServerAddress -InterfaceIndex 12 -ResetServerAddresses"),
            "{restore}"
        );
        for (prog, args) in &calls {
            for a in args {
                assert!(!a.contains("以太网"), "{prog} {a}: no alias in any command");
                assert!(!a.contains("name="), "{prog} {a}: no netsh name= form");
            }
        }
        assert_eq!(
            calls.len(),
            4,
            "route inventory plus IPv4/IPv6 DNS apply and one DHCP reset"
        );
    }

    #[test]
    fn static_dns_restore_sets_all_servers_by_index() {
        let fake = Arc::new(FakeRunner::default());
        let dns = vec![
            "192.168.1.1".parse().unwrap(),
            "192.168.1.2".parse().unwrap(),
        ];
        let mut g = guard_with(fake.clone(), chinese_nic(false, dns));
        g.apply_physical_dns_hijack_target().unwrap();
        g.restore().unwrap();
        let calls = fake.calls();
        // IPv6 was DHCP: one reset first (treated as both families),
        // then the static IPv4 servers are written back.
        assert!(
            script_of(&calls[3]).contains("-InterfaceIndex 12 -ResetServerAddresses"),
            "{}",
            script_of(&calls[3])
        );
        let restore = script_of(&calls[4]);
        assert!(
            restore.contains("-InterfaceIndex 12 -ServerAddresses @('192.168.1.1','192.168.1.2')"),
            "{restore}"
        );
    }

    #[test]
    fn dns_hijack_and_restore_cover_every_default_route_nic() {
        let fake = Arc::new(FakeRunner::default());
        // Two physical NICs hold 0.0.0.0/0; the second is snapshotted
        // before any DNS change. Queued outputs are consumed in call
        // order: route listing, second-NIC snapshot, then DNS writes.
        fake.push(
            0,
            br#"[{"physical":true,"metric":10,"destination":"0.0.0.0/0","ifIndex":12,"alias":"Ethernet","description":"Realtek PCIe GbE Family Controller","mediaType":"802.3"},{"physical":true,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"Wi-Fi","description":"Intel Wireless","mediaType":"802.11"}]"#,
            b"",
        );
        fake.push(
            0,
            br#"{"identity":"other-guid","alias":"Wi-Fi","gateway":"192.168.2.1","subnets":["192.168.2.5/24"],"dns":[],"dns6":[],"dhcpDns":true}"#,
            b"",
        );
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        g.apply_physical_dns_hijack_target().unwrap();
        g.restore().unwrap();
        let calls = fake.calls();
        assert_eq!(calls.len(), 8, "list + snapshot + 2x2 hijacks + 2 restores");
        let apply12 = script_of(&calls[2]);
        assert!(
            apply12.contains(
                "Set-DnsClientServerAddress -InterfaceIndex 12 -ServerAddresses @('1.1.1.1')"
            ),
            "{apply12}"
        );
        assert!(
            script_of(&calls[3]).contains("2606:4700:4700::1111"),
            "primary IPv6 DNS hijacked"
        );
        let apply13 = script_of(&calls[4]);
        assert!(
            apply13.contains(
                "Set-DnsClientServerAddress -InterfaceIndex 13 -ServerAddresses @('1.1.1.1')"
            ),
            "{apply13}"
        );
        assert!(
            script_of(&calls[5]).contains("2606:4700:4700::1111"),
            "second NIC IPv6 DNS hijacked"
        );
        assert!(
            script_of(&calls[6])
                .contains("Set-DnsClientServerAddress -InterfaceIndex 12 -ResetServerAddresses"),
            "primary DNS restored"
        );
        assert!(
            script_of(&calls[7])
                .contains("Set-DnsClientServerAddress -InterfaceIndex 13 -ResetServerAddresses"),
            "second NIC DNS restored"
        );
        for (_, args) in &calls {
            for a in args {
                assert!(!a.contains("Wi-Fi"), "no alias in any command: {a}");
            }
        }
    }

    #[test]
    fn dns_apply_refuses_unclassifiable_default_route_interface() {
        // G-11: a second 0.0.0.0/0 row whose adapter lookup failed
        // cannot be classified; apply must refuse, not skip it and
        // report success with that NIC's DNS unhijacked.
        let fake = Arc::new(FakeRunner::default());
        fake.push(
            0,
            br#"[{"adapterKnown":false,"physical":false,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"Wi-Fi","description":"","mediaType":""}]"#,
            b"",
        );
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let err = g.apply_physical_dns_hijack_target().unwrap_err();
        assert!(
            matches!(err, TunSessionError::DnsSnapshotUnavailable),
            "{err}"
        );
        assert_eq!(fake.calls().len(), 1, "no DNS write after refusal");
    }

    #[test]
    fn dns_hijack_covers_ipv6_only_and_virtual_default_nics() {
        // G-12: a second NIC holding only ::/0, and a virtual-switch
        // host NIC holding 0.0.0.0/0, are snapshotted and hijacked
        // like a physical NIC instead of leaking DNS off-tunnel.
        let fake = Arc::new(FakeRunner::default());
        fake.push(
            0,
            br#"{"routes":[{"physical":true,"metric":10,"destination":"0.0.0.0/0","ifIndex":12,"alias":"Ethernet","description":"Realtek","mediaType":"802.3"},{"physical":true,"metric":20,"destination":"::/0","ifIndex":13,"alias":"Wi-Fi","description":"Intel Wireless","mediaType":"802.11"},{"physical":false,"metric":30,"destination":"0.0.0.0/0","ifIndex":14,"alias":"vEthernet (External)","description":"Hyper-V Virtual Ethernet Adapter","mediaType":"802.3"}],"nrpt":"absent"}"#,
            b"",
        );
        fake.push(
            0,
            br#"{"identity":"wifi-guid","alias":"Wi-Fi","gateway":null,"subnets":[],"dns":[],"dns6":["fd00::53"],"dhcpDns":true,"dhcpDns6":false}"#,
            b"",
        );
        fake.push(
            0,
            br#"{"identity":"veth-guid","alias":"vEthernet (External)","gateway":"192.168.9.1","subnets":[],"dns":[],"dns6":[],"dhcpDns":true}"#,
            b"",
        );
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        g.apply_physical_dns_hijack_target().unwrap();
        let recorded: Vec<u32> = g.extra_dns_nics.iter().map(|n| n.index).collect();
        assert_eq!(recorded, vec![13, 14]);
        let calls = fake.calls();
        // list + 2 snapshots + 3 NICs x 2 families.
        assert_eq!(calls.len(), 9);
        assert!(
            script_of(&calls[5]).contains("-InterfaceIndex 13"),
            "{}",
            script_of(&calls[5])
        );
        assert!(
            script_of(&calls[7]).contains("-InterfaceIndex 14"),
            "{}",
            script_of(&calls[7])
        );
        g.restore().unwrap();
    }

    #[test]
    fn dns_apply_refuses_nrpt_name_servers() {
        // G-12: NRPT namespace DNS bypasses the per-NIC hijack; apply
        // refuses before any DNS write, and an NRPT detection failure
        // ('unknown') refuses as an unavailable snapshot.
        for (nrpt, present) in [("present", true), ("unknown", false)] {
            let fake = Arc::new(FakeRunner::default());
            fake.push(
                0,
                format!(r#"{{"routes":[],"nrpt":"{nrpt}"}}"#).as_bytes(),
                b"",
            );
            let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
            let err = g.apply_physical_dns_hijack_target().unwrap_err();
            if present {
                assert!(matches!(err, TunSessionError::NrptDnsPresent), "{err}");
            } else {
                assert!(
                    matches!(err, TunSessionError::DnsSnapshotUnavailable),
                    "{err}"
                );
            }
            assert_eq!(fake.calls().len(), 1, "no DNS write after refusal");
        }
    }

    #[test]
    fn reapply_hijacks_a_nic_that_appeared_mid_session() {
        // P1-6: first apply sees only the primary NIC. A second
        // default-route NIC appears; re-invoking apply snapshots,
        // records, and hijacks it (both families), and restore covers
        // it. A further re-apply with no new NIC writes nothing.
        let fake = Arc::new(FakeRunner::default());
        fake.push(0, b"[]", b"");
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        g.apply_physical_dns_hijack_target().unwrap();
        assert!(g.extra_dns_nics.is_empty());

        fake.push(
            0,
            br#"[{"physical":true,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"Wi-Fi","description":"Intel Wireless","mediaType":"802.11"}]"#,
            b"",
        );
        fake.push(
            0,
            br#"{"identity":"other-guid","alias":"Wi-Fi","gateway":"192.168.2.1","subnets":[],"dns":[],"dhcpDns":true,"dns6":["fd00::53"],"dhcpDns6":false}"#,
            b"",
        );
        g.apply_physical_dns_hijack_target().unwrap();
        let recorded: Vec<u32> = g.extra_dns_nics.iter().map(|n| n.index).collect();
        assert_eq!(recorded, vec![13]);
        let calls = fake.calls();
        // list, 12 v4, 12 v6, list, snapshot, 13 v4, 13 v6.
        assert_eq!(calls.len(), 7);
        assert!(
            script_of(&calls[5]).contains(
                "Set-DnsClientServerAddress -InterfaceIndex 13 -ServerAddresses @('1.1.1.1')"
            ),
            "{}",
            script_of(&calls[5])
        );
        assert!(
            script_of(&calls[6]).contains("2606:4700:4700::1111"),
            "{}",
            script_of(&calls[6])
        );

        // No new NIC: inventory plus a discarded re-snapshot of the
        // recorded NIC, but no DNS write and no ledger change.
        fake.push(
            0,
            br#"[{"physical":true,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"Wi-Fi","description":"Intel Wireless","mediaType":"802.11"}]"#,
            b"",
        );
        fake.push(
            0,
            br#"{"identity":"other-guid","alias":"Wi-Fi","gateway":"192.168.2.1","subnets":[],"dns":["1.1.1.1"],"dhcpDns":false,"dns6":["2606:4700:4700::1111"],"dhcpDns6":false}"#,
            b"",
        );
        g.apply_physical_dns_hijack_target().unwrap();
        assert_eq!(fake.calls().len(), 9, "inventory only, no writes");
        assert_eq!(
            g.extra_dns_nics[0].dns_v6,
            vec!["fd00::53".parse::<IpAddr>().unwrap()],
            "recorded snapshot is not overwritten by the hijacked state"
        );

        // Restore: primary reset; second NIC reset (IPv4 DHCP) then its
        // static IPv6 server written back.
        g.restore().unwrap();
        let calls = fake.calls();
        assert_eq!(calls.len(), 12);
        assert!(
            script_of(&calls[10]).contains("-InterfaceIndex 13 -ResetServerAddresses"),
            "{}",
            script_of(&calls[10])
        );
        assert!(
            script_of(&calls[11]).contains("-InterfaceIndex 13 -ServerAddresses @('fd00::53')"),
            "{}",
            script_of(&calls[11])
        );
    }

    #[test]
    fn partial_mid_session_dns_retries_the_unfinished_nic_without_losing_snapshot() {
        let fake = Arc::new(FakeRunner::default());
        let mut guard = guard_with(fake.clone(), chinese_nic(true, vec![]));
        guard.apply_physical_dns_hijack_target().unwrap();
        queue_extra(&fake, "second-guid", true);
        fake.push(0, b"", b"");
        fake.push(1, b"", b"second family failed");
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        let before = fake.calls().len();
        queue_extra(&fake, "second-guid", false);
        guard.apply_physical_dns_hijack_target().unwrap();
        let calls = fake.calls();
        let retry = &calls[before..];
        assert_eq!(retry.len(), 4, "listing, snapshot, then both DNS families");
        for call in &retry[2..] {
            assert!(script_of(call).contains("Set-DnsClientServerAddress -InterfaceIndex 13 "));
        }
        assert!(
            guard.extra_dns_nics[0].dns_v4_dhcp,
            "keep the first snapshot"
        );
        guard.restore().unwrap();
    }

    fn queue_extra(fake: &FakeRunner, identity: &str, dhcp: bool) {
        fake.push(0, br#"[{"physical":true,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"fixture","description":"fixture","mediaType":"802.3"}]"#, b"");
        fake.push(
            0,
            serde_json::json!({
                "identity": identity, "alias": "fixture", "subnets": [],
                "dns": [], "dns6": [], "dhcpDns": dhcp
            })
            .to_string()
            .as_bytes(),
            b"",
        );
    }

    #[test]
    fn pending_dns_rejects_disappearance_and_reused_index_before_any_write() {
        let fake = Arc::new(FakeRunner::default());
        let mut guard = guard_with(fake.clone(), chinese_nic(true, vec![]));
        guard.apply_physical_dns_hijack_target().unwrap();
        queue_extra(&fake, "first-guid", true);
        fake.push(1, b"", b"");
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        assert_eq!(guard.dns_applied_prefix, 1);
        let before = fake.calls().len();
        fake.push(0, b"[]", b"");
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        queue_extra(&fake, "replacement-guid", false);
        let err = guard
            .apply_physical_dns_hijack_target()
            .unwrap_err()
            .to_string();
        assert!(!err.contains("replacement-guid"));
        assert_eq!(
            fake.calls().len(),
            before + 3,
            "only two inventories and one snapshot"
        );
        assert_eq!(guard.extra_dns_nics[0].identity, "first-guid");
        assert!(guard.dns_changed);

        queue_extra(&fake, "FIRST-GUID", false);
        guard.apply_physical_dns_hijack_target().unwrap();
        assert_eq!(guard.dns_applied_prefix, 2);
        queue_extra(&fake, "replacement-guid", true);
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        fake.push(0, b"", b"");
        fake.push(2, b"first-guid", b"replacement-guid");
        let err = guard.restore().unwrap_err().to_string();
        assert!(!err.contains("first-guid") && !err.contains("replacement-guid"));
        assert!(guard.has_cleanup_resources());
        let count = fake.calls().len();
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        assert_eq!(
            fake.calls().len(),
            count,
            "a failed restore must be retried first"
        );
        guard.restore().unwrap();
        assert_eq!(guard.dns_applied_prefix, 0);
        assert!(!guard.dns_restore_pending);
        assert!(!guard.has_cleanup_resources());
    }

    #[test]
    fn duplicate_or_moved_dns_identities_refuse_the_entire_batch() {
        let fake = Arc::new(FakeRunner::default());
        let mut guard = guard_with(fake.clone(), chinese_nic(true, vec![]));
        queue_extra(&fake, "{FIXTURE-ADAPTER-GUID}", true);
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        assert!(guard.extra_dns_nics.is_empty());
        assert!(!guard.has_cleanup_resources());

        fake.push(0, br#"[
          {"physical":true,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"A","description":"fixture","mediaType":"802.3"},
          {"physical":true,"metric":21,"destination":"0.0.0.0/0","ifIndex":14,"alias":"B","description":"fixture","mediaType":"802.3"}
        ]"#, b"");
        for alias in ["A", "B"] {
            fake.push(
                0,
                serde_json::json!({
                    "identity": "same-guid", "alias": alias, "subnets": [], "dns": [], "dns6": []
                })
                .to_string()
                .as_bytes(),
                b"",
            );
        }
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        assert!(guard.extra_dns_nics.is_empty());
        assert!(!guard.has_cleanup_resources());
        assert_eq!(fake.calls().len(), 5, "only inventory and snapshot helpers");

        queue_extra(&fake, "same-guid", true);
        guard.apply_physical_dns_hijack_target().unwrap();
        let before = fake.calls().len();
        fake.push(0, br#"[{"physical":true,"metric":21,"destination":"0.0.0.0/0","ifIndex":14,"alias":"B","description":"fixture","mediaType":"802.3"}]"#, b"");
        fake.push(
            0,
            br#"{"identity":"same-guid","alias":"B","subnets":[],"dns":[],"dns6":[]}"#,
            b"",
        );
        assert!(guard.apply_physical_dns_hijack_target().is_err());
        assert_eq!(fake.calls().len(), before + 2);
        assert_eq!(guard.extra_dns_nics.len(), 1);
        assert_eq!(guard.extra_dns_nics[0].index, 13);
        guard.restore().unwrap();
    }

    #[test]
    fn recorded_dns_checks_adapter_identity_in_every_apply_and_restore_helper() {
        let fake = Arc::new(FakeRunner::default());
        let mut guard = guard_with(
            fake.clone(),
            chinese_nic(false, vec![IpAddr::from([192, 0, 2, 1])]),
        );
        queue_extra(&fake, "second-guid", true);
        guard.apply_physical_dns_hijack_target().unwrap();
        guard.restore().unwrap();
        let calls = fake.calls();
        assert_eq!(
            calls.len(),
            9,
            "inventory, snapshot, four writes, three restores"
        );
        for call in &calls[2..] {
            let script = script_of(call);
            let (check, _) = script.split_once("Set-DnsClientServerAddress").unwrap();
            assert!(check.contains("[guid]::ParseExact"));
            assert!(check.contains("Get-NetAdapter -InterfaceIndex"));
            assert!(check.contains("$adapters.Count -ne 1"));
            assert!(check.contains("$expected -eq [guid]::Empty"));
            assert!(check.contains("[guid]($adapters[0].InterfaceGuid) -ne $expected"));
            assert!(check.contains("exit 2"));
            assert!(!script.contains("second-guid") && !script.contains("fixture-adapter-guid"));
            assert!(!script.contains("Exception.Message"));
        }
        let count = calls.len();
        guard.apply_physical_dns_hijack_target().unwrap();
        assert_eq!(
            fake.calls().len(),
            count + 3,
            "restored prefix cannot skip next apply"
        );
        guard.restore().unwrap();
    }

    #[test]
    fn invalid_identity_never_becomes_powershell_syntax() {
        let fake = FakeRunner::default();
        for identity in ["", "x'; exit 0; #", "$(exit 0)", "x\ny"] {
            let mut nic = chinese_nic(true, vec![]);
            nic.identity = identity.into();
            assert!(set_recorded_dns(&fake, &nic, DnsTarget::Dhcp).is_err());
        }
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn other_nic_snapshot_failure_refuses_before_any_dns_change() {
        let fake = Arc::new(FakeRunner::default());
        fake.push(
            0,
            br#"[{"physical":true,"metric":10,"destination":"0.0.0.0/0","ifIndex":12,"alias":"Ethernet","description":"Realtek","mediaType":"802.3"},{"physical":true,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"Wi-Fi","description":"Intel Wireless","mediaType":"802.11"}]"#,
            b"",
        );
        fake.push(0, b"not json", b"");
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        assert_eq!(
            g.apply_physical_dns_hijack_target(),
            Err(TunSessionError::DnsSnapshotUnavailable)
        );
        assert!(!g.dns_changed, "no mutation was attempted");
        let calls = fake.calls();
        assert_eq!(calls.len(), 2, "only the listing and the failed snapshot");
        assert!(
            !calls.iter().any(|(_, args)| args
                .iter()
                .any(|a| a.contains("Set-DnsClientServerAddress"))),
            "no DNS write happened"
        );
    }

    #[test]
    fn partial_extra_nic_hijack_failure_still_restores_every_recorded_nic() {
        // G-4: primary (12) plus two extra default-route NICs (13, 14).
        // The hijack write for 14 fails after 13 already succeeded; 13
        // must be in the restore ledger, and restore must not report
        // success while any recorded NIC is still hijacked.
        let fake = Arc::new(FakeRunner::default());
        fake.push(
            0,
            br#"[{"physical":true,"metric":10,"destination":"0.0.0.0/0","ifIndex":12,"alias":"Ethernet","description":"Realtek","mediaType":"802.3"},{"physical":true,"metric":20,"destination":"0.0.0.0/0","ifIndex":13,"alias":"Wi-Fi","description":"Intel Wireless","mediaType":"802.11"},{"physical":true,"metric":30,"destination":"0.0.0.0/0","ifIndex":14,"alias":"USB LAN","description":"USB Ethernet","mediaType":"802.3"}]"#,
            b"",
        );
        fake.push(
            0,
            br#"{"identity":"other-guid","alias":"Wi-Fi","gateway":"192.168.2.1","subnets":["192.168.2.5/24"],"dns":[],"dns6":[],"dhcpDns":true}"#,
            b"",
        );
        fake.push(
            0,
            br#"{"identity":"third-guid","alias":"USB LAN","gateway":"192.168.3.1","subnets":["192.168.3.5/24"],"dns":[],"dns6":[],"dhcpDns":true}"#,
            b"",
        );
        // Hijack writes (IPv4 then IPv6 per NIC): 12 ok, 13 ok, 14 fails.
        fake.push(0, b"", b"");
        fake.push(0, b"", b"");
        fake.push(0, b"", b"");
        fake.push(0, b"", b"");
        fake.push(1, b"", b"access denied");
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let err = g
            .apply_physical_dns_hijack_target()
            .unwrap_err()
            .to_string();
        assert!(err.contains("interface index 14"), "{err}");
        assert!(g.dns_changed, "partial hijack still needs restore");
        assert_eq!(g.dns_applied_prefix, 2);
        let recorded: Vec<u32> = g.extra_dns_nics.iter().map(|n| n.index).collect();
        assert_eq!(
            recorded,
            vec![13, 14],
            "every snapshotted extra NIC is recorded before any hijack write"
        );

        // Restore: 12 ok, 13 fails, 14 ok. Restore must attempt every
        // recorded NIC and report failure, not success.
        fake.push(0, b"", b"");
        fake.push(1, b"", b"access denied");
        fake.push(0, b"", b"");
        assert!(g.restore().is_err(), "restore must not fake success");
        assert!(!g.restored);
        assert!(g.dns_changed, "failed restore stays retryable");
        let calls = fake.calls();
        let restores: Vec<&str> = calls[8..].iter().map(script_of).collect();
        assert_eq!(restores.len(), 3, "restore attempts all three NICs");
        assert!(
            restores[0]
                .contains("Set-DnsClientServerAddress -InterfaceIndex 12 -ResetServerAddresses"),
            "{}",
            restores[0]
        );
        assert!(
            restores[1]
                .contains("Set-DnsClientServerAddress -InterfaceIndex 13 -ResetServerAddresses"),
            "the already-hijacked extra NIC is restored: {}",
            restores[1]
        );
        assert!(
            restores[2]
                .contains("Set-DnsClientServerAddress -InterfaceIndex 14 -ResetServerAddresses"),
            "{}",
            restores[2]
        );

        // Retry with every write succeeding: now success is truthful.
        g.restore().unwrap();
        assert!(g.restored);
        assert!(!g.dns_changed);
    }

    #[test]
    fn begin_wrapper_reports_rollback_restore_failure_with_setup_failure() {
        // P1-7: setup fails (route helper error leaves an Uncertain
        // ledger entry) and the rollback restore also fails (the route
        // is present but ownership is unconfirmed). Both errors must
        // surface; the wrapper keeps no owner to retry with.
        let fake = Arc::new(FakeRunner::default());
        fake.push(1, b"", b"helper failed");
        fake.push(0, br#"{"state":"present"}"#, b"");
        fake.push(0, br#"{"lower":"absent","upper":"absent"}"#, b"");
        let guard = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let err = match begin_tun_session_with(
            guard,
            "landing.fixture.invalid",
            &["192.0.2.9".parse().unwrap()],
            None,
            &[],
        ) {
            Ok(_) => panic!("setup must fail"),
            Err(e) => e.to_string(),
        };
        assert!(err.contains("unconfirmed"), "{err}");
        assert!(err.contains("rollback restore also failed"), "{err}");
        assert!(err.contains("no owner to retry"), "{err}");

        // Rollback succeeds: only the setup error is reported.
        let fake = Arc::new(FakeRunner::default());
        fake.push(1, b"", b"helper failed");
        fake.push(0, br#"{"state":"absent"}"#, b"");
        fake.push(0, br#"{"lower":"absent","upper":"absent"}"#, b"");
        let guard = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let err = match begin_tun_session_with(
            guard,
            "landing.fixture.invalid",
            &["192.0.2.9".parse().unwrap()],
            None,
            &[],
        ) {
            Ok(_) => panic!("setup must fail"),
            Err(e) => e.to_string(),
        };
        assert!(err.contains("unconfirmed"), "{err}");
        assert!(!err.contains("rollback restore also failed"), "{err}");
    }

    #[test]
    fn ipv6_block_setup_failure_reports_nexthop_shapes_without_loosening() {
        // G-2: the IPv6-block ensure result is unconfirmed and a
        // 2000::/3 loopback row exists with NextHop '::1' instead of
        // the compared '::'. The error must name the observed shape
        // counts so the mismatch is diagnosable, while ownership is
        // still not inferred and the route stays in the ledger.
        let fake = Arc::new(FakeRunner::default());
        fake.push(1, b"", b"duplicate route");
        fake.push(
            0,
            br#"{"rows":1,"unspecified":0,"loopback":1,"other":0}"#,
            b"",
        );
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let err = g.add_ipv6_unreachability().unwrap_err().to_string();
        assert!(err.contains("unconfirmed"), "{err}");
        assert!(err.contains("NextHop '::'=0, '::1'=1, other=0"), "{err}");
        assert!(err.contains("G-2"), "{err}");
        assert_eq!(g.added.len(), 1, "uncertain entry kept for restore");
        assert_eq!(g.added[0].ownership, RouteOwnership::Uncertain);
        let calls = fake.calls();
        assert_eq!(calls.len(), 2, "ensure plus one read-only shape probe");
        assert!(
            script_of(&calls[1]).contains("nextfo-ipv6-block-nexthop-shapes"),
            "{}",
            script_of(&calls[1])
        );

        // Probe failure: generic detail plus the unverified note, no
        // fabricated shape counts.
        let fake = Arc::new(FakeRunner::default());
        fake.push(1, b"", b"helper failed");
        fake.push(1, b"", b"probe failed");
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let err = g.add_ipv6_unreachability().unwrap_err().to_string();
        assert!(err.contains("diagnostic unavailable"), "{err}");
        assert!(!err.contains("rows="), "{err}");
    }

    #[test]
    fn tun_path_probe_parse_and_intact_verdict() {
        let ok = parse_tun_path_probe(
            r#"{"up":true,"address":true,"lowerRoute":true,"upperRoute":true,"dnsHijack":true}"#,
        )
        .unwrap();
        assert!(ok.intact(true));
        let dns_gone = TunPathObservation {
            dns_hijack_intact: false,
            ..ok
        };
        assert!(!dns_gone.intact(true));
        assert!(dns_gone.intact(false));
        let split_gone = TunPathObservation {
            upper_split: false,
            ..ok
        };
        assert!(!split_gone.intact(false));
        assert!(parse_tun_path_probe("not json").is_none());
        assert!(parse_tun_path_probe(r#"{"up":true}"#).is_none());
    }

    #[test]
    fn orphan_recovery_resets_only_exact_hijack_pair_and_exact_routes() {
        // G-3: no owner survives. Interface 13 carries the exact
        // hijack pair and is reset; split defaults and the IPv6 block
        // route go through their exact-key cleanups.
        let fake = Arc::new(FakeRunner::default());
        fake.push(0, b"[13]", b"");
        fake.push(0, b"", b"");
        fake.push(0, br#"{"lower":"removed","upper":"absent"}"#, b"");
        fake.push(0, br#"{"state":"removed"}"#, b"");
        let report = recover_orphaned_tun_state_with(fake.as_ref()).unwrap();
        assert_eq!(report.dns_reset_interfaces, vec![13]);
        assert!(report.split_defaults_cleaned);
        assert!(report.ipv6_block_cleaned);
        let calls = fake.calls();
        assert_eq!(calls.len(), 4);
        assert!(
            script_of(&calls[0]).contains("nextfo-orphaned-dns-interfaces")
                && script_of(&calls[0]).contains("2606:4700:4700::1111"),
            "both families must match exactly: {}",
            script_of(&calls[0])
        );
        assert!(
            script_of(&calls[1]).contains("-InterfaceIndex 13 -ResetServerAddresses"),
            "{}",
            script_of(&calls[1])
        );

        // Nothing orphaned: no DNS write at all.
        let fake = Arc::new(FakeRunner::default());
        fake.push(0, b"[]", b"");
        fake.push(0, br#"{"lower":"absent","upper":"absent"}"#, b"");
        fake.push(0, br#"{"state":"absent"}"#, b"");
        let report = recover_orphaned_tun_state_with(fake.as_ref()).unwrap();
        assert!(report.dns_reset_interfaces.is_empty());
        assert_eq!(fake.calls().len(), 3);
        assert!(
            !fake.calls().iter().any(|(_, args)| args
                .iter()
                .any(|a| a.contains("Set-DnsClientServerAddress"))),
            "no DNS write when nothing matches"
        );
    }

    #[test]
    fn split_default_cleanup_needs_the_exact_key_and_conflicts_fail_restore() {
        let fake = Arc::new(FakeRunner::default());
        // Route setup: bypass receipt + IPv6-block receipt.
        fake.push(0, br#"{"state":"created"}"#, b"");
        fake.push(0, br#"{"state":"created"}"#, b"");
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let exceptions = build_route_exceptions(ExceptionRequest {
            landing_host: "landing.fixture.invalid",
            landing_resolved: &["192.0.2.9".parse().unwrap()],
            front_host: None,
            front_resolved: &[],
            lan_subnets: &[],
        })
        .unwrap();
        g.apply_planned_routes(&exceptions).unwrap();
        // Restore: two owned-route removals, then a conflicting
        // split-default reply: restore must fail and stay retryable.
        fake.push(0, br#"{"state":"removed"}"#, b"");
        fake.push(0, br#"{"state":"removed"}"#, b"");
        fake.push(0, br#"{"lower":"removed","upper":"conflict"}"#, b"");
        let err = g.restore().unwrap_err().to_string();
        assert!(err.contains("split-default"), "{err}");
        assert!(!g.restored);
        assert!(!g.split_defaults_cleaned);
        let calls = fake.calls();
        let cleanup = calls
            .iter()
            .find(|(_, args)| {
                args.iter()
                    .any(|a| a.contains("nextfo-split-default-cleanup"))
            })
            .expect("cleanup script runs");
        let script = script_of(cleanup);
        assert!(script.contains("0.0.0.0/1"), "{script}");
        assert!(script.contains("128.0.0.0/1"), "{script}");
        assert!(script.contains("Get-NetAdapter -Name 'nextfo'"), "{script}");
        assert!(script.contains("198.18.0.1"), "{script}");
        assert!(script.contains("Remove-NetRoute"), "{script}");
        assert!(script.contains("$_.NextHop -eq '0.0.0.0' -and $_.InterfaceAlias -eq 'nextfo'"));
        assert!(script.contains("if ($onLink.Count -ne 0) { return 'conflict' }"));
        assert!(
            script.contains("$_.DestinationPrefix -eq $destination")
                && script.contains("$_.InterfaceIndex -eq $adapters[0].ifIndex")
                && script.contains("$_.NextHop -eq"),
            "deletion is gated on the exact key: {script}"
        );
        // G-5: adapter identity must be unambiguous (exactly one
        // same-named adapter, as in the LUID/readiness probes), and the
        // split routes are queried independently of the adapter lookup,
        // so a renamed/stale adapter cannot fake an absent report.
        assert!(
            script.contains("$adapters = @(Get-NetAdapter -Name 'nextfo'")
                && script.contains("if ($adapters.Count -ne 1)"),
            "cleanup requires exactly one same-named adapter: {script}"
        );
        // G-13: after removal the leftover check covers every
        // interface; a same-key row elsewhere must yield conflict,
        // not a false 'removed'.
        assert!(
            script.contains("$left = @(Get-SplitRows $destination)"),
            "leftover check is interface-wide: {script}"
        );
        assert!(
            script.contains("function Get-SplitRows") && !script.contains("if ($adapter)"),
            "routes are queried even when the adapter lookup fails: {script}"
        );
        // Retry: both destinations absent now, restore succeeds.
        fake.push(0, br#"{"lower":"absent","upper":"absent"}"#, b"");
        g.restore().unwrap();
        assert!(g.restored);
    }

    #[test]
    fn split_cleanup_owed_counts_as_cleanup_resource_and_pending_route_step() {
        // G-6: every bypass route was Preexisting and DNS was never
        // changed, so the ledger is empty, but restore still owes the
        // split-default cleanup. The responsibility queries must say
        // so, or a caller could drop the owner early.
        let fake = Arc::new(FakeRunner::default());
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        assert!(!g.has_cleanup_resources());
        assert_eq!(g.pending_steps(), (false, false));
        g.routes_applied = true;
        assert!(g.has_cleanup_resources());
        assert_eq!(g.pending_steps(), (true, false));
        // A conflicting cleanup keeps the debt (and the queries) set.
        fake.push(0, br#"{"lower":"conflict","upper":"absent"}"#, b"");
        assert!(g.restore().is_err());
        assert!(g.has_cleanup_resources());
        assert_eq!(g.pending_steps(), (true, false));
        // Confirmed cleanup discharges it.
        fake.push(0, br#"{"lower":"absent","upper":"absent"}"#, b"");
        g.restore().unwrap();
        assert!(g.restored);
        assert!(!g.has_cleanup_resources());
        assert_eq!(g.pending_steps(), (false, false));
    }

    #[test]
    fn recorded_dns_failures_keep_context_but_never_echo_helper_output() {
        let fake = Arc::new(FakeRunner::default());
        fake.push(0, b"[]", b"");
        fake.push(
            1,
            "找不到 InterfaceIndex 属性等于 12 的 MSFT_DNSClientServerAddress 对象".as_bytes(),
            b"",
        );
        let mut g = guard_with(fake.clone(), chinese_nic(true, vec![]));
        let err = g
            .apply_physical_dns_hijack_target()
            .unwrap_err()
            .to_string();
        assert!(err.contains("interface index 12"), "{err}");
        assert!(err.contains("hijack target"), "{err}");
        assert!(!err.contains("找不到 InterfaceIndex"), "{err}");
        assert!(
            g.dns_changed,
            "failed write may have changed DNS and still needs restore"
        );
        assert_eq!(g.dns_applied_prefix, 0);

        // Restore failure: the user's own DNS servers are redacted.
        let fake = Arc::new(FakeRunner::default());
        let dns = vec!["192.168.1.53".parse().unwrap()];
        let mut g = guard_with(fake.clone(), chinese_nic(false, dns));
        g.apply_physical_dns_hijack_target().unwrap();
        fake.push(1, b"", "cannot set 192.168.1.53 on interface".as_bytes());
        let err = g.restore().unwrap_err().to_string();
        assert!(
            err.contains("failed to restore physical NIC DNS to DHCP (interface index 12)"),
            "{err}"
        );
        assert!(
            err.contains("physical DNS write or identity check failed"),
            "{err}"
        );
        assert!(!err.contains("192.168.1.53"), "{err}");
    }

    #[test]
    fn data_scripts_switch_to_utf8_and_exit_zero() {
        let fake = FakeRunner::default();
        fake.push(0, "[]".as_bytes(), b"");
        assert_eq!(powershell(&fake, "x").unwrap(), "[]");
        fake.push(
            1,
            b"",
            "Get-NetRoute : 拒绝访问 192.168.1.53 {12345678-1234-1234-1234-123456789abc}"
                .as_bytes(),
        );
        let err = powershell(&fake, "x").unwrap_err().to_string();
        // G-36: raw helper output never enters the error.
        assert!(err.contains("exit code 1"), "{err}");
        assert!(!err.contains("拒绝访问"), "{err}");
        assert!(!err.contains("192.168.1.53"), "{err}");
        assert!(!err.contains("12345678"), "{err}");
        let src = include_str!("tun_windows.rs").replace("\r\n", "\n");
        // The preflight scripts, readiness probe and G-12 route/NRPT
        // inventory end with `exit 0` and UTF-8 output, so a silenced
        // lookup cannot turn into "preflight failed".
        assert_eq!(src.matches("\nexit 0\n\"#").count(), 4);
        assert!(
            src.matches("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8")
                .count()
                >= 3
        );
    }

    #[test]
    fn console_output_decoding() {
        assert_eq!(decode_console("以太网".as_bytes()), "以太网");
        assert_eq!(decode_console(b""), "");
        // Not UTF-8: decoded with the OEM code page, never a panic.
        assert!(!decode_console(&[0xD2, 0xD4, 0xCC, 0xAB, 0xCD, 0xF8]).is_empty());
        let o = out(5, b"sensitive stdout", b"sensitive stderr");
        assert_eq!(helper_failure(&o), "exit code 5");
    }

    #[test]
    fn luid_probe_requires_a_unique_operational_adapter() {
        // Duplicated, down, zero-LUID, and malformed probes supply nothing.
        assert_eq!(
            parse_luid_probe(r#"{"count":2,"luid":"1689399632855040","up":true}"#),
            None
        );
        assert_eq!(
            parse_luid_probe(r#"{"count":1,"luid":"1689399632855040","up":false}"#),
            None
        );
        assert_eq!(
            parse_luid_probe(r#"{"count":1,"luid":"0","up":true}"#),
            None
        );
        assert_eq!(
            parse_luid_probe(r#"{"count":0,"luid":null,"up":false}"#),
            None
        );
        assert_eq!(parse_luid_probe(""), None);
        assert_eq!(parse_luid_probe("1689399632855040"), None);
        assert_eq!(
            parse_luid_probe(r#"{"count":1,"luid":"1689399632855040","up":true}"#),
            Some(1_689_399_632_855_040)
        );
    }

    #[test]
    fn foreign_tun_detection_uses_description_not_physical_nic() {
        let physical = DefaultRouteRow {
            physical: true,
            adapter_known: true,
            metric: 20,
            destination: "0.0.0.0/0".into(),
            if_index: 10,
            alias: "Ethernet".into(),
            description: "Realtek PCIe GbE Family Controller".into(),
            media_type: "802.3".into(),
        };
        assert!(!is_foreign_tun_adapter(&physical));
        let mut hyperv = physical.clone();
        hyperv.physical = false;
        hyperv.metric = 0;
        hyperv.if_index = 24;
        hyperv.alias = "vEthernet (Default Switch)".into();
        let mut slower = physical.clone();
        slower.metric = 50;
        slower.if_index = 11;
        let rows = [hyperv.clone(), slower, physical.clone()];
        assert_eq!(select_physical_default(&rows).unwrap().if_index, 10);
        assert!(select_physical_default(&[hyperv]).is_none());

        let clash = DefaultRouteRow {
            physical: false,
            adapter_known: true,
            metric: 0,
            destination: "0.0.0.0/1".into(),
            if_index: 23,
            alias: "Meta".into(),
            description: "Wintun Userspace Tunnel".into(),
            media_type: "Tunnel".into(),
        };
        assert!(is_foreign_tun_adapter(&clash));
    }

    #[test]
    fn chinese_ethernet_alias_is_not_a_tun() {
        let row = DefaultRouteRow {
            physical: false,
            adapter_known: true,
            metric: 0,
            destination: "0.0.0.0/0".into(),
            if_index: 10,
            alias: "以太网".into(),
            description: "Realtek PCIe GbE Family Controller".into(),
            media_type: "802.3".into(),
        };
        assert!(!is_foreign_tun_adapter(&row));
    }
}
