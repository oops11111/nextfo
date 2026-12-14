//! Test-only model for future cancellation and side-effect boundaries.
//! No production task scheduler, network I/O, helper, or path evidence exists here.
//! Every observation is synthetic; `PrepareAllowed` models only a measurement barrier,
//! not authorization, a real connect, or confirmed cleanup. P0-2 and N1–N4 remain unaccepted.
//! Only confirmed completion releases a matching reservation. No real scheduler is modeled.
use super::CONCURRENCY;

#[derive(Clone, Copy, PartialEq, Eq)]
struct TaskKey {
    id: u8,
    generation: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PrepareKey(u8);

#[derive(Clone, Copy, PartialEq, Eq)]
struct IoKey(u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OwnerState {
    Unknown,
    Running,
    TerminalObserved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CleanupState {
    NotRequested,
    Requested,
    Complete,
    Failed,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    AdmissionBlocked,
    Cancelled,
    RoundDeadline,
    OperationFailed,
    OwnerUnknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Decision {
    Started,
    Busy,
    Refused,
    Issued,
    NoIssue,
    Committed,
    DrainedLate,
    Discarded,
    Rejected,
    PrepareWait,
    PrepareExpired,
    PrepareAllowed,
    PrepareAlreadyAllowed,
    PrepareHeld,
    PrepareReleased,
    HoldUnknownOwner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrepareState {
    Pending,
    Expired,
    Allowed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrepareCompletion {
    Unknown,
    ConfirmedFinished,
}

struct Owner {
    id: u8,
    state: OwnerState,
    kill_requested: bool,
    outstanding: Option<IoKey>,
    used_io: Vec<IoKey>,
    cleanup: CleanupState,
    cleanup_deadline: Option<u64>,
}

struct Round {
    key: TaskKey,
    deadline: u64,
    cancel_requested: bool,
    first_failure: Option<Failure>,
    cleanup_failed: bool,
    owners: Vec<Owner>,
    committed_samples: Vec<u32>,
}

impl Round {
    fn has_outstanding(&self) -> bool {
        self.owners.iter().any(|owner| owner.outstanding.is_some())
    }

    fn is_closed(&self) -> bool {
        !self.has_outstanding()
            && self.owners.iter().all(|owner| {
                owner.state == OwnerState::TerminalObserved
                    && owner.cleanup == CleanupState::Complete
            })
            && !self.cleanup_failed
    }

    fn owner_mut(&mut self, id: u8) -> Option<&mut Owner> {
        self.owners.iter_mut().find(|owner| owner.id == id)
    }
}

struct PrepareRequest {
    key: PrepareKey,
    deadline: u64,
    state: PrepareState,
}

#[derive(Default)]
struct Harness {
    round: Option<Round>,
    prepare: Option<PrepareRequest>,
    used_rounds: Vec<TaskKey>,
    used_prepares: Vec<PrepareKey>,
}

impl Harness {
    fn start_round(
        &mut self,
        key: TaskKey,
        now: u64,
        deadline: u64,
        owners: usize,
        synthetic_admitted: bool,
        synthetic_p0_gate: bool,
    ) -> Decision {
        if self.round.as_ref().is_some_and(|round| !round.is_closed())
            || self
                .prepare
                .as_ref()
                .is_some_and(|request| request.state == PrepareState::Pending)
        {
            return Decision::Busy;
        }
        if self
            .prepare
            .as_ref()
            .is_some_and(|request| request.state == PrepareState::Allowed)
        {
            return Decision::Refused;
        }
        if self.used_rounds.contains(&key) {
            return Decision::Refused;
        }
        if !synthetic_admitted
            || !synthetic_p0_gate
            || owners == 0
            || owners > CONCURRENCY
            || deadline <= now
        {
            return Decision::Refused;
        }
        self.round = Some(Round {
            key,
            deadline,
            cancel_requested: false,
            first_failure: None,
            cleanup_failed: false,
            owners: (0..owners)
                .map(|id| Owner {
                    id: id as u8,
                    state: OwnerState::Running,
                    kill_requested: false,
                    outstanding: None,
                    used_io: Vec::new(),
                    cleanup: CleanupState::NotRequested,
                    cleanup_deadline: None,
                })
                .collect(),
            committed_samples: Vec::new(),
        });
        self.used_rounds.push(key);
        Decision::Started
    }

    fn request_cancel(&mut self, key: TaskKey, now: u64) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        round.cancel_requested = true;
        if round.first_failure.is_none() {
            round.first_failure = Some(if now >= round.deadline {
                Failure::RoundDeadline
            } else {
                Failure::Cancelled
            });
        }
        Decision::NoIssue
    }

    fn request_kill(&mut self, key: TaskKey, owner_id: u8) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        owner.kill_requested = true;
        Decision::NoIssue
    }

    fn set_owner_unknown(&mut self, key: TaskKey, owner_id: u8) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        owner.state = OwnerState::Unknown;
        if round.first_failure.is_none() {
            round.first_failure = Some(Failure::OwnerUnknown);
        }
        Decision::HoldUnknownOwner
    }

    fn issue(&mut self, key: TaskKey, owner_id: u8, io: IoKey, now: u64) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        if now >= round.deadline && round.first_failure.is_none() {
            round.first_failure = Some(Failure::RoundDeadline);
        }
        if round.cancel_requested || round.first_failure.is_some() || now >= round.deadline {
            return Decision::NoIssue;
        }
        if round
            .owners
            .iter()
            .filter(|owner| owner.outstanding.is_some())
            .count()
            >= CONCURRENCY
        {
            return Decision::Refused;
        }
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        // S-33: a kill-requested owner must not receive new IO.
        if owner.kill_requested {
            return Decision::NoIssue;
        }
        if owner.state != OwnerState::Running
            || owner.outstanding.is_some()
            || owner.used_io.contains(&io)
        {
            return Decision::Refused;
        }
        owner.outstanding = Some(io);
        owner.used_io.push(io);
        Decision::Issued
    }

    fn complete(
        &mut self,
        key: TaskKey,
        owner_id: u8,
        io: IoKey,
        now: u64,
        result: Result<u32, Failure>,
    ) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        if owner.outstanding != Some(io) {
            return Decision::Discarded;
        }
        let kill_requested = owner.kill_requested;
        owner.outstanding = None;
        if now >= round.deadline && round.first_failure.is_none() {
            round.first_failure = Some(Failure::RoundDeadline);
        }
        // A per-owner kill revokes this result, not the other owners' work.
        // Observe the round deadline above even when discarding this payload.
        if kill_requested
            || round.cancel_requested
            || round.first_failure.is_some()
            || now >= round.deadline
        {
            return Decision::DrainedLate;
        }
        match result {
            Ok(sample) => {
                round.committed_samples.push(sample);
                Decision::Committed
            }
            Err(failure) => {
                if round.first_failure.is_none() {
                    round.first_failure = Some(failure);
                }
                Decision::Rejected
            }
        }
    }

    fn observe_terminal(&mut self, key: TaskKey, owner_id: u8) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        // S-33: terminal may only be observed once no IO is
        // outstanding; order is monotonic (drain, then terminal).
        if owner.outstanding.is_some() {
            return Decision::Rejected;
        }
        owner.state = OwnerState::TerminalObserved;
        Decision::NoIssue
    }

