//! Offline P0-2 contract checks. Only the fake modules below are linked.
//! Production consumers do not include this example or the test contracts.
#![forbid(unsafe_code)]

use std::ffi::OsString;
use std::process::ExitCode;

#[path = "../src/pktmon_capability.rs"]
mod pktmon_capability;
#[path = "../src/pktmon_contract.rs"]
mod pktmon_contract;
#[path = "../src/provider_witness_contract.rs"]
mod provider_witness_contract;

fn checks() {
    use pktmon_capability::{classify_initialize_lookup, LookupResult, PktmonCapability};
    use pktmon_contract::{
        capability_tests as lookup, module_owner_lifecycle_tests as owner, tests as helper,
    };
    use provider_witness_contract::tests as witness;
    assert_eq!(
        classify_initialize_lookup(LookupResult::AccessDenied),
        PktmonCapability::Unknown
    );

    // Call the actual unit fixtures. They assert both success and rejection
    // against the single PathWitness evaluator, including the fake I/O counts.
    witness::s24_local_remote_peer_and_stale_evidence_are_rejected();
    witness::w1_provider_independent_socket_receipt_and_boundary_complete();
    witness::w1b_tcp_udp_native_families_and_mapped_v4_witnesses_complete();
    witness::w1c_mapped_wildcard_and_mixed_address_families_are_rejected();
    witness::w2_each_missing_leg_stays_incomplete();
    witness::w2b_stale_replay_and_inactive_attempt_context_never_complete();
    witness::w2c_unordered_or_stale_trace_cannot_complete_a_candidate();
    witness::w2d_a_trace_for_another_socket_cannot_back_a_complete_candidate();
    witness::w2e_cancel_after_first_io_remains_in_the_trace();
    witness::w2c_fake_gate_refuses_io_until_ready_and_after_cancel_or_timeout();
    witness::w3_ready_ack_must_match_reserved_filter_before_post_io();
    witness::w4_post_io_observation_must_be_same_socket_and_actual_concrete_flow();
    witness::w5_receipt_binds_attempt_challenge_target_transport_and_independent_source();
    witness::w6_aggregate_etw_or_unknown_are_not_same_flow_boundary_evidence();
    witness::proxy_upstream_cannot_witness_client_even_when_endpoint_accepts();
    witness::w7_flow_boundary_requires_independent_same_socket_bidirectional_no_loss_samples();
    witness::w8_aggregate_matching_payload_bytes_still_cannot_replace_flow_correlation();
    witness::w9_evidence_must_be_causally_ordered_and_local_unicast();
    lookup::missing_initialize_rejects_without_legacy_fallback_or_later_calls();
    lookup::present_initialize_is_only_an_export_observation();
    lookup::unavailable_module_and_unknown_resolution_fail_closed();
    owner::acquisition_failure_has_no_lookup_or_release();
    owner::explicit_success_releases_one_owned_reference();
    owner::explicit_release_failure_stays_pending_without_drop_retry();
    owner::ordinary_scope_drop_is_one_best_effort_attempt_without_receipt();
    helper::f1_bytes_needed_then_rows_projects_all_source_ids();
    helper::s23_projection_rejects_ambiguous_or_inconsistent_rows();
    helper::f2_api_failures_are_preserved();
    helper::f3_empty_or_over_cap_capacity_is_rejected_before_allocation();
    helper::f4_missing_guid_and_partial_conversion_remain_unknown();
    helper::f5_owned_projection_survives_buffer_overwrite_and_drop();
    helper::f6_only_luid_conversion_is_observed_not_path_confirmation();
    helper::f7_close_or_zero_callbacks_do_not_release_before_wait_and_job_empty();
    helper::s22_terminal_observations_latch_and_reject_regression();
    helper::f8_channel_requires_one_complete_matching_message_and_successful_exit();
    helper::f9_capacity_does_not_validate_malformed_layout();
    helper::f11_invalid_socket_tuples_reject();
    helper::s19_mapped_wildcard_and_mixed_mapped_native_tuples_reject();
}

const PASS: &str = r#"{"mode":"SYNTHETIC","self_check":"PASS","live":"NOT_RUN","p0_2":"HOLD"}"#;
const FAIL: &str = r#"{"mode":"SYNTHETIC","self_check":"FAIL","live":"NOT_RUN","p0_2":"HOLD"}"#;
const INVALID: &str =
    r#"{"mode":"SYNTHETIC","self_check":"INVALID_ARGUMENTS","live":"NOT_RUN","p0_2":"HOLD"}"#;

fn run(args: impl Iterator<Item = OsString>, suite: fn()) -> (u8, &'static str) {
    if !args.eq([OsString::from("--self-check")]) {
        return (2, INVALID);
    }
    match std::panic::catch_unwind(suite) {
        Ok(()) => (0, PASS),
        Err(_) => (1, FAIL),
    }
}

fn main() -> ExitCode {
    // Suppress fixture assertion payloads only in this standalone process.
    std::panic::set_hook(Box::new(|_| {}));
    let (code, report) = run(std::env::args_os().skip(1), checks);
    println!("{report}");
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn successful_self_check_is_still_live_not_run_and_hold() {
        let result = run([OsString::from("--self-check")].into_iter(), checks);
        assert_eq!(result, (0, PASS));
        assert!(result.1.contains(r#""live":"NOT_RUN""#));
        assert!(result.1.contains(r#""p0_2":"HOLD""#));
    }

    #[test]
    fn bad_arguments_do_not_run_checks_or_echo_inputs() {
        for args in [
            vec![],
            vec!["--live"],
            vec!["--self-check", "private-fixture"],
        ] {
            assert_eq!(
                run(args.into_iter().map(OsString::from), || panic!()),
                (2, INVALID)
            );
        }
    }

    #[test]
    fn broken_fixture_returns_only_a_fixed_failure() {
        assert_eq!(
            run([OsString::from("--self-check")].into_iter(), || panic!(
                "fixture detail"
            )),
            (1, FAIL)
        );
    }
}
