//! Diagnostics use only the resident state and the passive, redacted report.
use super::*;
use nextfo_service::diagnostic_client::DiagnosticRead;

impl NextfoApp {
    pub(super) fn diagnostic_panel(&mut self, ui: &mut egui::Ui) {
        self.panel_header(ui, Key::ActDiagnostics);
        let lang = self.vm.lang;
        let read = self
            .vm
            .diagnostic()
            .filter(|_| self.vm.diagnostic_current());
        let mut rows = crate::diagnostics::rows(read, lang);
        if let Some(counts) = filter_counts(self.vm.link(), lang) {
            rows.push((Key::DiagFilters, counts));
        }
        // A resident status is independent of the generation of the diagnostic
        // read. In particular, a recorded setup never implies protection.
        rows.insert(0, (self.vm.state_word(), String::new()));
        let (action, _) = draw_diagnostic_content(
            ui,
            lang,
            &rows,
            self.vm.cleanup_ready(),
            self.vm.pending().is_none(),
            self.vm.cleanup_may_be_pending(),
        );
        match action {
            Some(DiagnosticAction::Refresh) => self.refresh(),
            Some(DiagnosticAction::Cleanup) => self.vm.open_cleanup_confirmation(),
            Some(DiagnosticAction::Copy) => {
                #[cfg(test)]
                if self.suppress_fixture_effect("clipboard") {
                    return;
                }
                if let Some(read) = read {
                    ui.ctx().copy_text(copy_report(read, lang));
                }
            }
            None => {}
        }
    }
}

// Project the typed report again on explicit click. Never accept widget text,
// user metadata, diagnostic IDs, debug output or raw service messages here.
fn copy_report(read: &DiagnosticRead, lang: Lang) -> String {
    crate::diagnostics::rows(Some(read), lang)
        .into_iter()
        .filter(|(key, _)| {
            matches!(
                key,
                Key::DiagService
                    | Key::DiagGuard
                    | Key::DiagSession
                    | Key::DiagProcess
                    | Key::DiagFreshness
                    | Key::DiagTun
                    | Key::DiagDns
                    | Key::DiagPending
                    | Key::DiagFailure
                    | Key::DiagCompatibility
                    | Key::DiagLegacy
            )
        })
        .map(|(key, value)| format!("{}: {value}", key.text(lang)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn filter_counts(link: &crate::model::Link, lang: Lang) -> Option<String> {
    let crate::model::Link::Status(status) = link else {
        return None;
    };
    if status.guard_error.is_some() {
        return None;
    }
    let g = status.guard.as_ref()?;
    Some(format!(
        "{} {}  ·  {} {}",
        Key::FilterPermit.text(lang),
        g.permit_filters,
        Key::FilterBlock.text(lang),
        g.block_filters
    ))
}

fn title(ui: &mut egui::Ui, key: Key, lang: Lang) {
    ui.label(
        RichText::new(key.text(lang))
            .strong()
            .size(15.0)
            .color(c(palette::INK)),
    );
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(c(palette::MUTED))).wrap());
}

fn summary(ui: &mut egui::Ui, status: Key, lang: Lang, wide: bool) {
    let color = match status {
        Key::StateProtected => palette::TEAL,
        Key::StateBlocked => palette::OCHRE_RED,
        Key::StateConnecting => palette::STEEL_BLUE,
        _ => palette::MUTED,
    };
    let metrics = [
        (Key::DiagProtection, status, color),
        (Key::DiagLatency, Key::DiagNoData, palette::MUTED),
        (Key::DiagUptime, Key::DiagNoData, palette::MUTED),
    ];
    card(ui, |ui| {
        if wide {
            ui.columns(3, |columns| {
                for (column, (label, value, tint)) in columns.iter_mut().zip(metrics) {
                    note(column, label.text(lang));
                    column.add(
                        egui::Label::new(
                            RichText::new(value.text(lang))
                                .size(17.0)
                                .strong()
                                .color(c(tint)),
                        )
                        .wrap(),
                    );
                }
            });
        } else {
            for (label, value, tint) in metrics {
                ui.horizontal(|ui| {
                    note(ui, label.text(lang));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(value.text(lang))
                                .size(14.0)
                                .strong()
                                .color(c(tint)),
                        );
                    });
                });
            }
        }
    });
}

