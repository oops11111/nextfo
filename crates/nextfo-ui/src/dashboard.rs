//! Dashboard drawing is state-derived. All actions retain ViewModel gates.
use super::*;
use crate::model::{Resident, Secondary};
use egui::{pos2, vec2, Align2, FontId, Pos2, Rect, Sense};

const VIOLET: Color32 = Color32::from_rgb(161, 132, 255);
const EDGE: Color32 = Color32::from_rgb(50, 57, 67);
const HOVER: Color32 = Color32::from_rgb(37, 43, 52);
pub(super) fn border() -> Stroke {
    Stroke::new(1., EDGE)
}
pub(super) fn setup_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let mut v = egui::Visuals::dark();
    v.override_text_color = Some(c(palette::INK));
    v.panel_fill = c(palette::PAPER);
    v.window_fill = c(palette::CARD);
    v.faint_bg_color = HOVER;
    v.extreme_bg_color = Color32::from_rgb(15, 17, 21);
    v.hyperlink_color = c(palette::TEAL);
    v.selection.bg_fill = Color32::from_rgb(15, 85, 68);
    v.selection.stroke = Stroke::new(1.5, c(palette::TEAL));
    v.widgets.noninteractive.bg_stroke = border();
    v.widgets.inactive.bg_stroke = border();
    v.widgets.inactive.weak_bg_fill = c(palette::CARD);
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1., c(palette::TEAL));
    v.widgets.active.bg_stroke = v.widgets.hovered.bg_stroke;
    v.widgets.inactive.corner_radius = 8.into();
    v.widgets.hovered.corner_radius = 8.into();
    v.widgets.active.corner_radius = 8.into();
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.button_padding = vec2(10., 6.);
        s.spacing.interact_size.y = 26.;
    });
}
pub(super) fn overlay_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(c(palette::CARD))
        .stroke(border())
        .corner_radius(16)
        .inner_margin(20)
        .shadow(egui::epaint::Shadow {
            offset: [0, 6],
            blur: 22,
            spread: 1,
            color: Color32::from_black_alpha(90),
        })
}
pub(super) fn action_button(label: &str, size: Vec2, primary: bool) -> egui::Button<'static> {
    let text = RichText::new(label.to_owned())
        .size(14.)
        .strong()
        .color(if primary {
            c(palette::PAPER)
        } else {
            c(palette::INK)
        });
    egui::Button::new(text)
        .fill(if primary {
            c(palette::TEAL)
        } else {
            c(palette::CARD)
        })
        .stroke(if primary { Stroke::NONE } else { border() })
        .corner_radius(8)
        .min_size(size)
}
pub(super) fn panel_footer(
    ui: &mut egui::Ui,
    body: impl FnOnce(&mut egui::Ui),
    actions: impl FnOnce(&mut egui::Ui),
) {
    let rect = ui.available_rect_before_wrap();
    let (r, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
    let foot = Rect::from_min_max(pos2(r.left(), r.bottom() - 54.), r.max);
    let area = Rect::from_min_max(r.min, pos2(r.right(), foot.top() - 10.));
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.shrink_clip_rect(area);
        egui::ScrollArea::vertical()
            .id_salt("landing-files")
            .auto_shrink([false, false])
            .show(ui, body);
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
        ui.painter().hline(foot.x_range(), foot.top(), border());
        ui.add_space(10.);
        actions(ui);
    });
}
#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Brand,
    Shield,
    Checked,
    Server,
    File,
    Clock,
    Lock,
    Folder,
    Diag,
    Speed,
    Unlock,
}

