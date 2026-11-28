// Fixed scripts around the real flow. No alternate connection state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FaultEvent { RouteWriteFailed, PartialTunFailed, DnsWriteFailed, PhaseTwoFailed, Restore, ExplicitStop }
fn require_flow(trace: &[FaultEvent], invariant: &'static str, actual: bool) {
    assert!(actual, "events={trace:?} invariant={invariant} expected=Pass actual=Fail");
}
struct ScriptedSteps { failure: FaultEvent, restore_failures: usize, restores: usize }
impl TunSteps for ScriptedSteps {
    fn start_tun(&mut self) -> Result<u64, String> {
        if matches!(self.failure, FaultEvent::RouteWriteFailed | FaultEvent::PartialTunFailed) { Err("fixed startup failure".into()) } else { Ok(TUN) }
    }
    fn finish_setup(&mut self) -> Result<(), String> {
        if self.failure == FaultEvent::DnsWriteFailed { Err("fixed DNS failure".into()) } else { Ok(()) }
    }
    fn restore(&mut self) -> Result<(), String> {
        self.restores += 1;
        if self.restore_failures > 0 { self.restore_failures -= 1; Err("fixed recovery failure".into()) } else { Ok(()) }
    }
}

#[test]
fn fixed_fault_phase_one_success_then_later_failure_never_unlocks_during_recovery_retries() {
    for failure in [FaultEvent::RouteWriteFailed, FaultEvent::PartialTunFailed, FaultEvent::PhaseTwoFailed, FaultEvent::DnsWriteFailed] {
        let mut guard = FakeGuard::default();
        if failure == FaultEvent::PhaseTwoFailed { guard.fail_apply_at = Some(1); }
        let mut steps = ScriptedSteps { failure, restore_failures: 2, restores: 0 };
        let l = landing("fixture.invalid");
        let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
        let trace = [failure, FaultEvent::Restore, FaultEvent::Restore, FaultEvent::Restore];
        let result = start(&mut guard, &mut steps, &hop, &lan(), Debouncer::default(), &mut |_| {}, &mut |_| {});
        let expected_step = match failure { FaultEvent::DnsWriteFailed => "DNS setup", FaultEvent::PhaseTwoFailed => "guard phase 2", _ => "TUN start" };
        require_flow(&trace, "no-partial-active-session", matches!(result, Err(Outcome::FailedBlockKept { step }) if step == expected_step));
        require_flow(&trace, "phase-one-keeps-block", guard.installed && guard.cleanups == 0);
        require_flow(&trace, "first-recovery-attempted", steps.restores == 1);
        require_flow(&trace, "second-recovery-still-fails", steps.restore().is_err());
        require_flow(&trace, "third-recovery-completes", steps.restore().is_ok() && steps.restores == 3);
        require_flow(&trace, "recovery-does-not-unlock", guard.installed && guard.cleanups == 0);
    }
}

#[test]
fn fixed_fault_explicit_unlock_policy_is_only_applied_after_successful_restore() {
    for failed_restores in [0, 1] {
        let mut guard = FakeGuard::default();
        let mut steps = ScriptedSteps { failure: FaultEvent::ExplicitStop, restore_failures: failed_restores, restores: 0 };
        let l = landing("fixture.invalid"); let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
        let session = start(&mut guard, &mut steps, &hop, &lan(), Debouncer::default(), &mut |_| {}, &mut |_| {}).unwrap();
        let outcome = stop(session, &mut guard, &mut steps, true, Ok(()), &mut |_| {}, &mut |_| {});
        require_flow(&[FaultEvent::ExplicitStop, FaultEvent::Restore], "unlock-only-after-restored",
            if failed_restores == 0 { outcome == Outcome::StoppedUnlocked && guard.cleanups == 1 && !guard.installed }
            else { outcome == Outcome::RestoreFailedBlockKept && guard.cleanups == 0 && guard.installed });
    }
}
