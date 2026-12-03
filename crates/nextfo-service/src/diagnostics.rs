//! Payload-free passive diagnostic types. Recorded setup is never live health.
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Internal identity only. Never serialized, and equality is allocation identity.
#[derive(Clone)]
pub struct OwnerKey(Arc<()>);
impl Default for OwnerKey {
    fn default() -> Self {
        Self(Arc::new(()))
    }
}
impl OwnerKey {
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl std::fmt::Debug for OwnerKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OwnerKey(<opaque>)")
    }
}
impl PartialEq for OwnerKey {
    fn eq(&self, other: &Self) -> bool {
        self.same(other)
    }
}
impl Eq for OwnerKey {}

/// A fresh internal epoch exists even when the public random identity is absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservationContext {
    epoch: OwnerKey,
    pub stamp: Option<SnapshotStamp>,
}
impl ObservationContext {
    pub fn new(stamp: Option<SnapshotStamp>) -> Self {
        Self {
            epoch: OwnerKey::default(),
            stamp,
        }
    }
    pub fn same(&self, other: &Self) -> bool {
        self.epoch.same(&other.epoch) && self.stamp == other.stamp
    }
}

/// Host capture of one explicitly borrowed owner; no setup or cleanup actions.
#[derive(Debug, Clone)]
pub struct RunningObservation {
    pub tun_cleanup: bool,
    pub dns_cleanup: bool,
    pub owner: OwnerKey,
    pub context: ObservationContext,
    pub process: ProcessObservation,
    pub tun: TunEvidence,
    pub dns: DnsEvidence,
}

/// Per-process correlation identifier, NOT a secret and NOT an
/// authentication token (S-15). In production it is 16 bytes from the
/// Windows system RNG, generated once at service start
/// (`windows::instance::generate`); `None` when the RNG fails, which
/// makes every snapshot `IdentityUnavailable`. It is exposed to every
/// admitted pipe caller in `SnapshotStamp` (32 hex chars) so clients
/// can tell a stale diagnostic read from a current one. The service
/// never accepts an `InstanceId` from a client as a credential: it is
/// only compared for staleness against the stamp the service itself
/// issued. A forged stamp can at most make a diagnostic read look
/// stale or current; it grants nothing. `Debug` is opaque so the value
/// never lands in a debug log by accident.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct InstanceId(String);
impl InstanceId {
    pub fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes.iter().map(|b| format!("{b:02x}")).collect())
    }
}
impl std::fmt::Debug for InstanceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("InstanceId(<opaque>)")
    }
}
impl TryFrom<String> for InstanceId {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() == 32
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            Ok(Self(value))
        } else {
            Err("invalid service instance")
        }
    }
}
impl From<InstanceId> for String {
    fn from(value: InstanceId) -> String {
        value.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapshotStamp {
    pub instance: InstanceId,
    pub generation: u64,
}

macro_rules! diagnostic_enum {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
    };
}
diagnostic_enum!(Freshness {
    Current,
    Stale,
    IdentityUnavailable,
    ObservationUnavailable
});
diagnostic_enum!(GuardObservation {
    Clean,
    Blocking,
    ObjectsPresent,
    Unreadable
});
diagnostic_enum!(DiagnosticSession {
    Idle,
    Active,
    Connecting,
    CleanupPending
});
diagnostic_enum!(ProcessObservation {
    Unknown,
    NotStarted,
    Running,
    Exited
});
diagnostic_enum!(TunEvidence {
    Unknown,
    NotStarted,
    RecordedReady,
    RecordedIncomplete,
    RestorePending
});
diagnostic_enum!(DnsEvidence {
    Unknown,
    NotApplied,
    RecordedApplied,
    RestorePending
});
diagnostic_enum!(FailureStage {
    Prepare,
    Guard,
    Tun,
    Dns,
    Connect,
    Restore,
    DataPlane,
    Generation
});
diagnostic_enum!(FailureKind {
    Failed,
    Unsupported,
    Cancelled,
    Deadline,
    Exited,
    Exhausted,
    Unknown
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticFailure {
    pub stage: FailureStage,
    pub kind: FailureKind,
}

/// Internal backend contract, not a wire payload. Implementations must not
/// fetch, connect, restore, refresh WFP or infer current DNS from a cached flag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendObservation {
    pub context: Option<ObservationContext>,
    pub stamp: Option<SnapshotStamp>,
    pub process: ProcessObservation,
    pub tun: TunEvidence,
    pub dns: DnsEvidence,
    /// One-shot invalidation: backend first retains cleanup owner and clears
    /// active/probe evidence, then reports this event. Not a reconnect request.
    pub invalidated: bool,
}
impl Default for BackendObservation {
    fn default() -> Self {
        Self {
            context: None,
            stamp: None,
            process: ProcessObservation::Unknown,
            tun: TunEvidence::Unknown,
            dns: DnsEvidence::Unknown,
            invalidated: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagnosticReport {
    /// Replied service / audit state, not a tunnel-health claim.
    pub service: crate::protocol::ServiceCheck,
    pub stamp: Option<SnapshotStamp>,
    pub freshness: Freshness,
    pub guard: GuardObservation,
    pub session: DiagnosticSession,
    pub cleanup_pending: bool,
    pub process: ProcessObservation,
    pub tun: TunEvidence,
    pub dns: DnsEvidence,
    pub last_failure: Option<DiagnosticFailure>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn instance_wire_shape_is_bounded_and_debug_does_not_echo_input() {
        let id = InstanceId::from_bytes([7; 16]);
        let encoded = serde_json::to_string(&id).unwrap();
        assert_eq!(encoded.len(), 34);
        assert!(!format!("{id:?}").contains("0707"));
        for invalid in [
            "SENSITIVE_NODE_UUID",
            "FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF",
            "",
            "abcdef",
        ] {
            let error =
                serde_json::from_value::<InstanceId>(serde_json::json!(invalid)).unwrap_err();
            assert!(!error.to_string().contains(invalid) || invalid.is_empty());
        }
    }
}
