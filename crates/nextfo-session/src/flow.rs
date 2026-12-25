//! The guarded TUN session, shared by `nextfo-cli connect --tun --guard` and
//! (from M5 PR-d2) the NextfoGuard service. Moved from `nextfo-cli`'s
//! `connect_guard` in M5 PR-d1 and split into [`start`] / [`ActiveSession`] /
//! [`stop`] so a caller that does not block (the service) can hold a running
//! session between requests. [`run_guarded`] is the blocking composition
//! the CLI uses.
//!
//! Order (see `docs/policy/m4-wfp.md`, "connect --tun --guard"):
//!
//! 1. Before any TUN / route / DNS change: build a policy from the first
//!    hop's exact IPs / port / protocol plus the physical NIC's private LAN
//!    prefix(es), **without** a TUN permit, and apply it. Public traffic is
//!    blocked from here on.
//! 2. Start routes + the clash-rs TUN and read the TUN LUID.
//! 3. Re-apply the same policy **with** the TUN permit (one WFP transaction;
//!    a failure keeps the phase-1 block, `GuardError::KeptPrevious`).
//! 4. Point DNS at the hijack target. The session is now active.
//! 5. While active, debounced network changes re-detect the LAN and
//!    re-apply the whole policy in one transaction (PR-c `LanReapplier`);
//!    first hop and TUN permit never change; a failure keeps the previous
//!    policy and never unlocks.
//! 6. [`stop`]: restore routes / DNS. By default the block is **kept**
//!    (fail-closed); with `unlock_on_exit` cleanup runs only after routes and
//!    DNS were restored successfully.
//!
//! Every failure is fail-closed: once phase 1 succeeded, no failure path
//! removes the Nextfo filters.

use nextfo_guard::{
    build_policy, ApplyReport, CleanupReport, FirstHopInput, GuardError, GuardInput, GuardPolicy,
};
use nextfo_netwatch::{Debouncer, LanDetector, LanReapplier, PolicyApplier, ReapplyOutcome};

use crate::lan::{LanSelection, MAX_TRANSIENT_REFRESH_FAILURES};
use crate::UNLOCK_COMMAND;

/// Guard engine operations used by a session (real: `nextfo_guard`).
pub trait GuardOps {
    /// Installs `policy` (re-apply is one transaction, `KeptPrevious` on
    /// failure).
    fn apply(&mut self, policy: &GuardPolicy) -> Result<ApplyReport, GuardError>;
    /// Removes every Nextfo WFP object.
    fn cleanup(&mut self) -> Result<CleanupReport, GuardError>;
    /// G-33: whether a previous Nextfo policy is still installed.
    /// Read-only probe for failures that happen before `apply` is
    /// reached, where no `KeptPrevious` error exists to derive it
    /// from. Implementations must answer conservatively (`true`)
    /// when presence cannot be disproven.
    fn previous_block_present(&mut self) -> bool;
}