fn traffic(ui: &mut egui::Ui, lang: Lang) {
    card(ui, |ui| {
        title(ui, Key::DiagTraffic, lang);
        ui.add_space(4.0);
        // No traffic samples in this protocol. Leave the grid empty, including
        // axes and ticks, to distinguish unavailable data from zero traffic.
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 108.0), egui::Sense::hover());
        let painter = ui.painter();
        let grid = Stroke::new(1.0, Color32::from_white_alpha(14));
        for i in 1..8 {
            painter.vline(
                rect.left() + rect.width() * i as f32 / 8.0,
                rect.y_range(),
                grid,
            );
        }
        for i in 1..4 {
            painter.hline(
                rect.x_range(),
                rect.top() + rect.height() * i as f32 / 4.0,
                grid,
            );
        }
        let label = painter.layout_no_wrap(
            Key::DiagNoData.text(lang).into(),
            egui::FontId::proportional(13.0),
            c(palette::MUTED),
        );
        let bounds = egui::Rect::from_center_size(rect.center(), label.size());
        painter.rect_filled(bounds.expand2(Vec2::new(12.0, 6.0)), 6, c(palette::CARD));
        painter.galley(bounds.min, label, c(palette::MUTED));
    });
}

fn details(ui: &mut egui::Ui, lang: Lang, rows: &[(Key, String)], wide: bool, pending: bool) {
    let value = |key| {
        rows.iter()
            .find(|row| row.0 == key)
            .map(|row| row.1.as_str())
    };
    ui.spacing_mut().item_spacing.y = 10.0;
    card(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        title(ui, Key::DiagPath, lang);
        if pending {
            ui.add(
                egui::Label::new(
                    RichText::new(Key::DiagPendingHint.text(lang))
                        .size(12.0)
                        .color(c(palette::OCHRE_RED)),
                )
                .wrap(),
            );
        }
        if rows.is_empty() {
            note(ui, Key::DiagUnavailable.text(lang));
            return;
        }
        for (key, value) in rows {
            if matches!(key, Key::DiagDns | Key::DiagFailure | Key::DiagFilters) {
                continue;
            }
            ui.horizontal_top(|ui| {
                let label_width = (ui.available_width() * 0.32).min(150.0);
                ui.allocate_ui(Vec2::new(label_width, 0.0), |ui| {
                    ui.set_min_width(label_width);
                    note(ui, key.text(lang));
                });
                ui.add(
                    egui::Label::new(RichText::new(value).size(13.0).color(c(palette::INK))).wrap(),
                );
            });
        }
        ui.separator();
        note(ui, Key::DiagRecorded.text(lang));
    });
    traffic(ui, lang);
    let evidence = |ui: &mut egui::Ui, key| {
        card(ui, |ui| {
            ui.set_min_height(62.0);
            title(ui, key, lang);
            note(ui, value(key).unwrap_or_else(|| Key::DiagNoData.text(lang)));
        })
    };
    if wide {
        ui.columns(2, |columns| {
            evidence(&mut columns[0], Key::DiagDns);
            evidence(&mut columns[1], Key::DiagFilters);
        });
    } else {
        evidence(ui, Key::DiagDns);
        evidence(ui, Key::DiagFilters);
    }
    for (_, failure) in rows.iter().filter(|(key, _)| *key == Key::DiagFailure) {
        card(ui, |ui| {
            title(ui, Key::DiagFailure, lang);
            note(ui, failure);
        });
    }
}

