// Scripts feed the actual ServiceCore + ServiceSession, not a mirrored state machine.
#[derive(Debug, Clone, Copy)]
enum ServiceFaultEvent { Connect, Network, Disconnect, RestoreFail, StopBeforeComplete, StopAfterComplete, RestoreAgain, Reconnect, OldOwnerEvent, Status, Check, ExplicitUnlock }
fn require_service(trace: &[ServiceFaultEvent], invariant: &'static str, actual: bool) {
    assert!(actual, "events={trace:?} invariant={invariant} expected=Pass actual=Fail");
}
fn fixed_service_call(core: &mut ProbeFaultCore, conn: &mut crate::core::Connection, next: &mut u64, request: crate::protocol::Request) -> crate::protocol::ResponseLine {
    *next += 1; core.handle(conn, crate::protocol::RequestLine::new(*next, request)).line
}

#[test]
fn fixed_fault_network_disconnect_serial_orders_do_not_revive_a_stopped_owner() {
    use crate::core::NetChangeReport;
    use crate::protocol::{Request, Response};
    for network_first in [false, true] {
        let (mut core, mut conn) = probe_fault_core(0, None, true, true, true);
        let mut id = 2;
        let trace = if network_first { [ServiceFaultEvent::Connect, ServiceFaultEvent::Network, ServiceFaultEvent::Disconnect] }
            else { [ServiceFaultEvent::Connect, ServiceFaultEvent::Disconnect, ServiceFaultEvent::Network] };
        if network_first { require_service(&trace, "connected-network-refresh", matches!(core.on_network_change(), NetChangeReport::Refreshed(_))); }
        let reply = fixed_service_call(&mut core, &mut conn, &mut id, Request::Disconnect);
        require_service(&trace, "disconnect-succeeds", matches!(reply.result, Some(Response::Disconnected { block_kept: true })));
        require_service(&trace, "network-after-disconnect-is-inert", matches!(core.on_network_change(), NetChangeReport::NoSession));
        let h = core.session().host();
        require_service(&trace, "only-admitted-refresh", h.log.iter().filter(|e| *e == "refresh").count() == usize::from(network_first));
        require_service(&trace, "one-start-one-stop-no-network", h.started.len() == 1 && h.log.iter().filter(|e| *e == "stop").count() == 1 && h.fetched.is_empty());
        require_service(&trace, "owner-released-block-kept", h.live_pins.get() == 0 && core.guard().installed && core.guard().unlock_calls == 0);
    }
}

#[test]
fn fixed_fault_pending_disconnect_rejects_refresh_and_new_resources_until_real_recovery() {
    use crate::core::{Connection, ServiceCore, NetChangeReport, fakes::FakeGuard};
    use crate::protocol::{Request, Response, SessionState, PROTOCOL_VERSION};
    let user = standard_user(); let mut host = host_for(&user.sid);
    host.child_observation = Some(crate::diagnostics::ProcessObservation::Running);
    host.stop_results = [Err("fixed restore failure".into()), Err("fixed restore failure".into()), Ok(())].into();
    let mut core = ServiceCore::new(FakeGuard { installed: true, ..Default::default() }, ServiceSession::new(host));
    let mut conn = Connection::with_caller(Some(user)); let mut id = 0;
    let trace = [ServiceFaultEvent::Connect, ServiceFaultEvent::Disconnect, ServiceFaultEvent::RestoreFail, ServiceFaultEvent::Network, ServiceFaultEvent::Status, ServiceFaultEvent::Check, ServiceFaultEvent::RestoreAgain];
    fixed_service_call(&mut core, &mut conn, &mut id, Request::Hello { version: PROTOCOL_VERSION, client: "fixed-fault".into() });
    let connected = fixed_service_call(&mut core, &mut conn, &mut id, Request::Connect { params: params() });
    require_service(&trace, "initial-connect-completed", matches!(connected.result, Some(Response::Connected)));
    require_service(&trace, "first-disconnect-fails", fixed_service_call(&mut core, &mut conn, &mut id, Request::Disconnect).error.is_some());
    require_service(&trace, "pending-network-is-inert", matches!(core.on_network_change(), NetChangeReport::NoSession));
    let status = fixed_service_call(&mut core, &mut conn, &mut id, Request::Status);
    require_service(&trace, "effective-idle-not-healthy", matches!(status.result, Some(Response::Status { status }) if status.session == SessionState::Idle));
    let report = fixed_service_call(&mut core, &mut conn, &mut id, Request::Check { egress: true });
    require_service(&trace, "pending-has-no-probe", matches!(report.result, Some(Response::Check { report }) if report.egress == EgressCheck::NoSession));
    require_service(&trace, "new-connect-refused", fixed_service_call(&mut core, &mut conn, &mut id, Request::Connect { params: params() }).error.is_some());
    require_service(&trace, "second-cleanup-still-fails", fixed_service_call(&mut core, &mut conn, &mut id, Request::Disconnect).error.is_some());
    require_service(&trace, "failed-owner-retained", core.session().host.live_pins.get() == 2 && core.session().cleanup_pending());
    require_service(&trace, "third-cleanup-completes", fixed_service_call(&mut core, &mut conn, &mut id, Request::Disconnect).error.is_none());
    require_service(&trace, "no-recreate-refresh-http-or-unlock", core.session().host.started.len() == 1 && core.session().host.fetched.is_empty() && !core.session().host.log.iter().any(|e| e == "refresh") && core.guard().unlock_calls == 0);
    require_service(&trace, "released-after-completion-only", core.session().host.live_pins.get() == 0 && !core.session().cleanup_pending());
}

