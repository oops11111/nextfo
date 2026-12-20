//! Explicit, read-only snapshots of prior protected exit checks. Filtering
//! never changes a selection, starts a probe or rewrites a subscription.
use super::*;
use crate::model::Failure;
use nextfo_service::protocol::{FrontBand, FrontEntry, FrontObservation};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

type Row<'a> = (&'a FrontEntry, Option<FrontBand>);

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    All,
    Working,
    Fast,
}

impl Mode {
    fn label(self) -> Key {
        match self {
            Self::All => Key::FilterAll,
            Self::Working => Key::FilterWorking,
            Self::Fast => Key::FilterFast,
        }
    }
    fn accepts(self, band: Option<FrontBand>) -> bool {
        match self {
            Self::All => true,
            Self::Working => matches!(
                band,
                Some(FrontBand::Fast | FrontBand::Normal | FrontBand::Slow)
            ),
            Self::Fast => band == Some(FrontBand::Fast),
        }
    }
}

#[derive(Default)]
pub(super) struct Filter {
    pub(super) manual: Option<super::front_check::Attempt>,
    mode: Mode,
    pending: Option<(Instant, u64)>,
    loaded: bool,
    failed: bool,
    entries: BTreeMap<String, (Instant, FrontBand)>,
}
impl Filter {
    pub(super) fn accept(
        &mut self,
        start: Instant,
        result: Result<Vec<FrontObservation>, Failure>,
    ) {
        if !self.pending.is_some_and(|(when, _)| when == start) {
            return;
        }
        self.pending = None;
        let mut entries = BTreeMap::new();
        let Ok(values) = result else {
            self.reject();
            return;
        };
        for value in values {
            // Charge queue and IPC time against the reported lifetime.
            if !(1..=nextfo_service::protocol::MAX_FRONT_OBSERVATION_SECS)
                .contains(&value.expires_in_secs)
                || value.id.is_empty()
                || entries
                    .insert(
                        value.id,
                        (
                            start + Duration::from_secs(value.expires_in_secs.into()),
                            value.band,
                        ),
                    )
                    .is_some()
            {
                self.reject();
                return;
            }
        }
        self.entries = entries;
        self.loaded = true;
        self.failed = false;
    }
    pub(super) fn clear_history(&mut self) {
        self.pending = None;
        self.loaded = false;
        self.failed = false;
        self.entries.clear();
    }
    fn reject(&mut self) {
        *self = Self {
            manual: self.manual.take(),
            failed: true,
            ..Default::default()
        }
    }
    pub(super) fn rows<'a>(
        &self,
        list: &'a FrontsView,
        chosen: Option<&str>,
        now: Instant,
    ) -> Vec<Row<'a>> {
        let mut rows: Vec<_> = list
            .fronts
            .iter()
            .filter_map(|entry| {
                let band = self
                    .entries
                    .get(&entry.id)
                    .filter(|(until, _)| now < *until)
                    .map(|(_, b)| *b);
                (self.mode.accepts(band) || chosen == Some(entry.id.as_str()))
                    .then_some((entry, band))
            })
            .collect();
        if self.mode != Mode::All {
            rows.sort_by_key(|(_, b)| match b {
                Some(FrontBand::Fast) => 0,
                Some(FrontBand::Normal) => 1,
                Some(FrontBand::Slow) => 2,
                Some(FrontBand::Failed) | None => 3,
            });
        }
        rows
    }
    pub(super) fn empty(&self, rows: &[Row<'_>]) -> bool {
        self.loaded
            && !rows
                .iter()
                .any(|(_, b)| self.mode.accepts(*b) && b.is_some())
    }
    pub(super) fn label(&self, band: Option<FrontBand>) -> Option<Key> {
        self.loaded.then_some(match band {
            Some(FrontBand::Fast) => Key::FilterFast,
            Some(FrontBand::Normal) => Key::FilterNormal,
            Some(FrontBand::Slow) => Key::FilterSlow,
            Some(FrontBand::Failed) => Key::FilterFailed,
            None => Key::FilterUnknown,
        })
    }
}

impl NextfoApp {
    pub(super) fn read_front_history(&mut self, now: Instant) {
        self.filter.pending = Some((now, self.vm.ticket()));
        self.filter.failed = false;
        if self.queue(Job::ReadObservations(now)).is_err() {
            self.filter.reject()
        }
    }