    fn begin_cleanup(
        &mut self,
        key: TaskKey,
        owner_id: u8,
        cleanup_deadline: u64,
        now: u64,
    ) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        if owner.cleanup != CleanupState::NotRequested || cleanup_deadline <= now {
            owner.cleanup = CleanupState::Failed;
            round.cleanup_failed = true;
            return Decision::Rejected;
        }
        owner.cleanup_deadline = Some(cleanup_deadline);
        owner.cleanup = CleanupState::Requested;
        Decision::NoIssue
    }

    fn complete_cleanup(&mut self, key: TaskKey, owner_id: u8, now: u64) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        if owner.state != OwnerState::TerminalObserved
            || owner.outstanding.is_some()
            || owner.cleanup != CleanupState::Requested
            || owner
                .cleanup_deadline
                .is_none_or(|deadline| now >= deadline)
        {
            owner.cleanup = CleanupState::Failed;
            round.cleanup_failed = true;
            return Decision::Rejected;
        }
        owner.cleanup = CleanupState::Complete;
        Decision::NoIssue
    }

    fn fail_cleanup(&mut self, key: TaskKey, owner_id: u8, unknown: bool) -> Decision {
        let Some(round) = self.matching_round_mut(key) else {
            return Decision::Discarded;
        };
        let Some(owner) = round.owner_mut(owner_id) else {
            return Decision::Discarded;
        };
        owner.cleanup = if unknown {
            CleanupState::Unknown
        } else {
            CleanupState::Failed
        };
        round.cleanup_failed = true;
        Decision::HoldUnknownOwner
    }

    fn prepare(&mut self, key: PrepareKey, deadline: u64, now: u64) -> Decision {
        let same = self
            .prepare
            .as_ref()
            .is_some_and(|request| request.key == key);
        if !same {
            if self
                .prepare
                .as_ref()
                .is_some_and(|request| request.state == PrepareState::Allowed)
            {
                return Decision::Rejected;
            }
            if self.used_prepares.contains(&key) {
                return Decision::Rejected;
            }
            if self
                .prepare
                .as_ref()
                .is_some_and(|request| request.state == PrepareState::Pending)
            {
                return Decision::Busy;
            }
            self.prepare = Some(PrepareRequest {
                key,
                deadline,
                state: if deadline <= now {
                    PrepareState::Expired
                } else {
                    PrepareState::Pending
                },
            });
            self.used_prepares.push(key);
        }
        let Some(request) = self.prepare.as_mut() else {
            return Decision::Refused;
        };
        if request.state == PrepareState::Expired {
            return Decision::PrepareExpired;
        }
        if request.state == PrepareState::Allowed {
            return Decision::PrepareAlreadyAllowed;
        }
        if now >= request.deadline {
            request.state = PrepareState::Expired;
            return Decision::PrepareExpired;
        }
        if let Some(round) = self.round.as_mut().filter(|round| !round.is_closed()) {
            round.cancel_requested = true;
            if round.first_failure.is_none() {
                round.first_failure = Some(if now >= round.deadline {
                    Failure::RoundDeadline
                } else {
                    Failure::Cancelled
                });
            }
        }
        if self.round.as_ref().is_some_and(|round| !round.is_closed()) {
            return if self.round.as_ref().is_some_and(|round| {
                round.owners.iter().any(|owner| {
                    owner.state == OwnerState::Unknown
                        || matches!(owner.cleanup, CleanupState::Unknown | CleanupState::Failed)
                })
            }) {
                Decision::HoldUnknownOwner
            } else {
                Decision::PrepareWait
            };
        }
        request.state = PrepareState::Allowed;
        Decision::PrepareAllowed
    }

    fn finish_prepare(&mut self, key: PrepareKey, completion: PrepareCompletion) -> Decision {
        if !self
            .prepare
            .as_ref()
            .is_some_and(|request| request.key == key && request.state == PrepareState::Allowed)
        {
            return Decision::Discarded;
        }
        if completion != PrepareCompletion::ConfirmedFinished {
            return Decision::PrepareHeld;
        }
        // Keep the key in used_prepares so a late duplicate can never match
        // another reservation, even after a new round starts.
        self.prepare = None;
        Decision::PrepareReleased
    }

    fn current_first_failure(&self) -> Option<Failure> {
        self.round.as_ref().and_then(|round| round.first_failure)
    }

    fn current_cleanup_failed(&self) -> bool {
        self.round
            .as_ref()
            .is_some_and(|round| round.cleanup_failed)
    }

    fn current_sample_count(&self) -> usize {
        self.round
            .as_ref()
            .map_or(0, |round| round.committed_samples.len())
    }

    fn current_owner_state(&self, id: u8) -> Option<OwnerState> {
        self.round
            .as_ref()?
            .owners
            .iter()
            .find(|owner| owner.id == id)
            .map(|owner| owner.state)
    }

    fn current_kill_requested(&self, id: u8) -> Option<bool> {
        self.round
            .as_ref()?
            .owners
            .iter()
            .find(|owner| owner.id == id)
            .map(|owner| owner.kill_requested)
    }

    fn matching_round_mut(&mut self, key: TaskKey) -> Option<&mut Round> {
        self.round.as_mut().filter(|round| round.key == key)
    }
}

