//! One forward-only transaction. Each closure consumes the previous owner;
//! the caller retains the failing step's original error and its resources.

pub(crate) fn run<Stopped, Switched, Restored, Observed, Healthy, Failure>(
    stop: impl FnOnce() -> Result<Stopped, Failure>,
    switch: impl FnOnce(Stopped) -> Result<Switched, Failure>,
    restore: impl FnOnce(Switched) -> Result<Restored, Failure>,
    request: impl FnOnce(Restored) -> Result<Observed, Failure>,
    health: impl FnOnce(Observed) -> Result<Healthy, Failure>,
    commit: impl FnOnce(Healthy) -> Result<(), Failure>,
) -> Result<(), Failure> {
    let stopped = stop()?;
    let switched = switch(stopped)?;
    let restored = restore(switched)?;
    let observed = request(restored)?;
    // Even a RUNNING observation still requires the peer and image checks.
    let healthy = health(observed)?;
    commit(healthy)
}

#[cfg(test)]
mod tests {
    use crate::{ServiceStartDisposition, ServiceStartState};
    use std::cell::{Cell, RefCell};

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Step {
        Stop,
        Switch,
        Restore,
        Request,
        Health,
        Commit,
    }
    const ORDER: [Step; 6] = [
        Step::Stop,
        Step::Switch,
        Step::Restore,
        Step::Request,
        Step::Health,
        Step::Commit,
    ];

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Fault {
        Refused,
        Cancelled,
        Uncertain,
    }

    struct Owner<'a>(&'a Cell<usize>);
    impl Drop for Owner<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    fn exercise(
        observation: (ServiceStartDisposition, ServiceStartState),
        failure: Option<(Step, Fault)>,
    ) {
        let events = RefCell::new(Vec::new());
        let drops = Cell::new(0);
        let candidate = Owner(&drops);
        let step = |current, owner| {
            events.borrow_mut().push(current);
            assert_eq!(drops.get(), 0);
            match failure {
                Some((at, cause)) if current == at => Err((at, cause, owner)),
                _ => Ok(owner),
            }
        };
        let outcome = super::run(
            || step(Step::Stop, candidate),
            |owner| step(Step::Switch, owner),
            |owner| step(Step::Restore, owner),
            |owner| step(Step::Request, owner).map(|owner| (owner, observation)),
            |(owner, observed)| {
                assert_eq!(observed, observation);
                step(Step::Health, owner)
            },
            |owner| step(Step::Commit, owner).map(drop),
        );
        match failure {
            None => {
                assert!(outcome.is_ok());
                assert_eq!(*events.borrow(), ORDER);
            }
            Some((at, cause)) => {
                let (returned_step, returned_cause, held) = outcome.unwrap_err();
                assert_eq!((returned_step, returned_cause), (at, cause));
                let last = ORDER.iter().position(|s| *s == at).unwrap();
                assert_eq!(*events.borrow(), ORDER[..=last]);
                assert_eq!(drops.get(), 0);
                drop(held);
            }
        }
        assert_eq!(drops.get(), 1);
    }

    #[test]
    fn pending_and_running_always_require_health_before_commit() {
        for disposition in [
            ServiceStartDisposition::AcceptedByScm,
            ServiceStartDisposition::NotIssuedAlreadyActive,
        ] {
            for state in [ServiceStartState::StartPending, ServiceStartState::Running] {
                exercise((disposition, state), None);
            }
        }
    }

    #[test]
    fn each_failed_step_returns_the_original_failure_and_owner_without_retry() {
        for step in ORDER {
            for fault in [Fault::Refused, Fault::Cancelled, Fault::Uncertain] {
                exercise(
                    (
                        ServiceStartDisposition::AcceptedByScm,
                        ServiceStartState::StartPending,
                    ),
                    Some((step, fault)),
                );
            }
        }
    }
}
