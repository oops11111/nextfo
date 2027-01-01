//! Imported exits: list them and choose one. The service owns the files; this
//! only shows metadata. Nothing is requested until the user asks.
use super::*;
use crate::model::{
    exit_change_allowed, exit_delete_confirm_live, settle_sent_link, Resident,
    EXIT_DELETE_CONFIRM_WINDOW,
};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ExitPicker {
    pub(super) routes: super::routes::Routes,
    pub(super) pending: Option<(Instant, u64)>,
    pub(super) shown: Option<(Vec<ExitInfo>, Option<String>)>,
    pub(super) failure: Option<Key>,
    importing: bool,
    imported_total: Option<usize>,
    /// The exit whose delete button was pressed once, and when; the
    /// confirmation expires (U-15).
    confirm: Option<(String, Instant)>,
    /// Subscription link being typed.
    link: String,
    /// Link sent for import, held until the reply so a failure can put
    /// it back in the field instead of losing it (U-16).
    sent_link: Option<String>,
    /// Import time of the saved exit when `shown` was taken; a later exit-file
    /// import makes the list stale.
    pub(super) stamp: Option<u64>,
}

impl NextfoApp {
    /// Queues an exit request; false when nothing was sent.
    pub(super) fn request_exits(&mut self, job: impl FnOnce(Instant) -> Job) -> bool {
        if self.exits.pending.is_some() || !self.landing_idle() {
            return false;
        }
        let start = Instant::now();
        self.exits.failure = None;
        self.exits.imported_total = None;
        self.exits.confirm = None;
        let job = job(start);
        let importing = matches!(job, Job::ImportExits(..));
        if self.queue(job).is_ok() {
            self.exits.importing = importing;
            self.exits.pending = Some((start, self.vm.ticket()));
            true
        } else {
            self.exits.failure = Some(Key::ExitsFailed);
            false
        }
    }

    pub(super) fn sync_exits(&mut self) {
        if let Some((start, ticket)) = self.exits.pending {
            // A link import downloads the subscription first.
            if !self.vm.accepts_ticket(ticket)
                || start.elapsed()
                    >= nextfo_service::client::BUSINESS_BUDGET + Duration::from_secs(35)
            {
                self.exits.pending = None;
                self.exits.importing = false;
                self.exits.failure = Some(Key::ErrUnknown);
                settle_sent_link(&mut self.exits.link, &mut self.exits.sent_link, false);
            }
        }
    }

    pub(super) fn exits_reply(&mut self, start: Instant, changed: bool, result: ExitsReply) {
        let Some((_, ticket)) = self.exits.pending.filter(|(at, _)| start == *at) else {
            return;
        };
        self.exits.pending = None;
        let importing = std::mem::take(&mut self.exits.importing);
        match result {
            Ok(listed) if self.vm.accepts_ticket(ticket) => {
                self.exits.imported_total = importing.then_some(listed.0.len());
                self.route_selected(start, &listed.1);
                self.exits.shown = Some(listed);
                if changed {
                    // The old file name belongs to the previous exit. Read the
                    // saved exit again for its protocol.
                    self.vm.meta.landing_file = None;
                    self.vm.meta.landing_imported_at = None;
                    self.landing.reread();
                }
                self.exits.stamp = self.vm.meta.landing_imported_at;
                settle_sent_link(&mut self.exits.link, &mut self.exits.sent_link, true);
            }
            result => {
                self.exits.routes.applying = None;
                self.exits.failure = Some(match result {
                    Err(crate::model::Failure::Rejected(
                        nextfo_service::protocol::ErrorCode::Failed,
                    )) => Key::ExitsFailed,
                    Err(failure) => failure.key(),
                    Ok(_) => Key::ErrUnknown,
                });
                settle_sent_link(&mut self.exits.link, &mut self.exits.sent_link, false);
            }
        }
    }

