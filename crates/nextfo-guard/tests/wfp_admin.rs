//! Real WFP install tests. **Windows + Administrator only. Never in CI.**
//!
//! Every test is `#[ignore]`: GitHub `windows-latest` runners are elevated,
//! so without `#[ignore]` `cargo test` would install persistent filters
//! there. The rules used here are narrow documentation-range rules
//! (`203.0.113.0/24`) and never block general traffic, but they still need
//! an explicit, permitted run:
//!
//! ```text
//! cargo test -p nextfo-guard --features fault-injection --test wfp_admin -- --ignored --test-threads=1
//! ```
//!
//! WARNING: every test starts with `cleanup()`, so running them removes any
//! Nextfo policy installed on the machine. Fault-injection tests only exist
//! with the `fault-injection` feature (off by default).
//!
//! Not run on K93 (waiting for permission).
#![cfg(all(windows, feature = "fault-injection"))]

use std::net::IpAddr;

use nextfo_guard::engine::{apply_rules_unchecked, apply_rules_with_fault};
use nextfo_guard::policy::Prefix;
use nextfo_guard::rules::{Action, Condition, Direction, Family, PortMatch, Proto, RuleKind, Tier};
use nextfo_guard::GuardError;
use nextfo_guard::{cleanup, emergency_unlock, status, Rule};

fn narrow_rules() -> Vec<Rule> {
    let host: IpAddr = "203.0.113.10".parse().unwrap();
    vec![
        Rule {
            index: 0,
            action: Action::Permit,
            family: Family::V4,
            direction: Direction::Outbound,
            boot_time: false,
            tier: Tier::Permit,
            kind: RuleKind::FirstHop,
            label: "landing-tcp",
            conditions: vec![
                Condition::RemotePrefix(Prefix::host(host)),
                Condition::RemotePort(PortMatch::Single(443)),
                Condition::Protocol(Proto::Tcp),
            ],
        },
        Rule {
            index: 1,
            action: Action::Block,
            family: Family::V4,
            direction: Direction::Outbound,
            boot_time: false,
            tier: Tier::DefaultBlock,
            kind: RuleKind::Default,
            label: "doc-range",
            conditions: vec![Condition::RemotePrefix("203.0.113.0/24".parse().unwrap())],
        },
    ]
}

fn assert_clean() {
    let s = status().expect("status");
    assert!(s.is_clean(), "Nextfo objects left behind:\n{s}");
}

#[test]
#[ignore = "installs real persistent WFP objects; Windows Administrator only; never in CI"]
fn install_then_cleanup_removes_only_nextfo_objects() {
    cleanup().expect("initial cleanup");
    assert_clean();

    let report = apply_rules_unchecked(&narrow_rules()).expect("apply narrow rules");
    assert_eq!(report.filters_added, 2);
    let s = status().expect("status after apply");
    assert!(s.provider_present && s.sublayer_present);
    assert_eq!(s.filters.len(), 2, "{s}");
    assert!(s.filters.iter().all(|f| f.name.starts_with("Nextfo: ")));

    let removed = cleanup().expect("cleanup");
    assert_eq!(removed.filters_deleted, 2);
    assert!(removed.sublayer_deleted && removed.provider_deleted);
    assert_clean();

    // Idempotent.
    let again = cleanup().expect("second cleanup");
    assert!(again.was_noop(), "{again}");
}

#[test]
#[ignore = "installs real persistent WFP objects; Windows Administrator only; never in CI"]
fn reapply_replaces_in_one_transaction() {
    cleanup().expect("initial cleanup");
    apply_rules_unchecked(&narrow_rules()).expect("first apply");
    let second = apply_rules_unchecked(&narrow_rules()).expect("second apply");
    assert_eq!(second.replaced.filters_deleted, 2);
    assert_eq!(status().expect("status").filters.len(), 2);
    emergency_unlock(true).expect("unlock");
    assert_clean();
}

#[test]
#[ignore = "installs real persistent WFP objects; Windows Administrator only; never in CI"]
fn half_apply_failure_aborts_and_cleans_up() {
    cleanup().expect("initial cleanup");
    let err = apply_rules_with_fault(&narrow_rules(), 1).expect_err("fault must fail");
    match err {
        GuardError::RolledBack { cause, cleanup } => {
            assert_eq!(*cause, GuardError::Injected);
            assert!(cleanup.expect("cleanup after abort").was_noop());
        }
        other => panic!("unexpected: {other}"),
    }
    assert_clean();
}

#[test]
#[ignore = "installs real persistent WFP objects; Windows Administrator only; never in CI"]
fn abort_before_commit_leaves_nothing() {
    cleanup().expect("initial cleanup");
    let rules = narrow_rules();
    let err = apply_rules_with_fault(&rules, rules.len()).expect_err("fault must fail");
    assert!(matches!(err, GuardError::RolledBack { .. }), "{err}");
    assert_clean();
}

#[test]
#[ignore = "installs real persistent WFP objects; Windows Administrator only; never in CI"]
fn unlock_after_previous_install_restores_clean_state() {
    cleanup().expect("initial cleanup");
    apply_rules_unchecked(&narrow_rules()).expect("apply");
    // Simulate a crashed CLI: no state, a fresh call path, only the fixed keys.
    let report = emergency_unlock(true).expect("unlock");
    assert_eq!(report.filters_deleted, 2);
    assert_clean();
}

#[test]
#[ignore = "installs real persistent WFP objects; Windows Administrator only; never in CI"]
fn failed_reapply_keeps_previous_policy() {
    cleanup().expect("initial cleanup");
    apply_rules_unchecked(&narrow_rules()).expect("first apply");
    let rules = narrow_rules();
    for at in [0, 1, rules.len()] {
        let err = apply_rules_with_fault(&rules, at).expect_err("fault must fail");
        match err {
            GuardError::KeptPrevious { cause } => assert_eq!(*cause, GuardError::Injected),
            other => panic!("unexpected: {other}"),
        }
        let s = status().expect("status");
        assert!(s.provider_present && s.sublayer_present, "{s}");
        assert_eq!(s.filters.len(), 2, "previous policy lost: {s}");
    }
    emergency_unlock(true).expect("unlock");
    assert_clean();
}