fn task(id: u8, generation: u8) -> TaskKey {
    TaskKey { id, generation }
}

fn started(owners: usize) -> Harness {
    started_with(task(1, 1), owners)
}

fn started_with(key: TaskKey, owners: usize) -> Harness {
    let mut harness = Harness::default();
    assert_eq!(
        harness.start_round(key, 0, 100, owners, true, true),
        Decision::Started
    );
    harness
}

#[test]
fn admission_and_p0_gates_refuse_without_issuing_work() {
    for (admitted, p0) in [(false, true), (true, false), (false, false)] {
        let mut harness = Harness::default();
        assert_eq!(
            harness.start_round(task(1, 1), 0, 100, 1, admitted, p0),
            Decision::Refused
        );
        assert_eq!(harness.current_sample_count(), 0);
        assert_eq!(
            harness.prepare(PrepareKey(1), 50, 1),
            Decision::PrepareAllowed
        );
    }
}

#[test]
fn cancellation_blocks_unissued_work_but_does_not_mark_owner_terminal() {
    let key = task(1, 1);
    let mut harness = started(1);
    assert_eq!(harness.issue(key, 0, IoKey(1), 1), Decision::Issued);
    assert_eq!(harness.request_cancel(key, 2), Decision::NoIssue);
    assert_eq!(harness.current_owner_state(0), Some(OwnerState::Running));
    assert_eq!(harness.issue(key, 0, IoKey(2), 2), Decision::NoIssue);
    assert_eq!(
        harness.complete(key, 0, IoKey(1), 3, Ok(150)),
        Decision::DrainedLate
    );
    assert_eq!(harness.current_sample_count(), 0);
    assert_eq!(harness.current_first_failure(), Some(Failure::Cancelled));
}