    pub(super) fn exits_ui(&mut self, ui: &mut egui::Ui, lang: Lang) {
        let t = |k: Key| k.text(lang);
        if self.exits.stamp != self.vm.meta.landing_imported_at {
            self.exits.stamp = self.vm.meta.landing_imported_at;
            self.exits.shown = None;
        }
        let idle = self.exits.pending.is_none() && self.landing_idle();
        // The service changes the exit only while no session runs; delete
        // is gated the same way (U-14), not left clickable while protected.
        let can_switch = exit_change_allowed(idle, self.vm.resident());
        // A link is downloaded directly, which the service allows only while
        // nothing is blocked.
        let can_fetch = idle && matches!(self.vm.resident(), Some(Resident::Unprotected));
        ui.label(RichText::new(t(Key::ExitsImportTitle)).strong());
        ui.label(
            RichText::new(t(Key::ExitsSupported))
                .size(12.)
                .color(c(palette::MUTED)),
        );
        let from_link = ui
            .horizontal(|ui| {
                let field = egui::TextEdit::singleline(&mut self.exits.link)
                    .password(true)
                    .id_salt("exit_https_subscription")
                    .hint_text(t(Key::ExitsLinkHint))
                    .desired_width((ui.available_width() - 66.).max(80.));
                let response = ui.add_enabled(!self.exits.importing, field);
                if ui
                    .add_enabled(!self.exits.importing, egui::Button::new(t(Key::ExitPaste)))
                    .clicked()
                {
                    response.request_focus();
                    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), response.id) {
                        let range = egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(self.exits.link.chars().count()),
                        );
                        state.cursor.set_char_range(Some(range));
                        state.store(ui.ctx(), response.id);
                    }
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                }
                can_fetch && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            })
            .inner;
        let typed = !self.exits.link.trim().is_empty();
        let (clicked, from_file) = ui
            .horizontal_wrapped(|ui| {
                let link = ui
                    .add_enabled(
                        can_fetch && typed,
                        egui::Button::new(t(Key::ExitsImportLink)),
                    )
                    .clicked();
                let file = ui
                    .add_enabled(can_switch, egui::Button::new(t(Key::ExitsImportFile)))
                    .clicked();
                (link, file)
            })
            .inner;
        let from_link = typed && (from_link || clicked);
        if self.exits.importing {
            ui.label(t(Key::ExitImportBusy));
        } else if let Some(key) = self.exits.failure {
            ui.label(RichText::new(t(key)).size(12.).color(c(palette::OCHRE_RED)));
        } else if let Some(count) = self.exits.imported_total {
            ui.label(
                RichText::new(format!("{} · {count}", t(Key::ExitImportOk)))
                    .color(c(palette::TEAL)),
            );
        } else if !can_fetch
            && self.exits.pending.is_none()
            && !matches!(self.vm.resident(), Some(Resident::Unprotected))
        {
            ui.label(
                RichText::new(t(Key::ExitNeedsIdle))
                    .size(12.)
                    .color(c(palette::MUTED)),
            );
        }
        ui.separator();
        if self
            .exits
            .shown
            .as_ref()
            .is_some_and(|(exits, _)| exits.iter().any(|e| e.country.is_some()))
        {
            ui.label(
                RichText::new(t(Key::ExitsGeoCredit))
                    .size(11.)
                    .color(c(palette::MUTED)),
            );
        }
        let mut show = false;
        let mut chosen = None;
        let mut asked = None;
        let mut removed = None;
        // U-15: an armed confirmation expires instead of waiting forever
        // for a stray click; repaint when it lapses so the label resets.
        if let Some((_, armed_at)) = self.exits.confirm {
            let now = Instant::now();
            if exit_delete_confirm_live(armed_at, now) {
                let left = EXIT_DELETE_CONFIRM_WINDOW - now.duration_since(armed_at);
                ui.ctx().request_repaint_after(left);
            } else {
                self.exits.confirm = None;
            }
        }
        let confirm = self.exits.confirm.as_ref().map(|(id, _)| id.clone());
        match &self.exits.shown {
            None => {
                let button = egui::Button::new(t(Key::ExitsShow));
                show = ui.add_enabled(idle, button).clicked();
            }
            Some((exits, selected)) => {
                ui.label(RichText::new(t(Key::ExitsTitle)).strong());
                if exits.is_empty() {
                    ui.label(t(Key::ExitsEmpty));
                }
                for exit in exits {
                    let in_use = selected.as_deref() == Some(exit.id.as_str());
                    let mut note = exit.protocol.clone();
                    if !exit.kind.claims_own_landing() {
                        note = format!("{note} · {}", t(Key::ExitsUnverified));
                    }
                    if let Some(cc) = exit.country {
                        note = format!("{note} · {} {}", cc.as_str(), t(Key::ExitsEstimate));
                    }
                    // The name has its own line so that a long one cannot push
                    // the buttons out of the panel.
                    ui.add(egui::Label::new(&exit.name).truncate());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(note).size(12.).color(c(palette::MUTED)));
                        if in_use {
                            let mark = RichText::new(t(Key::ExitsInUse));
                            ui.label(mark.color(c(palette::TEAL)));
                        } else {
                            let button = egui::Button::new(t(Key::ExitsUse));
                            if ui.add_enabled(can_switch, button).clicked() {
                                chosen = Some(exit.id.clone());
                            }
                            let armed = confirm.as_deref() == Some(exit.id.as_str());
                            let label = if armed {
                                t(Key::ExitsConfirmRemove)
                            } else {
                                t(Key::ExitsRemove)
                            };
                            let text = RichText::new(label).color(c(palette::OCHRE_RED));
                            if ui
                                .add_enabled(can_switch, egui::Button::new(text))
                                .clicked()
                            {
                                if armed {
                                    removed = Some(exit.id.clone());
                                } else {
                                    asked = Some(exit.id.clone());
                                }
                            }
                        }
                    });
                }
                if !can_switch {
                    let hint = RichText::new(t(Key::ExitsIdleOnly));
                    ui.label(hint.size(12.).color(c(palette::MUTED)));
                }
            }
        }
        if let Some(id) = asked {
            self.exits.confirm = Some((id, Instant::now()));
        }
        if show {
            self.request_exits(Job::ListExits);
        }
        if from_link {
            // U-16: hold the typed link until the reply; only clear the
            // field once the request is actually queued.
            let typed = self.exits.link.clone();
            if nextfo_service::http::validate_subscription_url(typed.trim()).is_err() {
                self.exits.failure = Some(Key::FrSubBadUrl);
                return;
            }
            let url = SecretUrl(typed.trim().to_string());
            if self.request_exits(move |at| Job::ImportExits(at, None, Some(url))) {
                self.exits.link.clear();
                self.exits.sent_link = Some(typed);
            }
        }
        if from_file {
            if let Some(path) = pick_local_file(lang, true) {
                match path.into_os_string().into_string() {
                    Ok(path) => {
                        self.request_exits(move |at| Job::ImportExits(at, Some(path), None));
                    }
                    Err(_) => self.exits.failure = Some(Key::ExitsFailed),
                }
            }
        }
        if let Some(exit) = chosen {
            self.request_exits(move |at| Job::SelectExit(at, exit));
        }
        if let Some(exit) = removed {
            self.request_exits(move |at| Job::RemoveExit(at, exit));
        }
    }
}

