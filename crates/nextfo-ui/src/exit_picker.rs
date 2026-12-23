//! Imported exits: list them and choose one. The service owns the files; this
//! only shows metadata. Nothing is requested until the user asks.
use super::*;
use crate::model::Resident;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct ExitPicker {
    pending: Option<(Instant, u64)>,
    shown: Option<(Vec<ExitInfo>, Option<String>)>,
    failed: bool,
}

impl NextfoApp {
    fn request_exits(&mut self, select: Option<String>) {
        if self.exits.pending.is_some() || !self.landing_idle() {
            return;
        }
        let start = Instant::now();
        let job = match select {
            Some(exit) => Job::SelectExit(start, exit),
            None => Job::ListExits(start),
        };
        self.exits.failed = false;
        if self.queue(job).is_ok() {
            self.exits.pending = Some((start, self.vm.ticket()));
        } else {
            self.exits.failed = true;
        }
    }

    pub(super) fn sync_exits(&mut self) {
        if let Some((start, ticket)) = self.exits.pending {
            if !self.vm.accepts_ticket(ticket) || start.elapsed() >= Duration::from_secs(15) {
                self.exits.pending = None;
                self.exits.failed = true;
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
            }
            _ => self.exits.failed = true,
        }
    }

    pub(super) fn exits_ui(&mut self, ui: &mut egui::Ui, lang: Lang) {
        let t = |k: Key| k.text(lang);
        let idle = self.exits.pending.is_none() && self.landing_idle();
        // The service changes the exit only while no session runs.
        let can_switch = idle
            && matches!(
                self.vm.resident(),
                Some(Resident::Unprotected | Resident::Blocked(_))
            );
        let mut show = false;
        let mut chosen = None;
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
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(&exit.name).truncate());
                        ui.label(RichText::new(note).size(12.).color(c(palette::MUTED)));
                        if in_use {
                            let mark = RichText::new(t(Key::ExitsInUse));
                            ui.label(mark.color(c(palette::TEAL)));
                        } else {
                            let button = egui::Button::new(t(Key::ExitsUse));
                            if ui.add_enabled(can_switch, button).clicked() {
                                chosen = Some(exit.id.clone());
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
        if self.exits.failed {
            let text = RichText::new(t(Key::ExitsFailed));
            ui.label(text.size(12.).color(c(palette::OCHRE_RED)));
        }
        if show {
            self.request_exits(None);
        }
        if let Some(exit) = chosen {
            self.request_exits(Some(exit));
        }
    }
}
