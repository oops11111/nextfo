//! A single picker over the two caller-owned stores. Only opaque keys cross
//! into preferences. Port measurements are transient and never prove egress.
use super::*;
use crate::model::{Failure, Resident};
use nextfo_service::protocol::{ExitContent, FrontCheckResult as Probe};
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Routes {
    pub(super) details: bool,
    pub(super) after_import: bool,
    pub(super) applying: Option<(Instant, String)>,
    loaded: bool,
    file_dialog: bool,
    input: Option<bool>,
    draft: Option<String>,
    group: Option<Vec<String>>,
    boost: Option<Option<String>>,
    tests: VecDeque<String>,
    in_flight: Option<(Instant, String, u64)>,
    due: Option<Instant>,
    results: BTreeMap<String, (Instant, Result<u32, Probe>)>,
    descending: bool,
    note: Option<Key>,
}
impl Routes {
    fn ms(&self, id: &str) -> Option<Result<u32, Probe>> {
        self.results
            .get(id)
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(1800))
            .map(|v| v.1)
    }
    fn order(&self, id: &str) -> (bool, u32) {
        match self.ms(id) {
            Some(Ok(ms)) => (false, if self.descending { u32::MAX - ms } else { ms }),
            _ => (true, 0),
        }
    }
    fn cancel(&mut self) {
        self.tests.clear();
        self.in_flight = None;
        self.after_import = false;
    }
    fn reset_choice(&mut self) {
        self.boost = None;
        self.draft = None;
        self.group = None;
    }
}
#[derive(Clone)]
struct Row {
    id: String,
    name: String,
    protocol: String,
    front: bool,
}
impl NextfoApp {
    pub(super) fn ranked_members(&self, active: &str) -> Vec<String> {
        let r = &self.exits.routes;
        let mut ids = self
            .vm
            .meta
            .group
            .iter()
            .filter(|id| {
                Some(*id) != self.vm.meta.route_exit.as_ref()
                    && self
                        .vm
                        .fronts()
                        .is_some_and(|l| l.fronts.iter().any(|n| &n.id == *id))
                    && (id.as_str() == active || !matches!(r.ms(id), Some(Err(_))))
            })
            .cloned()
            .collect::<Vec<_>>();
        // Never preempt a working connection on unmeasured candidates.
        let baseline = r.ms(active).and_then(Result::ok);
        ids.sort_by_key(|id| {
            if id == active {
                (1, 0)
            } else if let Some(Ok(ms)) = r.ms(id) {
                (
                    if baseline.is_some_and(|b| ms < b) {
                        0
                    } else {
                        2
                    },
                    ms,
                )
            } else {
                (3, 0)
            }
        });
        ids
    }
    pub(super) fn routes_loaded(&mut self) {
        let r = &mut self.exits.routes;
        let Some(list) = self.vm.fronts() else {
            r.cancel();
            return;
        };
        let ids: Vec<_> = list.fronts.iter().map(|f| f.id.clone()).collect();
        let valid = |id: &String| ids.contains(id);
        self.vm.meta.group.retain(valid);
        r.results.retain(|id, _| valid(id));
        if std::mem::take(&mut r.after_import) {
            r.reset_choice();
            r.results.clear();
            if self.vm.resident() == Some(Resident::Unprotected)
                && self.first_run.is_none()
                && self.vm.view() == View::AccelPanel
            {
                r.tests = ids.into_iter().collect();
            }
        }
    }
    pub(super) fn route_tested(
        &mut self,
        at: Instant,
        id: String,
        result: Result<(Probe, Option<u32>), Failure>,
    ) {
        let r = &mut self.exits.routes;
        if !r.in_flight.as_ref().is_some_and(|(start, key, ticket)| {
            *start == at && key == &id && self.vm.accepts_ticket(*ticket)
        }) {
            return;
        }
        r.in_flight = None;
        if self.vm.resident() != Some(Resident::Unprotected) {
            r.cancel();
            return;
        }
        let value = match result {
            Ok((Probe::Reachable, Some(ms))) if ms > 0 => Ok(ms),
            Ok((code @ (Probe::Unreachable | Probe::Unsupported), _)) => Err(code),
            Ok((code @ (Probe::Busy | Probe::Unavailable), _)) => Err(code),
            _ => {
                r.cancel();
                Err(Probe::Unavailable)
            }
        };
        r.results.insert(id, (Instant::now(), value));
    }
    pub(super) fn tick_routes(&mut self, ctx: &egui::Context) {
        if self.vm.view() == View::ExitPanel
            && !self.exits.routes.details
            && self.vm.panel_busy().is_none()
        {
            self.vm.return_from_route_file();
            self.exits.routes.loaded = false;
        }
        if self.vm.view() != View::AccelPanel
            || self.exiting
            || self.first_run.is_some()
            || self.exits.routes.details
        {
            self.exits.routes.cancel();
            self.exits.routes.loaded = false;
            return;
        }
        if !self.exits.routes.loaded
            && self.landing_idle()
            && !self.landing.waiting()
            && self.exits.pending.is_none()
        {
            self.exits.routes.loaded = self.request_exits(Job::ListExits);
        }
        let r = &mut self.exits.routes;
        if r.after_import && self.vm.panel_busy() == Some(crate::model::PanelBusy::List) {
            return;
        }
        if self.vm.resident() != Some(Resident::Unprotected)
            || self.vm.pending().is_some()
            || self.vm.panel_busy().is_some()
            || r.in_flight.as_ref().is_some_and(|(at, _, ticket)| {
                !self.vm.accepts_ticket(*ticket) || at.elapsed() > Duration::from_secs(15)
            })
        {
            r.cancel();
            return;
        }
        if r.in_flight.is_some() || self.exits.pending.is_some() || r.tests.is_empty() {
            return;
        }
        if let Some(wait) = r
            .due
            .and_then(|due| due.checked_duration_since(Instant::now()))
        {
            ctx.request_repaint_after(wait);
            return;
        }
        if let Some(id) = r.tests.pop_front() {
            let now = Instant::now();
            r.due = Some(now + Duration::from_millis(3100));
            r.in_flight = Some((now, id.clone(), self.vm.ticket()));
            if self.queue(Job::TestRoute(now, id)).is_err() {
                self.exits.routes.cancel();
                self.exits.routes.note = Some(Key::ErrUnknown);
            }
        }
    }
    fn rows(&self) -> Vec<Row> {
        let mut rows = vec![];
        if let Some(list) = self.vm.fronts() {
            for n in &list.fronts {
                rows.push(Row {
                    id: n.id.clone(),
                    name: n.name.clone(),
                    protocol: n.protocol.clone(),
                    front: true,
                });
            }
        }
        let m = &self.vm.meta;
        if let Some((exits, _)) = &self.exits.shown {
            for e in exits {
                if m.route_saved.as_ref() == Some(&e.id)
                    && rows.iter().any(|r| Some(&r.id) == m.route_exit.as_ref())
                {
                    continue;
                }
                rows.push(Row {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    protocol: e.protocol.clone(),
                    front: false,
                });
            }
        }
        rows.sort_by_key(|n| self.exits.routes.order(&n.id));
        rows
    }
    fn current_exit(&self, rows: &[Row]) -> Option<String> {
        let id = self.exits.shown.as_ref()?.1.as_ref()?;
        let m = &self.vm.meta;
        if m.route_saved.as_ref() == Some(id)
            && rows
                .iter()
                .any(|r| r.front && Some(&r.id) == m.route_exit.as_ref())
        {
            return m.route_exit.clone();
        }
        Some(id.clone())
    }
    fn commit_group(&mut self) {
        let r = &mut self.exits.routes;
        if let Some(group) = r.group.take() {
            self.vm.meta.group = group;
        }
        let boost = r.boost.take();
        r.reset_choice();
        r.note = Some(Key::RoutesApplied);
        if let Some(id) = boost {
            if self.vm.select_front(id) {
                self.stop_watch();
                self.set_front(self.vm.meta.front_ref.clone());
            }
        }
        self.persist_meta();
    }
    pub(super) fn route_selected(&mut self, at: Instant, active: &Option<String>) {
        if let Some((start, id)) = self.exits.routes.applying.take() {
            if start == at && active.is_some() {
                if active.as_ref() != Some(&id) {
                    self.vm.meta.route_exit = Some(id);
                    self.vm.meta.route_saved = active.clone()
                } else {
                    self.vm.meta.route_exit = None;
                    self.vm.meta.route_saved = None
                }
                self.commit_group()
            }
        }
    }
    fn import_modal(&mut self, ui: &mut egui::Ui, share: bool) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        let mut submit = false;
        let mut cancel = false;
        let modal = egui::Modal::new(Id::unique("route-import"))
            .frame(overlay_frame())
            .show(ui.ctx(), |ui| {
                ui.set_width(DIALOG_WIDTH);
                ui.heading(t(if share {
                    Key::RoutesShare
                } else {
                    Key::RoutesUrl
                }));
                ui.label(t(Key::RoutesReplace));
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.sub_input)
                        .password(true)
                        .desired_width(ui.available_width()),
                );
                ui.horizontal(|ui| {
                    if ui.button(t(Key::ExitPaste)).clicked() {
                        response.request_focus();
                        ui.ctx().send_viewport_cmd(ViewportCommand::RequestPaste);
                    }
                    cancel = ui.button(t(Key::PanelBack)).clicked();
                    submit = ui
                        .add_enabled(
                            !self.sub_input.trim().is_empty(),
                            egui::Button::new(t(Key::RoutesImport)),
                        )
                        .clicked();
                });
            });
        if cancel || modal.should_close() {
            self.exits.routes.input = None;
            self.sub_input.clear();
            return;
        }
        if submit && self.landing_idle() {
            self.exits.routes.input = None;
            if share {
                let input = std::mem::take(&mut self.sub_input);
                let Some(content) = ExitContent::new(input.trim().to_owned())
                    .filter(|_| input.trim().contains("://") && !input.trim().starts_with("http"))
                else {
                    self.exits.routes.note = Some(Key::FrSubBadUrl);
                    return;
                };
                if self.vm.begin_share() {
                    self.stop_watch();
                    if self.queue(Job::Data(DataCall::Share(content))).is_err() {
                        self.vm.panel_subscription_not_queued(self.vm.ticket())
                    }
                }
            } else {
                self.submit_panel_subscription(ui.ctx());
            }
        }
    }
    pub(super) fn smart_settings(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        let eligible = self
            .vm
            .meta
            .front_ref
            .as_ref()
            .is_some_and(|id| self.vm.meta.group.contains(id));
        card(ui, |ui| {
            ui.label(RichText::new(t(Key::SmartBoost)).strong().size(16.));
            self.watch_controls(ui, eligible);
            if ui
                .button(format!(
                    "{}  {}  ›",
                    t(Key::BoostGroup),
                    self.vm.meta.group.len()
                ))
                .clicked()
            {
                self.vm.show(View::AccelPanel);
                self.exits.routes.details = false;
                self.list_fronts();
            }
            for (k, v) in [
                (Key::RoutePeriod, "30 s"),
                (Key::RouteThreshold, "200 ms"),
                (Key::RouteCount, "3"),
                (Key::RouteCooldown, "5 min"),
            ] {
                kv_row(ui, t(k), v);
            }
            ui.label(
                RichText::new(t(Key::GroupHint))
                    .size(12.)
                    .color(c(palette::MUTED)),
            );
        });
        ui.collapsing(t(Key::RoutesMore), |ui| self.login_controls(ui));
    }
    pub(super) fn routes_panel(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        let rows = self.rows();
        let current = self.current_exit(&rows);
        let idle = self.landing_idle()
            && self.exits.pending.is_none()
            && !self.landing.waiting()
            && matches!(self.vm.view(), View::AccelPanel | View::ExitPanel);
        let clean = self.vm.resident() == Some(Resident::Unprotected);
        let can_change = crate::model::exit_change_allowed(idle, self.vm.resident());
        let r = &mut self.exits.routes;
        let testing = r.in_flight.is_some() || !r.tests.is_empty();
        let mut exit = r.draft.clone().or(current.clone());
        let mut group = r
            .group
            .clone()
            .unwrap_or_else(|| self.vm.meta.group.clone());
        let mut boost = r
            .boost
            .clone()
            .unwrap_or_else(|| self.vm.meta.front_ref.clone());
        let mut file = false;
        let mut single = false;
        let mut detail = None;
        let mut apply = false;
        let mut settings = false;
        let label = |ui: &mut egui::Ui, k: Key, on: bool| {
            ui.add_enabled(
                on,
                egui::Button::new(RichText::new(t(k)).size(13.)).frame(false),
            )
            .clicked()
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(t(Key::RoutesTitle)).size(23.).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if label(
                    ui,
                    if testing {
                        Key::RoutesCancel
                    } else {
                        Key::RoutesTest
                    },
                    testing || (idle && clean && !rows.is_empty()),
                ) {
                    if testing {
                        r.cancel()
                    } else {
                        r.tests = rows.iter().map(|n| n.id.clone()).collect();
                    }
                }
                ui.menu_button("•••", |ui| {
                    if ui.button(t(Key::LandingFile)).clicked() {
                        detail = Some(View::ExitPanel);
                        ui.close();
                    }
                    if ui.button(t(Key::RoutesMore)).clicked() {
                        detail = Some(View::AccelPanel);
                        ui.close();
                    }
                });
            });
        });
        ui.add_space(5.);
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 16.) / 3.;
            for (i, k) in [Key::RoutesFile, Key::RoutesUrl, Key::RoutesShare]
                .into_iter()
                .enumerate()
            {
                let b = egui::Button::new(RichText::new(t(k)).size(13.))
                    .min_size(Vec2::new(w, 34.))
                    .fill(Color32::from_rgb(246, 248, 250))
                    .stroke(border())
                    .corner_radius(9);
                if ui.add_enabled(idle && !testing, b).clicked() {
                    r.note = None;
                    if i == 0 {
                        r.file_dialog = true
                    } else {
                        self.sub_input.clear();
                        r.input = Some(i == 2)
                    }
                }
            }
        });
        ui.add_space(6.);
        let mut chosen_test = None;
        let w = ui.available_width();
        let height = (ui.available_height() - 85.).max(96.);
        let (table, _) = ui.allocate_exact_size(Vec2::new(w, height), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(table, 12, Color32::WHITE);
        let head = egui::Rect::from_min_size(table.min, Vec2::new(w, 31.));
        p.rect_filled(
            head,
            CornerRadius {
                nw: 12,
                ne: 12,
                sw: 0,
                se: 0,
            },
            Color32::from_rgb(244, 245, 247),
        );
        let x = |f: f32| table.left() + w * f;
        for (k, f) in [
            (Key::RoutesName, 0.037),
            (Key::RoutesDelay, 0.49),
            (Key::CardExit, 0.67),
            (Key::ActionAccel, 0.82),
        ] {
            let title = if k == Key::RoutesDelay {
                format!("{} {}", t(k), if r.descending { "↓" } else { "↑" })
            } else {
                t(k).to_owned()
            };
            p.text(
                egui::pos2(x(f), head.center().y),
                if f < 0.1 {
                    egui::Align2::LEFT_CENTER
                } else {
                    egui::Align2::CENTER_CENTER
                },
                title,
                egui::FontId::proportional(12.),
                c(palette::MUTED),
            );
        }
        if ui
            .interact(
                egui::Rect::from_center_size(
                    egui::pos2(x(0.49), head.center().y),
                    Vec2::new(78., 29.),
                ),
                ui.scope_id().with("delay"),
                egui::Sense::click(),
            )
            .clicked()
        {
            r.descending = !r.descending
        }
        let body = egui::Rect::from_min_max(head.left_bottom(), table.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
            ui.shrink_clip_rect(body);
            ui.spacing_mut().item_spacing.y = 0.;
            if rows.is_empty() {
                ui.centered_and_justified(|ui| ui.label(t(Key::RoutesEmpty)));
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("routes")
                .auto_shrink([false, false])
                .show_rows(ui, 45., rows.len(), |ui, range| {
                    for index in range {
                        let row = &rows[index];
                        let id = &row.id;
                        let (rect, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 45.),
                            egui::Sense::hover(),
                        );
                        let y = rect.center().y;
                        let is_exit = exit.as_ref() == Some(id);
                        let p = ui.painter();
                        if is_exit {
                            p.rect_filled(rect, 0, Color32::from_rgb(238, 241, 245));
                        }
                        p.hline(rect.x_range(), rect.bottom(), border());
                        let name = egui::Rect::from_min_max(
                            egui::pos2(x(0.035), rect.top()),
                            egui::pos2(x(0.38), rect.bottom()),
                        );
                        let np = p.with_clip_rect(name.intersect(ui.clip_rect()));
                        np.text(
                            egui::pos2(name.left(), y - 8.),
                            egui::Align2::LEFT_CENTER,
                            &row.name,
                            egui::FontId::proportional(13.),
                            c(palette::INK),
                        );
                        let mut proto = row.protocol.clone();
                        if self.vm.meta.front_ref.as_ref() == Some(id) {
                            proto.push_str(" · ");
                            proto.push_str(t(Key::RoutesActive));
                        }
                        np.text(
                            egui::pos2(name.left(), y + 9.),
                            egui::Align2::LEFT_CENTER,
                            proto,
                            egui::FontId::proportional(11.),
                            c(palette::MUTED),
                        );
                        let result = r.ms(id);
                        let (delay, color) =
                            if r.in_flight.as_ref().is_some_and(|(_, key, _)| key == id) {
                                ("…".into(), c(palette::MUTED))
                            } else {
                                match result {
                                    Some(Ok(ms)) => (
                                        format!("{ms} ms"),
                                        if ms < 150 {
                                            Color32::from_rgb(18, 123, 87)
                                        } else {
                                            Color32::from_rgb(160, 92, 8)
                                        },
                                    ),
                                    Some(Err(Probe::Unreachable)) => {
                                        (t(Key::RoutesFail).into(), c(palette::OCHRE_RED))
                                    }
                                    Some(Err(_)) => ("N/A".into(), c(palette::MUTED)),
                                    None => ("—".into(), c(palette::MUTED)),
                                }
                            };
                        p.text(
                            egui::pos2(x(0.49), y),
                            egui::Align2::CENTER_CENTER,
                            delay,
                            egui::FontId::proportional(12.),
                            color,
                        );
                        let at =
                            |f| egui::Rect::from_center_size(egui::pos2(x(f), y), Vec2::splat(23.));
                        let usable = can_change
                            && !testing
                            && !matches!(result, Some(Err(Probe::Unreachable)));
                        ui.scope_builder(egui::UiBuilder::new().id_salt(id).max_rect(rect), |ui| {
                            ui.add_enabled_ui(
                                usable
                                    && (!row.front
                                        || matches!(
                                            row.protocol.as_str(),
                                            "ss" | "vless" | "vless-reality"
                                        )),
                                |ui| {
                                    if ui
                                        .put(at(0.67), egui::RadioButton::new(is_exit, ""))
                                        .clicked()
                                    {
                                        exit = Some(id.clone());
                                        group.retain(|key| key != id);
                                        if boost.as_ref() == Some(id) {
                                            boost = None
                                        }
                                    }
                                },
                            );
                            let mut enabled = group.contains(id);
                            ui.add_enabled_ui(
                                can_change
                                    && row.front
                                    && !is_exit
                                    && !testing
                                    && (usable || enabled),
                                |ui| {
                                    if ui
                                        .put(at(0.82), egui::Checkbox::without_text(&mut enabled))
                                        .changed()
                                    {
                                        if enabled {
                                            group.push(id.clone());
                                            if boost.is_none() {
                                                boost = Some(id.clone())
                                            }
                                        } else {
                                            group.retain(|key| key != id);
                                            if boost.as_ref() == Some(id) {
                                                boost = group.first().cloned()
                                            }
                                        }
                                    }
                                },
                            );
                            ui.scope_builder(egui::UiBuilder::new().max_rect(at(0.94)), |ui| {
                                ui.menu_button("•••", |ui| {
                                    ui.label(&row.name);
                                    if label(ui, Key::RoutesOne, clean && idle && !testing) {
                                        chosen_test = Some(id.clone());
                                        ui.close()
                                    }
                                    if row.front && !is_exit && label(ui, Key::RoutesUse, usable) {
                                        boost = Some(id.clone());
                                        if !group.contains(id) {
                                            group.push(id.clone())
                                        }
                                        ui.close()
                                    }
                                    if label(ui, Key::RoutesDirect, can_change) {
                                        boost = None;
                                        ui.close()
                                    }
                                    if !row.front && ui.button(t(Key::RoutesMore)).clicked() {
                                        detail = Some(View::ExitPanel);
                                        ui.close()
                                    }
                                });
                            });
                        });
                    }
                });
        });
        ui.painter()
            .rect_stroke(table, 12, border(), StrokeKind::Inside);
        if let Some(id) = chosen_test {
            r.tests.push_back(id);
        }
        if testing
            || exit != current
            || group != self.vm.meta.group
            || boost != self.vm.meta.front_ref
        {
            r.note = None;
        }
        r.draft = exit.clone().filter(|_| exit != current);
        r.group = (group != self.vm.meta.group).then_some(group.clone());
        r.boost = (boost != self.vm.meta.front_ref).then_some(boost.clone());
        let desc = |id: &Option<String>| {
            rows.iter()
                .find(|n| Some(&n.id) == id.as_ref())
                .map(|n| n.name.as_str())
                .unwrap_or("—")
        };
        let summary = if let Some(key) = self
            .exits
            .failure
            .or_else(|| self.vm.panel_problem().map(|p| p.key()))
            .or(r.note)
        {
            t(key).into()
        } else if testing {
            format!(
                "{} {}",
                t(Key::RoutesTesting),
                r.tests.len() + usize::from(r.in_flight.is_some())
            )
        } else {
            format!(
                "{}  {}      {}  {}",
                t(Key::CardExit),
                desc(&exit),
                t(Key::ActionAccel),
                desc(&boost)
            )
        };
        ui.add(
            egui::Label::new(RichText::new(summary).size(12.).color(c(palette::MUTED))).truncate(),
        );
        let input = r.input;
        ui.add_space(6.);
        ui.horizontal(|ui| {
            settings = ui
                .add(action_button(
                    &format!("{} · {}  ›", t(Key::BoostGroup), group.len()),
                    Vec2::new(133., 39.),
                    false,
                ))
                .clicked();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                apply = ui
                    .add_enabled(
                        can_change
                            && !testing
                            && exit.is_some()
                            && !(boost.is_some() && boost == exit),
                        action_button(t(Key::RoutesApply), Vec2::new(140., 39.), true),
                    )
                    .clicked();
            });
        });
        if settings {
            self.vm.show(View::Settings)
        }
        if let Some(view) = detail {
            self.exits.routes.details = true;
            self.vm.show(view);
        }
        if self.exits.routes.file_dialog {
            let modal = egui::Modal::new(Id::unique("route-file"))
                .frame(overlay_frame())
                .show(ui.ctx(), |ui| {
                    ui.set_width(DIALOG_WIDTH);
                    ui.heading(t(Key::RoutesFile));
                    ui.label(t(Key::RoutesReplace));
                    file = ui.button(t(Key::RoutesListFile)).clicked();
                    single = ui.button(t(Key::RoutesExitFile)).clicked();
                    ui.button(t(Key::PanelBack)).clicked()
                });
            if file || single || modal.inner || modal.should_close() {
                self.exits.routes.file_dialog = false;
            }
        }
        if single && can_change {
            self.vm.show(View::ExitPanel);
            if self.vm.panel_pick() {
                self.pick_file(ui.ctx());
            }
        }
        if file && self.vm.panel_pick_subscription() {
            self.pick_file(ui.ctx())
        }
        if let Some(share) = input {
            self.import_modal(ui, share)
        }
        if apply {
            self.stop_watch();
            if let Some(id) = self.exits.routes.draft.clone() {
                let front = rows.iter().any(|n| n.front && n.id == id);
                if self.request_exits(|at| {
                    if front {
                        Job::SelectRoute(at, id.clone())
                    } else {
                        Job::SelectExit(at, id.clone())
                    }
                }) {
                    self.exits.routes.applying = self.exits.pending.map(|(at, _)| (at, id));
                }
            } else {
                self.commit_group()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nextfo_service::protocol::FrontEntry;
    #[test]
    fn measured_candidates_only_preempt_slower_group_members() {
        let mut app = ui_submit_integration_tests::own_app(mpsc::channel().0, mpsc::channel().1);
        app.vm.apply_fronts(Ok(FrontsView {
            fronts: ["current", "better", "worse", "failed", "other", "exit"]
                .map(|id| FrontEntry {
                    id: id.into(),
                    name: id.into(),
                    protocol: "ss".into(),
                })
                .to_vec(),
            skipped: 0,
            unlisted: 0,
        }));
        app.vm.meta.group = ["current", "worse", "failed", "better", "exit"]
            .map(String::from)
            .to_vec();
        app.vm.meta.route_exit = Some("exit".into());
        let now = Instant::now();
        for (id, ms) in [
            ("current", 30),
            ("better", 20),
            ("worse", 50),
            ("exit", 5),
            ("other", 1),
        ] {
            app.exits.routes.results.insert(id.into(), (now, Ok(ms)));
        }
        app.exits
            .routes
            .results
            .insert("failed".into(), (now, Err(Probe::Unreachable)));
        assert_eq!(
            app.ranked_members("current"),
            ["better", "current", "worse"]
        );
        app.exits.routes.results.remove("current");
        assert_eq!(
            app.ranked_members("current"),
            ["current", "better", "worse"]
        );
        app.exits.routes.in_flight = Some((now, "current".into(), app.vm.ticket()));
        app.exits.routes.cancel();
        app.route_tested(now, "current".into(), Ok((Probe::Reachable, Some(1))));
        assert!(app.exits.routes.ms("current").is_none());
    }
}
