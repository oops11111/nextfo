//! Payload-free passive diagnostic types. Recorded setup is never live health.
use serde::{Deserialize, Serialize};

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
