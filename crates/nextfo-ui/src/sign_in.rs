//! One bounded sign-in intent. No retry after sending a mutation.
use super::*;
use crate::model::Link;
use nextfo_service::diagnostic_client::DiagnosticRead;
use nextfo_service::diagnostics::{DiagnosticSession, Freshness, GuardObservation};
use nextfo_service::protocol::{BlockReason, SessionState, UiState};
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(45);

#[derive(Default)]
pub(super) struct Login {
    pending: Option<(Instant, Option<String>)>,
    deferred_list: bool,
    pub(super) save_failed: bool,
}

impl Login {
    pub(super) fn new(at_login: bool, meta: &Meta) -> Self {
        let enabled = at_login && !meta.auto_connect_off && meta.landing_imported_at.is_some();
        Self {
            pending: enabled.then(|| (Instant::now(), meta.front_ref.clone())),
            deferred_list: enabled && meta.front_ref.is_some(),
            ..Default::default()
        }
    }
    pub(super) fn waiting(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn cancel(&mut self) {
        self.pending = None
    }
}

fn eligible(vm: &ViewModel) -> bool {
    let (Link::Status(s), Some(DiagnosticRead::Detailed(d))) = (vm.link(), vm.diagnostic()) else {
        return false;
    };
    if !vm.diagnostic_current()
        || d.freshness != Freshness::Current
        || d.stamp.is_none()
        || d.cleanup_pending
        || d.session != DiagnosticSession::Idle
        || s.session != SessionState::Idle
        || s.guard_error.is_some()
    {
        return false;
    }
    let Some(g) = s.guard.as_ref() else {
        return false;
    };
    match (s.ui, d.guard) {
        (UiState::Unprotected, GuardObservation::Clean) => g.is_clean(),
        (
            UiState::Blocked {
                reason: BlockReason::FoundAtStartup,
            },
            GuardObservation::Blocking,
        ) => g.blocking_shape(),
        _ => false,
    }
}

impl NextfoApp {
    pub(super) fn tick_login(&mut self, now: Instant) {
        // A cancelled login still owes validation for subsequent manual
        // connects. Do not issue this passive read over another UI action.
        if self.login.deferred_list
            && self.vm.resident().is_some()
            && self.first_run.is_none()
            && !self.exiting
            && self.vm.pending().is_none()
            && self.vm.panel_busy().is_none()
            && self.vm.view() == View::Main
        {
            self.login.deferred_list = false;
            if self.vm.front_choice_unsettled() {
                self.list_fronts();
            }
        }
        let Some((started, choice)) = self.login.pending.as_ref() else {
            return;
        };
        if now.saturating_duration_since(*started) >= WINDOW
            || self.exiting
            || self.first_run.is_some()
            || !self.backend_started
            || self.vm.view() != View::Main
            || self.vm.ticket() != 0
            || self.vm.meta.auto_connect_off
            || self.vm.meta.front_ref != *choice
            || !self.vm.first_run_connect_enabled()
        {
            self.login.cancel();
            return;
        }
        // Cold SCM starts may not have a pipe yet. Passive polling owns the wait.
        if self.vm.resident().is_none() {
            return;
        }
        if !eligible(&self.vm) {
            self.login.cancel();
            return;
        }
        if self.vm.panel_busy().is_some() {
            return;
        }
        let Some((_, choice)) = self.login.pending.take() else {
            return;
        };
        if choice.is_some()
            && (self.vm.list_failure().is_some() || self.vm.chosen_front_name().is_none())
        {
            return;
        }
        // SetFront and Run share one ordered worker channel. Never connect
        // with the worker's default if the saved reference was not submitted.
        if self.vm.main_enabled() && self.queue(Job::SetFront(choice)).is_ok() {
            self.send(Command::Connect);
        }
    }