pub(super) fn draw_diagnostic_content(
    ui: &mut egui::Ui,
    lang: Lang,
    rows: &[(Key, String)],
    cleanup: bool,
    idle: bool,
    pending: bool,
) -> (Option<DiagnosticAction>, DiagnosticGeometry) {
    let (status, rows) = match rows.split_first() {
        Some(((status, _), rest))
            if matches!(
                status,
                Key::StateProtected
                    | Key::StateBlocked
                    | Key::StateConnecting
                    | Key::StateUnprotected
                    | Key::ServiceUnreachable
            ) =>
        {
            (*status, rest)
        }
        _ => (Key::DiagNoData, rows),
    };
    let wide = ui.ctx().content_rect().width() >= 720.0 && ui.available_width() >= 600.0;
    let (panel, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
    let policy = ui.painter().layout(
        Key::DiagPolicy.text(lang).into(),
        egui::FontId::proportional(11.5),
        c(palette::MUTED),
        panel.width(),
    );
    let mut footer = panel;
    footer.min.y = panel.bottom() - policy.size().y - 48.0;
    let mut body = panel;
    body.max.y = footer.top() - 10.0;
    let mut scrolling = false;
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        let scroll = egui::ScrollArea::vertical()
            .id_salt("diagnostic-body")
            .max_height(body.height())
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                summary(ui, status, lang, wide);
                ui.add_space(4.0);
                details(ui, lang, rows, wide, pending);
            });
        scrolling = scroll.content_size.y > scroll.inner_rect.height();
    });
    let mut action = None;
    let mut buttons = Vec::new();
    ui.painter().galley(footer.min, policy, c(palette::MUTED));
    let mut bar = footer;
    bar.min.y = footer.bottom() - 36.0;
    ui.scope_builder(egui::UiBuilder::new().max_rect(bar), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.columns(3, |columns| {
            let actions = [
                (
                    Key::DiagCopy,
                    DiagnosticAction::Copy,
                    rows.iter().any(|(key, _)| *key != Key::DiagFilters),
                ),
                (Key::DiagRefresh, DiagnosticAction::Refresh, idle),
                (Key::DiagCleanup, DiagnosticAction::Cleanup, cleanup),
            ];
            for (col, (key, choice, enabled)) in columns.iter_mut().zip(actions) {
                col.spacing_mut().button_padding = Vec2::new(3.0, 2.0);
                let size = if col.available_width() < 135.0 {
                    10.5
                } else {
                    12.5
                };
                let color = if key == Key::DiagRefresh {
                    palette::TEAL
                } else {
                    palette::INK
                };
                let button =
                    egui::Button::new(RichText::new(key.text(lang)).size(size).color(c(color)))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(0.0, 34.0));
                let response = col
                    .vertical_centered_justified(|ui| ui.add_enabled(enabled, button))
                    .inner;
                buttons.push(response.rect);
                if response.clicked() {
                    action = Some(choice);
                }
            }
        });
    });
    (action, (body, footer, buttons, scrolling))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_counts_only_from_readable_service_status() {
        let mut status = crate::first_run::blocking_status();
        let show = |s| filter_counts(&crate::model::Link::Status(s), Lang::En);
        assert_eq!(
            show(status.clone()).as_deref(),
            Some("Permit 0  ·  Block 1")
        );
        status.guard_error = Some("unavailable".into());
        assert_eq!(show(status), None);
        assert!(filter_counts(&crate::model::Link::Unreachable, Lang::Zh).is_none());
    }

    #[test]
    fn diagnostic_clipboard_is_localized_and_excludes_stamp_and_service_text() {
        use nextfo_service::{
            diagnostic_client::{Compatibility, ReadFailure},
            protocol::{ErrorCode, SessionState, UiState},
        };
        let detailed = crate::model::tests::diagnostic(9, 81234567);
        let legacy = DiagnosticRead::Fallback {
            compatibility: Compatibility::Unconfirmed,
            diagnostic_failure: ReadFailure::Rejected(ErrorCode::BadRequest),
            status: Ok(StatusReport {
                check_url_present: None,
                session: SessionState::Idle,
                guard: None,
                guard_error: Some("sensitive-legacy-message".into()),
                ui: UiState::Unprotected,
                revision: 81234567,
                audit_degraded: false,
            }
            .into()),
        };
        for lang in [Lang::Zh, Lang::En] {
            for read in [&detailed, &legacy] {
                let report = copy_report(read, lang);
                assert!(report.contains(Key::DiagGuard.text(lang)));
                for forbidden in ["090909", "81234567", "sensitive-legacy-message", "42ms"] {
                    assert!(!report.contains(forbidden));
                }
                assert!(!nextfo_service::audit::contains_ip_like(&report));
            }
        }
    }
}