/// Vector icons in logical units, including the small header mark.
pub(super) fn draw_glyph(p: &egui::Painter, center: Pos2, size: f32, g: Glyph, col: Color32) {
    let xy = |x: f32, y: f32| center + vec2(x - 12., y - 12.) * (size / 24.);
    let rect = |x, y, w, h| Rect::from_min_max(xy(x, y), xy(x + w, y + h));
    let s = Stroke::new((size * 0.078).max(1.25), col);
    let path = |coords: &[(f32, f32)]| {
        p.line(coords.iter().map(|&(x, y)| xy(x, y)).collect(), s);
    };
    match g {
        Glyph::Brand | Glyph::Checked | Glyph::Shield => {
            let poly = |list: &[(f32, f32)], color: Color32| {
                p.add(egui::Shape::convex_polygon(
                    list.iter().map(|&(x, y)| xy(x, y)).collect(),
                    color,
                    Stroke::NONE,
                ));
            };
            poly(
                &[
                    (12., 0.4),
                    (22., 4.),
                    (21.7, 11.),
                    (21., 14.5),
                    (19.5, 17.6),
                    (17., 20.4),
                    (12., 23.6),
                    (7., 20.4),
                    (4.5, 17.6),
                    (3., 14.5),
                    (2.3, 11.),
                    (2., 4.),
                ],
                col,
            );
            poly(
                &[
                    (12., 0.4),
                    (22., 4.),
                    (21.7, 11.),
                    (21., 14.5),
                    (19.5, 17.6),
                    (17., 20.4),
                    (12., 23.6),
                ],
                Color32::from_black_alpha(22),
            );
            if matches!(g, Glyph::Checked | Glyph::Brand) {
                let points = if matches!(g, Glyph::Brand) {
                    vec![xy(8., 15.5), xy(8., 7.8), xy(16., 15.5), xy(16., 7.8)]
                } else {
                    vec![xy(7.6, 11.5), xy(10.7, 14.6), xy(16.9, 8.3)]
                };
                let width = size * 0.085;
                for pt in &points {
                    p.circle_filled(*pt, width / 2., Color32::WHITE);
                }
                p.line(points, Stroke::new(width, Color32::WHITE));
            }
        }
        Glyph::Server => {
            for y in [4., 13.] {
                p.rect_stroke(rect(2., y, 20., 7.), 2, s, StrokeKind::Inside);
                p.circle_filled(xy(6., y + 3.5), size * 0.05, col);
            }
        }
        Glyph::File => {
            path(&[
                (14., 2.),
                (4., 2.),
                (4., 22.),
                (20., 22.),
                (20., 8.),
                (14., 2.),
                (14., 8.),
                (20., 8.),
            ]);
            path(&[(8., 12.), (16., 12.)]);
            path(&[(8., 16.), (14., 16.)]);
        }
        Glyph::Clock => {
            p.circle_stroke(center, size * 0.397, s);
            path(&[(12., 6.), (12., 12.), (16., 14.)]);
        }
        Glyph::Diag => path(&[
            (1., 12.),
            (6., 12.),
            (9., 5.),
            (14., 19.),
            (18., 12.),
            (23., 12.),
        ]),
        Glyph::Speed => path(&[
            (13., 2.),
            (4., 14.),
            (11., 14.),
            (10., 22.),
            (20., 9.),
            (13., 9.),
            (13., 2.),
        ]),
        Glyph::Folder => path(&[
            (2., 20.),
            (2., 5.),
            (10., 5.),
            (12., 8.),
            (22., 8.),
            (22., 20.),
            (2., 20.),
        ]),
        Glyph::Lock | Glyph::Unlock => {
            path(&[
                (7., 11.),
                (7., 7.),
                (8., 4.),
                (10., 3.),
                (14., 3.),
                (16., 4.),
                (17., 7.),
                (17., if matches!(g, Glyph::Unlock) { 7. } else { 11. }),
            ]);
            p.rect_stroke(rect(4., 10., 16., 12.), 2, s, StrokeKind::Inside);
            path(&[(12., 14.), (12., 18.)]);
        }
    }
}
fn cols(width: f32) -> (usize, usize) {
    if width >= 720. {
        (3, 4)
    } else {
        (1, 2)
    }
}
fn icon(ui: &mut egui::Ui, g: Glyph, size: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    draw_glyph(ui.painter(), r.center(), size, g, color);
}

