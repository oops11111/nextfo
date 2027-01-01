//! Session-local opt-in. The app uses fresh worker polls as its clock;
//! the worker serializes active requests with manual commands.
use super::*;
use crate::model::{Failure, Resident};
use nextfo_service::diagnostic_client::DiagnosticRead;
use nextfo_service::diagnostics::{
    DiagnosticFailure, DiagnosticSession, FailureKind, FailureStage, Freshness, GuardObservation,
    ProcessObservation, SnapshotStamp,
};
use nextfo_service::protocol::FrontHealth;
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(super) struct Watch {
    // A missing deadline means disabled. Never serialized to Meta.
    due: Option<Instant>,
    stamp: Option<SnapshotStamp>,
    changed: bool,
    trying: bool,
    pub(super) pending: bool,
    pub(super) label: Option<Key>,
}

impl NextfoApp {
    fn watch_start_stamp(&self) -> Option<SnapshotStamp> {
        if self.first_run.is_some()
            || !self.backend_started
            || self.exiting
            || self.vm.resident() != Some(Resident::Protected)
            || self.vm.chosen_front_name().is_none()
            || !self
                .vm
                .meta
                .group
                .contains(self.vm.meta.front_ref.as_ref()?)
            || !self.vm.diagnostic_current()
            || self.vm.pending().is_some()
            || self.vm.panel_busy().is_some()
            || self.watch.pending
        {
            return None;
        }
        crate::backend::eligible_stamp(self.vm.diagnostic()?)
    }

    fn start_watch(&mut self, now: Instant) {
        if let Some(stamp) = self.watch_start_stamp() {
            self.watch = Watch {
                due: Some(now + PERIOD),
                stamp: Some(stamp),
                label: Some(Key::WatchReady),
                ..Default::default()
            };
        }
    }

    pub(super) fn stop_watch(&mut self) {
        self.watch = Watch::default();
    }

    fn disable_watch(&mut self) {
        if self.watch.pending {
            // Yield queued work to Refresh. A request already issued can
            // still return a confirmed selection, but cannot rearm the timer.
            self.watch.due = None;
            self.refresh();
        } else {
            self.stop_watch();
        }
    }

    pub(super) fn watch_controls(&mut self, ui: &mut egui::Ui, idle: bool) {
        let lang = self.vm.lang;
        let mut on = self.watch.due.is_some();
        let enabled = on || (idle && self.watch_start_stamp().is_some());
        if ui
            .add_enabled(
                enabled,
                egui::Checkbox::new(&mut on, Key::WatchEnable.text(lang)),
            )
            .changed()
        {
            if on {
                self.start_watch(Instant::now());
            } else {
                self.disable_watch();
            }
        }
        if let Some(key) = self.watch.label {
            ui.label(RichText::new(key.text(lang)).size(12.0));
        }
    }

    fn watch_failed(&mut self, key: Key) {
        self.stop_watch();
        self.watch.label = Some(key);
    }

    fn watch_stamp(&self) -> Option<SnapshotStamp> {
        if !self.vm.diagnostic_current() {
            return None;
        }
        let DiagnosticRead::Detailed(r) = self.vm.diagnostic()? else {
            return None;
        };
        let stamp = r.stamp.as_ref()?;
        let previous = self.watch.stamp.as_ref()?;
        if r.freshness != Freshness::Current
            || r.guard != GuardObservation::Blocking
            || stamp.instance != previous.instance
            || stamp.generation < previous.generation
        {
            return None;
        }
        let blocked =
            self.vm.resident() == Some(Resident::Blocked(crate::model::BlockKind::LinkFailed));
        let exited = blocked
            && (self.watch.changed || stamp.generation - previous.generation <= 1)
            && r.cleanup_pending
            && r.session == DiagnosticSession::CleanupPending
            && r.process == ProcessObservation::Exited;
        let reaped = blocked
            && r.session == DiagnosticSession::Idle
            && !r.cleanup_pending
            && r.process == ProcessObservation::NotStarted
            && (self.watch.changed || stamp.generation - previous.generation <= 1)
            && matches!(
                r.last_failure,
                Some(DiagnosticFailure {
                    stage: FailureStage::DataPlane,
                    kind: FailureKind::Exited
                })
            );
        let trying = self.watch.trying
            && blocked
            && r.process == ProcessObservation::NotStarted
            && !r.cleanup_pending
            && r.session == DiagnosticSession::Idle;
        let active = self.vm.resident() == Some(Resident::Protected)
            && crate::backend::eligible_stamp(self.vm.diagnostic()?).is_some();
        (exited || reaped || ((trying || active) && (self.watch.changed || stamp == previous)))
            .then(|| stamp.clone())
    }