    pub(super) fn login_controls(&mut self, ui: &mut egui::Ui) {
        let mut enabled = !self.vm.meta.auto_connect_off;
        if ui
            .checkbox(&mut enabled, Key::LoginConnect.text(self.vm.lang))
            .changed()
        {
            self.login.cancel();
            self.vm.meta.auto_connect_off = !enabled;
            self.persist_meta();
        }
        if self.login.save_failed {
            ui.colored_label(
                c(palette::OCHRE_RED),
                Key::LoginSaveFailed.text(self.vm.lang),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{diagnostic, status};
    use nextfo_service::protocol::{FrontEntry, GuardSummary};
    fn ready(front: Option<&str>) -> (NextfoApp, Receiver<Ticketed<Job>>) {
        let (tx, rx) = mpsc::channel();
        let mut a = ui_submit_integration_tests::own_app(tx, mpsc::channel().1);
        a.vm.meta.landing_imported_at = Some(17);
        a.vm.meta.front_ref = front.map(str::to_owned);
        a.login = Login::new(true, &a.vm.meta);
        snapshot(&mut a, UiState::Unprotected, false);
        (a, rx)
    }
    fn snapshot(a: &mut NextfoApp, ui: UiState, cleanup: bool) {
        let mut d = diagnostic(1, 1);
        let blocked = matches!(ui, UiState::Blocked { .. });
        if let DiagnosticRead::Detailed(r) = &mut d {
            r.session = DiagnosticSession::Idle;
            r.guard = if blocked {
                GuardObservation::Blocking
            } else {
                GuardObservation::Clean
            };
            r.cleanup_pending = cleanup;
        }
        let mut s = status(ui, 1);
        s.guard = Some(GuardSummary {
            provider_present: blocked,
            sublayer_present: blocked,
            permit_filters: 0,
            block_filters: if blocked { 2 } else { 0 },
        });
        a.vm.apply_diagnostic(0, d);
        a.handle_status(Ok(s));
    }
    #[test]
    fn release_click_cancels_auto_connect_and_cannot_queue_twice() {
        let (mut a, rx) = ready(None);
        a.release_now();
        assert!(rx.try_recv().is_err());
        snapshot(&mut a, UiState::Protected, false);
        assert_eq!(a.release_action(), Some(Key::ReleaseNow));
        a.release_now();
        a.release_now();
        assert!(!a.login.waiting());
        assert_eq!(rx.try_recv().unwrap().value, Job::ReleaseProtection);
        assert!(rx.try_recv().is_err());
        let (mut a, rx) = ready(None);
        snapshot(
            &mut a,
            UiState::Blocked {
                reason: BlockReason::FoundAtStartup,
            },
            true,
        );
        a.release_now();
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn login_direct_only_once_and_waits_for_cold_start() {
        for ui in [
            UiState::Unprotected,
            UiState::Blocked {
                reason: BlockReason::FoundAtStartup,
            },
        ] {
            let (mut a, rx) = ready(None);
            a.handle_status(Err(crate::model::Failure::Busy));
            a.tick_login(Instant::now());
            assert!(a.login.waiting());
            assert!(rx.try_recv().is_err());
            a.handle_status(Err(crate::model::Failure::Unreachable));
            a.tick_login(Instant::now());
            assert!(rx.try_recv().is_err());
            snapshot(&mut a, ui, false);
            a.tick_login(Instant::now());
            a.tick_login(Instant::now());
            assert_eq!(rx.try_recv().unwrap().value, Job::SetFront(None));
            assert_eq!(rx.try_recv().unwrap().value, Job::Run(Command::Connect));
            assert!(rx.try_recv().is_err());
        }
    }
    #[test]
    fn login_no_manual_start_no_unconfigured_or_disabled_profile() {
        let mut m = Meta::default();
        assert!(!Login::new(true, &m).waiting());
        m.landing_imported_at = Some(1);
        assert!(!Login::new(false, &m).waiting());
        m.auto_connect_off = true;
        assert!(!Login::new(true, &m).waiting());
    }
    #[test]
    fn login_never_reconnects_after_cancel_timeout_cleanup_or_active_session() {
        for i in 0..8 {
            let (mut a, rx) = ready(None);
            let mut now = Instant::now();
            match i {
                0 => now += WINDOW,
                1 => a.login.cancel(),
                2 => snapshot(&mut a, UiState::Unprotected, true),
                3 => snapshot(&mut a, UiState::Protected, false),
                4 => snapshot(
                    &mut a,
                    UiState::Blocked {
                        reason: BlockReason::KeptAfterDisconnect,
                    },
                    false,
                ),
                5 => snapshot(
                    &mut a,
                    UiState::Blocked {
                        reason: BlockReason::GuardUnreadable,
                    },
                    false,
                ),
                6 => a.first_run = Some(FirstRun::new()),
                _ => a.vm.apply_diagnostic(0, diagnostic(3, 4)),
            }
            a.tick_login(now);
            snapshot(&mut a, UiState::Unprotected, false);
            a.tick_login(now);
            assert!(rx.try_recv().is_err());
        }
    }
    #[test]
    fn login_never_downgrades_a_saved_front() {
        for id in [Some("choice"), Some("other"), None] {
            let (mut a, rx) = ready(Some("choice"));
            a.tick_login(Instant::now());
            assert_eq!(
                rx.try_recv().unwrap().value,
                Job::Data(DataCall::ListFronts)
            );
            let list = id
                .map(|value| FrontsView {
                    fronts: vec![FrontEntry {
                        id: value.into(),
                        name: "test".into(),
                        protocol: "ss".into(),
                    }],
                    skipped: 0,
                    unlisted: 0,
                })
                .ok_or(crate::model::Failure::Unreachable);
            a.vm.apply_fronts(list);
            a.tick_login(Instant::now());
            if id == Some("choice") {
                assert_eq!(
                    rx.try_recv().unwrap().value,
                    Job::SetFront(Some("choice".into()))
                );
                assert_eq!(rx.try_recv().unwrap().value, Job::Run(Command::Connect));
            } else if id.is_some() {
                assert!(!Login::new(true, &a.vm.meta).waiting());
            }
            assert!(rx.try_recv().is_err());
        }
    }
}