#[test]
fn matching_late_completion_drains_once_while_wrong_events_are_discarded() {
    let key = task(1, 7);
    let mut harness = started_with(key, 1);
    assert_eq!(harness.issue(key, 0, IoKey(4), 1), Decision::Issued);
    harness.request_cancel(key, 2);
    assert_eq!(
        harness.complete(task(1, 8), 0, IoKey(4), 2, Ok(123)),
        Decision::Discarded
    );
    assert_eq!(
        harness.complete(key, 0, IoKey(4), 3, Ok(123)),
        Decision::DrainedLate
    );
    assert_eq!(
        harness.complete(key, 0, IoKey(4), 4, Ok(124)),
        Decision::Discarded
    );
    assert_eq!(harness.current_sample_count(), 0);
    assert_eq!(harness.current_first_failure(), Some(Failure::Cancelled));
}

#[test]
fn connect_waits_for_every_owner_io_and_cleanup_within_single_round_limit() {
    let key = task(1, 1);
    let mut harness = started(2);
    assert_eq!(harness.issue(key, 0, IoKey(1), 1), Decision::Issued);
    assert_eq!(harness.issue(key, 1, IoKey(2), 1), Decision::Issued);
    assert_eq!(harness.prepare(PrepareKey(1), 90, 2), Decision::PrepareWait);

    // S-33 order: drain IO, then terminal, then cleanup.
    assert_eq!(
        harness.complete(key, 0, IoKey(1), 3, Ok(100)),
        Decision::DrainedLate
    );
    harness.observe_terminal(key, 0);
    harness.begin_cleanup(key, 0, 70, 4);
    harness.complete_cleanup(key, 0, 5);
    assert_eq!(harness.prepare(PrepareKey(1), 90, 6), Decision::PrepareWait);

    assert_eq!(
        harness.complete(key, 1, IoKey(2), 7, Ok(110)),
        Decision::DrainedLate
    );
    assert_eq!(harness.prepare(PrepareKey(1), 90, 8), Decision::PrepareWait);
    harness.observe_terminal(key, 1);
    harness.begin_cleanup(key, 1, 70, 9);
    harness.complete_cleanup(key, 1, 10);
    assert_eq!(
        harness.prepare(PrepareKey(1), 90, 12),
        Decision::PrepareAllowed
    );
    assert_eq!(harness.current_sample_count(), 0);
    assert_eq!(
        harness.prepare(PrepareKey(1), 90, 13),
        Decision::PrepareAlreadyAllowed
    );

    let four_key = task(4, 1);
    let mut four = started_with(four_key, CONCURRENCY);
    for owner in 0..CONCURRENCY as u8 {
        assert_eq!(
            four.issue(four_key, owner, IoKey(owner), 1),
            Decision::Issued
        );
    }
    assert_eq!(four.prepare(PrepareKey(4), 90, 2), Decision::PrepareWait);
    for owner in 0..(CONCURRENCY as u8 - 1) {
        assert_eq!(
            four.complete(four_key, owner, IoKey(owner), 5, Ok(100)),
            Decision::DrainedLate
        );
        four.observe_terminal(four_key, owner);
        four.begin_cleanup(four_key, owner, 70, 5);
        four.complete_cleanup(four_key, owner, 6);
        assert_eq!(four.prepare(PrepareKey(4), 90, 6), Decision::PrepareWait);
    }
    let final_owner = CONCURRENCY as u8 - 1;
    assert_eq!(
        four.complete(four_key, final_owner, IoKey(final_owner), 7, Ok(100)),
        Decision::DrainedLate
    );
    assert_eq!(four.prepare(PrepareKey(4), 90, 8), Decision::PrepareWait);
    four.observe_terminal(four_key, final_owner);
    four.begin_cleanup(four_key, final_owner, 70, 8);
    four.complete_cleanup(four_key, final_owner, 9);
    assert_eq!(
        four.prepare(PrepareKey(4), 90, 10),
        Decision::PrepareAllowed
    );

    let mut too_many = Harness::default();
    assert_eq!(
        too_many.start_round(task(2, 1), 0, 20, CONCURRENCY + 1, true, true),
        Decision::Refused
    );
}

