//! Windows TUN preflight, route/DNS snapshot, exceptions, and restore.
//!
//! clash-rs v0.10.12 does not restore routes or DNS on Windows
//! (`maybe_routes_clean_up` is a no-op) and does not add landing/front
//! bypass routes. This module does that work and always attempts restore
//! on [`WindowsTunGuard::restore`] and on drop.
//!
//! Addresses are not written to logs. Failures name the *kind* of route
//! (landing / front / LAN / IPv6 block) rather than the destination.

#![cfg(windows)]

use std::net::IpAddr;
use std::process::{Command, Stdio};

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
            TunSessionError::Command(why) => write!(f, "{why}"),
            TunSessionError::Exceptions(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for TunSessionError {}

/// Snapshot of the physical NIC used to restore state.
#[derive(Debug, Clone)]
pub struct PhysicalNic {
    /// Interface index.
    pub index: u32,
    /// Interface alias (for netsh).
    pub alias: String,
    /// IPv4 gateway used for host bypass routes.
    pub gateway_v4: Option<IpAddr>,
    /// IPv4/IPv6 subnets currently assigned to the NIC.
    pub subnets: Vec<(IpAddr, u8)>,
    /// IPv4 DNS servers, or empty when the NIC uses DHCP DNS.
    pub dns_v4: Vec<IpAddr>,
    /// True when IPv4 DNS was DHCP-assigned.
    pub dns_v4_dhcp: bool,
}

/// Live default-route row used for preflight.
#[derive(Debug, Clone)]
pub struct DefaultRouteRow {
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
    nic: PhysicalNic,
    added: Vec<AddedRoute>,
    dns_changed: bool,
    ipv6_block_added: bool,
    restored: bool,
}

#[derive(Debug, Clone)]
struct AddedRoute {
    cidr: String,
    kind: ExceptionKind,
}

/// Returns true when the current process token is elevated.
pub fn is_administrator() -> bool {
    let status = Command::new("net")
        .arg("session")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    matches!(status, Ok(s) if s.success())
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
    let default = rows
        .iter()
        .find(|r| r.destination == "0.0.0.0/0")
        .ok_or_else(|| {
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
    use std::net::ToSocketAddrs;
    let tagged = if host.contains(':') && !host.starts_with('[') {
        // Bare IPv6 literal: ToSocketAddrs wants a socket address.
        format!("[{host}]:0")
    } else {
        format!("{host}:0")
    };
    match tagged.to_socket_addrs() {
        Ok(iter) => {
            let mut addrs: Vec<IpAddr> = iter.map(|s| s.ip()).collect();
            addrs.sort();
            addrs.dedup();
            if addrs.is_empty() {
                Err(TunSessionError::Command(
                    "system DNS returned no addresses for a host that must be resolved before TUN is up"
                        .into(),
                ))
            } else {
                Ok(addrs)
            }
        }
        Err(e) => Err(TunSessionError::Command(format!(
            "failed to resolve a host before TUN was up: {e}"
        ))),
    }
}

/// After clash-rs reported the TUN ready: the LUID of the Nextfo TUN
/// adapter (`name`, see `clashrs_config::TUN_ADAPTER_NAME`), polled for up
/// to `timeout`. Used for the WFP guard's TUN permit. Read-only.
pub fn tun_adapter_luid(name: &str, timeout: std::time::Duration) -> Result<u64, TunSessionError> {
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(TunSessionError::Command("invalid TUN adapter name".into()));
    }
    let script = format!(
        "$a = Get-NetAdapter -Name '{name}' -IncludeHidden -ErrorAction SilentlyContinue | Select-Object -First 1\n\
         if ($a) {{ [string]$a.NetLuid }}"
    );
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let text = powershell(&script)?;
        if let Some(luid) = parse_luid(&text) {
            return Ok(luid);
        }
        if std::time::Instant::now() >= deadline {
            return Err(TunSessionError::Command(
                "the Nextfo TUN adapter did not appear; cannot add the WFP TUN permit".into(),
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
}

fn parse_luid(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok().filter(|v| *v != 0)
}

/// Snapshots DNS, adds landing/front/LAN bypass routes and IPv6 unreachability.
pub fn begin_tun_session(
    nic: PhysicalNic,
    landing_host: &str,
    landing_resolved: &[IpAddr],
    front_host: Option<&str>,
    front_resolved: &[IpAddr],
) -> Result<WindowsTunGuard, TunSessionError> {
    let exceptions = build_route_exceptions(ExceptionRequest {
        landing_host,
        landing_resolved,
        front_host,
        front_resolved,
        lan_subnets: &nic.subnets,
    })
    .map_err(|e| TunSessionError::Exceptions(e.to_string()))?;

    let mut guard = WindowsTunGuard {
        nic,
        added: Vec::new(),
        dns_changed: false,
        ipv6_block_added: false,
        restored: false,
    };

    if let Err(e) = guard.add_exceptions(&exceptions) {
        let _ = guard.restore();
        return Err(e);
    }
    if let Err(e) = guard.add_ipv6_unreachability() {
        let _ = guard.restore();
        return Err(e);
    }
    Ok(guard)
}

impl WindowsTunGuard {
    /// Physical NIC discovered at preflight.
    pub fn nic(&self) -> &PhysicalNic {
        &self.nic
    }

    /// After TUN is up: point the physical NIC DNS at 1.1.1.1 so queries
    /// follow the split default into TUN and are hijacked. Restored on stop.
    pub fn apply_physical_dns_hijack_target(&mut self) -> Result<(), TunSessionError> {
        if self.dns_changed {
            return Ok(());
        }
        let status = netsh(&[
            "interface",
            "ip",
            "set",
            "dnsservers",
            &format!("name={}", self.nic.alias),
            "static",
            "1.1.1.1",
            "validate=no",
        ])?;
        if !status {
            return Err(TunSessionError::Command(
                "failed to set physical NIC DNS to the hijack target".into(),
            ));
        }
        self.dns_changed = true;
        Ok(())
    }

    /// Restores routes and DNS. Idempotent. Always attempts every step.
    pub fn restore(&mut self) -> Result<(), TunSessionError> {
        if self.restored {
            return Ok(());
        }
        self.restored = true;
        let mut errors = Vec::new();

        if self.dns_changed {
            if let Err(e) = self.restore_dns() {
                errors.push(e.to_string());
            }
        }
        if self.ipv6_block_added {
            if let Err(e) = delete_route("2000::/3") {
                errors.push(format!("failed to remove IPv6 unreachability route: {e}"));
            }
        }
        for added in self.added.drain(..) {
            if let Err(e) = delete_route(&added.cidr) {
                errors.push(format!(
                    "failed to remove {:?} bypass route: {e}",
                    added.kind
                ));
            }
        }
        // clash-rs route-all leftovers, in case the adapter is already gone
        // but the split default stayed behind.
        for leftover in ["0.0.0.0/1", "128.0.0.0/1"] {
            let _ = delete_route(leftover);
        }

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
            IpAddr::V4(v) => v.to_string(),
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
            let cidr = item.cidr_string();
            add_host_route(&cidr, &gw, self.nic.index)?;
            self.added.push(AddedRoute {
                cidr,
                kind: item.kind,
            });
        }
        Ok(())
    }

    fn add_ipv6_unreachability(&mut self) -> Result<(), TunSessionError> {
        // Global unicast IPv6 (2000::/3) via loopback, so public IPv6 is
        // unreachable without taking over the TUN. Link-local / ULA remain.
        let ok = netsh(&[
            "interface",
            "ipv6",
            "add",
            "route",
            "2000::/3",
            "interface=1",
            "metric=1",
            "store=active",
        ])?;
        if !ok {
            // Treat "object already exists" as success and still undo on stop
            // only if we created it. Check by looking at output in a fallback.
            let existed = route_exists("2000::/3")?;
            if !existed {
                return Err(TunSessionError::Command(
                    "failed to install IPv6 unreachability route (2000::/3)".into(),
                ));
            }
            // Pre-existing: do not delete on restore.
            return Ok(());
        }
        self.ipv6_block_added = true;
        Ok(())
    }

    fn restore_dns(&self) -> Result<(), TunSessionError> {
        if self.nic.dns_v4_dhcp || self.nic.dns_v4.is_empty() {
            let ok = netsh(&[
                "interface",
                "ip",
                "set",
                "dnsservers",
                &format!("name={}", self.nic.alias),
                "dhcp",
            ])?;
            if !ok {
                return Err(TunSessionError::Command(
                    "failed to restore physical NIC DNS to DHCP".into(),
                ));
            }
            return Ok(());
        }
        let first = self.nic.dns_v4[0].to_string();
        let ok = netsh(&[
            "interface",
            "ip",
            "set",
            "dnsservers",
            &format!("name={}", self.nic.alias),
            "static",
            &first,
            "validate=no",
        ])?;
        if !ok {
            return Err(TunSessionError::Command(
                "failed to restore physical NIC DNS".into(),
            ));
        }
        for extra in self.nic.dns_v4.iter().skip(1) {
            let addr = extra.to_string();
            let _ = netsh(&[
                "interface",
                "ip",
                "add",
                "dnsservers",
                &format!("name={}", self.nic.alias),
                &format!("address={addr}"),
                "validate=no",
            ]);
        }
        Ok(())
    }
}

impl Drop for WindowsTunGuard {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn list_default_routes() -> Result<Vec<DefaultRouteRow>, TunSessionError> {
    let script = r#"
$ErrorActionPreference = 'Stop'
$rows = Get-NetRoute -AddressFamily IPv4 -ErrorAction SilentlyContinue |
  Where-Object { $_.DestinationPrefix -in @('0.0.0.0/0','0.0.0.0/1','128.0.0.0/1') }
$out = foreach ($r in $rows) {
  $a = Get-NetAdapter -InterfaceIndex $r.InterfaceIndex -ErrorAction SilentlyContinue
  [pscustomobject]@{
    destination = $r.DestinationPrefix
    ifIndex = $r.InterfaceIndex
    alias = $r.InterfaceAlias
    description = $(if ($a) { $a.InterfaceDescription } else { '' })
    mediaType = $(if ($a) { [string]$a.MediaType } else { '' })
  }
}
ConvertTo-Json -Compress -InputObject @($out)
"#;
    let text = powershell(script)?;
    parse_default_route_json(&text)
}

fn parse_default_route_json(text: &str) -> Result<Vec<DefaultRouteRow>, TunSessionError> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }
    // Avoid a serde_json hard dependency shape issue: tiny manual parse of
    // the objects we emit (destination, ifIndex, alias, description, mediaType).
    // Use serde_json if available via a lightweight split.
    parse_rows_serde(trimmed)
}

fn parse_rows_serde(trimmed: &str) -> Result<Vec<DefaultRouteRow>, TunSessionError> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Row {
        destination: String,
        if_index: u32,
        alias: String,
        description: String,
        media_type: Option<String>,
    }
    let rows: Vec<Row> = serde_json::from_str(trimmed).map_err(|e| {
        TunSessionError::Command(format!("failed to parse default-route listing: {e}"))
    })?;
    Ok(rows
        .into_iter()
        .map(|r| DefaultRouteRow {
            destination: r.destination,
            if_index: r.if_index,
            alias: r.alias,
            description: r.description,
            media_type: r.media_type.unwrap_or_default(),
        })
        .collect())
}

fn read_physical_nic(index: u32, alias: &str) -> Result<PhysicalNic, TunSessionError> {
    let script = format!(
        r#"
$ErrorActionPreference = 'Stop'
$idx = {index}
$alias = @'
{alias}
'@
$addrs = Get-NetIPAddress -InterfaceIndex $idx -ErrorAction SilentlyContinue |
  Where-Object {{ $_.AddressFamily -in @('IPv4','IPv6') -and $_.PrefixOrigin -ne 'WellKnown' }} |
  ForEach-Object {{ '{{0}}/{{1}}' -f $_.IPAddress, $_.PrefixLength }}
$cfg = Get-NetIPConfiguration -InterfaceIndex $idx -ErrorAction SilentlyContinue
$gw = $null
if ($cfg -and $cfg.IPv4DefaultGateway) {{
  $gw = $cfg.IPv4DefaultGateway.NextHop
}}
$dns = Get-DnsClientServerAddress -InterfaceIndex $idx -AddressFamily IPv4 -ErrorAction SilentlyContinue
$dnsAddrs = @()
$dhcp = $true
if ($dns) {{
  $dnsAddrs = @($dns.ServerAddresses)
  try {{
    $if = Get-NetIPInterface -InterfaceIndex $idx -AddressFamily IPv4
    $dhcp = ($if.Dhcp -eq 'Enabled')
  }} catch {{}}
}}
[pscustomobject]@{{
  gateway = $gw
  subnets = @($addrs)
  dns = @($dnsAddrs)
  dhcpDns = $dhcp
}} | ConvertTo-Json -Compress
"#
    );
    let text = powershell(&script)?;
    parse_nic_json(index, alias, text.trim())
}

fn parse_nic_json(index: u32, alias: &str, trimmed: &str) -> Result<PhysicalNic, TunSessionError> {
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Nic {
        gateway: Option<String>,
        subnets: Vec<String>,
        dns: Vec<String>,
        dhcp_dns: Option<bool>,
    }
    let nic: Nic = serde_json::from_str(trimmed).map_err(|e| {
        TunSessionError::Command(format!("failed to parse physical NIC snapshot: {e}"))
    })?;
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
    let mut dns_v4 = Vec::new();
    for d in nic.dns {
        if let Ok(ip) = d.parse::<IpAddr>() {
            dns_v4.push(ip);
        }
    }
    // If DHCP is enabled we always restore via DHCP, even if servers were listed.
    let dns_v4_dhcp = nic.dhcp_dns.unwrap_or(true);
    Ok(PhysicalNic {
        index,
        alias: alias.to_string(),
        gateway_v4,
        subnets,
        dns_v4,
        dns_v4_dhcp,
    })
}

fn add_host_route(cidr: &str, gateway: &str, if_index: u32) -> Result<(), TunSessionError> {
    // `route add a.b.c.d mask 255.255.255.255 gateway metric 1 if <idx>`
    let (ip, prefix) = cidr.split_once('/').ok_or_else(|| {
        TunSessionError::Command("internal error: exception was not a CIDR".into())
    })?;
    if prefix != "32" {
        return Err(TunSessionError::Command(
            "internal error: IPv4 bypass route must be a /32".into(),
        ));
    }
    let output = Command::new("route")
        .args([
            "add",
            ip,
            "mask",
            "255.255.255.255",
            gateway,
            "metric",
            "1",
            "if",
            &if_index.to_string(),
        ])
        .output()
        .map_err(|e| TunSessionError::Command(format!("failed to spawn route add: {e}")))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stdout}{stderr}").to_ascii_lowercase();
    // "The object already exists" — treat as present.
    if combined.contains("already exists") || combined.contains("对象已存在") {
        return Ok(());
    }
    Err(TunSessionError::Command(
        "failed to add a host bypass route via the physical NIC".into(),
    ))
}

fn delete_route(cidr: &str) -> Result<(), String> {
    let output = Command::new("route")
        .args(["delete", cidr])
        .output()
        .map_err(|e| format!("failed to spawn route delete: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    // Also try netsh for IPv6 prefixes.
    if cidr.contains(':') {
        let ok = netsh(&[
            "interface",
            "ipv6",
            "delete",
            "route",
            cidr,
            "interface=1",
            "store=active",
        ])
        .map_err(|e| e.to_string())?;
        if ok {
            return Ok(());
        }
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{stdout}{stderr}").to_ascii_lowercase();
    if combined.contains("not found")
        || combined.contains("element not found")
        || combined.contains("找不到")
        || combined.contains("the route deletion failed")
    {
        return Ok(());
    }
    Err("route delete failed".into())
}

fn route_exists(cidr: &str) -> Result<bool, TunSessionError> {
    let output = Command::new("route")
        .args(["print", cidr])
        .output()
        .map_err(|e| TunSessionError::Command(format!("failed to spawn route print: {e}")))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(text.contains(cidr) || text.contains(&cidr.replace('/', " ")))
}

fn powershell(script: &str) -> Result<String, TunSessionError> {
    let output = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .map_err(|e| TunSessionError::Command(format!("failed to spawn PowerShell: {e}")))?;
    if !output.status.success() {
        return Err(TunSessionError::Command(
            "a PowerShell preflight command failed".into(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

fn netsh(args: &[&str]) -> Result<bool, TunSessionError> {
    let output = Command::new("netsh")
        .args(args)
        .output()
        .map_err(|e| TunSessionError::Command(format!("failed to spawn netsh: {e}")))?;
    Ok(output.status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luid_parse_rejects_empty_and_zero() {
        assert_eq!(
            parse_luid(" 1689399632855040\r\n"),
            Some(1_689_399_632_855_040)
        );
        assert_eq!(parse_luid(""), None);
        assert_eq!(parse_luid("0"), None);
        assert_eq!(parse_luid("not-a-number"), None);
    }

    #[test]
    fn foreign_tun_detection_uses_description_not_physical_nic() {
        let physical = DefaultRouteRow {
            destination: "0.0.0.0/0".into(),
            if_index: 10,
            alias: "Ethernet".into(),
            description: "Realtek PCIe GbE Family Controller".into(),
            media_type: "802.3".into(),
        };
        assert!(!is_foreign_tun_adapter(&physical));

        let clash = DefaultRouteRow {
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
            destination: "0.0.0.0/0".into(),
            if_index: 10,
            alias: "以太网".into(),
            description: "Realtek PCIe GbE Family Controller".into(),
            media_type: "802.3".into(),
        };
        assert!(!is_foreign_tun_adapter(&row));
    }
}
