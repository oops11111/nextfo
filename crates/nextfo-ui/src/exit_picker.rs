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
    pending: Option<(Instant, u64)>,
    shown: Option<(Vec<ExitInfo>, Option<String>)>,
    failed: bool,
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
    stamp: Option<u64>,
}

impl NextfoApp {
    /// Queues an exit request; false when nothing was sent.
    fn request_exits(&mut self, job: impl FnOnce(Instant) -> Job) -> bool {
        if self.exits.pending.is_some() || !self.landing_idle() {
            return false;
        }
        let start = Instant::now();
        self.exits.failed = false;
        self.exits.confirm = None;
        if self.queue(job(start)).is_ok() {
            self.exits.pending = Some((start, self.vm.ticket()));
            true
        } else {
            self.exits.failed = true;
            false
        }
    }

    pub(super) fn sync_exits(&mut self) {
        if let Some((start, ticket)) = self.exits.pending {
            // A link import downloads the subscription first.
            if !self.vm.accepts_ticket(ticket) || start.elapsed() >= Duration::from_secs(60) {
                self.exits.pending = None;
                self.exits.failed = true;
                settle_sent_link(&mut self.exits.link, &mut self.exits.sent_link, false);
            }
        }
    }

    pub(super) fn exits_reply(&mut self, start: Instant, changed: bool, result: ExitsReply) {
        let Some((_, ticket)) = self.exits.pending.filter(|(at, _)| start == *at) else {
            return;
        };
        self.exits.pending = None;
        match result {
            Ok(listed) if self.vm.accepts_ticket(ticket) => {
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
            _ => {
                self.exits.failed = true;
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
        let mut from_link = false;
        let mut from_file = false;
        if let Some((exits, _)) = &self.exits.shown {
            if exits.iter().any(|exit| exit.country.is_some()) {
                let credit = RichText::new(t(Key::ExitsGeoCredit));
                ui.label(credit.size(11.).color(c(palette::MUTED)));
            }
            ui.separator();
            ui.label(RichText::new(t(Key::ExitsImportTitle)).strong());
            let note = RichText::new(t(Key::ExitsSupported));
            ui.label(note.size(12.).color(c(palette::MUTED)));
            let field = egui::TextEdit::singleline(&mut self.exits.link)
                .password(true)
                .hint_text(t(Key::ExitsLinkHint))
                .desired_width(f32::INFINITY);
            ui.add(field);
            ui.horizontal(|ui| {
                let typed = !self.exits.link.trim().is_empty();
                let link = egui::Button::new(t(Key::ExitsImportLink));
                from_link = ui.add_enabled(can_fetch && typed, link).clicked();
                let file = egui::Button::new(t(Key::ExitsImportFile));
                from_file = ui.add_enabled(can_switch, file).clicked();
            });
        }
        if self.exits.failed {
            let text = RichText::new(t(Key::ExitsFailed));
            ui.label(text.size(12.).color(c(palette::OCHRE_RED)));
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
                    Err(_) => self.exits.failed = true,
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