#[test]
fn prepare_wait_seals_round_new_io_and_only_drains_issued_results() {
    let key = task(8, 1);
    let mut harness = started_with(key, 3);
    assert_eq!(harness.issue(key, 0, IoKey(1), 1), Decision::Issued);
    assert_eq!(
        harness.complete(key, 0, IoKey(1), 2, Ok(100)),
        Decision::Committed
    );
    assert_eq!(harness.issue(key, 0, IoKey(2), 3), Decision::Issued);
    assert_eq!(harness.issue(key, 1, IoKey(3), 3), Decision::Issued);

    assert_eq!(harness.prepare(PrepareKey(8), 90, 4), Decision::PrepareWait);
    assert_eq!(harness.issue(key, 2, IoKey(4), 5), Decision::NoIssue);
    assert_eq!(
        harness.complete(key, 0, IoKey(2), 6, Ok(200)),
        Decision::DrainedLate
    );
    assert_eq!(
        harness.complete(key, 1, IoKey(3), 6, Ok(300)),
        Decision::DrainedLate
    );
    assert_eq!(harness.current_sample_count(), 1);
    for owner in 0..3 {
        harness.observe_terminal(key, owner);
        harness.begin_cleanup(key, owner, 70, 7);
        harness.complete_cleanup(key, owner, 8);
    }
    assert_eq!(
        harness.prepare(PrepareKey(8), 90, 9),
        Decision::PrepareAllowed
    );
    assert_eq!(harness.current_sample_count(), 1);
}

#[test]
fn io_identity_cannot_be_reused_to_accept_a_duplicate_old_completion() {
    let key = task(9, 1);
    let mut harness = started_with(key, 1);
    assert_eq!(harness.issue(key, 0, IoKey(1), 1), Decision::Issued);
    assert_eq!(
        harness.complete(key, 0, IoKey(1), 2, Ok(100)),
        Decision::Committed
    );
    assert_eq!(harness.issue(key, 0, IoKey(1), 3), Decision::Refused);
    assert_eq!(
        harness.complete(key, 0, IoKey(1), 4, Ok(200)),
        Decision::Discarded
    );
    assert_eq!(harness.current_sample_count(), 1);
}

#[test]
fn expired_prepare_identity_cannot_be_reused_after_another_request() {
    let mut harness = Harness::default();
    assert_eq!(
        harness.prepare(PrepareKey(1), 5, 5),
        Decision::PrepareExpired
    );
    assert_eq!(
        harness.prepare(PrepareKey(2), 20, 6),
        Decision::PrepareAllowed
    );
    assert_eq!(harness.prepare(PrepareKey(1), 30, 7), Decision::Rejected);
    assert_eq!(
        harness.prepare(PrepareKey(2), 20, 8),
        Decision::PrepareAlreadyAllowed
    );
}

#[test]
fn cleanup_failure_is_not_overwritten_by_a_late_cleanup_success() {
    let key = task(10, 1);
    let mut harness = started_with(key, 1);
    harness.observe_terminal(key, 0);
    harness.begin_cleanup(key, 0, 50, 1);
    harness.fail_cleanup(key, 0, false);
    assert_eq!(harness.complete_cleanup(key, 0, 2), Decision::Rejected);
    assert_eq!(
        harness.prepare(PrepareKey(10), 80, 3),
        Decision::HoldUnknownOwner
    );
    assert_eq!(
        harness.start_round(task(11, 1), 4, 100, 1, true, true),
        Decision::Busy
    );
}

#[test]
fn allowed_prepare_reserves_the_fake_boundary_against_new_measurement() {
    let mut harness = Harness::default();
    assert_eq!(
        harness.prepare(PrepareKey(1), 50, 1),
        Decision::PrepareAllowed
    );
    assert_eq!(
        harness.start_round(task(1, 1), 2, 100, 1, true, true),
        Decision::Refused
    );
}

#[test]
fn allowed_prepare_reservation_cannot_be_replaced_by_a_later_expired_request() {
    let mut harness = Harness::default();
    assert_eq!(
        harness.prepare(PrepareKey(1), 50, 1),
        Decision::PrepareAllowed
    );
    let replacement = harness.prepare(PrepareKey(2), 2, 3);
    assert_eq!(
        harness.start_round(task(2, 1), 4, 100, 1, true, true),
        Decision::Refused
    );
    assert_eq!(replacement, Decision::Rejected);
}

#[test]
fn task_identity_is_unique_and_late_events_cannot_cross_generations() {
    let first = task(1, 1);
    let mut harness = started_with(first, 1);
    harness.observe_terminal(first, 0);
    harness.begin_cleanup(first, 0, 50, 1);
    harness.complete_cleanup(first, 0, 2);

    let same_id_new_generation = task(1, 2);
    assert_eq!(
        harness.start_round(same_id_new_generation, 3, 100, 1, true, true),
        Decision::Started
    );
    assert_eq!(
        harness.complete(first, 0, IoKey(1), 4, Ok(999)),
        Decision::Discarded
    );
    assert_eq!(harness.current_first_failure(), None);
    harness.observe_terminal(same_id_new_generation, 0);
    harness.begin_cleanup(same_id_new_generation, 0, 80, 5);
    harness.complete_cleanup(same_id_new_generation, 0, 6);

    let different_id_same_generation = task(2, 2);
    assert_eq!(
        harness.start_round(different_id_same_generation, 7, 100, 1, true, true),
        Decision::Started
    );
    harness.observe_terminal(different_id_same_generation, 0);
    harness.begin_cleanup(different_id_same_generation, 0, 90, 8);
    harness.complete_cleanup(different_id_same_generation, 0, 9);
    assert_eq!(
        harness.start_round(different_id_same_generation, 10, 100, 1, true, true),
        Decision::Refused
    );
    assert_eq!(harness.current_sample_count(), 0);
}

