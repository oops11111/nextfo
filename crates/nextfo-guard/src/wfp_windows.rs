//! Windows WFP engine (user mode, `windows` crate).
//!
//! - `FwpmEngineOpen0` is called **without** `FWPM_SESSION_FLAG_DYNAMIC`:
//!   objects outlive the process. A dynamic session would fail *open* on a
//!   crash and is not used here.
//! - Provider, sublayer, and filters carry the `*_FLAG_PERSISTENT` flags.
//! - Every write runs inside `FwpmTransactionBegin0` / `Commit0`; any
//!   failure, including a failed commit, calls `FwpmTransactionAbort0`.
//!   A failed re-apply keeps the previously installed Nextfo policy; only
//!   a failed first install runs a separate cleanup transaction (see
//!   `txn_flow`).

use std::ffi::c_void;
use std::ptr::{null_mut, NonNull};

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FwpmEngineClose0, FwpmEngineOpen0, FwpmFilterAdd0, FwpmFilterCreateEnumHandle0,
    FwpmFilterDeleteByKey0, FwpmFilterDestroyEnumHandle0, FwpmFilterEnum0, FwpmFreeMemory0,
    FwpmProviderAdd0, FwpmProviderDeleteByKey0, FwpmProviderGetByKey0, FwpmSubLayerAdd0,
    FwpmSubLayerDeleteByKey0, FwpmSubLayerGetByKey0, FwpmTransactionAbort0, FwpmTransactionBegin0,
    FwpmTransactionCommit0, FWPM_ACTION0, FWPM_CONDITION_IP_LOCAL_INTERFACE,
    FWPM_CONDITION_IP_LOCAL_PORT, FWPM_CONDITION_IP_PROTOCOL, FWPM_CONDITION_IP_REMOTE_ADDRESS,
    FWPM_CONDITION_IP_REMOTE_PORT, FWPM_DISPLAY_DATA0, FWPM_FILTER0, FWPM_FILTER_CONDITION0,
    FWPM_FILTER_FLAG_DISABLED, FWPM_FILTER_FLAG_PERSISTENT, FWPM_LAYER_ALE_AUTH_CONNECT_V4,
    FWPM_LAYER_ALE_AUTH_CONNECT_V6, FWPM_PROVIDER0, FWPM_PROVIDER_FLAG_PERSISTENT, FWPM_SUBLAYER0,
    FWPM_SUBLAYER_FLAG_PERSISTENT, FWP_ACTION_BLOCK, FWP_ACTION_PERMIT, FWP_CONDITION_VALUE0,
    FWP_CONDITION_VALUE0_0, FWP_MATCH_EQUAL, FWP_MATCH_RANGE, FWP_RANGE0, FWP_RANGE_TYPE,
    FWP_UINT16, FWP_UINT64, FWP_UINT8, FWP_V4_ADDR_AND_MASK, FWP_V4_ADDR_MASK,
    FWP_V6_ADDR_AND_MASK, FWP_V6_ADDR_MASK, FWP_VALUE0, FWP_VALUE0_0,
};
use windows::Win32::System::Rpc::RPC_C_AUTHN_WINNT;

use crate::engine::{ApplyReport, GuardError};
use crate::ids::{
    Guid, PROVIDER_DESCRIPTION, PROVIDER_KEY, PROVIDER_NAME, SUBLAYER_DESCRIPTION, SUBLAYER_KEY,
    SUBLAYER_NAME, SUBLAYER_WEIGHT,
};
use crate::policy::Prefix;
use crate::rules::{Action, Condition, Family, PortMatch, Rule};
use crate::status::{GuardStatus, StatusFilter};
use crate::txn_flow;
use crate::unlock::{plan_cleanup, CleanupReport, ObservedFilter};

