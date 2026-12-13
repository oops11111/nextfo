//! Unconnected P0-2 facts, not a detector or a service observation publisher.
//! No raw names/addresses, Debug/Serialize implementations or path decisions.
use std::collections::BTreeSet;

/// Offline defensive projection caps, not OS-allocation or API-time bounds.
pub const MAX_INTERFACES: usize = 4096;
pub const MAX_ROUTES: usize = 65536;

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum Unknown {
    AccessDenied,
    Unsupported,
    NoRows,
    ApiFailed,
    Malformed,
    OverCap,
    MissingInterface,
    /// S-31: interface identity set changed between the two queries
    /// bracketing the route query; tables are not one snapshot.
    SnapshotChanged,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Identity {
    pub luid: u64,
    pub index: u32,
}

impl Identity {
    fn known(self) -> bool {
        self.luid != 0 && self.index != 0
    }
}

/// Raw OS-reported bits only; no physical-interface or path classification.
#[derive(Clone, Copy)]
pub struct OsReportedFlags {
    pub hardware_interface: bool,
    pub filter_interface: bool,
    pub connector_present: bool,
    pub not_authenticated: bool,
    pub not_media_connected: bool,
    pub paused: bool,
    pub low_power: bool,
    pub end_point_interface: bool,
}

impl OsReportedFlags {
    fn from_bits(bits: u8) -> Self {
        Self {
            hardware_interface: bits & 0x01 != 0,
            filter_interface: bits & 0x02 != 0,
            connector_present: bits & 0x04 != 0,
            not_authenticated: bits & 0x08 != 0,
            not_media_connected: bits & 0x10 != 0,
            paused: bits & 0x20 != 0,
            low_power: bits & 0x40 != 0,
            end_point_interface: bits & 0x80 != 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct InterfaceFact {
    pub identity: Identity,
    pub if_type: u32,
    pub tunnel_type: i32,
    pub up: bool,
    pub os_reported_flags: OsReportedFlags,
}

impl InterfaceFact {
    pub fn physical(&self) -> Option<bool> {
        None // OS-reported bits do not establish physical identity or path.
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug))]
pub enum PrefixKind {
    Default,
    SplitDefault { upper_half: bool },
    Other,
}

#[derive(Clone, Copy)]
pub struct RouteFact {
    pub identity: Identity,
    pub family: Family,
    pub prefix: PrefixKind,
    /// Route metric alone is NOT the effective route+interface metric.
    pub route_metric: u32,
}

/// Does not retain the address bytes. Canonical prefixes are validated first.
fn project_prefix(bytes: &[u8], length: u8) -> Result<PrefixKind, Unknown> {
    if !matches!(bytes.len(), 4 | 16) || usize::from(length) > bytes.len() * 8 {
        return Err(Unknown::Malformed);
    }
    for (i, byte) in bytes.iter().enumerate() {
        let retained = usize::from(length).saturating_sub(i * 8).min(8);
        let mask = if retained == 8 {
            0
        } else {
            u8::MAX >> retained
        };
        if byte & mask != 0 {
            return Err(Unknown::Malformed);
        }
    }
    Ok(match length {
        0 => PrefixKind::Default,
        1 => PrefixKind::SplitDefault {
            upper_half: bytes[0] & 0x80 != 0,
        },
        _ => PrefixKind::Other,
    })
}

pub struct Facts {
    pub interfaces: Vec<InterfaceFact>,
    pub routes: Vec<RouteFact>,
}

impl Facts {
    /// No independent proof, generation publisher, clock or age policy exists.
    pub fn independent_path_evidence(&self) -> Option<()> {
        None
    }
    pub fn generation_binding(&self) -> Option<()> {
        None
    }
    pub fn age_policy(&self) -> Option<()> {
        None
    }
}

/// Typed owned fake seam: no caller-supplied raw pointer enters FFI.
trait Rows<T> {
    fn len(&self) -> usize;
    fn row(&self, index: usize) -> Result<T, Unknown>;
}

trait Api {
    type Interfaces: Rows<InterfaceFact>;
    type Routes: Rows<RouteFact>;
    fn interfaces(&mut self) -> Result<Self::Interfaces, Unknown>;
    fn routes(&mut self) -> Result<Self::Routes, Unknown>;
}

fn count(count: usize, maximum: usize) -> Result<(), Unknown> {
    match count {
        0 => Err(Unknown::NoRows),
        n if n > maximum => Err(Unknown::OverCap),
        _ => Ok(()),
    }
}

fn collect(api: &mut impl Api) -> Result<Facts, Unknown> {
    let interfaces = api.interfaces()?;
    count(interfaces.len(), MAX_INTERFACES)?;
    let mut projected = Vec::with_capacity(interfaces.len());
    let mut luids = BTreeSet::new();
    let mut indices = BTreeSet::new();
    let mut identities = BTreeSet::new();
    for i in 0..interfaces.len() {
        let row = interfaces.row(i)?;
        if !row.identity.known()
            || !luids.insert(row.identity.luid)
            || !indices.insert(row.identity.index)
        {
            return Err(Unknown::Malformed);
        }
        identities.insert(row.identity);
        projected.push(row);
    }
    // No retry: the first table remains owned if the second query fails.
    let routes = api.routes()?;
    count(routes.len(), MAX_ROUTES)?;
    let mut route_facts = Vec::with_capacity(routes.len());
    for i in 0..routes.len() {
        let row = routes.row(i)?;
        if !row.identity.known() {
            return Err(Unknown::Malformed);
        }
        if !identities.contains(&row.identity) {
            return Err(Unknown::MissingInterface);
        }
        route_facts.push(row);
    }
    // S-31: the interface and route tables are separate queries, not
    // one snapshot. Re-query interfaces and require the identical
    // identity set; an interface deleted/recreated (identity reused)
    // between queries must not silently bind routes to the wrong
    // interface. This narrows, not eliminates, the race: generation
    // binding and age policy remain wiring gates (see Facts).
    let recheck = api.interfaces()?;
    count(recheck.len(), MAX_INTERFACES)?;
    let mut recheck_identities = BTreeSet::new();
    for i in 0..recheck.len() {
        let row = recheck.row(i)?;
        if !row.identity.known() || !recheck_identities.insert(row.identity) {
            return Err(Unknown::Malformed);
        }
    }
    if recheck_identities != identities {
        return Err(Unknown::SnapshotChanged);
    }
    Ok(Facts {
        interfaces: projected,
        routes: route_facts,
    })
}

#[cfg(windows)]
mod native;

#[cfg(test)]
mod tests;