#[test]
fn a_new_round_is_busy_until_prior_owners_io_and_cleanup_are_closed() {
    let old = task(1, 1);
    let mut harness = started(1);
    harness.issue(old, 0, IoKey(1), 1);
    harness.request_cancel(old, 2);
    assert_eq!(
        harness.start_round(task(2, 2), 2, 100, 1, true, true),
        Decision::Busy
    );

    // Terminal before draining outstanding IO is rejected (S-33);
    // the round stays busy until drain + terminal + cleanup.
    assert_eq!(harness.observe_terminal(old, 0), Decision::Rejected);
    assert_eq!(
        harness.start_round(task(2, 2), 5, 100, 1, true, true),
        Decision::Busy
    );

    assert_eq!(
        harness.complete(old, 0, IoKey(1), 6, Ok(90)),
        Decision::DrainedLate
    );
    harness.observe_terminal(old, 0);
    harness.begin_cleanup(old, 0, 50, 6);
    harness.complete_cleanup(old, 0, 6);
    assert_eq!(
        harness.start_round(task(2, 2), 7, 100, 1, true, true),
        Decision::Started
    );
    assert_eq!(
        harness.complete(old, 0, IoKey(1), 8, Ok(80)),
        Decision::Discarded
    );
    assert_eq!(harness.current_first_failure(), None);
    assert_eq!(harness.current_sample_count(), 0);
}

#[test]
fn unknown_owner_and_requested_kill_do_not_release_prepare_barrier() {
    let key = task(1, 1);
    let mut harness = started(1);
    assert_eq!(harness.request_kill(key, 0), Decision::NoIssue);
    assert_eq!(harness.current_kill_requested(0), Some(true));
    assert_eq!(harness.current_owner_state(0), Some(OwnerState::Running));
    assert_eq!(harness.prepare(PrepareKey(1), 80, 2), Decision::PrepareWait);

    // S-33: kill-requested owner receives no new IO.
    assert_eq!(harness.issue(key, 0, IoKey(1), 2), Decision::NoIssue);

    harness.set_owner_unknown(key, 0);
    assert_eq!(
        harness.prepare(PrepareKey(1), 80, 3),
        Decision::HoldUnknownOwner
    );
    assert_eq!(harness.current_first_failure(), Some(Failure::Cancelled));
}

#[test]
fn business_cause_and_cleanup_failure_are_independent_and_sticky() {
    let key = task(1, 1);
    let mut harness = started(1);
    harness.issue(key, 0, IoKey(1), 1);
    assert_eq!(
        harness.complete(key, 0, IoKey(1), 2, Err(Failure::OperationFailed)),
        Decision::Rejected
    );
    harness.request_cancel(key, 3);
    harness.observe_terminal(key, 0);
    harness.fail_cleanup(key, 0, false);
    assert_eq!(
        harness.current_first_failure(),
        Some(Failure::OperationFailed)
    );
    assert!(harness.current_cleanup_failed());
    assert_eq!(
        harness.prepare(PrepareKey(1), 80, 3),
        Decision::HoldUnknownOwner
    );
}

#[test]
fn round_prepare_and_cleanup_deadlines_are_independent_and_prepare_expiry_is_sticky() {
    let key = task(1, 1);
    let mut harness = Harness::default();
    assert_eq!(
        harness.start_round(key, 0, 20, 1, true, true),
        Decision::Started
    );
    assert_eq!(harness.issue(key, 0, IoKey(1), 1), Decision::Issued);
    assert_eq!(harness.prepare(PrepareKey(1), 10, 2), Decision::PrepareWait);
    assert_eq!(
        harness.prepare(PrepareKey(1), 10, 10),
        Decision::PrepareExpired
    );
    assert_eq!(harness.issue(key, 0, IoKey(2), 20), Decision::NoIssue);
    assert_eq!(harness.current_first_failure(), Some(Failure::Cancelled));

    assert_eq!(
        harness.complete(key, 0, IoKey(1), 25, Ok(1)),
        Decision::DrainedLate
    );
    harness.observe_terminal(key, 0);
    harness.begin_cleanup(key, 0, 30, 25);
    harness.complete_cleanup(key, 0, 26);
    assert_eq!(
        harness.prepare(PrepareKey(1), 10, 26),
        Decision::PrepareExpired
    );
    assert_eq!(
        harness.prepare(PrepareKey(2), 40, 26),
        Decision::PrepareAllowed
    );
    assert_eq!(harness.current_sample_count(), 0);
}

