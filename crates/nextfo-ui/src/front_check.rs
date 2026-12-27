//! Explicit checks are short-lived UI state. The service alone may record
//! protected exit observations. A port test never changes the worker's route.
use super::*;
use crate::model::{CheckLine, Failure, Resident};
use nextfo_service::protocol::{
    FrontCheckPath as Path, FrontCheckResult as ResultCode, FrontEntry,
};
use std::time::{Duration, Instant};

pub(super) struct Attempt {
    started: Instant,
    ticket: u64,
    front_ref: String,
    path: Path,
    label: Option<Key>,
}

impl Attempt {
    fn expired(&self) -> bool {
        let timeout = if self.label.is_some() {
            Duration::from_secs(60)
        } else {
            nextfo_service::client::BUSINESS_BUDGET + nextfo_service::client::LOCAL_BUDGET
        };
        self.started.elapsed() >= timeout
    }
}

impl NextfoApp {
    fn selected_node(&self) -> Option<&FrontEntry> {
        let (list, id) = match &self.first_run {
            Some(fr) if fr.step() == Step::Accel && fr.busy().is_none() => {
                (fr.fronts()?, fr.chosen()?)
            }
            None if self.vm.view() == View::AccelPanel => {
                (self.vm.fronts()?, self.vm.meta.front_ref.as_deref()?)
            }
            _ => return None,
        };
        list.fronts.iter().find(|f| f.id == id)
    }

    fn check_path(&self) -> Option<Path> {
        if !self.backend_started
            || self.exiting
            || self.watch.pending
            || !self.vm.first_run_connect_enabled()
            || self.vm.panel_busy().is_some()
        {
            return None;
        }
        let node = self.selected_node()?;
        match self.vm.resident()? {
            Resident::Unprotected if node.protocol != "hysteria2" => Some(Path::Port),
            Resident::Protected if self.first_run.is_none() && self.vm.diagnostic_current() => {
                let stamp = crate::backend::eligible_stamp(self.vm.diagnostic()?)?;
                Some(Path::Protected { stamp })
            }
            _ => None,
        }
    }

    fn current_attempt(&self) -> Option<&Attempt> {
        let attempt = self.filter.manual.as_ref()?;
        (self.vm.accepts_ticket(attempt.ticket)
            && !attempt.expired()
            && self.selected_node()?.id == attempt.front_ref
            && self.check_path()? == attempt.path)
            .then_some(attempt)
    }

    fn front_feedback(&self) -> Option<Key> {
        Some(self.current_attempt()?.label.unwrap_or(Key::FrontChecking))
    }

    pub(super) fn front_waiting(&self) -> bool {
        self.current_attempt().is_some_and(|a| a.label.is_none())
    }

    pub(super) fn discard_stale_check(&mut self) {
        if self.current_attempt().is_none() {
            self.filter.manual = None;
        }
    }

    fn start_front_check(&mut self, started: Instant) -> bool {
        let Some(path) = self.check_path() else {
            return false;
        };
        if self.front_waiting() {
            return false;
        }
        let Some(node) = self.selected_node() else {
            return false;
        };
        let front_ref = node.id.clone();
        self.login.cancel();
        let sent = self
            .queue(Job::CheckFront {
                front_ref: front_ref.clone(),
                path: path.clone(),
                started,
            })
            .is_ok();
        if sent && matches!(path, Path::Protected { .. }) {
            // Discard the last card and stale rankings before this probe.
            // A failed or uncertain reply must not leave a previous pass.
            self.vm.clear_exit_check();
            self.filter.clear_history();
        }
        self.filter.manual = Some(Attempt {
            started,
            ticket: self.vm.ticket(),
            front_ref,
            path,
            label: (!sent).then_some(Key::FrontUnavailable),
        });
        sent
    }