#[test]
fn fixed_fault_stop_at_start_completion_boundaries_retries_owner_and_keeps_guard_even_for_unlock_policy() {
    use crate::core::{Connection, ServiceCore, fakes::FakeGuard};
    use crate::protocol::{Request, Response, ErrorCode, PROTOCOL_VERSION, UNLOCK_CONFIRM};
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
    for during_start in [false, true] {
        let admin = elevated_admin(); let mut host = host_for(&admin.sid);
        let flag = Arc::new(AtomicBool::new(false)); host.setup_cancel = Some(flag.clone()); host.stop_during_start = during_start; host.retain_failed_start = true;
        host.stop_results = [Err("fixed restore failure".into()), Err("fixed restore failure".into()), Ok(())].into();
        let mut core = ServiceCore::new(FakeGuard { installed: true, ..Default::default() }, ServiceSession::new(host));
        let mut conn = Connection::with_caller(Some(admin)); let mut id = 0;
        let trace = [ServiceFaultEvent::Connect, if during_start { ServiceFaultEvent::StopBeforeComplete } else { ServiceFaultEvent::StopAfterComplete }, ServiceFaultEvent::RestoreFail, ServiceFaultEvent::RestoreAgain, ServiceFaultEvent::ExplicitUnlock];
        fixed_service_call(&mut core, &mut conn, &mut id, Request::Hello { version: PROTOCOL_VERSION, client: "fixed-fault".into() });
        let start = fixed_service_call(&mut core, &mut conn, &mut id, Request::Connect { params: ConnectParams { unlock_on_exit: true, ..params() } });
        require_service(&trace, "completion-order-respected", if during_start { start.error.is_some_and(|e| e.code == ErrorCode::Failed) } else { matches!(start.result, Some(Response::Connected)) });
        flag.store(true, Ordering::SeqCst);
        for _ in 0..2 {
            let stopped = core.on_stop();
            require_service(&trace, "failed-stop-not-clean", stopped.disconnect_error.is_some() && core.session().cleanup_pending() && core.session().host.live_pins.get() == 2);
            require_service(&trace, "stop-keeps-block", core.guard().installed && core.guard().unlock_calls == 0);
        }
        let stopped = core.on_stop();
        require_service(&trace, "real-third-recovery", stopped.disconnect_error.is_none() && !core.session().cleanup_pending() && core.session().host.live_pins.get() == 0);
        require_service(&trace, "no-start-replay-or-stop-unlock", core.session().host.started.len() == 1 && core.guard().unlock_calls == 0);
        let mut user = Connection::with_caller(Some(standard_user()));
        fixed_service_call(&mut core, &mut user, &mut id, Request::Hello { version: PROTOCOL_VERSION, client: "fixed-fault".into() });
        let denied = fixed_service_call(&mut core, &mut user, &mut id, Request::Unlock { confirm: UNLOCK_CONFIRM.into() });
        require_service(&trace, "unlock-still-requires-original-authority", denied.error.is_some_and(|e| e.code == ErrorCode::ForbiddenNotElevatedAdmin) && core.guard().unlock_calls == 0);
        let explicit = fixed_service_call(&mut core, &mut conn, &mut id, Request::Unlock { confirm: UNLOCK_CONFIRM.into() });
        require_service(&trace, "only-explicit-authorized-unlock", matches!(explicit.result, Some(Response::Unlocked { .. })) && core.guard().unlock_calls == 1);
    }
}