const ERROR_SUCCESS: u32 = 0;
const FWP_E_FILTER_NOT_FOUND: u32 = 0x8032_0003;
const FWP_E_PROVIDER_NOT_FOUND: u32 = 0x8032_0005;
const FWP_E_SUBLAYER_NOT_FOUND: u32 = 0x8032_0007;
const ENUM_BATCH: u32 = 256;

fn guid(g: Guid) -> GUID {
    GUID::from_u128(g.to_u128())
}

fn check(op: &'static str, rc: u32) -> Result<(), GuardError> {
    if rc == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(GuardError::Wfp { op, code: rc })
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// An open, non-dynamic engine session.
struct Engine(HANDLE);

impl Engine {
    fn open() -> Result<Self, GuardError> {
        let mut handle = HANDLE(null_mut());
        // No FWPM_SESSION0: the default session is non-dynamic, so objects
        // added through it are not removed when this handle closes.
        #[cfg(any(test, feature = "private-native-status-timing"))]
        let timing =
            crate::native_status_timing::begin(crate::native_status_timing::Stage::EngineOpen);
        let rc =
            unsafe { FwpmEngineOpen0(PCWSTR::null(), RPC_C_AUTHN_WINNT, None, None, &mut handle) };
        #[cfg(any(test, feature = "private-native-status-timing"))]
        timing.finish(Some(rc), 0);
        check("FwpmEngineOpen0", rc)?;
        Ok(Engine(handle))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        unsafe {
            #[cfg(any(test, feature = "private-native-status-timing"))]
            let timing =
                crate::native_status_timing::begin(crate::native_status_timing::Stage::EngineClose);
            let _rc = FwpmEngineClose0(self.0);
            #[cfg(any(test, feature = "private-native-status-timing"))]
            timing.finish(Some(_rc), 0);
        }
    }
}

/// [`txn_flow::Backend`] over a real engine session. Tracks whether a
/// transaction is open and aborts it on drop (panic safety); the flow
/// itself aborts explicitly on every failure, including a failed commit.
struct WfpBackend<'a> {
    engine: &'a Engine,
    in_txn: bool,
}

impl<'a> WfpBackend<'a> {
    fn new(engine: &'a Engine) -> Self {
        WfpBackend {
            engine,
            in_txn: false,
        }
    }
}

impl Drop for WfpBackend<'_> {
    fn drop(&mut self) {
        if self.in_txn {
            txn_flow::Backend::abort(self);
        }
    }
}

impl txn_flow::Backend for WfpBackend<'_> {
    fn nextfo_installed(&mut self) -> Result<bool, GuardError> {
        Ok(!status_with(self.engine)?.is_clean())
    }

    fn begin(&mut self) -> Result<(), GuardError> {
        check("FwpmTransactionBegin0", unsafe {
            FwpmTransactionBegin0(self.engine.0, 0)
        })?;
        self.in_txn = true;
        Ok(())
    }

    fn commit(&mut self) -> Result<(), GuardError> {
        // On failure `in_txn` stays true; the flow then calls `abort`.
        check("FwpmTransactionCommit0", unsafe {
            FwpmTransactionCommit0(self.engine.0)
        })?;
        self.in_txn = false;
        Ok(())
    }

    fn abort(&mut self) {
        if self.in_txn {
            unsafe {
                let _ = FwpmTransactionAbort0(self.engine.0);
            }
            self.in_txn = false;
        }
    }

    fn cleanup_in_txn(&mut self) -> Result<CleanupReport, GuardError> {
        cleanup_in_txn(self.engine)
    }

    fn add_provider_and_sublayer(&mut self) -> Result<(), GuardError> {
        add_provider_and_sublayer(self.engine)
    }

    fn add_filter(&mut self, rule: &Rule) -> Result<(), GuardError> {
        let mut storage = FilterStorage::default();
        let filter = build_filter(rule, &mut storage);
        check("FwpmFilterAdd0", unsafe {
            FwpmFilterAdd0(self.engine.0, &filter, None, None)
        })
    }
}

struct EnumeratedFilter {
    observed: ObservedFilter,
    status: StatusFilter,
}