    pub(super) fn front_checked(&mut self, start: Instant, result: Result<ResultCode, Failure>) {
        let Some(a) = self
            .current_attempt()
            .filter(|a| a.started == start && a.label.is_none())
        else {
            return;
        };
        let mut read_history = false;
        let label = match (&a.path, result) {
            (Path::Port, Ok(ResultCode::Reachable)) => Key::FrontReachable,
            (Path::Port, Ok(ResultCode::Unreachable)) => Key::FrontUnreachable,
            (Path::Port, Ok(ResultCode::Unsupported)) => Key::FrontUnsupported,
            (Path::Port, Ok(ResultCode::Busy)) => Key::FrontBusy,
            (Path::Protected { .. }, Ok(ResultCode::NotActive)) => Key::FrontNotActive,
            (Path::Protected { .. }, Ok(ResultCode::Protected { egress })) => {
                read_history = true;
                CheckLine::from_egress(egress).key()
            }
            (_, Err(e)) => e.key(),
            _ => Key::FrontUnavailable,
        };
        if let Some(a) = self.filter.manual.as_mut() {
            a.label = Some(label);
        }
        if read_history {
            self.read_front_history(Instant::now());
        }
    }

    fn can_connect_selected(&self) -> bool {
        self.first_run.is_none()
            && !self.exiting
            && self.backend_started
            && self.selected_node().is_some()
            && !self.watch.pending
            && !self.front_waiting()
            && !self.vm.check_url_absent()
            && self.vm.panel_busy().is_none()
            && self.vm.pending().is_none()
            && self.vm.main_enabled()
            && self.vm.main_button().action == MainAction::Send(Command::Connect)
    }

    fn connect_selected(&mut self) -> bool {
        if !self.can_connect_selected() {
            return false;
        }
        let Some(id) = self.vm.meta.front_ref.clone() else {
            return false;
        };
        // Same serialized channel as the normal Connect. Never continue
        // with an older selection if the channel rejected this choice.
        if self.queue(Job::SetFront(Some(id))).is_err() || !self.send(Command::Connect) {
            return false;
        }
        self.filter.manual = None;
        self.vm.show(View::Main);
        // The existing protected-state transition owns the one egress probe.
        true
    }