#[test]
fn fixed_fault_multiple_reconnects_ignore_original_owner_before_mutating_backend() {
    use crate::core::{Connection, ServiceCore, fakes::FakeGuard};
    use crate::diagnostics as d;
    use crate::protocol::{Request, Response, PROTOCOL_VERSION};
    use std::sync::{Arc, Mutex};
    for identity in [false, true] {
        let user = standard_user(); let mut host = host_for(&user.sid);
        let mailbox = Arc::new(Mutex::new(None)); host.observation_mailbox = Some(mailbox.clone()); host.child_observation = Some(d::ProcessObservation::Running);
        let mut core = ServiceCore::new_with_instance(FakeGuard { installed: true, ..Default::default() }, ServiceSession::new(host), identity.then(|| d::InstanceId::from_bytes([5; 16])));
        let mut conn = Connection::with_caller(Some(user)); let mut id = 0;
        let trace = [ServiceFaultEvent::Connect, ServiceFaultEvent::Reconnect, ServiceFaultEvent::Reconnect, ServiceFaultEvent::OldOwnerEvent];
        fixed_service_call(&mut core, &mut conn, &mut id, Request::Hello { version: PROTOCOL_VERSION, client: "fixed-fault".into() });
        let connected = fixed_service_call(&mut core, &mut conn, &mut id, Request::Connect { params: params() });
        require_service(&trace, "initial-connect-completed", matches!(connected.result, Some(Response::Connected)));
        let original = d::RunningObservation { owner: core.session().owner.clone().unwrap(), context: core.session().observation_context.clone().unwrap(), process: d::ProcessObservation::Exited,
            tun: d::TunEvidence::RecordedReady, dns: d::DnsEvidence::RecordedApplied, tun_cleanup: true, dns_cleanup: true };
        for _ in 0..2 {
            let disconnected = fixed_service_call(&mut core, &mut conn, &mut id, Request::Disconnect);
            require_service(&trace, "disconnect-completed", matches!(disconnected.result, Some(Response::Disconnected { block_kept: true })));
            let connected = fixed_service_call(&mut core, &mut conn, &mut id, Request::Connect { params: params() });
            require_service(&trace, "reconnect-completed", matches!(connected.result, Some(Response::Connected)));
        }
        require_service(&trace, "new-epoch-and-generation", core.session().observation_context.as_ref().is_some_and(|current| !current.same(&original.context) && current.stamp.as_ref().map(|s| s.generation) == identity.then_some(5)));
        let revision = core.revision(); let owner = core.session().owner.clone().unwrap(); let target = core.session().probe_target.clone();
        *mailbox.lock().unwrap() = Some(original);
        for _ in 0..2 { fixed_service_call(&mut core, &mut conn, &mut id, Request::Diagnose); }
        require_service(&trace, "old-event-cannot-change-current-facts", core.revision() == revision && core.session().is_running() && !core.session().cleanup_pending() && core.session().owner.as_ref().is_some_and(|k| k.same(&owner)) && core.session().probe_target == target);
        require_service(&trace, "no-old-event-side-effects", core.session().host.fetched.is_empty() && core.guard().unlock_calls == 0 && core.session().host.started.len() == 3 && core.session().host.live_pins.get() == 2);
        *mailbox.lock().unwrap() = None;
    }
}