fn enumerate_filters(engine: &Engine) -> Result<Vec<EnumeratedFilter>, GuardError> {
    let mut enum_handle = HANDLE(null_mut());
    #[cfg(any(test, feature = "private-native-status-timing"))]
    let timing = crate::native_status_timing::begin(crate::native_status_timing::Stage::EnumCreate);
    let rc = unsafe { FwpmFilterCreateEnumHandle0(engine.0, None, &mut enum_handle) };
    #[cfg(any(test, feature = "private-native-status-timing"))]
    timing.finish(Some(rc), 0);
    check("FwpmFilterCreateEnumHandle0", rc)?;
    let mut out = Vec::new();
    let result = (|| -> Result<(), GuardError> {
        loop {
            let mut entries: *mut *mut FWPM_FILTER0 = null_mut();
            let mut returned: u32 = 0;
            #[cfg(any(test, feature = "private-native-status-timing"))]
            let timing =
                crate::native_status_timing::begin(crate::native_status_timing::Stage::EnumBatches);
            let rc = unsafe {
                FwpmFilterEnum0(
                    engine.0,
                    enum_handle,
                    ENUM_BATCH,
                    &mut entries,
                    &mut returned,
                )
            };
            #[cfg(any(test, feature = "private-native-status-timing"))]
            timing.finish(Some(rc), u64::from(returned));
            check("FwpmFilterEnum0", rc)?;
            if let Some(list) = NonNull::new(entries) {
                #[cfg(any(test, feature = "private-native-status-timing"))]
                let timing = crate::native_status_timing::begin(
                    crate::native_status_timing::Stage::FilterProjection,
                );
                for i in 0..returned as usize {
                    let filter = unsafe { &**list.as_ptr().add(i) };
                    out.push(read_filter(filter));
                }
                #[cfg(any(test, feature = "private-native-status-timing"))]
                timing.finish(None, u64::from(returned));
                let mut raw = entries as *mut c_void;
                #[cfg(any(test, feature = "private-native-status-timing"))]
                let timing = crate::native_status_timing::begin(
                    crate::native_status_timing::Stage::MemoryFree,
                );
                unsafe { FwpmFreeMemory0(&mut raw) };
                #[cfg(any(test, feature = "private-native-status-timing"))]
                timing.finish(None, 0);
            }
            if returned < ENUM_BATCH {
                return Ok(());
            }
        }
    })();
    unsafe {
        #[cfg(any(test, feature = "private-native-status-timing"))]
        let timing =
            crate::native_status_timing::begin(crate::native_status_timing::Stage::EnumDestroy);
        let _rc = FwpmFilterDestroyEnumHandle0(engine.0, enum_handle);
        #[cfg(any(test, feature = "private-native-status-timing"))]
        timing.finish(Some(_rc), 0);
    }
    result.map(|()| out)
}

fn read_filter(filter: &FWPM_FILTER0) -> EnumeratedFilter {
    let provider = if filter.providerKey.is_null() {
        None
    } else {
        Some(Guid::from_u128(unsafe { (*filter.providerKey).to_u128() }))
    };
    let name = if filter.displayData.name.is_null() {
        String::new()
    } else {
        unsafe { filter.displayData.name.to_string() }.unwrap_or_default()
    };
    let family = if filter.layerKey == FWPM_LAYER_ALE_AUTH_CONNECT_V4 {
        "v4"
    } else if filter.layerKey == FWPM_LAYER_ALE_AUTH_CONNECT_V6 {
        "v6"
    } else {
        "other"
    };
    let action = if filter.action.r#type == FWP_ACTION_PERMIT {
        "permit"
    } else if filter.action.r#type == FWP_ACTION_BLOCK {
        "block"
    } else {
        "other"
    };
    let observed = ObservedFilter {
        key: Guid::from_u128(filter.filterKey.to_u128()),
        provider,
        sublayer: Guid::from_u128(filter.subLayerKey.to_u128()),
    };
    // Cleanup deliberately accepts any one match. Positive evidence requires
    // all three identities and the actual rule shape on the expected layer.
    let default_block = observed.provider == Some(PROVIDER_KEY)
        && observed.sublayer == SUBLAYER_KEY
        && crate::ids::is_nextfo_filter_key(observed.key)
        && family != "other"
        && action == "block"
        && filter.numFilterConditions == 0
        && filter.flags.contains(FWPM_FILTER_FLAG_PERSISTENT)
        && !filter.flags.contains(FWPM_FILTER_FLAG_DISABLED);
    EnumeratedFilter {
        observed,
        status: StatusFilter {
            default_block,
            name,
            family,
            action,
        },
    }
}