/// TUN session steps (real: routes + clash-rs + DNS on Windows).
pub trait TunSteps {
    fn network_event(&mut self) {}
    fn begin_refresh(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Only a known transient failure may preserve normal stop semantics.
    fn refresh_retryable(&self) -> bool {
        false
    }
    /// G-16: the kept-previous refresh budget is exhausted; mark the
    /// session invalidated so cleanup runs with the block kept.
    fn invalidate_refresh(&mut self) {}
    /// Called once after a complete successful refresh, including unchanged LAN.
    fn refresh_succeeded(&mut self) {}
    fn validate_refresh(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn validate_refresh_policy(&mut self, _policy: &GuardPolicy) -> Result<(), String> {
        self.validate_refresh()
    }
    /// Revalidates the immutable setup plan immediately before a side effect.
    /// Cleanup never uses this gate: stale setup still owns its recovery ledger.
    fn validate_plan(&mut self, _hop: &FirstHopInput, _lan: &LanSelection) -> Result<(), String> {
        Ok(())
    }
    /// Adds bypass routes, starts the clash-rs TUN, returns the TUN LUID.
    fn start_tun(&mut self) -> Result<u64, String>;
    /// Points the physical NIC DNS at the hijack target.
    fn finish_setup(&mut self) -> Result<(), String>;
    /// A process-only gate at setup boundaries, independent of the active
    /// session's throttled adapter health checks.
    fn check_setup_process(&mut self) -> Result<(), String> {
        self.check_dataplane()
    }
    /// Checks child liveness; mocks without a child are healthy by default.
    fn check_dataplane(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Stops clash-rs and restores routes / DNS. Idempotent.
    fn restore(&mut self) -> Result<(), String>;
}

/// What happened, for the caller and the tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Phase 1 failed: TUN never started, routes / DNS untouched. `kept`
    /// says whether a previous Nextfo policy is still installed.
    Phase1Failed { kept_previous: bool },
    /// A later step failed: routes / DNS restored (or restore error
    /// reported), Nextfo block kept.
    FailedBlockKept { step: &'static str },
    /// Normal exit; block kept (default).
    StoppedBlockKept,
    /// Normal exit with unlock-on-exit; cleanup ran.
    StoppedUnlocked,
    /// Normal exit, but restore failed: block kept even with
    /// unlock-on-exit.
    RestoreFailedBlockKept,
    /// Normal exit, restore ok, unlock-on-exit cleanup failed.
    UnlockFailed,
    /// The wait step failed, but unlock-on-exit cleanup then succeeded.
    /// Exit 1 (the wait failed); the Nextfo block is gone.
    WaitFailedUnlocked,
}

impl Outcome {
    /// CLI exit code.
    pub fn exit_code(&self) -> u8 {
        match self {
            Outcome::StoppedBlockKept | Outcome::StoppedUnlocked => 0,
            _ => 1,
        }
    }

    /// Whether the Nextfo block was removed.
    pub fn unlocked(&self) -> bool {
        matches!(self, Outcome::StoppedUnlocked | Outcome::WaitFailedUnlocked)
    }
}

/// Builds the guard policy (`tun_luid = None` for phase 1).
pub fn assemble_policy(
    first_hop: &FirstHopInput,
    lan: &LanSelection,
    tun_luid: Option<u64>,
) -> Result<GuardPolicy, GuardError> {
    build_policy(&guard_input(first_hop, lan, tun_luid)).map_err(GuardError::from)
}

fn guard_input(first_hop: &FirstHopInput, lan: &LanSelection, tun_luid: Option<u64>) -> GuardInput {
    GuardInput {
        first_hop: first_hop.clone(),
        tun_luid,
        lan: lan.accepted.clone(),
        extra_lan: Vec::new(),
    }
}

/// The only [`PolicyApplier`]: validation runs before the one `apply`
/// transaction, and no cleanup is reachable (S-14: there is deliberately
/// no unchecked re-apply path).
struct CheckedGuardApplier<'a> {
    guard: &'a mut dyn GuardOps,
    validate: &'a mut dyn FnMut(&GuardPolicy) -> Result<(), String>,
}
impl PolicyApplier for CheckedGuardApplier<'_> {
    fn apply_policy(&mut self, policy: &GuardPolicy) -> Result<(), String> {
        (self.validate)(policy)?;
        self.guard
            .apply(policy)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// A session after phase 2 and DNS setup: the TUN is up and the policy with
/// the TUN permit is installed. Holds the input of that policy for LAN
/// re-apply. Dropping it changes nothing (the block stays); end it with
/// [`stop`].
#[derive(Debug)]
pub struct ActiveSession {
    reapplier: LanReapplier,
    /// G-16: consecutive kept-previous refreshes (detector, policy or
    /// apply failures included), reset by any successful refresh.
    consecutive_kept_previous: u32,
}

impl ActiveSession {
    /// The input of the policy currently installed.
    pub fn input(&self) -> &GuardInput {
        self.reapplier.current()
    }

    /// TUN LUID permitted by the installed policy.
    pub fn tun_luid(&self) -> Option<u64> {
        self.reapplier.current().tun_luid
    }

    /// Records a network-change / resume event (debounced).
    pub fn network_event(&mut self, now_ms: u64) {
        self.reapplier.on_event(now_ms);
    }

    /// When a debounced network change can next be acted on.
    pub fn network_deadline(&self) -> Option<u64> {
        self.reapplier.deadline()
    }

    /// Re-detect and re-apply now (the service debounces on its own).
    /// `validate` must approve the candidate policy before it is applied;
    /// a validation failure keeps the previous policy and never unlocks.
    /// This checked path is the only public refresh entry point (S-14).
    pub fn refresh_checked(
        &mut self,
        guard: &mut dyn GuardOps,
        detector: &mut dyn LanDetector,
        validate: &mut dyn FnMut(&GuardPolicy) -> Result<(), String>,
    ) -> ReapplyOutcome {
        self.reapplier
            .reapply_now(detector, &mut CheckedGuardApplier { guard, validate })
    }

    /// Shared service and guarded CLI refresh. Validate the active plan and
    /// reconcile DNS before LAN detection, even for an unchanged LAN.
    pub fn refresh_with_steps(
        &mut self,
        guard: &mut dyn GuardOps,
        detector: &mut dyn LanDetector,
        steps: &mut dyn TunSteps,
    ) -> ReapplyOutcome {
        if let Err(reason) = steps.begin_refresh() {
            return ReapplyOutcome::KeptPrevious { reason };
        }
        let outcome = self.refresh_checked(guard, detector, &mut |policy| {
            steps.validate_refresh_policy(policy)
        });
        match &outcome {
            ReapplyOutcome::Unchanged | ReapplyOutcome::Applied { .. } => {
                self.consecutive_kept_previous = 0;
                steps.refresh_succeeded();
            }
            ReapplyOutcome::KeptPrevious { .. } if steps.refresh_retryable() => {
                // G-16: detector/policy/apply failures count against
                // the same bounded budget as validation transients;
                // they must not keep the stale LAN exception forever.
                self.consecutive_kept_previous = self.consecutive_kept_previous.saturating_add(1);
                if self.consecutive_kept_previous > MAX_TRANSIENT_REFRESH_FAILURES {
                    steps.invalidate_refresh();
                }
            }
            _ => {}
        }
        outcome
    }
}

/// A user-facing line for a re-apply result (no addresses).
pub fn describe_reapply(out: &ReapplyOutcome) -> Option<String> {
    match out {
        ReapplyOutcome::NotDue | ReapplyOutcome::Unchanged => None,
        ReapplyOutcome::Applied { lan } => Some(format!(
            "network changed: LAN exception re-applied ({} prefix(es)); first hop and TUN permit unchanged",
            lan.len()
        )),
        ReapplyOutcome::KeptPrevious { reason } => Some(format!(
            "network changed, but the LAN re-apply failed ({reason}); the previous Nextfo policy is still enforced (fail-closed)"
        )),
    }
}

/// Phases 1 and 2 plus DNS setup. On failure the TUN / routes / DNS are
/// restored and the block is kept; the returned [`Outcome`] says why.
pub fn start(
    guard: &mut dyn GuardOps,
    steps: &mut dyn TunSteps,
    first_hop: &FirstHopInput,
    lan: &LanSelection,
    debouncer: Debouncer,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Result<ActiveSession, Outcome> {
    // G-33: failures before `apply` cannot derive kept_previous from
    // a KeptPrevious error; probe instead of hardcoding false, which
    // told the user no block remained while a previous one was still
    // installed (and suppressed the unlock hint).
    let phase1_failed = |guard: &mut dyn GuardOps, warn: &mut dyn FnMut(String)| {
        let kept_previous = guard.previous_block_present();
        if kept_previous {
            warn(format!(
                "a previous Nextfo block is still installed. Remove it with: {UNLOCK_COMMAND}"
            ));
        }
        Outcome::Phase1Failed { kept_previous }
    };
    if let Err(why) = steps.validate_plan(first_hop, lan) {
        warn(why);
        return Err(phase1_failed(guard, warn));
    }
    // Phase 1: block before any TUN / route / DNS change.
    let phase1 = match assemble_policy(first_hop, lan, None) {
        Ok(p) => p,
        Err(e) => {
            warn(format!("guard policy rejected; TUN not started: {e}"));
            return Err(phase1_failed(guard, warn));
        }
    };
    match guard.apply(&phase1) {
        Ok(report) => say(format!(
            "guard phase 1: {} filter(s) installed (first hop, LAN, DHCP; no TUN permit yet; public traffic blocked)",
            report.filters_added
        )),
        Err(e) => {
            let kept_previous = matches!(e, GuardError::KeptPrevious { .. });
            warn(format!("guard phase 1 failed; TUN not started: {e}"));
            if kept_previous {
                warn(format!(
                    "a previous Nextfo block is still installed. Remove it with: {UNLOCK_COMMAND}"
                ));
            }
            return Err(Outcome::Phase1Failed { kept_previous });
        }
    }

    let fail = |steps: &mut dyn TunSteps,
                warn: &mut dyn FnMut(String),
                step: &'static str,
                why: String| {
        warn(format!("{step} failed: {why}"));
        if let Err(rest) = steps.restore() {
            warn(format!("failed to restore routes/DNS: {rest}"));
        }
        warn(format!(
            "the Nextfo WFP block is KEPT (fail-closed). Remove it with: {UNLOCK_COMMAND}"
        ));
        Outcome::FailedBlockKept { step }
    };

    let luid = match steps.start_tun() {
        Ok(luid) => luid,
        Err(why) => return Err(fail(steps, warn, "TUN start", why)),
    };

    // Phase 2: same policy plus the TUN permit, one transaction.
    if let Err(why) = steps.validate_plan(first_hop, lan) {
        return Err(fail(steps, warn, "plan validation", why));
    }
    let phase2 = match assemble_policy(first_hop, lan, Some(luid)) {
        Ok(p) => p,
        Err(e) => return Err(fail(steps, warn, "guard phase 2", e.to_string())),
    };
    let require_live = |steps: &mut dyn TunSteps, warn: &mut dyn FnMut(String)| {
        steps
            .check_setup_process()
            .map_err(|why| fail(steps, warn, "dataplane liveness", why))
    };
    require_live(steps, warn)?;
    match guard.apply(&phase2) {
        Ok(report) => say(format!(
            "guard phase 2: {} filter(s) installed (TUN permitted by LUID)",
            report.filters_added
        )),
        Err(e) => return Err(fail(steps, warn, "guard phase 2", e.to_string())),
    }

    if let Err(why) = steps.validate_plan(first_hop, lan) {
        return Err(fail(steps, warn, "plan validation", why));
    }
    require_live(steps, warn)?;
    if let Err(why) = steps.finish_setup() {
        return Err(fail(steps, warn, "DNS setup", why));
    }
    require_live(steps, warn)?;
    Ok(ActiveSession {
        reapplier: LanReapplier::new(guard_input(first_hop, lan, Some(luid)), debouncer),
        consecutive_kept_previous: 0,
    })
}

/// Ends an active session: restore routes / DNS, then unlock only if
/// `unlock_on_exit` and the restore succeeded. `waited` is the result of
/// whatever kept the session alive (Ctrl+C wait, or `Ok` for a service
/// disconnect). The service's stop / shutdown path passes
/// `unlock_on_exit = false` unconditionally.
pub fn stop(
    session: ActiveSession,
    guard: &mut dyn GuardOps,
    steps: &mut dyn TunSteps,
    unlock_on_exit: bool,
    waited: Result<(), String>,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Outcome {
    let mut after_restore = |_| Ok(());
    let mut callbacks = StopCallbacks {
        after_restore: &mut after_restore,
        say,
        warn,
    };
    stop_with_post_restore(
        Some(session),
        guard,
        steps,
        unlock_on_exit,
        waited,
        &mut callbacks,
    )
}

/// Independent TUN restore retry entry (G-3): re-runs route/DNS restore
/// without an [`ActiveSession`], for a caller whose earlier [`stop`]
/// reported [`Outcome::RestoreFailedBlockKept`] (or whose session
/// object is already gone) and who still holds the [`TunSteps`] owner
/// with its recovery ledger. Same fail-closed semantics as [`stop`]:
/// the block is kept unless `unlock_on_exit` and the restore succeeds;
/// `guard unlock` alone never restores DNS or routes.
///
/// Wiring point: a CLI/service "retry restore" command should call
/// this with the retained steps owner instead of telling the user to
/// unlock first. When no owner survives (process death), the ledger
/// is gone and only the dataplane orphan recovery
/// (`recover_orphaned_tun_state`) can clean the exact-match leftovers.
pub fn retry_restore(
    guard: &mut dyn GuardOps,
    steps: &mut dyn TunSteps,
    unlock_on_exit: bool,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Outcome {
    let mut after_restore = |_| Ok(());
    let mut callbacks = StopCallbacks {
        after_restore: &mut after_restore,
        say,
        warn,
    };
    stop_with_post_restore(None, guard, steps, unlock_on_exit, Ok(()), &mut callbacks)
}

struct StopCallbacks<'a> {
    after_restore: &'a mut dyn FnMut(bool) -> Result<(), String>,
    say: &'a mut dyn FnMut(String),
    warn: &'a mut dyn FnMut(String),
}

fn stop_with_post_restore(
    session: Option<ActiveSession>,
    guard: &mut dyn GuardOps,
    steps: &mut dyn TunSteps,
    unlock_on_exit: bool,
    waited: Result<(), String>,
    callbacks: &mut StopCallbacks<'_>,
) -> Outcome {
    drop(session);
    if let Err(why) = &waited {
        (callbacks.warn)(why.clone());
    }
    let restore = steps.restore();
    if let Err(why) = &restore {
        (callbacks.warn)(format!("failed to restore routes and DNS: {why}"));
        (callbacks.warn)(
            "the DNS hijack and bypass routes may still be installed: retry \
             stopping with the same physical adapter present before unlocking, \
             because `guard unlock` only removes WFP filters and does not \
             restore DNS or routes."
                .into(),
        );
        (callbacks.warn)(format!(
            "the Nextfo WFP block is KEPT (fail-closed). Remove it with: {UNLOCK_COMMAND}"
        ));
    }
    if let Err(why) = (callbacks.after_restore)(restore.is_ok()) {
        (callbacks.warn)(why);
        (callbacks.warn)(format!(
            "network-change notification cleanup is unresolved; the Nextfo WFP block is KEPT (fail-closed). Remove it with: {UNLOCK_COMMAND}"
        ));
        return if restore.is_err() {
            Outcome::RestoreFailedBlockKept
        } else {
            Outcome::FailedBlockKept {
                step: "network notification cleanup",
            }
        };
    }
    if restore.is_err() {
        return Outcome::RestoreFailedBlockKept;
    }
    (callbacks.say)(
        "stopped; TUN, routes, and DNS restored; temporary clash-rs profile deleted.".into(),
    );

    if unlock_on_exit {
        match guard.cleanup() {
            Ok(report) => {
                (callbacks.say)(format!(
                    "--unlock-on-exit: {report}. Protection is OFF: public traffic is no longer blocked."
                ));
                if waited.is_err() {
                    (callbacks.say)(
                        "the wait step failed, but the Nextfo WFP block was unlocked.".into(),
                    );
                    Outcome::WaitFailedUnlocked
                } else {
                    Outcome::StoppedUnlocked
                }
            }
            Err(e) => {
                (callbacks.warn)(format!(
                    "--unlock-on-exit cleanup failed: {e}. The block may still be installed; run: {UNLOCK_COMMAND}"
                ));
                Outcome::UnlockFailed
            }
        }
    } else {
        (callbacks.say)(format!(
            "the Nextfo WFP block is KEPT (fail-closed): public traffic stays blocked. Remove it with: {UNLOCK_COMMAND}"
        ));
        if waited.is_err() {
            Outcome::FailedBlockKept { step: "wait" }
        } else {
            Outcome::StoppedBlockKept
        }
    }
}

/// What a blocking waiter can do with the running session.
pub trait LiveLan {
    /// Checks the dataplane process; errors end the session with protection kept.
    fn check_dataplane(&mut self) -> Result<(), String>;
    /// Records a network-change / resume event.
    fn network_event(&mut self, now_ms: u64);
    /// Next time [`poll`](Self::poll) can act.
    fn deadline(&self) -> Option<u64>;
    /// Re-detect + re-apply if a debounced change is due.
    fn poll(&mut self, now_ms: u64) -> ReapplyOutcome;
}

struct Live<'a> {
    steps: &'a mut dyn TunSteps,
    dataplane_failed: &'a mut bool,
    session: &'a mut ActiveSession,
    guard: &'a mut dyn GuardOps,
    detector: &'a mut dyn LanDetector,
}

impl LiveLan for Live<'_> {
    fn check_dataplane(&mut self) -> Result<(), String> {
        let result = self.steps.check_dataplane();
        if result.is_err() {
            *self.dataplane_failed = true;
        }
        result
    }
    fn network_event(&mut self, now_ms: u64) {
        self.steps.network_event();
        self.session.network_event(now_ms);
    }
    fn deadline(&self) -> Option<u64> {
        self.session.network_deadline()
    }
    fn poll(&mut self, now_ms: u64) -> ReapplyOutcome {
        if !self.session.reapplier.take_due(now_ms) {
            return ReapplyOutcome::NotDue;
        }
        // CLI setup has already ended. Give one refresh a shared helper
        // deadline, preserving any enclosing cancellation context.
        #[cfg(windows)]
        let _scope = nextfo_dataplane::windows_helper::enter_context(
            nextfo_dataplane::windows_helper::current_context(),
        );
        let outcome = self
            .session
            .refresh_with_steps(self.guard, self.detector, self.steps);
        if matches!(outcome, ReapplyOutcome::KeptPrevious { .. }) {
            if self.steps.refresh_retryable() {
                // G-16: the consumed event must not be the last retry;
                // re-arm the debounce so the refresh is retried on a
                // timer even without another network event.
                self.session.network_event(now_ms);
            } else {
                *self.dataplane_failed = true;
            }
        }
        outcome
    }
}

/// Blocking composition for the CLI: [`start`], `wait` (Ctrl+C plus
/// network events through [`LiveLan`]), [`stop`].
#[allow(clippy::too_many_arguments)]
pub fn run_guarded(
    guard: &mut dyn GuardOps,
    steps: &mut dyn TunSteps,
    detector: &mut dyn LanDetector,
    wait: &mut dyn FnMut(&mut dyn LiveLan) -> Result<(), String>,
    first_hop: &FirstHopInput,
    lan: &LanSelection,
    unlock_on_exit: bool,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Outcome {
    run_guarded_with_post_restore(
        guard,
        steps,
        detector,
        wait,
        first_hop,
        lan,
        unlock_on_exit,
        &mut |_| Ok(()),
        say,
        warn,
    )
}

/// Blocking guarded composition with a cleanup barrier after route/DNS
/// restoration has been attempted and before `unlock_on_exit` can run.
#[allow(clippy::too_many_arguments)]
pub fn run_guarded_with_post_restore(
    guard: &mut dyn GuardOps,
    steps: &mut dyn TunSteps,
    detector: &mut dyn LanDetector,
    wait: &mut dyn FnMut(&mut dyn LiveLan) -> Result<(), String>,
    first_hop: &FirstHopInput,
    lan: &LanSelection,
    unlock_on_exit: bool,
    after_restore: &mut dyn FnMut(bool) -> Result<(), String>,
    say: &mut dyn FnMut(String),
    warn: &mut dyn FnMut(String),
) -> Outcome {
    let mut session = match start(
        guard,
        steps,
        first_hop,
        lan,
        Debouncer::default(),
        say,
        warn,
    ) {
        Ok(s) => s,
        Err(out) => return out,
    };
    let mut dataplane_failed = false;
    let mut waited = wait(&mut Live {
        steps,
        dataplane_failed: &mut dataplane_failed,
        session: &mut session,
        guard,
        detector,
    });
    // Ctrl+C may arrive between a liveness poll and the receive completing.
    // Recheck before treating that stop as permission to unlock.
    if waited.is_ok() {
        if let Err(why) = steps.check_dataplane() {
            dataplane_failed = true;
            waited = Err(why);
        }
    }
    let mut callbacks = StopCallbacks {
        after_restore,
        say,
        warn,
    };
    stop_with_post_restore(
        Some(session),
        guard,
        steps,
        unlock_on_exit && !dataplane_failed,
        waited,
        &mut callbacks,
    )
}

#[cfg(test)]
mod tests {
    include!("flow_plan_tests.rs");
    include!("flow_fault_tests.rs");
    include!("flow_seed_tests.rs");
    use super::*;
    use crate::hop::first_hop_input;
    use crate::hop::fixtures::{hy2_front, ip, landing};
    use crate::lan::{select_lan, StaticLan};
    use nextfo_guard::rules::{generate_rules, RuleKind};
    use nextfo_guard::{HopRole, Transport, TunPermit};
    use std::cell::RefCell;
    use std::net::IpAddr;
    use std::rc::Rc;

    const TUN: u64 = 0x0011_2233;

    // ---------- policy assembly ----------

    fn lan() -> LanSelection {
        select_lan(&StaticLan(vec![(ip("192.168.50.23"), 24)]))
    }

    #[test]
    fn single_hop_policy_permits_only_the_landing() {
        let l = landing("example.com");
        let hop = first_hop_input(&l, &[ip("203.0.113.10"), ip("203.0.113.11")], None);
        assert_eq!(hop.role, HopRole::Landing);
        let p = assemble_policy(&hop, &lan(), None).unwrap();
        assert_eq!(
            p.first_hop_addrs,
            vec![ip("203.0.113.10"), ip("203.0.113.11")]
        );
        assert_eq!(p.port, 443);
        assert_eq!(p.transport, Transport::Tcp);
        assert_eq!(p.tun, TunPermit::Pending);
        assert_eq!(p.lan.len(), 1);
        let p2 = assemble_policy(&hop, &lan(), Some(TUN)).unwrap();
        assert_eq!(p2.tun, TunPermit::Luid(TUN));
    }

    #[test]
    fn two_hop_policy_permits_only_the_front() {
        let l = landing("203.0.113.20");
        let f = hy2_front("example.com", None);
        let front_ips = [ip("203.0.113.30")];
        let hop = first_hop_input(&l, &[ip("203.0.113.20")], Some((&f, &front_ips)));
        assert_eq!(hop.role, HopRole::Front);
        let p = assemble_policy(&hop, &lan(), Some(TUN)).unwrap();
        assert_eq!(p.first_hop_addrs, vec![ip("203.0.113.30")]);
        assert_eq!(p.port, 8443);
        assert_eq!(p.transport, Transport::Udp);
        let rules = generate_rules(&p);
        let first_hop: Vec<_> = rules
            .iter()
            .filter(|r| r.kind == RuleKind::FirstHop)
            .collect();
        assert!(!first_hop.is_empty());
        for r in &first_hop {
            assert!(r.label.starts_with("front-"), "{}", r.label);
        }
        // The landing address is never permitted directly.
        let text = nextfo_guard::audit_lines(&rules, nextfo_guard::Redaction::None).join("\n");
        assert!(!text.contains("203.0.113.20"), "{text}");
    }

    #[test]
    fn unresolved_domain_is_rejected() {
        let l = landing("example.com");
        let hop = first_hop_input(&l, &[], None);
        assert!(matches!(
            assemble_policy(&hop, &lan(), None),
            Err(GuardError::Policy(
                nextfo_guard::PolicyError::UnresolvedDomain
            ))
        ));
    }

    // ---------- two-phase flow ----------

    #[derive(Default)]
    struct FakeGuard {
        applied: Vec<TunPermit>,
        policies: Vec<GuardPolicy>,
        installed: bool,
        fail_apply_at: Option<usize>,
        fail_kept_previous: bool,
        fail_cleanup: bool,
        cleanups: usize,
        log: Vec<&'static str>,
        shared_trace: Rc<RefCell<Vec<&'static str>>>,
    }

    impl GuardOps for FakeGuard {
        fn apply(&mut self, policy: &GuardPolicy) -> Result<ApplyReport, GuardError> {
            self.log.push("apply");
            self.shared_trace.borrow_mut().push("guard_apply");
            let n = self.applied.len();
            self.applied.push(policy.tun);
            self.policies.push(policy.clone());
            if self.fail_apply_at == Some(n) {
                let cause = Box::new(GuardError::Injected);
                return Err(if self.installed || self.fail_kept_previous {
                    GuardError::KeptPrevious { cause }
                } else {
                    GuardError::RolledBack {
                        cause,
                        cleanup: Ok(CleanupReport::default()),
                    }
                });
            }
            self.installed = true;
            Ok(ApplyReport {
                replaced: CleanupReport::default(),
                filters_added: 10,
            })
        }
        fn cleanup(&mut self) -> Result<CleanupReport, GuardError> {
            self.log.push("cleanup");
            self.shared_trace.borrow_mut().push("guard_cleanup");
            self.cleanups += 1;
            if self.fail_cleanup {
                return Err(GuardError::Injected);
            }
            self.installed = false;
            Ok(CleanupReport::default())
        }
        fn previous_block_present(&mut self) -> bool {
            self.installed || self.fail_kept_previous
        }
    }

    #[derive(Default)]
    struct FakeSteps {
        fail: Option<&'static str>,
        shared: Rc<RefCell<Vec<&'static str>>>,
        tun_up: bool,
    }

    impl FakeSteps {
        fn log(&self) -> Vec<&'static str> {
            self.shared.borrow().clone()
        }
        fn step(&mut self, name: &'static str) -> Result<(), String> {
            self.shared.borrow_mut().push(name);
            if self.fail == Some(name) {
                Err(format!("{name} broke"))
            } else {
                Ok(())
            }
        }
    }

    impl TunSteps for FakeSteps {
        fn check_setup_process(&mut self) -> Result<(), String> {
            // The injected "check_dataplane" fault belongs to the wait
            // phase. Setup faults use the phase-counting fixture below.
            self.tun_up
                .then_some(())
                .ok_or_else(|| "not started".into())
        }
        fn refresh_retryable(&self) -> bool {
            self.fail != Some("fatal_refresh")
        }
        fn begin_refresh(&mut self) -> Result<(), String> {
            if self.fail == Some("fatal_refresh") {
                return self.step("fatal_refresh");
            }
            self.step("refresh")
        }
        fn check_dataplane(&mut self) -> Result<(), String> {
            self.step("check_dataplane")
        }
        fn start_tun(&mut self) -> Result<u64, String> {
            self.step("start_tun")?;
            self.tun_up = true;
            Ok(TUN)
        }
        fn finish_setup(&mut self) -> Result<(), String> {
            self.step("finish_setup")
        }
        fn restore(&mut self) -> Result<(), String> {
            self.tun_up = false;
            self.step("restore")
        }
    }

    struct NoDetector;
    impl LanDetector for NoDetector {
        fn detect(&mut self) -> Result<Vec<(IpAddr, u8)>, String> {
            Err("not used".into())
        }
    }

    fn run(guard: &mut FakeGuard, steps: &mut FakeSteps, unlock: bool) -> (Outcome, Vec<String>) {
        let log = steps.shared.clone();
        let fail = steps.fail;
        let mut wait = move |_live: &mut dyn LiveLan| -> Result<(), String> {
            log.borrow_mut().push("wait");
            if fail == Some("wait") {
                Err("wait broke".into())
            } else {
                Ok(())
            }
        };
        run_with(guard, steps, &mut NoDetector, &mut wait, unlock)
    }

    #[test]
    fn retry_restore_is_independent_of_the_session_object() {
        // G-3: after a failed stop the caller still holds the steps
        // owner; retry_restore re-runs restore without an
        // ActiveSession and keeps the block until restore succeeds.
        let mut guard = FakeGuard::default();
        let mut steps = FakeSteps {
            fail: Some("restore"),
            ..Default::default()
        };
        let mut lines = Vec::new();
        let mut errs = Vec::new();
        let out = retry_restore(
            &mut guard,
            &mut steps,
            true,
            &mut |s| lines.push(s),
            &mut |s| errs.push(s),
        );
        assert_eq!(out, Outcome::RestoreFailedBlockKept);
        assert_eq!(guard.cleanups, 0, "no unlock while restore fails");

        steps.fail = None;
        let out = retry_restore(
            &mut guard,
            &mut steps,
            true,
            &mut |s| lines.push(s),
            &mut |s| errs.push(s),
        );
        assert_eq!(out, Outcome::StoppedUnlocked);
        assert_eq!(guard.cleanups, 1);
    }

    fn run_with(
        guard: &mut FakeGuard,
        steps: &mut FakeSteps,
        detector: &mut dyn LanDetector,
        wait: &mut dyn FnMut(&mut dyn LiveLan) -> Result<(), String>,
        unlock: bool,
    ) -> (Outcome, Vec<String>) {
        let l = landing("203.0.113.10");
        let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
        let mut lines = Vec::new();
        let mut errs = Vec::new();
        let out = run_guarded(
            guard,
            steps,
            detector,
            wait,
            &hop,
            &lan(),
            unlock,
            &mut |s| lines.push(s),
            &mut |s| errs.push(s),
        );
        lines.extend(errs);
        (out, lines)
    }

    fn run_with_post_restore(
        guard: &mut FakeGuard,
        steps: &mut FakeSteps,
        detector: &mut dyn LanDetector,
        wait: &mut dyn FnMut(&mut dyn LiveLan) -> Result<(), String>,
        unlock: bool,
        after_restore: &mut dyn FnMut(bool) -> Result<(), String>,
    ) -> (Outcome, Vec<String>) {
        let l = landing("203.0.113.10");
        let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
        let mut lines = Vec::new();
        let mut errs = Vec::new();
        let out = run_guarded_with_post_restore(
            guard,
            steps,
            detector,
            wait,
            &hop,
            &lan(),
            unlock,
            after_restore,
            &mut |s| lines.push(s),
            &mut |s| errs.push(s),
        );
        lines.extend(errs);
        (out, lines)
    }

    #[test]
    fn startup_exit_cannot_publish_a_dead_session_or_advance_the_next_phase() {
        struct Startup {
            fail_at: usize,
            checks: usize,
            dns: usize,
            restored: usize,
        }
        impl TunSteps for Startup {
            fn start_tun(&mut self) -> Result<u64, String> {
                Ok(TUN)
            }
            fn check_dataplane(&mut self) -> Result<(), String> {
                self.checks += 1;
                if self.checks == self.fail_at {
                    Err("process unavailable".into())
                } else {
                    Ok(())
                }
            }
            fn finish_setup(&mut self) -> Result<(), String> {
                self.dns += 1;
                Ok(())
            }
            fn restore(&mut self) -> Result<(), String> {
                self.restored += 1;
                Ok(())
            }
        }
        let fixture = std::net::Ipv4Addr::from([192, 0, 2, 10]);
        let hop = first_hop_input(&landing("fixture.invalid"), &[fixture.into()], None);
        for fail_at in 1..=3 {
            let mut g = FakeGuard::default();
            let mut s = Startup {
                fail_at,
                checks: 0,
                dns: 0,
                restored: 0,
            };
            let result = start(
                &mut g,
                &mut s,
                &hop,
                &lan(),
                Debouncer::default(),
                &mut |_| {},
                &mut |_| {},
            );
            assert!(matches!(
                result,
                Err(Outcome::FailedBlockKept {
                    step: "dataplane liveness"
                })
            ));
            assert_eq!(g.applied.len(), if fail_at == 1 { 1 } else { 2 });
            assert_eq!(s.dns, usize::from(fail_at == 3));
            assert_eq!((s.checks, s.restored, g.cleanups), (fail_at, 1, 0));
            assert!(g.installed);
        }
    }

    #[test]
    fn happy_path_applies_block_before_tun_then_tun_permit() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps::default();
        let (out, lines) = run(&mut g, &mut s, false);
        assert_eq!(out, Outcome::StoppedBlockKept);
        assert_eq!(out.exit_code(), 0);
        assert_eq!(g.applied, vec![TunPermit::Pending, TunPermit::Luid(TUN)]);
        assert_eq!(
            s.log(),
            vec![
                "start_tun",
                "finish_setup",
                "wait",
                "check_dataplane",
                "restore"
            ]
        );
        assert_eq!(g.cleanups, 0, "default exit keeps the block");
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains(UNLOCK_COMMAND), "{text}");
        assert!(text.contains("KEPT"), "{text}");
    }

    #[test]
    fn unlock_on_exit_cleans_up_only_after_restore() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps::default();
        let (out, _) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::StoppedUnlocked);
        assert_eq!(out.exit_code(), 0);
        assert_eq!(g.cleanups, 1);
        assert!(!g.installed);
        assert_eq!(s.log().last().copied(), Some("restore"));
        assert!(!s.tun_up);
    }

    #[test]
    fn post_restore_barrier_precedes_unlock_and_failure_keeps_block() {
        let trace = Rc::new(RefCell::new(Vec::new()));
        let mut guard = FakeGuard {
            shared_trace: trace.clone(),
            ..Default::default()
        };
        let mut steps = FakeSteps {
            shared: trace.clone(),
            ..Default::default()
        };
        let mut wait = |_live: &mut dyn LiveLan| Ok(());
        let mut barrier_called = false;
        let (out, _) = run_with_post_restore(
            &mut guard,
            &mut steps,
            &mut NoDetector,
            &mut wait,
            true,
            &mut |restored| {
                barrier_called = true;
                assert!(restored);
                assert_eq!(trace.borrow().last().copied(), Some("restore"));
                Err("synthetic cancellation unresolved".into())
            },
        );
        assert!(barrier_called);
        assert_eq!(
            out,
            Outcome::FailedBlockKept {
                step: "network notification cleanup"
            }
        );
        assert_eq!(out.exit_code(), 1);
        assert_eq!(guard.cleanups, 0);
        assert!(guard.installed);
    }

    #[test]
    fn successful_post_restore_barrier_precedes_unlock() {
        let trace = Rc::new(RefCell::new(Vec::new()));
        let mut guard = FakeGuard {
            shared_trace: trace.clone(),
            ..Default::default()
        };
        let mut steps = FakeSteps {
            shared: trace.clone(),
            ..Default::default()
        };
        let mut wait = |_live: &mut dyn LiveLan| Ok(());
        let (out, _) = run_with_post_restore(
            &mut guard,
            &mut steps,
            &mut NoDetector,
            &mut wait,
            true,
            &mut |restored| {
                assert!(restored);
                trace.borrow_mut().push("notifier_cancel");
                Ok(())
            },
        );
        assert_eq!(out, Outcome::StoppedUnlocked);
        let trace = trace.borrow();
        let restore = trace.iter().position(|entry| *entry == "restore").unwrap();
        let cancel = trace
            .iter()
            .position(|entry| *entry == "notifier_cancel")
            .unwrap();
        let unlock = trace
            .iter()
            .position(|entry| *entry == "guard_cleanup")
            .unwrap();
        assert!(restore < cancel && cancel < unlock, "{trace:?}");
    }

    #[test]
    fn post_restore_barrier_runs_after_failed_restore_before_return() {
        let mut guard = FakeGuard::default();
        let mut steps = FakeSteps {
            fail: Some("restore"),
            ..Default::default()
        };
        let mut wait = |_live: &mut dyn LiveLan| Ok(());
        let mut observed = None;
        let (out, _) = run_with_post_restore(
            &mut guard,
            &mut steps,
            &mut NoDetector,
            &mut wait,
            true,
            &mut |restored| {
                observed = Some(restored);
                Ok(())
            },
        );
        assert_eq!(observed, Some(false));
        assert_eq!(out, Outcome::RestoreFailedBlockKept);
        assert_eq!(guard.cleanups, 0);
        assert!(guard.installed);
    }

    #[test]
    fn unlock_on_exit_is_skipped_when_restore_fails() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("restore"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::RestoreFailedBlockKept);
        assert_eq!(out.exit_code(), 1);
        assert_eq!(g.cleanups, 0);
        assert!(g.installed);
        assert!(lines.join("\n").contains(UNLOCK_COMMAND));
    }

    #[test]
    fn unlock_on_exit_cleanup_failure_exits_non_zero() {
        let mut g = FakeGuard {
            fail_cleanup: true,
            ..Default::default()
        };
        let mut s = FakeSteps::default();
        let (out, _) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::UnlockFailed);
        assert_eq!(out.exit_code(), 1);
    }

    #[test]
    fn phase1_failure_never_starts_tun() {
        for kept in [false, true] {
            let mut g = FakeGuard {
                fail_apply_at: Some(0),
                fail_kept_previous: kept,
                ..Default::default()
            };
            let mut s = FakeSteps::default();
            let (out, lines) = run(&mut g, &mut s, true);
            assert_eq!(
                out,
                Outcome::Phase1Failed {
                    kept_previous: kept
                }
            );
            assert_eq!(out.exit_code(), 1);
            assert!(
                s.log().is_empty(),
                "no TUN / route / DNS step: {:?}",
                s.log()
            );
            assert_eq!(g.cleanups, 0);
            assert_eq!(lines.join("\n").contains(UNLOCK_COMMAND), kept);
        }
    }

    #[test]
    fn phase1_failure_before_apply_probes_previous_block() {
        // G-33: policy assembly fails before apply is reached; a
        // previous block must still be reported (with the unlock
        // hint), not hardcoded away.
        for installed in [false, true] {
            let mut g = FakeGuard {
                installed,
                ..Default::default()
            };
            let mut s = FakeSteps::default();
            let l = landing("example.com");
            let hop = first_hop_input(&l, &[], None);
            let mut errs = Vec::new();
            let out = start(
                &mut g,
                &mut s,
                &hop,
                &lan(),
                Debouncer::default(),
                &mut |_| {},
                &mut |line| errs.push(line),
            )
            .unwrap_err();
            assert_eq!(
                out,
                Outcome::Phase1Failed {
                    kept_previous: installed
                }
            );
            assert_eq!(errs.join("\n").contains(UNLOCK_COMMAND), installed);
            assert!(s.log().is_empty());
        }
    }

    #[test]
    fn tun_start_failure_restores_and_keeps_block() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("start_tun"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::FailedBlockKept { step: "TUN start" });
        assert_eq!(s.log(), vec!["start_tun", "restore"]);
        assert_eq!(g.applied, vec![TunPermit::Pending]);
        assert_eq!(
            g.cleanups, 0,
            "failure never unlocks, even with --unlock-on-exit"
        );
        assert!(g.installed);
        assert!(lines.join("\n").contains(UNLOCK_COMMAND));
    }

    #[test]
    fn phase2_failure_keeps_phase1_block_and_restores() {
        let mut g = FakeGuard {
            fail_apply_at: Some(1),
            ..Default::default()
        };
        let mut s = FakeSteps::default();
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(
            out,
            Outcome::FailedBlockKept {
                step: "guard phase 2"
            }
        );
        assert_eq!(s.log(), vec!["start_tun", "restore"]);
        assert_eq!(g.cleanups, 0);
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains("previous Nextfo policy"), "{text}");
    }

    #[test]
    fn dns_setup_failure_restores_and_keeps_block() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("finish_setup"),
            ..Default::default()
        };
        let (out, _) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::FailedBlockKept { step: "DNS setup" });
        assert_eq!(s.log(), vec!["start_tun", "finish_setup", "restore"]);
        assert_eq!(g.cleanups, 0);
    }

    #[test]
    fn wait_error_without_unlock_keeps_block() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("wait"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, false);
        assert_eq!(out, Outcome::FailedBlockKept { step: "wait" });
        assert_eq!(out.exit_code(), 1);
        assert_eq!(
            s.log(),
            vec!["start_tun", "finish_setup", "wait", "restore"]
        );
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains("KEPT"), "{text}");
        assert!(text.contains(UNLOCK_COMMAND), "{text}");
    }

    #[test]
    fn wait_error_with_unlock_success_reports_unlocked() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("wait"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        assert_eq!(out, Outcome::WaitFailedUnlocked);
        assert_eq!(out.exit_code(), 1);
        assert_eq!(g.cleanups, 1);
        assert!(!g.installed, "cleanup succeeded; the block must be gone");
        let text = lines.join("\n");
        assert!(text.contains("Protection is OFF"), "{text}");
        assert!(text.contains("block was unlocked"), "{text}");
        assert!(!text.contains("block is KEPT"), "{text}");
        assert!(!text.contains("stays blocked"), "{text}");
    }

    #[test]
    fn wait_error_with_unlock_failure_keeps_block() {
        let mut g = FakeGuard {
            fail_cleanup: true,
            ..Default::default()
        };
        let mut s = FakeSteps {
            fail: Some("wait"),
            ..Default::default()
        };
        let (out, lines) = run(&mut g, &mut s, true);
        // Cleanup also failed, so UnlockFailed (the block may still be
        // installed) rather than WaitFailedUnlocked or a success code.
        assert_eq!(out, Outcome::UnlockFailed);
        assert_eq!(out.exit_code(), 1);
        assert!(g.installed);
        let text = lines.join("\n");
        assert!(text.contains("cleanup failed"), "{text}");
        assert!(text.contains(UNLOCK_COMMAND), "{text}");
        assert!(!text.contains("Protection is OFF"), "{text}");
    }

    // ---------- network change during the session (PR-d1) ----------

    struct SeqDetector(Vec<Result<Vec<(IpAddr, u8)>, String>>);
    impl LanDetector for SeqDetector {
        fn detect(&mut self) -> Result<Vec<(IpAddr, u8)>, String> {
            self.0.remove(0)
        }
    }

    #[test]
    fn refresh_runs_once_even_when_lan_is_unchanged() {
        let mut g = FakeGuard::default();
        let mut steps = FakeSteps::default();
        let mut detector = SeqDetector(vec![Ok(vec![(ip("192.168.50.23"), 24)])]);
        let mut wait = |live: &mut dyn LiveLan| {
            live.network_event(0);
            live.network_event(100);
            let due = live.deadline().unwrap();
            assert_eq!(live.poll(due - 1), ReapplyOutcome::NotDue);
            assert_eq!(live.poll(due), ReapplyOutcome::Unchanged);
            assert_eq!(live.poll(due + 1), ReapplyOutcome::NotDue);
            Ok(())
        };
        let (out, _) = run_with(&mut g, &mut steps, &mut detector, &mut wait, false);
        assert_eq!(steps.log().iter().filter(|&&s| s == "refresh").count(), 1);
        assert_eq!(g.applied.len(), 2);
        assert_eq!(out, Outcome::StoppedBlockKept);
    }

    #[test]
    fn fatal_refresh_restores_without_unlock_even_on_immediate_stop() {
        let mut g = FakeGuard::default();
        let mut steps = FakeSteps {
            fail: Some("fatal_refresh"),
            ..Default::default()
        };
        let mut wait = |live: &mut dyn LiveLan| {
            live.network_event(0);
            let due = live.deadline().unwrap();
            assert!(matches!(
                live.poll(due),
                ReapplyOutcome::KeptPrevious { .. }
            ));
            assert_eq!(live.deadline(), None);
            Ok(())
        };
        let (out, _) = run_with(&mut g, &mut steps, &mut NoDetector, &mut wait, true);
        assert_eq!(steps.log().last(), Some(&"restore"));
        assert_eq!(g.applied.len(), 2);
        assert_eq!(g.cleanups, 0);
        assert_eq!(out, Outcome::StoppedBlockKept);
    }

    #[test]
    fn transient_refresh_consumes_the_event_without_poisoning_a_normal_stop() {
        let mut g = FakeGuard::default();
        let mut steps = FakeSteps {
            fail: Some("refresh"),
            ..Default::default()
        };
        let mut wait = |live: &mut dyn LiveLan| {
            live.network_event(0);
            let due = live.deadline().unwrap();
            assert!(matches!(
                live.poll(due),
                ReapplyOutcome::KeptPrevious { .. }
            ));
            // G-16: a retryable kept-previous re-arms the debounce
            // instead of consuming the event for good.
            assert!(live.deadline().is_some());
            assert_eq!(live.poll(due), ReapplyOutcome::NotDue);
            Ok(())
        };
        let (out, _) = run_with(&mut g, &mut steps, &mut NoDetector, &mut wait, true);
        assert_eq!(steps.log().iter().filter(|&&s| s == "refresh").count(), 1);
        assert_eq!(g.applied.len(), 2);
        assert_eq!(out, Outcome::StoppedUnlocked);
    }

    #[test]
    fn network_change_reapplies_lan_with_first_hop_and_tun_unchanged() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps::default();
        let mut det = SeqDetector(vec![Ok(vec![(ip("10.1.2.3"), 24)])]);
        let mut seen = Vec::new();
        let mut wait = |live: &mut dyn LiveLan| -> Result<(), String> {
            live.network_event(0);
            live.network_event(500);
            assert_eq!(live.poll(1_000), ReapplyOutcome::NotDue);
            let d = live.deadline().unwrap();
            seen.push(live.poll(d));
            Ok(())
        };
        let (out, _) = run_with(&mut g, &mut s, &mut det, &mut wait, false);
        assert_eq!(out, Outcome::StoppedBlockKept);
        assert_eq!(
            seen,
            vec![ReapplyOutcome::Applied {
                lan: vec!["10.1.2.0/24".parse().unwrap()]
            }]
        );
        assert_eq!(
            g.applied,
            vec![
                TunPermit::Pending,
                TunPermit::Luid(TUN),
                TunPermit::Luid(TUN)
            ]
        );
        let (p2, p3) = (&g.policies[1], &g.policies[2]);
        assert_eq!(p3.first_hop_addrs, p2.first_hop_addrs);
        assert_eq!(p3.port, p2.port);
        assert_eq!(p3.transport, p2.transport);
        assert_ne!(p3.lan, p2.lan);
        assert_eq!(g.cleanups, 0);
    }

    #[test]
    fn failed_network_reapply_keeps_block_and_never_unlocks() {
        let mut g = FakeGuard {
            fail_apply_at: Some(2),
            ..Default::default()
        };
        let mut s = FakeSteps::default();
        let mut det = SeqDetector(vec![Ok(vec![(ip("10.1.2.3"), 24)])]);
        let mut seen = Vec::new();
        let mut wait = |live: &mut dyn LiveLan| -> Result<(), String> {
            live.network_event(0);
            let d = live.deadline().unwrap();
            let r = live.poll(d);
            seen.push(r);
            Ok(())
        };
        let (out, _) = run_with(&mut g, &mut s, &mut det, &mut wait, false);
        assert!(
            matches!(seen[0], ReapplyOutcome::KeptPrevious { .. }),
            "{seen:?}"
        );
        assert_eq!(out, Outcome::StoppedBlockKept);
        assert_eq!(g.cleanups, 0);
        assert!(g.installed);
        assert!(describe_reapply(&seen[0])
            .unwrap()
            .contains("still enforced"));
    }

    #[test]
    fn detect_failure_during_session_keeps_previous() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps::default();
        let mut det = SeqDetector(vec![Err("adapter query failed".into())]);
        let mut seen = Vec::new();
        let mut wait = |live: &mut dyn LiveLan| -> Result<(), String> {
            live.network_event(0);
            let d = live.deadline().unwrap();
            seen.push(live.poll(d));
            Ok(())
        };
        let (out, _) = run_with(&mut g, &mut s, &mut det, &mut wait, true);
        assert!(matches!(seen[0], ReapplyOutcome::KeptPrevious { .. }));
        assert_eq!(g.applied.len(), 2, "no third apply after a failed detect");
        // The normal exit with unlock-on-exit still behaves as before.
        assert_eq!(out, Outcome::StoppedUnlocked);
    }

    #[test]
    fn dataplane_exit_restores_state_and_keeps_block_even_with_unlock_on_exit() {
        let mut guard = FakeGuard::default();
        let mut steps = FakeSteps {
            fail: Some("check_dataplane"),
            ..Default::default()
        };
        let mut wait = |live: &mut dyn LiveLan| live.check_dataplane();
        let (out, _) = run_with(&mut guard, &mut steps, &mut NoDetector, &mut wait, true);
        assert_eq!(out, Outcome::FailedBlockKept { step: "wait" });
        assert_eq!(guard.cleanups, 0);
        assert!(guard.installed);
        assert!(!steps.tun_up);
        assert_eq!(steps.log().last(), Some(&"restore"));
    }

    #[test]
    fn dataplane_exit_at_user_stop_still_keeps_block() {
        let mut guard = FakeGuard::default();
        let mut steps = FakeSteps {
            fail: Some("check_dataplane"),
            ..Default::default()
        };
        let mut wait = |_live: &mut dyn LiveLan| Ok(());
        let (out, _) = run_with(&mut guard, &mut steps, &mut NoDetector, &mut wait, true);
        assert_eq!(out, Outcome::FailedBlockKept { step: "wait" });
        assert_eq!(guard.cleanups, 0);
        assert!(guard.installed);
        assert!(!steps.tun_up);
    }

    // ---------- non-blocking use (the service) ----------

    #[test]
    fn start_then_refresh_then_stop_without_unlock() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps::default();
        let l = landing("203.0.113.10");
        let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
        let mut sink = Vec::new();
        let mut session = start(
            &mut g,
            &mut s,
            &hop,
            &lan(),
            Debouncer::default(),
            &mut |x| sink.push(x),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(session.tun_luid(), Some(TUN));
        let mut det = SeqDetector(vec![
            Ok(vec![(ip("192.168.50.9"), 24)]),
            Ok(vec![(ip("10.1.2.3"), 24)]),
        ]);
        assert_eq!(
            session.refresh_checked(&mut g, &mut det, &mut |_| Ok(())),
            ReapplyOutcome::Unchanged
        );
        assert!(matches!(
            session.refresh_checked(&mut g, &mut det, &mut |_| Ok(())),
            ReapplyOutcome::Applied { .. }
        ));
        assert_eq!(session.input().tun_luid, Some(TUN));
        // Service stop / shutdown: never unlock.
        let out = stop(
            session,
            &mut g,
            &mut s,
            false,
            Ok(()),
            &mut |_| {},
            &mut |_| {},
        );
        assert_eq!(out, Outcome::StoppedBlockKept);
        assert!(!out.unlocked());
        assert_eq!(g.cleanups, 0);
        assert!(g.installed);
        assert_eq!(s.log(), vec!["start_tun", "finish_setup", "restore"]);
    }

    #[test]
    fn start_failure_returns_outcome_and_no_session() {
        let mut g = FakeGuard::default();
        let mut s = FakeSteps {
            fail: Some("start_tun"),
            ..Default::default()
        };
        let l = landing("203.0.113.10");
        let hop = first_hop_input(&l, &[ip("203.0.113.10")], None);
        let r = start(
            &mut g,
            &mut s,
            &hop,
            &lan(),
            Debouncer::default(),
            &mut |_| {},
            &mut |_| {},
        );
        assert_eq!(
            r.unwrap_err(),
            Outcome::FailedBlockKept { step: "TUN start" }
        );
        assert_eq!(g.cleanups, 0);
    }
}
