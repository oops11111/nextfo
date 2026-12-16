use super::*;
use std::cell::Cell;

struct Fake {
    pending: usize,
    stopped: bool,
    reads: Vec<Instant>,
    error: Option<Failure>,
}
impl Fake {
    fn new(pending: usize) -> Self {
        Self {
            pending,
            stopped: false,
            reads: vec![],
            error: None,
        }
    }
}
impl Backend for Fake {
    fn startup_pending(&mut self) -> Result<Option<bool>, Failure> {
        if self.pending > 0 {
            self.pending -= 1;
            Ok(Some(true))
        } else {
            Ok((!self.stopped).then_some(false))
        }
    }
    fn startup_read(
        &mut self,
        deadline: Instant,
    ) -> Result<(DiagnosticRead, StatusReport), Failure> {
        self.reads.push(deadline);
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        Ok((
            unavailable_diagnostic(),
            crate::first_run::blocking_status(),
        ))
    }
    fn call(&mut self, _: Request) -> Result<Response, Failure> {
        panic!("no fallback or replay")
    }
}

#[test]
fn pending_caps_intervals_then_uses_remaining_budget_once() {
    let start = Instant::now();
    let mut w = StartupWindow::new(start);
    let clock = Cell::new(start);
    let mut waits = vec![];
    let mut f = Fake::new(4);
    let r = startup_poll(
        &mut f,
        &mut w,
        || clock.get(),
        |d| {
            if !d.is_zero() {
                waits.push(d.as_millis());
            }
            clock.set(clock.get() + d);
            false
        },
    );
    assert!(matches!(r, Some(Ok(_))));
    assert_eq!(waits, [50, 100, 200, 200]);
    assert_eq!(f.reads, [start + nextfo_service::client::LOCAL_BUDGET]);
}

#[test]
fn queued_time_counts_and_stop_preempts_delay() {
    let mut w = StartupWindow::new(Instant::now());
    let clock = Cell::new(w.deadline - Duration::from_millis(7));
    let mut f = Fake::new(1);
    let r = startup_poll(
        &mut f,
        &mut w,
        || clock.get(),
        |d| {
            assert_eq!(d, Duration::from_millis(7));
            clock.set(clock.get() + d);
            false
        },
    );
    assert!(matches!(r, Some(Err(Failure::Timeout))));
    f.pending = 1;
    let mut w = StartupWindow::new(clock.get());
    assert!(startup_poll(&mut f, &mut w, || clock.get(), |_| true).is_none());
    assert!(f.reads.is_empty());
}

#[test]
fn stopped_or_restarted_service_never_reuses_a_reply() {
    let mut f = Fake::new(1);
    f.stopped = true;
    let t = Instant::now();
    let mut w = StartupWindow::new(t);
    assert!(matches!(
        startup_poll(&mut f, &mut w, || t, |_| false),
        Some(Err(Failure::Unreachable))
    ));
    assert!(f.reads.is_empty());
    f.stopped = false;
    for e in [
        Failure::Busy,
        Failure::Unreachable,
        Failure::Protocol,
        Failure::Timeout,
    ] {
        f.error = Some(e);
        let actual = startup_poll(
            &mut f,
            &mut w,
            || t,
            |d| {
                assert!(d.is_zero());
                false
            },
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(actual, e);
    }
    assert_eq!(f.reads.len(), 4);
}

#[test]
fn refreshes_coalesce_without_eating_a_control_or_new_ticket() {
    for control in [Job::Stop, Job::SetFront(None), Job::Refresh] {
        let (tx, rx) = std::sync::mpsc::channel();
        for value in [Job::Refresh, Job::StartupRefresh(Instant::now())] {
            tx.send(Ticketed { ticket: 3, value }).unwrap();
        }
        let ticket = if matches!(control, Job::Refresh) {
            4
        } else {
            3
        };
        tx.send(Ticketed {
            ticket,
            value: control,
        })
        .unwrap();
        let mut next = None;
        assert!(wait_startup(&rx, 3, &mut next, Duration::ZERO));
        let job = next.unwrap();
        assert_eq!(job.ticket, ticket);
        assert!(!matches!(job.value, Job::Refresh | Job::StartupRefresh(_)) || ticket == 4);
    }
}