/// `Ok(true)` on success, `Ok(false)` when the object does not exist.
fn found_or_missing(op: &'static str, rc: u32, not_found: u32) -> Result<bool, GuardError> {
    match rc {
        ERROR_SUCCESS => Ok(true),
        rc if rc == not_found => Ok(false),
        rc => Err(GuardError::Wfp { op, code: rc }),
    }
}

/// Deletes only Nextfo objects. Must run inside a transaction.
fn cleanup_in_txn(engine: &Engine) -> Result<CleanupReport, GuardError> {
    let observed: Vec<ObservedFilter> = enumerate_filters(engine)?
        .into_iter()
        .map(|f| f.observed)
        .collect();
    let plan = plan_cleanup(&observed);
    let mut report = CleanupReport::default();
    for key in &plan.filters {
        let key = guid(*key);
        let rc = unsafe { FwpmFilterDeleteByKey0(engine.0, &key) };
        if found_or_missing("FwpmFilterDeleteByKey0", rc, FWP_E_FILTER_NOT_FOUND)? {
            report.filters_deleted += 1;
        }
    }
    let sublayer = guid(plan.sublayer);
    let rc = unsafe { FwpmSubLayerDeleteByKey0(engine.0, &sublayer) };
    report.sublayer_deleted =
        found_or_missing("FwpmSubLayerDeleteByKey0", rc, FWP_E_SUBLAYER_NOT_FOUND)?;
    let provider = guid(plan.provider);
    let rc = unsafe { FwpmProviderDeleteByKey0(engine.0, &provider) };
    report.provider_deleted =
        found_or_missing("FwpmProviderDeleteByKey0", rc, FWP_E_PROVIDER_NOT_FOUND)?;
    Ok(report)
}

pub fn cleanup() -> Result<CleanupReport, GuardError> {
    let engine = Engine::open()?;
    let mut backend = WfpBackend::new(&engine);
    let result = txn_flow::cleanup(&mut backend);
    drop(backend);
    result
}

pub fn status() -> Result<GuardStatus, GuardError> {
    #[cfg(any(test, feature = "private-native-status-timing"))]
    let _total =
        crate::native_status_timing::begin(crate::native_status_timing::Stage::StatusTotal);
    let engine = Engine::open()?;
    status_with(&engine)
}