impl NextfoApp {
    pub(super) fn header(&mut self, ui: &mut egui::Ui) {
        let w = ui.available_width();
        ui.allocate_ui_with_layout(vec2(w, 42.), Layout::left_to_right(Align::Center), |ui| {
            icon(ui, Glyph::Brand, 28., VIOLET);
            ui.label(
                RichText::new(Key::Brand.text(self.vm.lang))
                    .size(19.)
                    .strong()
                    .color(c(palette::INK)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                for (lang, label) in [(Lang::En, "EN"), (Lang::Zh, "ZH")] {
                    let selected = lang == self.vm.lang;
                    let b = egui::Button::new(RichText::new(label).size(12.).strong().color(
                        if selected {
                            c(palette::TEAL)
                        } else {
                            c(palette::MUTED)
                        },
                    ))
                    .fill(if selected {
                        Color32::from_rgb(20, 52, 44)
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(Stroke::NONE)
                    .corner_radius(7)
                    .min_size(vec2(40., 27.));
                    if ui.add(b).clicked() {
                        self.vm.lang = lang;
                    }
                }
            });
        });
        ui.separator();
    }

    fn hero(&mut self, ui: &mut egui::Ui, compact: bool) {
        let state = self.vm.resident();
        let lang = self.vm.lang;
        let narrow = ui.ctx().content_rect().width() < 520.;
        let size = if narrow {
            42.
        } else if compact {
            48.
        } else {
            74.
        };
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(
                Vec2::splat(size + if compact { 8. } else { 30. }),
                Sense::hover(),
            );
            let col = match state {
                Some(Resident::Protected) => c(palette::TEAL),
                Some(r) => c(r.shape().color()),
                None => c(palette::STONE),
            };
            let p = ui.painter();
            for (rad, a) in [(0.71, 0.055), (0.585, 0.08)] {
                p.circle_filled(r.center(), size * rad, col.gamma_multiply(a));
                p.circle_stroke(
                    r.center(),
                    size * rad,
                    Stroke::new(1., col.gamma_multiply(0.15)),
                );
            }
            match state {
                Some(Resident::Protected) => draw_glyph(p, r.center(), size, Glyph::Checked, col),
                Some(Resident::Connecting | Resident::Blocked(_)) => {
                    let texture = self.texture(ui.ctx(), self.vm.tray_shape());
                    p.image(
                        texture.id(),
                        Rect::from_center_size(r.center(), Vec2::splat(size)),
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                _ => draw_glyph(p, r.center(), size, Glyph::Shield, col),
            }
            ui.label(
                RichText::new(self.vm.state_word().text(lang))
                    .size(if narrow {
                        25.
                    } else if compact {
                        28.
                    } else {
                        36.
                    })
                    .strong()
                    .color(c(palette::INK)),
            );
            if let Some(line) = self.vm.state_line() {
                ui.label(
                    RichText::new(line.text(lang))
                        .size(14.)
                        .color(c(palette::MUTED)),
                );
            }
        });
        if let Some(b) = self.vm.banner() {
            egui::Frame::new()
                .fill(c(b.fill()))
                .corner_radius(9)
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("{} · {}", b.reason.text(lang), b.suffix.text(lang)))
                            .size(13.)
                            .color(c(b.text_color()))
                            .strong(),
                    );
                });
        }
        if let Some(key) = self.vm.sub_failure_note() {
            ui.label(
                RichText::new(key.text(lang))
                    .size(12.)
                    .color(c(palette::OCHRE_TEXT)),
            );
        }
    }
    // Keep dispatch keyed by intent when the menu ordering changes.
    pub(super) fn secondary_action(&self, action: SecondaryAction) -> Secondary {
        self.vm
            .secondary()
            .into_iter()
            .find(|item| item.action == action)
            .expect("dashboard action in ViewModel")
    }

    fn dispatch_secondary(&mut self, s: Secondary) {
        if !s.enabled {
            return;
        }
        self.login.cancel();
        match s.action {
            SecondaryAction::Diagnostics => {
                self.vm.show(View::Diagnostics);
                self.refresh();
            }
            SecondaryAction::Send(cmd) => {
                self.send(cmd);
            }
            SecondaryAction::OpenUnlock => self.vm.open_unlock(),
            SecondaryAction::ExitFilePanel => self.vm.show(View::ExitPanel),
            SecondaryAction::AccelPanel => {
                self.vm.show(View::AccelPanel);
                self.sub_input.clear();
                self.list_fronts();
            }
        }
    }

    fn sources(&mut self, ui: &mut egui::Ui, wide: bool, short: bool) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        let m = &self.vm.meta;
        let exit = self.vm.exit_card();
        let status = match &exit {
            Some(e) => match &e.country {
                Some(cc) => format!("{} · {}", t(e.result), cc.as_str()),
                None => t(e.result).to_owned(),
            },
            None => t(Key::CardUnchecked).to_owned(),
        };
        let front = if m.front_ref.is_some() {
            self.vm
                .chosen_front_name()
                .unwrap_or(t(Key::LabelUnavailable))
        } else {
            t(Key::MetaDirect)
        };
        let chosen = if m.front_ref.is_some() {
            format!("{} · {}", t(Key::AccelExperimental), front)
        } else {
            front.to_string()
        };
        let sub_extra = if let Some(key) = self.watch.label {
            t(key).to_owned()
        } else if m.has_subscription() {
            format!(
                "{} {} · {}",
                m.sub_usable.unwrap_or_default(),
                t(Key::MetaNodes),
                m.sub_updated_at.map(local_time).unwrap_or_default()
            )
        } else {
            t(Key::MetaNoSub).to_owned()
        };
        let file_extra = match (&m.landing_protocol, m.landing_imported_at) {
            (Some(p), Some(d)) => format!("{p} · {}", local_time(d)),
            (Some(p), _) => p.clone(),
            _ => t(Key::MetaNoFile).to_string(),
        };
        let entries = [
            (
                Glyph::Server,
                Key::CardExit,
                status.as_str(),
                t(Key::CardEstimate),
                self.secondary_action(SecondaryAction::Send(Command::Check)),
                exit.as_ref().is_some_and(|e| e.result == Key::CheckPassed),
            ),
            (
                Glyph::File,
                Key::LandingFile,
                m.landing_file.as_deref().unwrap_or(t(Key::MetaNoFile)),
                file_extra.as_str(),
                self.secondary_action(SecondaryAction::ExitFilePanel),
                m.landing_file.is_some(),
            ),
            (
                Glyph::Clock,
                Key::ActAccel,
                chosen.as_str(),
                sub_extra.as_str(),
                self.secondary_action(SecondaryAction::AccelPanel),
                m.has_subscription() && !m.sub_failed,
            ),
        ];
        let h = if wide {
            72.
        } else if short {
            38.
        } else {
            54.
        };
        let gap = if wide {
            12.
        } else if short {
            4.
        } else {
            6.
        };
        let mut clicked = None;
        let w = if wide {
            (ui.available_width() - gap * 2.) / 3.
        } else {
            ui.available_width()
        };
        let render = |ui: &mut egui::Ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            for (g, title, value, extra, s, good) in entries {
                let button = egui::Button::new("")
                    .fill(c(palette::CARD))
                    .stroke(border())
                    .corner_radius(12)
                    .min_size(vec2(w, h));
                let resp = ui.add_enabled(s.enabled, button);
                let r = resp.rect;
                let p = ui.painter();
                let accent = if state_is_protected(&self.vm) {
                    c(palette::TEAL)
                } else {
                    c(palette::MUTED)
                };
                let ip = pos2(r.left() + 26., r.center().y);
                p.circle_filled(ip, 16., accent.gamma_multiply(0.10));
                draw_glyph(p, ip, 18., g, accent);
                let x = r.left() + 50.;
                let y = r.center().y;
                p.text(
                    pos2(x, if wide { y - 12. } else { y }),
                    Align2::LEFT_CENTER,
                    t(title),
                    FontId::proportional(12.),
                    c(palette::MUTED),
                );
                let area = Rect::from_min_max(
                    pos2(if wide { x } else { x + 103. }, r.top()),
                    pos2(r.right() - 38., r.bottom()),
                );
                let galley = p.layout(
                    value.to_owned(),
                    FontId::proportional(14.),
                    c(palette::INK),
                    f32::INFINITY,
                );
                let overflow = galley.size().x > area.width();
                let mut clip = area;
                if overflow {
                    clip.max.x -= 16.;
                }
                let label_y = if wide { y + 10. } else { y };
                let px = if wide {
                    area.left()
                } else {
                    (area.right() - galley.size().x).max(area.left())
                };
                p.with_clip_rect(clip).galley(
                    pos2(px, label_y - galley.size().y / 2.),
                    galley,
                    c(palette::INK),
                );
                if overflow {
                    p.text(
                        pos2(area.right(), label_y),
                        Align2::RIGHT_CENTER,
                        "…",
                        FontId::proportional(14.),
                        c(palette::INK),
                    );
                }
                let tip = pos2(r.right() - 14., y);
                p.circle_filled(
                    tip - vec2(13., 0.),
                    3.,
                    if good {
                        c(palette::TEAL)
                    } else {
                        c(palette::STONE)
                    },
                );
                if s.enabled {
                    p.line(
                        vec![tip - vec2(2., 4.), tip + vec2(2., 0.), tip + vec2(-2., 4.)],
                        Stroke::new(1.4, c(palette::MUTED)),
                    );
                }
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Button, s.enabled, t(s.label))
                });
                if resp.clicked() {
                    clicked = Some(s);
                }
                let hint = format!("{} · {}\n{}", t(s.label), value, extra);
                resp.on_hover_text(&hint).on_disabled_hover_text(&hint);
            }
        };
        if wide {
            ui.horizontal(render);
        } else {
            ui.vertical(render);
        }
        if let Some(s) = clicked {
            self.dispatch_secondary(s);
        }
    }

    fn secondary_row(&mut self, ui: &mut egui::Ui, n: usize) {
        let lang = self.vm.lang;
        let mut clicked = None;
        let w = (ui.available_width() - (n - 1) as f32 * 8.) / n as f32;
        for slots in [
            (SecondaryAction::Diagnostics, Glyph::Diag),
            (SecondaryAction::OpenUnlock, Glyph::Unlock),
            (SecondaryAction::ExitFilePanel, Glyph::File),
            (SecondaryAction::AccelPanel, Glyph::Speed),
        ]
        .chunks(n)
        {
            ui.horizontal(|ui| {
                for &(action, glyph) in slots {
                    let s = self.secondary_action(action);
                    let label = match action {
                        SecondaryAction::ExitFilePanel => Key::LandingFile,
                        SecondaryAction::AccelPanel => Key::ActionAccel,
                        _ => s.label,
                    };
                    let color = if s.danger {
                        c(palette::OCHRE_RED)
                    } else {
                        c(palette::INK)
                    };
                    let btn =
                        egui::Button::new(RichText::new(label.text(lang)).size(13.).color(color))
                            .min_size(vec2(w, 37.))
                            .fill(Color32::TRANSPARENT)
                            .stroke(border())
                            .corner_radius(8);
                    let response = ui.add_enabled(s.enabled, btn);
                    if w > 180. || (lang == Lang::Zh && w > 135.) {
                        draw_glyph(
                            ui.painter(),
                            response.rect.left_center() + vec2(18., 0.),
                            16.,
                            glyph,
                            if s.enabled { color } else { c(palette::STONE) },
                        );
                    }
                    #[cfg(test)]
                    if s.action == SecondaryAction::OpenUnlock {
                        ui_submit_integration_tests::record_hit(
                            ui,
                            ui_submit_integration_tests::Control::Open,
                            &response,
                        );
                    }
                    if response.clicked() {
                        clicked = Some(s);
                    }
                }
            });
        }
        if let Some(s) = clicked {
            self.dispatch_secondary(s);
        }
    }
    pub(super) fn dashboard(&mut self, ui: &mut egui::Ui) {
        let width = ui.ctx().content_rect().width();
        let (n, k) = cols(width);
        let wide = n == 3;
        let available = ui.available_height();
        let compact = !wide || available < 525. || self.vm.banner().is_some();
        let short = available < 540.;
        let gap = if short { 3. } else { 13. };
        if short {
            ui.spacing_mut().item_spacing.y = 3.;
        }
        let extra = (available - if wide { 536. } else { 580. }).max(0.);
        ui.add_space(gap + extra * 0.43);
        self.hero(ui, compact);
        ui.add_space(gap);
        let pinned = (!wide && short) || self.vm.banner().is_some() && (!wide || short);
        if pinned {
            self.main_button(ui);
            ui.add_space(3.);
        }
        egui::ScrollArea::vertical()
            .id_salt(("dashboard-body", wide, pinned))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if pinned {
                    self.failure_line(ui);
                }
                if wide {
                    ui.add_space(8.);
                }
                self.sources(ui, wide, short);
                ui.add_space(gap);
                if !pinned {
                    self.main_button(ui);
                    self.failure_line(ui);
                    ui.add_space(gap);
                }
                self.secondary_row(ui, k);
                ui.horizontal_wrapped(|ui| {
                    self.login_controls(ui);
                    if let Some(key) = self.release_action() {
                        let button = egui::Button::new(
                            RichText::new(key.text(self.vm.lang)).color(c(palette::OCHRE_RED)),
                        );
                        if ui.add(button).clicked() {
                            self.release_now();
                        }
                    }
                });
                ui.add_space(gap);
                ui.separator();
                let lang = self.vm.lang;
                let log = self.secondary_action(SecondaryAction::Send(Command::OpenLogDir));
                ui.horizontal(|ui| {
                    let footer = match self.vm.resident() {
                        Some(Resident::Protected) => Some(Key::GuardActive),
                        Some(Resident::Unprotected) => Some(Key::GuardReady),
                        _ => None,
                    };
                    if let Some(f) = footer {
                        icon(
                            ui,
                            Glyph::Shield,
                            14.,
                            if state_is_protected(&self.vm) {
                                c(palette::TEAL)
                            } else {
                                c(palette::STONE)
                            },
                        );
                        ui.label(
                            RichText::new(f.text(lang))
                                .size(12.)
                                .color(c(palette::MUTED)),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                log.enabled,
                                egui::Button::new(
                                    RichText::new(log.label.text(lang))
                                        .size(12.)
                                        .color(c(palette::MUTED)),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            self.dispatch_secondary(log);
                        }
                    });
                });
                if let Some(key) = self.vm.footer() {
                    ui.label(
                        RichText::new(key.text(lang))
                            .size(11.)
                            .color(c(palette::MUTED)),
                    );
                }
            });
    }
}
fn state_is_protected(vm: &ViewModel) -> bool {
    vm.resident() == Some(Resident::Protected)
}