#[test]
fn round_deadline_without_prepare_or_cancel_is_sticky() {
    let key = task(12, 1);
    let mut harness = Harness::default();
    assert_eq!(
        harness.start_round(key, 0, 20, 1, true, true),
        Decision::Started
    );
    assert_eq!(harness.issue(key, 0, IoKey(1), 1), Decision::Issued);
    assert_eq!(harness.issue(key, 0, IoKey(2), 20), Decision::NoIssue);
    assert_eq!(
        harness.current_first_failure(),
        Some(Failure::RoundDeadline)
    );
    assert_eq!(
        harness.complete(key, 0, IoKey(1), 20, Ok(7)),
        Decision::DrainedLate
    );
    assert_eq!(harness.current_sample_count(), 0);
}

#[test]
fn prepare_at_round_deadline_preserves_the_same_first_cause_as_cancel() {
    let key = task(13, 1);
    let mut harness = Harness::default();
    assert_eq!(
        harness.start_round(key, 0, 10, 1, true, true),
        Decision::Started
    );
    assert_eq!(
        harness.prepare(PrepareKey(1), 30, 10),
        Decision::PrepareWait
    );
    assert_eq!(
        harness.current_first_failure(),
        Some(Failure::RoundDeadline)
    );
    assert_eq!(harness.issue(key, 0, IoKey(1), 10), Decision::NoIssue);
}

#[test]
fn cleanup_unknown_or_failed_never_counts_as_closed() {
    for unknown in [true, false] {
        let key = task(1, 1);
        let mut harness = started(1);
        harness.observe_terminal(key, 0);
        harness.fail_cleanup(key, 0, unknown);
        assert_eq!(
            harness.prepare(PrepareKey(1), 80, 2),
            Decision::HoldUnknownOwner
        );
        assert_eq!(
            harness.start_round(task(2, 2), 3, 100, 1, true, true),
            Decision::Busy
        );
    }

    let key = task(3, 1);
    let mut expired = started_with(key, 1);
    expired.observe_terminal(key, 0);
    expired.begin_cleanup(key, 0, 5, 1);
    assert_eq!(expired.complete_cleanup(key, 0, 5), Decision::Rejected);
    assert_eq!(
        expired.prepare(PrepareKey(3), 80, 6),
        Decision::HoldUnknownOwner
    );
}

#[test]
fn kill_drains_success_without_committing_before_any_prepare() {
    assert_kill_drains_once(Ok(42));
}

#[test]
fn kill_drains_error_without_poisoning_the_round_before_any_prepare() {
    assert_kill_drains_once(Err(Failure::OperationFailed));
}

fn assert_kill_drains_once(result: Result<u32, Failure>) {
    let key = task(1, 1);
    let mut h = started(2);
    assert_eq!(h.issue(key, 0, IoKey(1), 1), Decision::Issued);
    assert_eq!(h.request_kill(key, 0), Decision::NoIssue);
    assert_eq!(h.observe_terminal(key, 0), Decision::Rejected);
    assert_eq!(
        h.complete(key, 0, IoKey(1), 2, result),
        Decision::DrainedLate
    );
    assert_eq!(h.complete(key, 0, IoKey(1), 3, result), Decision::Discarded);
    assert_eq!(h.current_sample_count(), 0);
    assert_eq!(h.current_first_failure(), None);
    assert_eq!(h.issue(key, 0, IoKey(2), 4), Decision::NoIssue);

    // A local kill must not seal the other owner.
    assert_eq!(h.issue(key, 1, IoKey(1), 4), Decision::Issued);
    assert_eq!(h.complete(key, 1, IoKey(1), 5, Ok(7)), Decision::Committed);
    assert_eq!(h.current_sample_count(), 1);
    assert_eq!(h.observe_terminal(key, 1), Decision::NoIssue);
    assert_eq!(h.begin_cleanup(key, 1, 50, 6), Decision::NoIssue);
    assert_eq!(h.complete_cleanup(key, 1, 7), Decision::NoIssue);

    // Drained is neither terminal nor cleaned.
    let prepare = PrepareKey(1);
    assert_eq!(h.prepare(prepare, 80, 8), Decision::PrepareWait);
    assert_eq!(h.observe_terminal(key, 0), Decision::NoIssue);
    assert_eq!(h.begin_cleanup(key, 0, 50, 9), Decision::NoIssue);
    assert_eq!(h.prepare(prepare, 80, 10), Decision::PrepareWait);
    assert_eq!(h.complete_cleanup(key, 0, 11), Decision::NoIssue);
    assert_eq!(h.prepare(prepare, 80, 12), Decision::PrepareAllowed);
}