fn status_with(engine: &Engine) -> Result<GuardStatus, GuardError> {
    let provider_present = {
        let key = guid(PROVIDER_KEY);
        let mut out: *mut FWPM_PROVIDER0 = null_mut();
        #[cfg(any(test, feature = "private-native-status-timing"))]
        let timing =
            crate::native_status_timing::begin(crate::native_status_timing::Stage::ProviderLookup);
        let rc = unsafe { FwpmProviderGetByKey0(engine.0, &key, &mut out) };
        #[cfg(any(test, feature = "private-native-status-timing"))]
        timing.finish(Some(rc), 0);
        if !out.is_null() {
            let mut raw = out as *mut c_void;
            #[cfg(any(test, feature = "private-native-status-timing"))]
            let timing =
                crate::native_status_timing::begin(crate::native_status_timing::Stage::MemoryFree);
            unsafe { FwpmFreeMemory0(&mut raw) };
            #[cfg(any(test, feature = "private-native-status-timing"))]
            timing.finish(None, 0);
        }
        found_or_missing("FwpmProviderGetByKey0", rc, FWP_E_PROVIDER_NOT_FOUND)?
    };
    let sublayer_present = {
        let key = guid(SUBLAYER_KEY);
        let mut out: *mut FWPM_SUBLAYER0 = null_mut();
        #[cfg(any(test, feature = "private-native-status-timing"))]
        let timing =
            crate::native_status_timing::begin(crate::native_status_timing::Stage::SublayerLookup);
        let rc = unsafe { FwpmSubLayerGetByKey0(engine.0, &key, &mut out) };
        #[cfg(any(test, feature = "private-native-status-timing"))]
        timing.finish(Some(rc), 0);
        if !out.is_null() {
            let mut raw = out as *mut c_void;
            #[cfg(any(test, feature = "private-native-status-timing"))]
            let timing =
                crate::native_status_timing::begin(crate::native_status_timing::Stage::MemoryFree);
            unsafe { FwpmFreeMemory0(&mut raw) };
            #[cfg(any(test, feature = "private-native-status-timing"))]
            timing.finish(None, 0);
        }
        found_or_missing("FwpmSubLayerGetByKey0", rc, FWP_E_SUBLAYER_NOT_FOUND)?
    };
    let filters = enumerate_filters(engine)?
        .into_iter()
        .filter(|f| f.observed.is_nextfo())
        .map(|f| f.status)
        .collect();
    Ok(GuardStatus {
        provider_present,
        sublayer_present,
        filters,
    })
}

/// Owns every buffer a `FWPM_FILTER0` points into, so the pointers stay
/// valid until `FwpmFilterAdd0` returns. Values are boxed on purpose: a
/// `Vec<T>` may reallocate while conditions are being built, a `Box<T>`
/// never moves.
#[allow(clippy::vec_box)]
#[derive(Default)]
struct FilterStorage {
    name: Vec<u16>,
    description: Vec<u16>,
    provider_key: Box<GUID>,
    v4: Vec<Box<FWP_V4_ADDR_AND_MASK>>,
    v6: Vec<Box<FWP_V6_ADDR_AND_MASK>>,
    ranges: Vec<Box<FWP_RANGE0>>,
    u64s: Vec<Box<u64>>,
    conditions: Vec<FWPM_FILTER_CONDITION0>,
}

fn uint16_value(v: u16) -> FWP_VALUE0 {
    FWP_VALUE0 {
        r#type: FWP_UINT16,
        Anonymous: FWP_VALUE0_0 { uint16: v },
    }
}

fn port_condition(
    storage: &mut FilterStorage,
    field: GUID,
    port: PortMatch,
) -> FWPM_FILTER_CONDITION0 {
    match port {
        PortMatch::Single(p) => FWPM_FILTER_CONDITION0 {
            fieldKey: field,
            matchType: FWP_MATCH_EQUAL,
            conditionValue: FWP_CONDITION_VALUE0 {
                r#type: FWP_UINT16,
                Anonymous: FWP_CONDITION_VALUE0_0 { uint16: p },
            },
        },
        PortMatch::Range(lo, hi) => {
            let mut range = Box::new(FWP_RANGE0 {
                valueLow: uint16_value(lo),
                valueHigh: uint16_value(hi),
            });
            let ptr: *mut FWP_RANGE0 = &mut *range;
            storage.ranges.push(range);
            FWPM_FILTER_CONDITION0 {
                fieldKey: field,
                matchType: FWP_MATCH_RANGE,
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_RANGE_TYPE,
                    Anonymous: FWP_CONDITION_VALUE0_0 { rangeValue: ptr },
                },
            }
        }
    }
}