    pub(super) fn front_check_controls(&mut self, ui: &mut egui::Ui, idle: bool) {
        let lang = self.vm.lang;
        let t = |key: Key| key.text(lang);
        let direct = self.vm.resident() == Some(Resident::Unprotected);
        let protected = self.vm.resident() == Some(Resident::Protected);
        let selected = self.selected_node();
        let available = self.check_path().is_some();
        let hint = match selected {
            None => Key::FrontPick,
            Some(f) if direct && f.protocol == "hysteria2" => Key::FrontUnsupported,
            Some(_) if direct && available => Key::FrontDirect,
            Some(_) => Key::FrontUnavailable,
        };
        if let Some(f) = selected {
            ui.add(
                egui::Label::new(RichText::new(format!("{} · {}", f.name, f.protocol)).strong())
                    .truncate(),
            );
        }
        if !protected || !available {
            ui.label(RichText::new(t(hint)).size(12.).color(c(palette::MUTED)));
        }
        ui.horizontal_wrapped(|ui| {
            let key = if protected {
                Key::FrontCheck
            } else {
                Key::FrontPort
            };
            if ui
                .add_enabled(
                    idle && available && !self.front_waiting(),
                    egui::Button::new(t(key)),
                )
                .clicked()
            {
                self.start_front_check(Instant::now());
            }
            if self.vm.check_url_absent() && direct {
                ui.label(RichText::new(t(Key::CheckNoUrl)).size(12.));
            } else if self.first_run.is_some() {
                ui.label(RichText::new(t(Key::FrontReady)).size(12.));
            } else if direct
                && ui
                    .add_enabled(
                        idle && self.can_connect_selected(),
                        egui::Button::new(t(Key::FrontConnect)),
                    )
                    .clicked()
            {
                self.connect_selected();
            }
        });
        if let Some(label) = self.front_feedback() {
            let color = match label {
                Key::FrontReachable | Key::CheckPassed => palette::TEAL,
                Key::FrontChecking => palette::MUTED,
                _ => palette::OCHRE_RED,
            };
            ui.colored_label(c(color), t(label));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{diagnostic, stamp, status};
    use nextfo_service::protocol::{
        BlockReason, EgressCheck, FrontEntry, Request, Response, UiState,
    };

    fn fixture(state: UiState) -> (NextfoApp, Receiver<Ticketed<Job>>) {
        let (tx, rx) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(tx, mpsc::channel().1);
        app.vm.apply_status(Some(status(state, 1)));
        app.vm.apply_fronts(Ok(FrontsView {
            fronts: [("a", "ss"), ("b", "hysteria2")]
                .map(|(id, protocol)| FrontEntry {
                    id: id.into(),
                    name: id.into(),
                    protocol: protocol.into(),
                })
                .to_vec(),
            skipped: 0,
            unlisted: 0,
        }));
        app.vm.show(View::AccelPanel);
        assert!(app.vm.select_front(Some("a".into())));
        (app, rx)
    }

    #[test]
    fn port_is_opt_in_single_shot_and_isolated_from_history() {
        let (mut app, rx) = fixture(UiState::Unprotected);
        let now = Instant::now();
        assert!(rx.try_recv().is_err());
        assert!(app.start_front_check(now));
        assert!(!app.start_front_check(now));
        assert_eq!(
            rx.try_recv().unwrap().value,
            Job::CheckFront {
                front_ref: "a".into(),
                path: Path::Port,
                started: now
            }
        );
        app.front_checked(now, Ok(ResultCode::Reachable));
        assert_eq!(app.front_feedback(), Some(Key::FrontReachable));
        assert!(rx.try_recv().is_err());
        assert!(app.vm.select_front(Some("b".into())));
        assert_eq!(app.front_feedback(), None);
        assert!(!app.start_front_check(now));
        assert!(app.vm.select_front(None));
        assert!(!app.start_front_check(now));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn wizard_checks_its_own_choice_for_both_import_sources_without_connecting() {
        for file in [true, false] {
            let (mut app, rx) = fixture(UiState::Unprotected);
            let mut fr = FirstRun::new();
            fr.on_service(Some(&crate::first_run::blocking_status()));
            fr.understood();
            fr.pick_exit_file().unwrap();
            fr.file_picked(Some(std::env::temp_dir().join("synthetic.yaml")))
                .unwrap();
            fr.import_finished(Ok(nextfo_service::protocol::LandingSummary {
                check_url_present: Some(true),
                check_url_plaintext_http: false,
                protocol: "vless".into(),
                connect_ready: true,
            }));
            fr.exit_continue();
            if file {
                fr.pick_subscription().unwrap();
                fr.file_picked(Some(std::env::temp_dir().join("fronts.yaml")))
                    .unwrap();
            } else {
                fr.subscribe("https://synthetic.invalid/sub").unwrap();
            }
            fr.subscribe_finished(Ok((1, 0))).unwrap();
            fr.fronts_finished(Ok(FrontsView {
                fronts: vec![FrontEntry {
                    id: "wizard".into(),
                    name: "fixture".into(),
                    protocol: "ss".into(),
                }],
                skipped: 0,
                unlisted: 0,
            }));
            fr.choose_front(Some("wizard".into()));
            app.first_run = Some(fr);
            let started = Instant::now();
            assert!(!app.connect_selected());
            assert!(app.start_front_check(started));
            assert_eq!(
                rx.try_recv().unwrap().value,
                Job::CheckFront {
                    front_ref: "wizard".into(),
                    path: Path::Port,
                    started
                }
            );
            app.front_checked(started, Ok(ResultCode::Unreachable));
            assert_eq!(app.front_feedback(), Some(Key::FrontUnreachable));
            assert_eq!(app.vm.meta.front_ref.as_deref(), Some("a"));
            assert_eq!(app.first_run.as_ref().unwrap().step(), Step::Accel);
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn invalid_late_and_failed_results_cannot_turn_into_a_pass() {
        let (mut app, rx) = fixture(UiState::Unprotected);
        let t = Instant::now();
        assert!(app.start_front_check(t));
        app.front_checked(t - Duration::from_secs(1), Ok(ResultCode::Reachable));
        assert!(app.front_waiting());
        app.front_checked(
            t,
            Ok(ResultCode::Protected {
                egress: EgressCheck::MatchesLanding,
            }),
        );
        assert_eq!(app.front_feedback(), Some(Key::FrontUnavailable));
        assert_eq!(rx.try_iter().count(), 1);
        let t = Instant::now();
        assert!(app.start_front_check(t));
        app.vm.show(View::Main);
        app.discard_stale_check();
        app.vm.show(View::AccelPanel);
        app.front_checked(t, Ok(ResultCode::Reachable));
        assert_eq!(app.front_feedback(), None);
        drop(rx);
        assert!(!app.start_front_check(Instant::now()));
        assert_eq!(app.front_feedback(), Some(Key::FrontUnavailable));
    }

    #[test]
    fn selected_but_not_active_does_not_retry_or_change_the_preference() {
        let (mut app, rx) = fixture(UiState::Protected);
        app.vm.apply_diagnostic(0, diagnostic(1, 1));
        let t = Instant::now();
        assert!(app.start_front_check(t));
        app.front_checked(t, Ok(ResultCode::NotActive));
        assert_eq!(app.front_feedback(), Some(Key::FrontNotActive));
        assert_eq!(app.vm.meta.front_ref.as_deref(), Some("a"));
        assert_eq!(rx.try_iter().count(), 1);
    }

    #[test]
    fn no_direct_dial_when_not_clean_or_no_service() {
        for state in [
            UiState::Blocked {
                reason: BlockReason::KeptAfterDisconnect,
            },
            UiState::Protected,
            UiState::Connecting,
        ] {
            let (mut app, rx) = fixture(state);
            assert!(!app.start_front_check(Instant::now()));
            assert!(!app.connect_selected());
            assert!(rx.try_recv().is_err());
        }
        let (mut app, rx) = fixture(UiState::Unprotected);
        app.vm.apply_status(None);
        assert!(!app.start_front_check(Instant::now()));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn active_reply_is_bound_to_stamp_and_selection_and_refreshes_only_history() {
        let (mut app, rx) = fixture(UiState::Protected);
        app.vm.apply_diagnostic(0, diagnostic(1, 1));
        let t = Instant::now();
        assert!(app.start_front_check(t));
        assert_eq!(
            rx.try_recv().unwrap().value,
            Job::CheckFront {
                front_ref: "a".into(),
                path: Path::Protected { stamp: stamp(1, 1) },
                started: t
            }
        );
        let matched = ResultCode::Protected {
            egress: EgressCheck::MatchesLanding,
        };
        app.front_checked(t, Ok(matched));
        assert_eq!(app.front_feedback(), Some(Key::CheckPassed));
        assert!(matches!(
            rx.try_recv().unwrap().value,
            Job::ReadObservations(_)
        ));
        let t2 = Instant::now();
        assert!(app.start_front_check(t2));
        rx.try_recv().unwrap();
        app.vm.apply_diagnostic(0, diagnostic(1, 2));
        app.front_checked(t2, Ok(matched));
        assert_eq!(app.front_feedback(), None);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn explicit_protected_connection_sets_the_front_before_connect() {
        let (mut app, rx) = fixture(UiState::Unprotected);
        assert!(app.connect_selected());
        assert_eq!(
            rx.try_recv().unwrap().value,
            Job::SetFront(Some("a".into()))
        );
        assert_eq!(rx.try_recv().unwrap().value, Job::Run(Command::Connect));
        assert_eq!(app.vm.view(), View::Main);
        app.handle_outcome(Outcome::Done(Command::Connect));
        app.fire_auto_check();
        assert!(rx.try_recv().is_err());
        app.handle_status(Ok(status(UiState::Protected, 2)));
        app.fire_auto_check();
        app.fire_auto_check();
        assert_eq!(rx.try_recv().unwrap().value, Job::Run(Command::Check));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn worker_forwards_only_the_chosen_ref_and_never_replays_or_falls_back() {
        struct Fake(usize);
        impl Backend for Fake {
            fn call(&mut self, r: Request) -> Result<Response, Failure> {
                self.0 += 1;
                assert!(
                    matches!(r, Request::CheckFront { front_ref, path: Path::Port } if front_ref == "a")
                );
                Err(Failure::Timeout)
            }
        }
        let (tx, rx) = mpsc::channel();
        let (out, replies) = mpsc::channel();
        let t = Instant::now();
        let mut fake = Fake(0);
        for started in [t - Duration::from_secs(3), t] {
            tx.send(Ticketed {
                ticket: 7,
                value: Job::CheckFront {
                    front_ref: "a".into(),
                    path: Path::Port,
                    started,
                },
            })
            .unwrap();
        }
        tx.send(Ticketed {
            ticket: 7,
            value: Job::Stop,
        })
        .unwrap();
        run_worker(&mut fake, &rx, &out, &|| {}, POLL_INTERVAL);
        assert_eq!(fake.0, 1);
        assert_eq!(
            replies
                .try_iter()
                .filter(|r| matches!(r.value, Update::FrontChecked(_, Err(Failure::Timeout))))
                .count(),
            2
        );
    }
}