#[test]
fn kill_preserves_round_deadline_and_prior_failure() {
    let key = task(1, 1);
    for prior in [None, Some(Failure::OperationFailed)] {
        let mut h = started(2);
        assert_eq!(h.issue(key, 0, IoKey(1), 1), Decision::Issued);
        if let Some(cause) = prior {
            assert_eq!(h.issue(key, 1, IoKey(1), 1), Decision::Issued);
            assert_eq!(
                h.complete(key, 1, IoKey(1), 2, Err(cause)),
                Decision::Rejected
            );
        }
        assert_eq!(h.request_kill(key, 0), Decision::NoIssue);
        assert_eq!(
            h.complete(key, 0, IoKey(1), 100, Ok(11)),
            Decision::DrainedLate
        );
        assert_eq!(
            h.current_first_failure(),
            prior.or(Some(Failure::RoundDeadline))
        );
        assert_eq!(h.current_sample_count(), 0);
    }
}

#[test]
fn only_confirmed_completion_releases_a_matching_allowed_prepare() {
    use PrepareCompletion::{ConfirmedFinished, Unknown};
    let mut h = Harness::default();
    let first = PrepareKey(1);
    let next = PrepareKey(2);
    assert_eq!(
        h.finish_prepare(first, ConfirmedFinished),
        Decision::Discarded
    );
    assert_eq!(h.prepare(first, 10, 1), Decision::PrepareAllowed);
    assert_eq!(
        h.finish_prepare(next, ConfirmedFinished),
        Decision::Discarded
    );
    assert_eq!(h.finish_prepare(first, Unknown), Decision::PrepareHeld);
    // The wait deadline does not end the reservation after admission.
    assert_eq!(h.prepare(first, 10, 11), Decision::PrepareAlreadyAllowed);
    assert_eq!(h.prepare(next, 40, 11), Decision::Rejected);
    assert_eq!(
        h.start_round(task(1, 1), 11, 100, 1, true, true),
        Decision::Refused
    );

    assert_eq!(
        h.finish_prepare(first, ConfirmedFinished),
        Decision::PrepareReleased
    );
    assert_eq!(
        h.finish_prepare(first, ConfirmedFinished),
        Decision::Discarded
    );
    assert_eq!(h.prepare(first, 40, 12), Decision::Rejected);
    assert_eq!(h.prepare(next, 40, 13), Decision::PrepareAllowed);
    for stale in [ConfirmedFinished, Unknown] {
        assert_eq!(h.finish_prepare(first, stale), Decision::Discarded);
    }
    assert_eq!(h.prepare(next, 40, 14), Decision::PrepareAlreadyAllowed);
    assert_eq!(
        h.finish_prepare(next, ConfirmedFinished),
        Decision::PrepareReleased
    );

    for (admitted, p0) in [(false, true), (true, false)] {
        assert_eq!(
            h.start_round(task(1, 1), 15, 100, 1, admitted, p0),
            Decision::Refused
        );
    }
    assert_eq!(
        h.start_round(task(1, 1), 16, 100, 1, true, true),
        Decision::Started
    );
}

#[test]
fn pending_or_expired_prepare_cannot_release_the_next_reservation() {
    use PrepareCompletion::ConfirmedFinished;
    let mut h = started(1);
    let key = task(1, 1);
    let old = PrepareKey(3);
    let new = PrepareKey(4);
    assert_eq!(h.prepare(old, 10, 1), Decision::PrepareWait);
    assert_eq!(
        h.finish_prepare(old, ConfirmedFinished),
        Decision::Discarded
    );
    assert_eq!(h.prepare(old, 10, 10), Decision::PrepareExpired);
    assert_eq!(
        h.finish_prepare(old, ConfirmedFinished),
        Decision::Discarded
    );
    assert_eq!(h.observe_terminal(key, 0), Decision::NoIssue);
    assert_eq!(h.begin_cleanup(key, 0, 30, 11), Decision::NoIssue);
    assert_eq!(h.complete_cleanup(key, 0, 12), Decision::NoIssue);
    assert_eq!(h.prepare(new, 40, 13), Decision::PrepareAllowed);
    assert_eq!(
        h.finish_prepare(old, ConfirmedFinished),
        Decision::Discarded
    );
    assert_eq!(h.prepare(new, 40, 14), Decision::PrepareAlreadyAllowed);
    assert_eq!(
        h.finish_prepare(new, ConfirmedFinished),
        Decision::PrepareReleased
    );
    assert_eq!(
        h.start_round(key, 15, 100, 1, true, true),
        Decision::Refused
    );
    assert_eq!(
        h.start_round(task(1, 2), 16, 100, 1, true, true),
        Decision::Started
    );
}