fn prefix_condition(storage: &mut FilterStorage, prefix: Prefix) -> FWPM_FILTER_CONDITION0 {
    match prefix.addr() {
        std::net::IpAddr::V4(v4) => {
            let len = u32::from(prefix.len());
            let mask = if len == 0 { 0 } else { u32::MAX << (32 - len) };
            let mut value = Box::new(FWP_V4_ADDR_AND_MASK {
                addr: u32::from(v4),
                mask,
            });
            let ptr: *mut FWP_V4_ADDR_AND_MASK = &mut *value;
            storage.v4.push(value);
            FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_IP_REMOTE_ADDRESS,
                matchType: FWP_MATCH_EQUAL,
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_V4_ADDR_MASK,
                    Anonymous: FWP_CONDITION_VALUE0_0 { v4AddrMask: ptr },
                },
            }
        }
        std::net::IpAddr::V6(v6) => {
            let mut value = Box::new(FWP_V6_ADDR_AND_MASK {
                addr: v6.octets(),
                prefixLength: prefix.len(),
            });
            let ptr: *mut FWP_V6_ADDR_AND_MASK = &mut *value;
            storage.v6.push(value);
            FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_IP_REMOTE_ADDRESS,
                matchType: FWP_MATCH_EQUAL,
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_V6_ADDR_MASK,
                    Anonymous: FWP_CONDITION_VALUE0_0 { v6AddrMask: ptr },
                },
            }
        }
    }
}

fn build_filter(rule: &Rule, storage: &mut FilterStorage) -> FWPM_FILTER0 {
    storage.name = wide(&rule.display_name());
    storage.description = wide("Nextfo fail-closed guard rule (persistent)");
    *storage.provider_key = guid(PROVIDER_KEY);
    let mut conditions = Vec::with_capacity(rule.conditions.len());
    for c in &rule.conditions {
        let cond = match *c {
            Condition::RemotePrefix(p) => prefix_condition(storage, p),
            Condition::RemotePort(p) => port_condition(storage, FWPM_CONDITION_IP_REMOTE_PORT, p),
            Condition::LocalPort(p) => port_condition(storage, FWPM_CONDITION_IP_LOCAL_PORT, p),
            Condition::Protocol(p) => FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_IP_PROTOCOL,
                matchType: FWP_MATCH_EQUAL,
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_UINT8,
                    Anonymous: FWP_CONDITION_VALUE0_0 { uint8: p.number() },
                },
            },
            Condition::LocalInterface(luid) => {
                let mut value = Box::new(luid);
                let ptr: *mut u64 = &mut *value;
                storage.u64s.push(value);
                FWPM_FILTER_CONDITION0 {
                    fieldKey: FWPM_CONDITION_IP_LOCAL_INTERFACE,
                    matchType: FWP_MATCH_EQUAL,
                    conditionValue: FWP_CONDITION_VALUE0 {
                        r#type: FWP_UINT64,
                        Anonymous: FWP_CONDITION_VALUE0_0 { uint64: ptr },
                    },
                }
            }
        };
        conditions.push(cond);
    }
    storage.conditions = conditions;

    let mut filter = FWPM_FILTER0 {
        filterKey: guid(rule.key()),
        displayData: FWPM_DISPLAY_DATA0 {
            name: PWSTR(storage.name.as_mut_ptr()),
            description: PWSTR(storage.description.as_mut_ptr()),
        },
        flags: FWPM_FILTER_FLAG_PERSISTENT,
        providerKey: &mut *storage.provider_key,
        layerKey: match rule.family {
            Family::V4 => FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            Family::V6 => FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        },
        subLayerKey: guid(SUBLAYER_KEY),
        weight: FWP_VALUE0 {
            r#type: FWP_UINT8,
            Anonymous: FWP_VALUE0_0 {
                uint8: rule.tier.weight(),
            },
        },
        numFilterConditions: storage.conditions.len() as u32,
        filterCondition: if storage.conditions.is_empty() {
            null_mut()
        } else {
            storage.conditions.as_mut_ptr()
        },
        ..Default::default()
    };
    filter.action = FWPM_ACTION0 {
        r#type: match rule.action {
            Action::Permit => FWP_ACTION_PERMIT,
            Action::Block => FWP_ACTION_BLOCK,
        },
        ..Default::default()
    };
    filter
}