    pub(super) fn tick_watch(&mut self, now: Instant) {
        let Some(due) = self.watch.due else { return };
        if self.watch.pending
            || self.front_waiting()
            || self.vm.pending().is_some()
            || self.vm.panel_busy().is_some()
            || self.vm.overlay().is_some()
            || self.vm.cleanup_confirmation().is_some()
        {
            return;
        }
        let Some(front_ref) = self
            .vm
            .meta
            .front_ref
            .clone()
            .filter(|_| self.first_run.is_none() && !self.exiting)
        else {
            self.stop_watch();
            return;
        };
        // The first observation of a process exit invalidates its own
        // generation. Wait for Current before treating it as an exit.
        if matches!(self.vm.diagnostic(), Some(DiagnosticRead::Detailed(r))
            if r.freshness == Freshness::Stale && r.cleanup_pending
                && r.guard == GuardObservation::Blocking)
        {
            self.watch.label = Some(Key::WatchUnknown);
            return;
        }
        let Some(stamp) = self.watch_stamp() else {
            self.watch_failed(Key::WatchStopped);
            return;
        };
        self.watch.changed = false;
        self.watch.stamp = Some(stamp.clone());
        // A confirmed process exit needs no third failure or additional timer wait.
        if now >= due || self.vm.cleanup_may_be_pending() {
            let job = {
                let members = self.ranked_members(&front_ref);
                if !members.contains(&front_ref) {
                    self.watch_failed(Key::WatchStopped);
                    return;
                }
                Job::WatchGroup(front_ref, stamp, members)
            };
            if self.queue(job).is_err() {
                self.watch_failed(Key::WatchStopped);
                return;
            }
            self.watch.pending = true;
            self.watch.label = Some(Key::WatchRunning);
        }
    }