#[cfg(test)]
#[test]
fn paste_and_import_without_loading_list_first() {
    use nextfo_service::protocol::UiState;
    let (tx, rx) = std::sync::mpsc::channel();
    let (_, up) = std::sync::mpsc::channel();
    let mut app = super::ui_submit_integration_tests::own_app(tx, up);
    app.vm
        .apply_poll(Ok(crate::model::tests::status(UiState::Unprotected, 1)));
    let ctx = egui::Context::default();
    super::install_fonts(&ctx);
    let draw = |app: &mut NextfoApp, events| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| app.exits_ui(ui, Lang::Zh),
        );
        out.textures_delta.clear();
        out
    };
    let click = |app: &mut NextfoApp, key: Key| {
        let out = draw(app, vec![]);
        let pos = out
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == key.text(Lang::Zh) => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        let event = |pressed| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]
        };
        draw(app, event(true));
        draw(app, event(false))
    };
    let url = "https://example.invalid/sub?token=fixture";
    app.exits.link = "old".into();
    draw(&mut app, vec![]);
    let out = click(&mut app, Key::ExitPaste);
    assert!(out.viewport_output.values().any(|v| v
        .commands
        .iter()
        .any(|c| matches!(c, egui::ViewportCommand::RequestPaste))));
    draw(&mut app, vec![egui::Event::Paste(url.into())]);
    assert_eq!(app.exits.link, url);
    click(&mut app, Key::ExitsImportLink);
    let Job::ImportExits(at, None, Some(sent)) = rx.try_recv().unwrap().value else {
        panic!("not import")
    };
    assert_eq!(sent.expose(), url);
    assert!(app.exits.link.is_empty());
    app.exits_reply(at, false, Err(crate::model::Failure::Unreachable));
    assert_eq!(app.exits.link, url);
}
