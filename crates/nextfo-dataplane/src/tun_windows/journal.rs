//! Versioned undo log. Only the service supplies a durable writer. Never
//! accept unsealed user input here or retain a command line in a checkpoint.
//!
//! Authentication (G-27): every checkpoint this module writes is
//! DPAPI-sealed here (user scope, domain entropy, SHA-256 frame)
//! before the writer sees it, and replay verifies the seal before
//! parsing. The service additionally seals the whole marker, so a
//! record is authenticated at both layers. Legacy plain-JSON records
//! written before this seal existed are still accepted on replay
//! (shape-validated as before) so an upgrade cannot strand a pending
//! recovery; that acceptance is the remaining Partial until a
//! release drops it.
use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Replace the previous record durably *before* returning success.
pub type RecoveryWriter = Arc<dyn Fn(&[u8]) -> std::io::Result<()> + Send + Sync>;
const MAX_BYTES: usize = 64 * 1024;
const MAX_SEALED: usize = MAX_BYTES + 16 * 1024;
const SEAL_MAGIC: &[u8] = b"NXJR1";
const SEAL_DOMAIN: &[u8] = b"NextfoGuard/tun-journal/v1";
const VERSION: u8 = 1;
// G-26: entry counts are bounded independently of the byte cap, so a
// record cannot turn replay into unbounded helper invocations.
const MAX_DNS_ENTRIES: usize = 8;
const MAX_ROUTE_ENTRIES: usize = 64;
const MAX_STATIC_DNS: usize = 8;

fn invalid() -> TunSessionError {
    TunSessionError::Command("invalid TUN recovery record".into())
}
fn pending() -> TunSessionError {
    TunSessionError::Command("TUN recovery could not be verified".into())
}

fn dpapi(input: &[u8], protect: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    if input.is_empty() || input.len() > MAX_SEALED {
        return None;
    }
    let blob = |bytes: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: both input slices stay live and immutable for this
    // synchronous call. No optional UI, description, or machine-wide
    // decryption scope: only the same user (the service account)
    // can unseal.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &blob(input),
                std::ptr::null(),
                &blob(SEAL_DOMAIN),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &blob(input),
                std::ptr::null_mut(),
                &blob(SEAL_DOMAIN),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return None;
    }
    // SAFETY: DPAPI allocated exactly cbData bytes on success; the
    // buffer belongs to this function until LocalFree on both paths.
    unsafe {
        let len = out.cbData as usize;
        let result = if (1..=MAX_SEALED).contains(&len) {
            let output = std::slice::from_raw_parts_mut(out.pbData, len);
            let bytes = output.to_vec();
            output.fill(0);
            Some(bytes)
        } else {
            None
        };
        LocalFree(out.pbData.cast());
        result
    }
}

/// Seals a serialized record for the writer (G-27).
fn seal_record(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() > MAX_BYTES {
        return None;
    }
    let mut frame = Sha256::digest(data).to_vec();
    frame.extend_from_slice(data);
    let sealed = dpapi(&frame, true);
    frame.fill(0);
    let mut out = SEAL_MAGIC.to_vec();
    out.extend_from_slice(&sealed?);
    Some(out)
}

/// Verifies and opens a sealed record. Legacy plain-JSON records
/// (pre-seal) pass through unchanged for migration; anything else
/// must carry a valid seal and digest.
pub(super) fn unseal_record(bytes: &[u8]) -> Result<Vec<u8>, TunSessionError> {
    let Some(sealed) = bytes.strip_prefix(SEAL_MAGIC) else {
        if bytes.len() > MAX_BYTES {
            return Err(invalid());
        }
        return Ok(bytes.to_vec());
    };
    if bytes.len() > MAX_SEALED {
        return Err(invalid());
    }
    let mut frame = dpapi(sealed, false).ok_or_else(invalid)?;
    if !(32..=MAX_BYTES + 32).contains(&frame.len())
        || frame[..32] != Sha256::digest(&frame[32..])[..]
    {
        frame.fill(0);
        return Err(invalid());
    }
    Ok(frame.split_off(32))
}

