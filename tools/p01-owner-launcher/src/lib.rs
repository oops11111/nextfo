//! P0-1 owner tool: pure policy/driver plus a Windows-only launcher backend.
//! Tests never instantiate the native backend. No runtime authority is created.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub const CASE: &str = "p01-production-engine-v1";
pub const FILTER: &str = "windows::winhttp::p01::phase_c::production_engine_phase_c_fresh_run";
pub const CLI_OPT_IN: &str = "--root-reviewed-phase-c-owner";
pub const SIDECAR_SHA: &str = "bd90ec88d904dde98f9b9345cb6d8cc9ef56fcb3785e10e52fb9df28f0040772";
pub const KILL_ONLY: u32 = 0x2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Verified,
    Refused,
    Failed,
    Unknown,
}
impl Status {
    pub fn fixed(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Refused => "refused",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }
    pub fn code(self) -> u8 {
        match self {
            Self::Verified => 0,
            Self::Refused => 2,
            Self::Failed => 3,
            Self::Unknown => 4,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    CreateJob,
    SetLimits,
    ReadLimits,
    MarkInherited,
    HandleList,
    CreateSuspended,
    Assign,
    Member,
    Resume,
    Wait,
    Active,
    TerminateJob,
    TerminateProcess,
    Confirm,
    Close,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Observation {
    Done,
    Flags(u32),
    Handles(usize),
    Member(bool),
    Terminal(bool),
    Timeout,
    Active(u32),
    Confirmed(bool),
}
pub trait Backend {
    fn call(&mut self, op: Op) -> Result<Observation, Status>;
    fn has_process(&self) -> bool;
}
fn abort<B: Backend>(b: &mut B) -> Status {
    if !b.has_process() {
        return Status::Refused;
    }
    let _job = b.call(Op::TerminateJob);
    let _process = b.call(Op::TerminateProcess);
    if matches!(b.call(Op::Confirm), Ok(Observation::Confirmed(true))) {
        Status::Failed
    } else {
        Status::Unknown
    }
}
fn drive_inner<B: Backend>(b: &mut B) -> Status {
    for op in [Op::CreateJob, Op::SetLimits] {
        if b.call(op) != Ok(Observation::Done) {
            return abort(b);
        }
    }
    if b.call(Op::ReadLimits) != Ok(Observation::Flags(KILL_ONLY)) {
        return abort(b);
    }
    if b.call(Op::MarkInherited) != Ok(Observation::Done)
        || b.call(Op::HandleList) != Ok(Observation::Handles(1))
    {
        return abort(b);
    }
    for op in [Op::CreateSuspended, Op::Assign] {
        if b.call(op) != Ok(Observation::Done) {
            return abort(b);
        }
    }
    if b.call(Op::Member) != Ok(Observation::Member(true)) {
        return abort(b);
    }
    if b.call(Op::Resume) != Ok(Observation::Done) {
        return abort(b);
    }
    match b.call(Op::Wait) {
        Ok(Observation::Terminal(success)) => {
            if b.call(Op::Active) == Ok(Observation::Active(0)) {
                if success {
                    Status::Verified
                } else {
                    Status::Failed
                }
            } else {
                abort(b)
            }
        }
        _ => abort(b),
    }
}
pub fn drive<B: Backend>(b: &mut B) -> Status {
    let result = drive_inner(b);
    if b.call(Op::Close) != Ok(Observation::Done) {
        Status::Unknown
    } else {
        result
    }
}
pub fn parse_args(args: &[OsString]) -> Result<PathBuf, Status> {
    if args.len() != 3 || args[1] != CLI_OPT_IN {
        return Err(Status::Refused);
    }
    let p = args[2].to_str().ok_or(Status::Refused)?;
    if p.is_empty() || p.len() > 2048 || p.chars().any(|c| c.is_control()) {
        return Err(Status::Refused);
    }
    Ok(p.into())
}
pub fn harness_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(hash) = name
        .strip_prefix("nextfo_service-")
        .and_then(|s| s.strip_suffix(".exe"))
    else {
        return false;
    };
    hash.len() == 16
        && hash
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
pub fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && value.bytes().any(|b| b != b'0')
}
pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn workspace_manifest_sha() -> String {
    hash(include_bytes!("../../../Cargo.toml"))
}
pub fn source_hash() -> String {
    let mut h = Sha256::new();
    for bytes in [
        include_bytes!("lib.rs").as_slice(),
        include_bytes!("main.rs").as_slice(),
        include_bytes!("windows.rs").as_slice(),
        include_bytes!("../Cargo.toml").as_slice(),
        include_bytes!("../../../Cargo.toml").as_slice(),
        include_bytes!("../../../Cargo.lock").as_slice(),
    ] {
        h.update((bytes.len() as u64).to_be_bytes());
        h.update(bytes);
    }
    format!("{:x}", h.finalize())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Descriptor {
    pub test_executable: PathBuf,
    pub preparation: PathBuf,
    pub sidecar: PathBuf,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreparationClaims {
    pub case: String,
    pub run_id: String,
    pub source: String,
    pub executable: String,
    pub sidecar: String,
    pub allowed_preparations: u8,
    pub owner_source: String,
    pub owner_executable: String,
    pub workspace_manifest: String,
}
pub fn claims_match(
    p: &PreparationClaims,
    observed_test: &str,
    observed_sidecar: &str,
    observed_owner: &str,
) -> bool {
    p.case == CASE
        && p.run_id.len() == 32
        && p.run_id
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        && p.allowed_preparations == 1
        && p.executable == observed_test
        && p.sidecar == SIDECAR_SHA
        && p.sidecar == observed_sidecar
        && p.owner_source == source_hash()
        && p.owner_executable == observed_owner
        && p.workspace_manifest == workspace_manifest_sha()
        && [
            &p.source,
            &p.executable,
            &p.sidecar,
            &p.owner_source,
            &p.owner_executable,
            &p.workspace_manifest,
        ]
        .into_iter()
        .all(|s| digest(s))
}
/// Windows command-line quoting for one argument; no shell is involved.
pub fn quote(value: &str) -> Result<String, Status> {
    if value.contains('\0') || value.chars().any(|c| c == '\r' || c == '\n') {
        return Err(Status::Refused);
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in value.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        if c == '"' {
            out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
        } else {
            out.extend(std::iter::repeat_n('\\', slashes));
        }
        slashes = 0;
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    Ok(out)
}
pub fn command_line(exe: &str) -> Result<Vec<u16>, Status> {
    if !harness_name(Path::new(exe)) {
        return Err(Status::Refused);
    }
    let s = format!(
        "{} --exact {FILTER} --ignored --test-threads=1 --quiet",
        quote(exe)?
    );
    if s.encode_utf16().count() > 32766 {
        return Err(Status::Refused);
    }
    Ok(s.encode_utf16().chain(Some(0)).collect())
}
pub fn environment(mut values: Vec<(&str, String)>) -> Result<Vec<u16>, Status> {
    values.sort_by_key(|(n, _)| n.to_ascii_uppercase());
    let mut out = String::new();
    let mut prior = None;
    for (n, v) in values {
        let upper = n.to_ascii_uppercase();
        if prior.as_ref() == Some(&upper)
            || n.is_empty()
            || n.contains(['=', '\0'])
            || v.contains('\0')
        {
            return Err(Status::Refused);
        }
        prior = Some(upper);
        out.push_str(n);
        out.push('=');
        out.push_str(&v);
        out.push('\0');
    }
    out.push('\0');
    let out: Vec<_> = out.encode_utf16().collect();
    if out.len() > 32767 {
        return Err(Status::Refused);
    }
    Ok(out)
}
pub fn parent_from_rows(current: u32, rows: impl IntoIterator<Item = (u32, u32)>) -> Option<u32> {
    if current == 0 {
        return None;
    }
    let mut parents = rows
        .into_iter()
        .filter(|(pid, _)| *pid == current)
        .map(|(_, parent)| parent);
    match (parents.next(), parents.next()) {
        (Some(parent), None) if parent != 0 && parent != current => Some(parent),
        _ => None,
    }
}
pub fn parent_facts_match(
    expected_pid: u32,
    observed_pid: u32,
    parent_created: u64,
    child_created: u64,
    running: bool,
    observed_hash: &str,
    expected_hash: &str,
) -> bool {
    expected_pid != 0
        && observed_pid == expected_pid
        && parent_created > 0
        && parent_created < child_created
        && running
        && digest(expected_hash)
        && observed_hash == expected_hash
}
#[cfg(windows)]
pub use windows::ParentProof;
#[cfg(windows)]
pub fn observe_parent(expected_hash: &str) -> Result<ParentProof, Status> {
    windows::observe_parent(expected_hash)
}
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub fn launch(descriptor: &Path) -> Status {
    windows::launch(descriptor)
}
#[cfg(not(windows))]
pub fn launch(_descriptor: &Path) -> Status {
    Status::Refused
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake {
        trace: Vec<Op>,
        fail: Option<Op>,
        flags: u32,
        handles: usize,
        member: bool,
        wait: Observation,
        active: u32,
        confirmed: bool,
        created: bool,
        partial_create: bool,
    }
    impl Default for Fake {
        fn default() -> Self {
            Self {
                trace: vec![],
                fail: None,
                flags: KILL_ONLY,
                handles: 1,
                member: true,
                wait: Observation::Terminal(true),
                active: 0,
                confirmed: true,
                created: false,
                partial_create: false,
            }
        }
    }
    impl Backend for Fake {
        fn call(&mut self, op: Op) -> Result<Observation, Status> {
            self.trace.push(op);
            if self.fail == Some(op) {
                if op == Op::CreateSuspended && self.partial_create {
                    self.created = true;
                }
                return Err(Status::Unknown);
            }
            Ok(match op {
                Op::CreateSuspended => {
                    self.created = true;
                    Observation::Done
                }
                Op::ReadLimits => Observation::Flags(self.flags),
                Op::HandleList => Observation::Handles(self.handles),
                Op::Member => Observation::Member(self.member),
                Op::Wait => self.wait,
                Op::Active => Observation::Active(self.active),
                Op::Confirm => Observation::Confirmed(self.confirmed),
                _ => Observation::Done,
            })
        }
        fn has_process(&self) -> bool {
            self.created
        }
    }
    #[test]
    fn exact_order_and_success_require_empty_job() {
        let mut f = Fake::default();
        assert_eq!(drive(&mut f), Status::Verified);
        assert_eq!(
            f.trace,
            vec![
                Op::CreateJob,
                Op::SetLimits,
                Op::ReadLimits,
                Op::MarkInherited,
                Op::HandleList,
                Op::CreateSuspended,
                Op::Assign,
                Op::Member,
                Op::Resume,
                Op::Wait,
                Op::Active,
                Op::Close
            ]
        );
    }
    #[test]
    fn every_failed_initial_step_refuses_without_resume() {
        for op in [
            Op::CreateJob,
            Op::SetLimits,
            Op::ReadLimits,
            Op::MarkInherited,
            Op::HandleList,
            Op::CreateSuspended,
        ] {
            let mut f = Fake {
                fail: Some(op),
                ..Fake::default()
            };
            assert_ne!(drive(&mut f), Status::Verified);
            assert!(!f.trace.contains(&Op::Resume));
            assert_eq!(f.trace.last(), Some(&Op::Close));
        }
    }
    #[test]
    fn assign_member_resume_failures_terminate_and_confirm() {
        for op in [Op::Assign, Op::Member, Op::Resume] {
            let mut f = Fake {
                fail: Some(op),
                ..Fake::default()
            };
            assert_eq!(drive(&mut f), Status::Failed);
            assert!(f.trace.contains(&Op::TerminateProcess));
            assert!(f.trace.contains(&Op::Confirm));
            if op != Op::Resume {
                assert!(!f.trace.contains(&Op::Resume));
            }
        }
    }
    #[test]
    fn no_or_many_inherited_handles_or_flag_deviation_never_creates_child() {
        for handles in [0, 2] {
            let mut f = Fake {
                handles,
                ..Fake::default()
            };
            assert_eq!(drive(&mut f), Status::Refused);
            assert!(!f.trace.contains(&Op::CreateSuspended));
        }
        for flags in [0, KILL_ONLY | 0x800, KILL_ONLY | 0x1000, KILL_ONLY | 1] {
            let mut f = Fake {
                flags,
                ..Fake::default()
            };
            assert_eq!(drive(&mut f), Status::Refused);
            assert!(!f.created);
        }
    }
    #[test]
    fn foreign_member_is_never_resumed() {
        let mut f = Fake {
            member: false,
            ..Fake::default()
        };
        assert_eq!(drive(&mut f), Status::Failed);
        assert!(!f.trace.contains(&Op::Resume));
    }
    #[test]
    fn timeout_terminates_job_once_and_never_becomes_success() {
        let mut f = Fake {
            wait: Observation::Timeout,
            ..Fake::default()
        };
        assert_eq!(drive(&mut f), Status::Failed);
        assert_eq!(
            f.trace.iter().filter(|&&o| o == Op::TerminateJob).count(),
            1
        );
    }
    #[test]
    fn wait_terminate_confirm_and_close_uncertainty_are_not_success() {
        for op in [
            Op::Wait,
            Op::TerminateJob,
            Op::TerminateProcess,
            Op::Confirm,
            Op::Close,
        ] {
            let mut f = Fake {
                wait: Observation::Timeout,
                fail: Some(op),
                confirmed: false,
                ..Fake::default()
            };
            assert_eq!(drive(&mut f), Status::Unknown);
        }
        let mut f = Fake {
            active: 1,
            ..Fake::default()
        };
        assert_eq!(drive(&mut f), Status::Failed);
    }
    #[test]
    fn args_and_harness_are_fixed() {
        assert!(parse_args(&["tool".into()]).is_err());
        assert!(parse_args(&["tool".into(), "--run".into(), "x".into()]).is_err());
        assert!(command_line("cmd.exe").is_err());
        assert!(command_line("nextfo_service-0123456789abcdef.exe").is_ok());
        assert!(!harness_name(Path::new("nextfo_service.exe")));
    }
    #[test]
    fn quoting_and_environment_never_enable_extra_arguments_or_handles() {
        assert_eq!(quote("a b\\").unwrap(), "\"a b\\\\\"");
        assert!(quote("a\0b").is_err());
        assert!(environment(vec![("X", "a".into()), ("x", "b".into())]).is_err());
        assert!(environment(vec![("X", "a\0b".into())]).is_err());
        let e = environment(vec![("B", "2".into()), ("A", "1".into())]).unwrap();
        assert_eq!(String::from_utf16(&e).unwrap(), "A=1\0B=2\0\0");
    }
    #[test]
    fn output_is_only_fixed_enumeration() {
        for s in [
            Status::Verified,
            Status::Refused,
            Status::Failed,
            Status::Unknown,
        ] {
            assert!(s.fixed().bytes().all(|b| b.is_ascii_lowercase()));
        }
    }
    #[test]
    fn owner_fields_are_mandatory_in_preparation() {
        let old = r#"{"case":"p01-production-engine-v1","run_id":"11111111111111111111111111111111","source":"x","executable":"x","sidecar":"x","allowed_preparations":1}"#;
        assert!(serde_json::from_str::<PreparationClaims>(old).is_err());
    }
    #[test]
    fn parent_projection_requires_unique_nonzero_parent() {
        assert_eq!(parent_from_rows(3, [(3, 2), (8, 1)]), Some(2));
        for rows in [vec![], vec![(3, 2), (3, 2)], vec![(3, 0)], vec![(3, 3)]] {
            assert_eq!(parent_from_rows(3, rows), None);
        }
    }
    #[test]
    fn parent_birth_hash_and_running_state_are_independent_requirements() {
        let hash = "1".repeat(64);
        assert!(parent_facts_match(2, 2, 10, 20, true, &hash, &hash));
        assert!(!parent_facts_match(2, 3, 10, 20, true, &hash, &hash));
        assert!(!parent_facts_match(2, 2, 20, 20, true, &hash, &hash));
        assert!(!parent_facts_match(2, 2, 30, 20, true, &hash, &hash));
        assert!(!parent_facts_match(2, 2, 10, 20, false, &hash, &hash));
        assert!(!parent_facts_match(
            2,
            2,
            10,
            20,
            true,
            &"2".repeat(64),
            &hash
        ));
    }
    #[test]
    fn partial_create_keeps_exact_process_for_abort_confirmation() {
        let mut f = Fake {
            fail: Some(Op::CreateSuspended),
            partial_create: true,
            ..Fake::default()
        };
        assert_eq!(drive(&mut f), Status::Failed);
        assert!(!f.trace.contains(&Op::Resume));
        assert!(f.trace.contains(&Op::TerminateProcess));
        assert!(f.trace.contains(&Op::Confirm));
        assert_eq!(f.trace.iter().filter(|&&o| o == Op::Close).count(), 1);
    }
    #[test]
    fn claims_match_rejects_historical_and_inconsistent_sidecar_pins() {
        const OLD: &str = "745eb080fbc211f66a3b43e7f1dca76ada64caecc5d8a8332da3f9c8c62e67d6";
        assert_eq!(
            SIDECAR_SHA,
            "bd90ec88d904dde98f9b9345cb6d8cc9ef56fcb3785e10e52fb9df28f0040772"
        );
        let mut p = PreparationClaims {
            case: CASE.into(),
            run_id: "1".repeat(32),
            source: "2".repeat(64),
            executable: "3".repeat(64),
            sidecar: SIDECAR_SHA.into(),
            allowed_preparations: 1,
            owner_source: source_hash(),
            owner_executable: "4".repeat(64),
            workspace_manifest: workspace_manifest_sha(),
        };
        assert!(claims_match(
            &p,
            &"3".repeat(64),
            SIDECAR_SHA,
            &"4".repeat(64)
        ));
        assert!(!claims_match(&p, &"3".repeat(64), OLD, &"4".repeat(64)));
        p.sidecar = OLD.into();
        assert!(!claims_match(&p, &"3".repeat(64), OLD, &"4".repeat(64)));
    }

    #[test]
    fn owner_and_workspace_identity_mismatches_refuse() {
        let mut p = PreparationClaims {
            case: CASE.into(),
            run_id: "1".repeat(32),
            source: "2".repeat(64),
            executable: "3".repeat(64),
            sidecar: SIDECAR_SHA.into(),
            allowed_preparations: 1,
            owner_source: source_hash(),
            owner_executable: "4".repeat(64),
            workspace_manifest: workspace_manifest_sha(),
        };
        assert!(claims_match(
            &p,
            &"3".repeat(64),
            SIDECAR_SHA,
            &"4".repeat(64)
        ));
        p.owner_source = "5".repeat(64);
        assert!(!claims_match(
            &p,
            &"3".repeat(64),
            SIDECAR_SHA,
            &"4".repeat(64)
        ));
        p.owner_source = source_hash();
        p.owner_executable = "5".repeat(64);
        assert!(!claims_match(
            &p,
            &"3".repeat(64),
            SIDECAR_SHA,
            &"4".repeat(64)
        ));
        p.owner_executable = "4".repeat(64);
        p.workspace_manifest = "5".repeat(64);
        assert!(!claims_match(
            &p,
            &"3".repeat(64),
            SIDECAR_SHA,
            &"4".repeat(64)
        ));
    }
}