    pub(super) fn observation_controls(&mut self, ui: &mut egui::Ui, idle: bool) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        let now = Instant::now();
        if self.filter.pending.is_some_and(|(when, ticket)| {
            !self.vm.accepts_ticket(ticket)
                || now.saturating_duration_since(when) >= Duration::from_secs(15)
        }) {
            self.filter.reject();
        }
        let waiting = self.filter.pending.is_some();
        let mut refresh = false;
        ui.add_enabled_ui(idle && !waiting, |ui| {
            ui.horizontal_wrapped(|ui| {
                let old = self.filter.mode;
                egui::ComboBox::from_id_salt("front-observations")
                    .selected_text(t(old.label()))
                    .show_ui(ui, |ui| {
                        for mode in [Mode::All, Mode::Working, Mode::Fast] {
                            ui.selectable_value(&mut self.filter.mode, mode, t(mode.label()));
                        }
                    });
                refresh = ui
                    .button(t(if waiting {
                        Key::FilterWaiting
                    } else {
                        Key::FilterRefresh
                    }))
                    .clicked()
                    || (self.filter.mode != old && self.filter.mode != Mode::All);
            });
        });
        if refresh {
            self.read_front_history(now);
        }
        if self.filter.failed {
            ui.colored_label(c(palette::OCHRE_RED), t(Key::FilterError));
        } else if self.filter.loaded {
            ui.label(
                RichText::new(t(Key::FilterHint))
                    .size(11.)
                    .color(c(palette::MUTED)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::run_worker;
    use nextfo_service::protocol::{Request, Response};
    fn sample(id: &str, band: FrontBand) -> FrontObservation {
        FrontObservation {
            id: id.into(),
            band,
            expires_in_secs: 10,
        }
    }
    fn list() -> FrontsView {
        FrontsView {
            fronts: ["slow", "failed", "new", "fast1", "normal", "fast2"]
                .map(|id| FrontEntry {
                    id: id.into(),
                    name: id.into(),
                    protocol: "ss".into(),
                })
                .into(),
            skipped: 0,
            unlisted: 0,
        }
    }
    #[test]
    fn working_filter_respects_order_expiry_and_keeps_current_selection() {
        let start = Instant::now();
        let mut f = Filter {
            pending: Some((start, 0)),
            mode: Mode::Working,
            ..Default::default()
        };
        f.accept(
            start,
            Ok(vec![
                sample("fast2", FrontBand::Fast),
                sample("normal", FrontBand::Normal),
                sample("failed", FrontBand::Failed),
                sample("slow", FrontBand::Slow),
                sample("fast1", FrontBand::Fast),
            ]),
        );
        let l = list();
        let ids = |rows: Vec<Row<'_>>| {
            rows.into_iter()
                .map(|(r, _)| r.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(f.rows(&l, None, start)),
            ["fast1", "fast2", "normal", "slow"]
        );
        assert_eq!(
            ids(f.rows(&l, Some("failed"), start)),
            ["fast1", "fast2", "normal", "slow", "failed"]
        );
        f.mode = Mode::Fast;
        assert_eq!(ids(f.rows(&l, None, start)), ["fast1", "fast2"]);
        assert!(f.rows(&l, None, start + Duration::from_secs(10)).is_empty());
        assert!(f.empty(&f.rows(&l, Some("new"), start + Duration::from_secs(10))));
        f.mode = Mode::All;
        assert_eq!(
            ids(f.rows(&l, None, start)),
            ["slow", "failed", "new", "fast1", "normal", "fast2"]
        );
        assert_eq!(f.label(None), Some(Key::FilterUnknown));
    }
    #[test]
    fn stale_or_malformed_reads_cannot_mark_a_node_available() {
        let t = Instant::now();
        let mut f = Filter {
            pending: Some((t, 0)),
            ..Default::default()
        };
        f.accept(
            t + Duration::from_secs(1),
            Ok(vec![sample("new", FrontBand::Fast)]),
        );
        assert!(!f.loaded);
        f.accept(
            t,
            Ok(vec![
                sample("new", FrontBand::Fast),
                sample("new", FrontBand::Slow),
            ]),
        );
        assert!(f.failed && f.entries.is_empty());
        f.pending = Some((t, 1));
        f.accept(t, Err(Failure::Unreachable));
        assert!(f.failed && !f.loaded);
    }
    #[test]
    fn refresh_is_a_single_read_no_probe() {
        struct Fake;
        impl Backend for Fake {
            fn call(&mut self, r: Request) -> Result<Response, Failure> {
                assert!(matches!(r, Request::FrontObservations));
                Ok(Response::FrontObservations { entries: vec![] })
            }
        }
        let (tx, rx) = mpsc::channel();
        let (out, replies) = mpsc::channel();
        let t = Instant::now();
        for value in [Job::ReadObservations(t), Job::Stop] {
            tx.send(Ticketed { ticket: 7, value }).unwrap();
        }
        run_worker(&mut Fake, &rx, &out, &|| {}, POLL_INTERVAL);
        assert_eq!(
            replies.try_recv().unwrap(),
            Ticketed {
                ticket: 7,
                value: Update::Observations(t, Ok(vec![]))
            }
        );
        assert!(replies.try_recv().is_err());
    }
}