pub(super) struct Journal {
    writer: RecoveryWriter,
    retirement_pending: bool,
    dns: Vec<DnsUndo>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u8,
    primary: Device,
    routes: Vec<(RouteIdentity, RouteOwnership)>,
    dns: Vec<DnsUndo>,
    check_splits: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Device {
    index: u32,
    guid: String,
}

impl Device {
    fn of(nic: &PhysicalNic) -> Self {
        Self {
            index: nic.index,
            guid: Self::normalize(&nic.identity),
        }
    }
    fn normalize(id: &str) -> String {
        id.strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .unwrap_or(id)
            .to_ascii_lowercase()
    }
    fn valid(&self) -> bool {
        self.index != 0
            && self.guid.len() == 36
            && self.guid.bytes().any(|c| !matches!(c, b'0' | b'-'))
            && self.guid.bytes().enumerate().all(|(i, c)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    c == b'-'
                } else {
                    c.is_ascii_hexdigit() && !c.is_ascii_uppercase()
                }
            })
    }

    fn check(&self) -> String {
        // Only validated GUIDs and numeric interface indices reach this helper.
        format!(
            r#"$nic = @(Get-NetAdapter -InterfaceIndex {i} -IncludeHidden -ErrorAction Stop)
if ($nic.Count -ne 1 -or $nic[0].InterfaceIndex -ne {i} -or [guid]$nic[0].InterfaceGuid -ne [guid]'{guid}') {{ exit 2 }}"#,
            i = self.index,
            guid = self.guid
        )
    }
}

// DHCP records the assignment mode, not transient lease addresses.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Source {
    Automatic,
    Static(Vec<IpAddr>),
}