fn add_provider_and_sublayer(engine: &Engine) -> Result<(), GuardError> {
    let mut name = wide(PROVIDER_NAME);
    let mut description = wide(PROVIDER_DESCRIPTION);
    let provider = FWPM_PROVIDER0 {
        providerKey: guid(PROVIDER_KEY),
        displayData: FWPM_DISPLAY_DATA0 {
            name: PWSTR(name.as_mut_ptr()),
            description: PWSTR(description.as_mut_ptr()),
        },
        flags: FWPM_PROVIDER_FLAG_PERSISTENT,
        ..Default::default()
    };
    check("FwpmProviderAdd0", unsafe {
        FwpmProviderAdd0(engine.0, &provider, None)
    })?;

    let mut provider_key = guid(PROVIDER_KEY);
    let mut sub_name = wide(SUBLAYER_NAME);
    let mut sub_description = wide(SUBLAYER_DESCRIPTION);
    let sublayer = FWPM_SUBLAYER0 {
        subLayerKey: guid(SUBLAYER_KEY),
        displayData: FWPM_DISPLAY_DATA0 {
            name: PWSTR(sub_name.as_mut_ptr()),
            description: PWSTR(sub_description.as_mut_ptr()),
        },
        flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
        providerKey: &mut provider_key,
        weight: SUBLAYER_WEIGHT,
        ..Default::default()
    };
    check("FwpmSubLayerAdd0", unsafe {
        FwpmSubLayerAdd0(engine.0, &sublayer, None)
    })
}

pub fn apply_rules(rules: &[Rule], fault: Option<usize>) -> Result<ApplyReport, GuardError> {
    // If the engine cannot be opened nothing was changed; no rollback needed.
    let engine = Engine::open()?;
    let mut backend = WfpBackend::new(&engine);
    let result = txn_flow::apply(&mut backend, rules, fault);
    drop(backend);
    result
}

#[cfg(test)]
mod readback_tests {
    use super::*;
    use crate::rules::{RuleKind, Tier};

    #[test]
    fn only_the_enabled_unconditional_owned_connect_rule_counts() {
        for (family, expected) in [(Family::V4, "v4"), (Family::V6, "v6")] {
            let rule = Rule {
                index: 3,
                action: Action::Block,
                family,
                tier: Tier::DefaultBlock,
                kind: RuleKind::Default,
                label: "all",
                conditions: vec![],
            };
            let mut storage = FilterStorage::default();
            let filter = build_filter(&rule, &mut storage);
            let found = read_filter(&filter).status;
            assert_eq!(found.family, expected);
            assert!(found.default_block);
            // Leave the display name intact in every counterexample.
            let mut changed = filter;
            changed.numFilterConditions = 1;
            assert!(!read_filter(&changed).status.default_block);
            changed = filter;
            changed.flags |= FWPM_FILTER_FLAG_DISABLED;
            assert!(!read_filter(&changed).status.default_block);
            changed = filter;
            changed.flags = Default::default();
            assert!(!read_filter(&changed).status.default_block);
            changed = filter;
            changed.providerKey = null_mut();
            assert!(!read_filter(&changed).status.default_block);
            changed = filter;
            changed.subLayerKey = GUID::zeroed();
            assert!(!read_filter(&changed).status.default_block);
            changed = filter;
            changed.layerKey = GUID::zeroed();
            assert!(!read_filter(&changed).status.default_block);
            changed = filter;
            changed.filterKey = GUID::zeroed();
            assert!(!read_filter(&changed).status.default_block);
            changed = filter;
            changed.action.r#type = FWP_ACTION_PERMIT;
            assert!(!read_filter(&changed).status.default_block);
        }
    }
}