    pub(super) fn watch_finished(&mut self, reply: Result<(FrontHealth, String), Failure>) {
        if !self.watch.pending {
            return;
        }
        self.watch.pending = false;
        let label = match reply {
            Ok((FrontHealth::Exhausted, _)) => return self.watch_failed(Key::WatchExhausted),
            Ok((state @ (FrontHealth::Switched | FrontHealth::Trying), id)) => {
                if id.is_empty()
                    || (!self.vm.meta.group.contains(&id))
                    || self.vm.meta.front_ref.as_ref() == Some(&id)
                    || !self
                        .vm
                        .fronts()
                        .is_some_and(|f| f.fronts.iter().any(|n| n.id == id))
                {
                    return self.watch_failed(Key::WatchStopped);
                }
                self.vm.meta.front_ref = Some(id.clone());
                self.set_front(Some(id));
                self.persist_meta();
                self.watch.changed = true;
                self.watch.trying = state == FrontHealth::Trying;
                if self.watch.trying {
                    Key::WatchTrying
                } else {
                    Key::WatchSwitched
                }
            }
            Ok((state, id)) if self.vm.meta.front_ref.as_ref() == Some(&id) => match state {
                FrontHealth::Healthy => Key::WatchHealthy,
                FrontHealth::Suspect => Key::WatchSuspect,
                FrontHealth::Unknown => Key::WatchUnknown,
                FrontHealth::Waiting => Key::WatchReady,
                _ => unreachable!(),
            },
            Err(Failure::Busy) => Key::WatchReady,
            _ => return self.watch_failed(Key::WatchStopped),
        };
        if self.watch.due.is_some() {
            self.watch.label = Some(label);
            self.watch.due = Some(Instant::now() + PERIOD);
        } else {
            self.stop_watch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{diagnostic, stamp, status};
    use nextfo_service::protocol::{BlockReason, FrontEntry, UiState};

    fn fixture() -> (NextfoApp, Receiver<Ticketed<Job>>) {
        let (tx, rx) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(tx, mpsc::channel().1);
        app.vm.apply_status(Some(status(UiState::Protected, 1)));
        app.vm.apply_diagnostic(0, diagnostic(1, 1));
        app.vm.apply_fronts(Ok(FrontsView {
            fronts: ["a", "b"]
                .map(|id| FrontEntry {
                    id: id.into(),
                    name: id.into(),
                    protocol: "ss".into(),
                })
                .to_vec(),
            skipped: 0,
            unlisted: 0,
        }));
        assert!(app.vm.select_front(Some("a".into())));
        assert!(app.watch_start_stamp().is_none());
        app.vm.meta.group = vec!["a".into(), "b".into()];
        (app, rx)
    }

    #[test]
    fn opt_in_requires_current_protected_selection_and_no_setup() {
        let (mut app, rx) = fixture();
        let now = Instant::now();
        app.tick_watch(now + PERIOD);
        assert!(rx.try_recv().is_err());
        app.first_run = Some(FirstRun::new());
        assert!(app.watch_start_stamp().is_none());
        app.first_run = None;
        assert!(app.vm.select_front(None));
        assert!(app.watch_start_stamp().is_none());
        assert!(app.vm.select_front(Some("a".into())));
        app.start_watch(now);
        app.tick_watch(now + PERIOD - Duration::from_millis(1));
        assert!(rx.try_recv().is_err());
        app.tick_watch(now + PERIOD);
        app.tick_watch(now + PERIOD);
        assert_eq!(
            rx.try_recv().unwrap().value,
            Job::WatchGroup("a".into(), stamp(1, 1), vec!["a".into(), "b".into()])
        );
        assert!(rx.try_recv().is_err());
        app.disable_watch();
        assert_eq!(rx.try_recv().unwrap().value, Job::Refresh);
        app.watch_finished(Ok((FrontHealth::Switched, "b".into())));
        assert_eq!(
            rx.try_recv().unwrap().value,
            Job::SetFront(Some("b".into()))
        );
        assert_eq!(app.vm.chosen_front_name(), Some("b"));
        assert_eq!(app.saved_meta.front_ref.as_deref(), Some("b"));
        assert!(app.watch.due.is_none());
    }

    #[test]
    fn watch_accepts_only_confirmed_reaped_exit() {
        let (mut app, _) = fixture();
        let now = Instant::now();
        app.start_watch(now);
        app.vm.apply_status(Some(status(
            UiState::Blocked {
                reason: BlockReason::ConnectFailed,
            },
            2,
        )));
        let DiagnosticRead::Detailed(mut r) = diagnostic(1, 2) else {
            unreachable!()
        };
        r.process = ProcessObservation::NotStarted;
        r.session = DiagnosticSession::Idle;
        r.cleanup_pending = false;
        r.last_failure = None;
        app.vm
            .apply_diagnostic(0, DiagnosticRead::Detailed(r.clone()));
        assert!(app.watch_stamp().is_none());
        r.last_failure = Some(DiagnosticFailure {
            stage: FailureStage::DataPlane,
            kind: FailureKind::Exited,
        });
        app.vm.apply_diagnostic(0, DiagnosticRead::Detailed(r));
        assert_eq!(app.watch_stamp(), Some(stamp(1, 2)));
    }

    #[test]
    fn stale_then_confirmed_exit_and_blocked_retry_use_fresh_stamps() {
        let (mut app, rx) = fixture();
        let now = Instant::now();
        app.start_watch(now);
        app.vm.apply_status(Some(status(
            UiState::Blocked {
                reason: BlockReason::ConnectFailed,
            },
            2,
        )));
        for (freshness, generation) in [
            (Freshness::Stale, 2),
            (Freshness::Current, 2),
            (Freshness::Current, 3),
        ] {
            let DiagnosticRead::Detailed(mut r) = diagnostic(1, generation) else {
                unreachable!()
            };
            r.cleanup_pending = generation == 2;
            r.freshness = freshness;
            r.session = if r.cleanup_pending {
                DiagnosticSession::CleanupPending
            } else {
                DiagnosticSession::Idle
            };
            r.process = if r.cleanup_pending {
                ProcessObservation::Exited
            } else {
                ProcessObservation::NotStarted
            };
            app.vm.apply_diagnostic(0, DiagnosticRead::Detailed(r));
            app.tick_watch(if generation == 2 {
                now
            } else {
                now + PERIOD * generation as u32
            });
            if freshness == Freshness::Stale {
                assert!(rx.try_recv().is_err());
                continue;
            }
            assert_eq!(
                rx.try_recv().unwrap().value,
                Job::WatchGroup(
                    if generation == 2 { "a" } else { "b" }.into(),
                    stamp(1, generation),
                    if generation == 2 {
                        vec!["a".into(), "b".into()]
                    } else {
                        vec!["b".into(), "a".into()]
                    }
                )
            );
            if generation == 2 {
                app.watch_finished(Ok((FrontHealth::Trying, "b".into())));
                assert_eq!(
                    rx.try_recv().unwrap().value,
                    Job::SetFront(Some("b".into()))
                );
            }
        }
        app.watch_finished(Ok((FrontHealth::Exhausted, "b".into())));
        assert_eq!(app.watch.label, Some(Key::WatchExhausted));
        assert!(app.watch.due.is_none());
        assert_eq!(app.vm.chosen_front_name(), Some("b"));
    }

    #[test]
    fn worker_issues_only_dedicated_request_and_yields_to_queued_disconnect() {
        use crate::backend::fake::FakeBackend;
        use nextfo_service::protocol::{Request, Response};
        for disconnect in [true, false] {
            let (tx, jobs) = mpsc::channel();
            let (up, updates) = mpsc::channel();
            let queue = |value| tx.send(Ticketed { ticket: 0, value }).unwrap();
            let mut fake = FakeBackend::default();
            queue(Job::SetFront(Some("a".into())));
            queue(Job::WatchGroup("a".into(), stamp(1, 2), vec!["a".into()]));
            let expected = if disconnect {
                queue(Job::Run(Command::Disconnect));
                fake.replies
                    .push_back(Ok(Response::Disconnected { block_kept: true }));
                Request::Disconnect
            } else {
                fake.replies.push_back(Ok(Response::FrontWatch {
                    state: FrontHealth::Healthy,
                    front_ref: "a".into(),
                }));
                Request::WatchGroup {
                    members: vec!["a".into()],
                    front_ref: "a".into(),
                    stamp: stamp(1, 2),
                }
            };
            run_worker(&mut fake, &jobs, &up, &|| queue(Job::Stop), Duration::ZERO);
            assert_eq!(fake.seen, [expected]);
            let result = if disconnect {
                Err(Failure::Busy)
            } else {
                Ok((FrontHealth::Healthy, "a".into()))
            };
            assert_eq!(updates.try_recv().unwrap().value, Update::Watched(result));
        }
    }

    #[test]
    fn manual_commands_and_ambiguous_outcomes_prevent_late_switches() {
        for cmd in [
            Command::Unlock,
            Command::Disconnect,
            Command::UpdateSubscription,
        ] {
            let (mut app, rx) = fixture();
            let now = Instant::now();
            app.start_watch(now);
            app.tick_watch(now + PERIOD);
            assert!(app.send(cmd));
            app.watch_finished(Ok((FrontHealth::Switched, "b".into())));
            assert!(app.watch.due.is_none());
            assert_eq!(app.vm.chosen_front_name(), Some("a"));
            assert_eq!(rx.try_iter().count(), 2);
        }
        let (mut app, rx) = fixture();
        let now = Instant::now();
        app.start_watch(now);
        app.tick_watch(now + PERIOD);
        app.watch_finished(Ok((FrontHealth::Unknown, "a".into())));
        assert!(app.watch.due.is_some());
        app.tick_watch(now + PERIOD * 2);
        app.watch_finished(Err(Failure::Unknown));
        app.tick_watch(now + PERIOD * 3);
        assert_eq!(rx.try_iter().count(), 2);
        assert!(app.watch.due.is_none());
        assert_eq!(app.vm.chosen_front_name(), Some("a"));
    }
}