impl Source {
    fn from_nic(nic: &PhysicalNic, v6: bool) -> Self {
        let (auto, list) = if v6 {
            (nic.dns_v6_dhcp, &nic.dns_v6)
        } else {
            (nic.dns_v4_dhcp, &nic.dns_v4)
        };
        if auto {
            Self::Automatic
        } else {
            Self::Static(list.clone())
        }
    }
    fn valid(&self, v6: bool) -> bool {
        match self {
            Self::Automatic => true,
            Self::Static(ips) => {
                !ips.is_empty()
                    && ips.len() <= MAX_STATIC_DNS
                    && ips.iter().all(|ip| {
                        ip.is_ipv6() == v6
                            && !ip.is_unspecified()
                            && !ip.is_multicast()
                            && *ip != IpAddr::V4(std::net::Ipv4Addr::BROADCAST)
                    })
            }
        }
    }
    fn target(v6: bool) -> Self {
        Self::Static(vec![if v6 {
            IPV6_DNS_HIJACK_TARGET
        } else {
            crate::TunnelDnsPolicy::HijackedIpv4.physical_target()
        }])
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DnsUndo {
    device: Device,
    original: [Source; 2],
    attempted: [bool; 2],
}

impl DnsUndo {
    fn new(nic: &PhysicalNic) -> Self {
        Self {
            device: Device::of(nic),
            original: [Source::from_nic(nic, false), Source::from_nic(nic, true)],
            attempted: [false; 2],
        }
    }
    fn read(&self, runner: &dyn Runner) -> Result<PhysicalNic, TunSessionError> {
        // Alias changes do not change device identity. Always require both
        // interface index and the saved hardware GUID.
        let now = read_physical_nic_with(runner, self.device.index, None).map_err(|_| pending())?;
        if Device::of(&now).guid != self.device.guid {
            return Err(TunSessionError::AdapterChanged);
        }
        for i in 0..2 {
            let live = Source::from_nic(&now, i == 1);
            if live != self.original[i] && (!self.attempted[i] || live != Source::target(i == 1)) {
                return Err(pending());
            }
        }
        Ok(now)
    }

    fn set(
        &self,
        runner: &dyn Runner,
        now: &PhysicalNic,
        v6: bool,
        desired: &Source,
    ) -> Result<(), TunSessionError> {
        // Limit a reset to one family. A process loss after a dual-stack
        // reset could otherwise erase the other family's static original.
        let action = match desired {
            Source::Automatic => dns_action(&DnsTarget::Dhcp),
            Source::Static(ips) => dns_action(&DnsTarget::Static(ips)),
        };
        let (family, servers) = if v6 {
            ("IPv6", &now.dns_v6)
        } else {
            ("IPv4", &now.dns_v4)
        };
        let expected = servers
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let script = format!(
            r#"{PS_UTF8}$ErrorActionPreference = 'Stop'
{}
$rows = @(Get-DnsClientServerAddress -InterfaceIndex {} -AddressFamily {family} -ErrorAction Stop)
if ($rows.Count -ne 1 -or (@($rows[0].ServerAddresses) -join ',') -ne '{expected}') {{ exit 2 }}
$rows[0] | Set-DnsClientServerAddress {action} -ErrorAction Stop
exit 0"#,
            self.device.check(),
            self.device.index
        );
        let out = runner
            .run("powershell", &ps_args(&script))
            .map_err(|_| pending())?;
        out.status.success().then_some(()).ok_or_else(pending)
    }

    fn restore(
        mut self,
        runner: &dyn Runner,
        mut retire: impl FnMut(usize) -> Result<(), TunSessionError>,
    ) -> Result<(), TunSessionError> {
        let mut now = self.read(runner)?;
        for i in 0..2 {
            if !self.attempted[i] {
                continue;
            }
            if Source::from_nic(&now, i == 1) != self.original[i] {
                self.set(runner, &now, i == 1, &self.original[i])?;
                now = self.read(runner)?;
                if Source::from_nic(&now, i == 1) != self.original[i] {
                    return Err(pending());
                }
            }
            self.attempted[i] = false;
            retire(i)?;
        }
        Ok(())
    }
}

fn retire_dns(rows: &mut Vec<DnsUndo>, i: usize, family: usize) {
    rows[i].attempted[family] = false;
    if rows[i].attempted == [false, false] {
        rows.remove(i);
    }
}

impl Record {
    fn save(&self, writer: &RecoveryWriter) -> Result<(), TunSessionError> {
        self.validate()?;
        let data = serde_json::to_vec(self).map_err(|_| invalid())?;
        if data.len() > MAX_BYTES {
            return Err(invalid());
        }
        let sealed = seal_record(&data)
            .ok_or_else(|| TunSessionError::Command("TUN recovery checkpoint failed".into()))?;
        writer(&sealed)
            .map_err(|_| TunSessionError::Command("TUN recovery checkpoint failed".into()))
    }

    fn validate(&self) -> Result<(), TunSessionError> {
        if self.version != VERSION
            || !self.primary.valid()
            || self.dns.len() > MAX_DNS_ENTRIES
            || self.routes.len() > MAX_ROUTE_ENTRIES
        {
            return Err(invalid());
        }
        for (i, dns) in self.dns.iter().enumerate() {
            if !dns.device.valid()
                || !dns.original[0].valid(false)
                || !dns.original[1].valid(true)
                || dns.attempted == [false, false]
                || (dns.device.index == self.primary.index)
                    != (dns.device.guid == self.primary.guid)
                || self.dns[..i].iter().any(|other| {
                    other.device.index == dns.device.index || other.device.guid == dns.device.guid
                })
            {
                return Err(invalid());
            }
        }
        for (i, (route, _)) in self.routes.iter().enumerate() {
            let valid = match route.destination {
                IpAddr::V4(dest) => {
                    // G-27: a bypass host route points at the public
                    // first hop via a gateway (G-23). A record naming
                    // a private/loopback destination or a nonsensical
                    // next hop was not written by a session and must
                    // not authorize a route deletion.
                    route.prefix == 32
                        && route.interface == self.primary.index
                        && matches!(route.next_hop, IpAddr::V4(hop)
                            if !hop.is_unspecified()
                                && !hop.is_loopback()
                                && !hop.is_multicast()
                                && !hop.is_broadcast())
                        && !dest.is_unspecified()
                        && !dest.is_loopback()
                        && !dest.is_multicast()
                        && !dest.is_broadcast()
                        && !dest.is_private()
                        && !dest.is_link_local()
                        && dest.octets()[0] != 0
                        && !(dest.octets()[0] == 100 && (64..128).contains(&dest.octets()[1]))
                }
                IpAddr::V6(_) => *route == ipv6_block(),
            };
            if !valid || self.routes[..i].iter().any(|(other, _)| other == route) {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

impl WindowsTunGuard {
    /// Service only. Attach before any route or DNS change. G-31:
    /// re-attaching must not silently drop the journaled DNS undo
    /// entries or a pending retirement; only the writer is replaced.
    pub fn with_recovery_writer(mut self, writer: RecoveryWriter) -> Self {
        match &mut self.recovery {
            Some(journal) => journal.writer = writer,
            None => {
                self.recovery = Some(Journal {
                    writer,
                    retirement_pending: false,
                    dns: vec![],
                });
            }
        }
        self
    }

    pub(super) fn retirement_pending(&self) -> bool {
        self.recovery.as_ref().is_some_and(|j| j.retirement_pending)
    }

    // A failed retirement cannot undo an already confirmed system change.
    // Keep the smaller in-memory record and retry its write first.
    pub(super) fn commit_retirement(&mut self) -> Result<(), TunSessionError> {
        let result = self.checkpoint();
        if let Some(journal) = &mut self.recovery {
            journal.retirement_pending = result.is_err();
        }
        result
    }

    pub(super) fn checkpoint(&self) -> Result<(), TunSessionError> {
        let Some(journal) = &self.recovery else {
            return Ok(());
        };
        let record = Record {
            version: VERSION,
            primary: Device::of(&self.nic),
            check_splits: self.split_cleanup_pending(),
            routes: self
                .added
                .iter()
                .map(|r| (r.identity.clone(), r.ownership))
                .collect(),
            dns: journal.dns.clone(),
        };
        record.save(&journal.writer)
    }

    pub(super) fn apply_journaled_dns(
        &mut self,
        policy: crate::TunnelDnsPolicy,
    ) -> Result<(), TunSessionError> {
        let crate::TunnelDnsPolicy::HijackedIpv4 = policy;
        let runner = self.runner.as_ref();
        for nic in std::iter::once(&self.nic)
            .chain(&self.extra_dns_nics)
            .skip(self.dns_applied_prefix)
        {
            let mut entry = DnsUndo::new(nic);
            if !entry.device.valid() {
                return Err(invalid());
            }
            let journal = self.recovery.as_ref().expect("journal attached");
            let pos = journal.dns.len();
            // A retry after a partially applied adapter must use the old
            // snapshot, even when the current values now show the target.
            let pos = journal
                .dns
                .iter()
                .position(|d| d.device.index == nic.index)
                .unwrap_or(pos);
            if let Some(prior) = journal.dns.get(pos) {
                entry = prior.clone();
            }
            let mut now = entry.read(runner)?;
            for i in 0..2 {
                let desired = Source::target(i == 1);
                if Source::from_nic(&now, i == 1) == desired {
                    continue;
                }
                let old = entry.clone();
                entry.attempted[i] = true;
                let rows = &mut self.recovery.as_mut().expect("journal attached").dns;
                if pos == rows.len() {
                    rows.push(entry.clone())
                } else {
                    rows[pos] = entry.clone()
                }
                if let Err(error) = self.checkpoint() {
                    let rows = &mut self.recovery.as_mut().expect("journal attached").dns;
                    if old.attempted == [false, false] {
                        rows.remove(pos);
                    } else {
                        rows[pos] = old;
                    }
                    return Err(error);
                }
                self.dns_changed = true;
                self.restored = false;
                entry.set(runner, &now, i == 1, &desired)?;
                now = entry.read(runner)?;
                if Source::from_nic(&now, i == 1) != desired {
                    return Err(pending());
                }
            }
            if [false, true]
                .into_iter()
                .any(|v6| Source::from_nic(&now, v6) != Source::target(v6))
            {
                return Err(pending());
            }
            self.dns_applied_prefix += 1;
        }
        Ok(())
    }

    pub(super) fn restore_journaled_dns(&mut self) -> Result<(), TunSessionError> {
        let mut failed = false;
        let count = self.recovery.as_ref().expect("journal attached").dns.len();
        for i in (0..count).rev() {
            let entry = self.recovery.as_ref().expect("journal attached").dns[i].clone();
            let runner = self.runner.clone();
            failed |= entry
                .restore(runner.as_ref(), |family| {
                    retire_dns(
                        &mut self.recovery.as_mut().expect("journal attached").dns,
                        i,
                        family,
                    );
                    self.commit_retirement()
                })
                .is_err();
            if self.retirement_pending() {
                return Err(pending());
            }
        }
        if failed {
            Err(pending())
        } else {
            Ok(())
        }
    }
}

pub(super) fn checked_route(guid: &str, route: &RouteIdentity, action: RouteAction) -> String {
    if route.destination.is_ipv6() || matches!(action, RouteAction::Inspect) {
        return route_script(route, action);
    }
    let device = Device {
        index: route.interface,
        guid: Device::normalize(guid),
    };
    if !device.valid() {
        return String::from("exit 2");
    }
    let check = match action {
        RouteAction::RemoveOwned => format!("if ($rows.Count -gt 0) {{\n{}\n}}", device.check()),
        _ => device.check(),
    };
    route_script_checked(route, action, &check)
}

pub(super) fn restore_exact(
    runner: &dyn Runner,
    guid: &str,
    route: &RouteIdentity,
    ownership: RouteOwnership,
) -> Result<(), &'static str> {
    let action = match ownership {
        RouteOwnership::Uncertain => RouteAction::Inspect,
        RouteOwnership::Created => RouteAction::RemoveOwned,
    };
    let receipt = route_receipt(runner, &checked_route(guid, route, action))?;
    accept_restoration(ownership, receipt)
}

// Split defaults are installed by the child. A restarted service has no
// create receipt for those routes. Never infer ownership from their shape.
pub(super) fn check_splits(runner: &dyn Runner) -> Result<(), TunSessionError> {
    let adapter = crate::clashrs_config::TUN_ADAPTER_NAME;
    let (gateway, _) = crate::clashrs_config::TUN_GATEWAY
        .split_once('/')
        .expect("fixed TUN prefix");
    let script = format!(
        r#"{PS_UTF8}$ErrorActionPreference = 'Stop'
$left = @(Get-NetRoute -AddressFamily IPv4 -PolicyStore ActiveStore -ErrorAction Stop |
  Where-Object {{ $_.DestinationPrefix -in @('0.0.0.0/1','128.0.0.0/1') -and ($_.NextHop -eq '{gateway}' -or ($_.NextHop -eq '0.0.0.0' -and $_.InterfaceAlias -eq '{adapter}')) }})
if ($left.Count -ne 0) {{ exit 2 }}
[Console]::Out.Write('{{"state":"absent"}}')
exit 0"#
    );
    match route_receipt(runner, &script) {
        Ok(RouteReceipt::Absent) => Ok(()),
        _ => Err(pending()),
    }
}

/// Replay a recovery record. **Authentication (G-27):** records
/// written by this module are DPAPI-sealed here and the seal is
/// verified before parsing; the service additionally unseals its own
/// DPAPI-protected, digest-checked marker before calling this, and
/// the writer re-seals every retirement checkpoint at both layers.
/// Legacy plain-JSON records (pre-seal) are still accepted for
/// migration and rely on the caller's seal plus the shape checks
/// below (version, counts, device identity, public bypass
/// destinations, DNS values matching live state before any
/// restore), so even an unauthenticated legacy record cannot delete
/// split defaults, unlock the network, or reset DNS that does not
/// currently hold the hijack target. Never feed it bytes read from a
/// user-writable location. No implicit Drop cleanup and no fallback
/// to scanning for familiar route/DNS values.
pub fn replay_recovery(bytes: &[u8], writer: RecoveryWriter) -> Result<(), TunSessionError> {
    let _cleanup = crate::windows_helper::enter_cleanup();
    replay_with_writer(bytes, &SystemRunner, writer, false)
}

/// G-10: replay for a record the caller has authenticated (the service
/// unseals its DPAPI-protected, digest-checked marker). Only this entry
/// may delete split defaults, and only through the exact-key cleanup
/// (unique TUN adapter, destination + gateway match, conflict rows left
/// alone): the authenticated `check_splits` flag is the ownership
/// evidence the unauthenticated path lacks. Never call this with bytes
/// from a user-writable location.
pub fn replay_recovery_authenticated(
    bytes: &[u8],
    writer: RecoveryWriter,
) -> Result<(), TunSessionError> {
    let _cleanup = crate::windows_helper::enter_cleanup();
    replay_with_writer(bytes, &SystemRunner, writer, true)
}

#[cfg(test)]
pub(super) fn replay_with(bytes: &[u8], runner: &dyn Runner) -> Result<(), TunSessionError> {
    replay_with_writer(bytes, runner, Arc::new(|_| Ok(())), false)
}

#[cfg(test)]
pub(super) fn replay_authenticated_with(
    bytes: &[u8],
    runner: &dyn Runner,
) -> Result<(), TunSessionError> {
    replay_with_writer(bytes, runner, Arc::new(|_| Ok(())), true)
}

pub(super) fn replay_with_writer(
    bytes: &[u8],
    runner: &dyn Runner,
    writer: RecoveryWriter,
    authenticated: bool,
) -> Result<(), TunSessionError> {
    let bytes = unseal_record(bytes)?;
    let mut record: Record = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    record.validate()?;
    // G-10: one stuck entry (a removed NIC, an Uncertain route still
    // present) must not stall the whole replay forever. Attempt every
    // entry, retire and durably save each success, keep failures in
    // the record, and report pending at the end. A save failure still
    // aborts: no later mutation without a durable record.
    let mut incomplete = false;
    let mut i = 0;
    while i < record.dns.len() {
        let entry = record.dns[i].clone();
        let before = record.dns.len();
        match entry.restore(runner, |family| {
            retire_dns(&mut record.dns, i, family);
            record.save(&writer)
        }) {
            Ok(()) => {
                // Fully retired entries shrink the list; a partially
                // retired entry stays and is not retried this replay.
                if record.dns.len() == before {
                    i += 1;
                }
            }
            Err(_) => {
                incomplete = true;
                i += 1;
            }
        }
    }
    let mut i = 0;
    while i < record.routes.len() {
        let (route, owner) = &record.routes[i];
        match restore_exact(runner, &record.primary.guid, route, *owner) {
            Ok(()) => {
                record.routes.remove(i);
                record.save(&writer)?;
            }
            Err(_) => {
                incomplete = true;
                i += 1;
            }
        }
    }
    if record.check_splits {
        // Split defaults have no create receipt in the record. The
        // unauthenticated path never deletes them (ownership rule);
        // presence keeps the record pending for the orphan-recovery
        // command. The authenticated path (G-10) may delete through
        // the exact-key cleanup only.
        let splits = if authenticated {
            super::cleanup_split_defaults(runner).map_err(|_| pending())
        } else {
            check_splits(runner)
        };
        match splits {
            Ok(()) => {
                record.check_splits = false;
                record.save(&writer)?;
            }
            Err(_) => incomplete = true,
        }
    }
    if incomplete {
        Err(pending())
    } else {
        Ok(())
    }
}
