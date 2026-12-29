//! Dashboard drawing is state-derived. All actions retain ViewModel gates.
use super::*;
use crate::model::{Resident, Secondary};
use egui::{pos2, vec2, Align2, FontId, Pos2, Rect, Sense};

const VIOLET: Color32 = Color32::from_rgb(10, 138, 95);
const EDGE: Color32 = Color32::from_rgb(231, 231, 222);
const HOVER: Color32 = Color32::from_rgb(240, 240, 234);
// Outline of interactive controls (outline buttons, checkboxes, text fields).
// EDGE is only 1.4:1 against CARD, too faint to find a control by; this grey
// is 3.6:1 on CARD and 4.0:1 on PAPER (WCAG 1.4.11 asks for 3:1).
const EDGE_CONTROL: Color32 = Color32::from_rgb(154, 154, 146);
thread_local! {
    /// Monitor scale last seen by `setup_style`; egui drawing is
    /// single-threaded, so border helpers without a `Context` read it here.
    static PIXELS_PER_POINT: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
}
/// Snap a thin stroke width to a whole number of physical pixels (at
/// least one), so 1.0pt at 125%/150% does not tessellate into adjacent
/// half-transparent pixels. egui 0.37 already rounds rect/line centres
/// (`Stroke::round_center_to_pixel`); the width is ours to fix.
pub(super) fn thin_stroke(width: f32, color: Color32) -> Stroke {
    let ppp = PIXELS_PER_POINT.with(|p| p.get()).max(0.5);
    Stroke::new((width * ppp).round().max(1.0) / ppp, color)
}
/// True when the monitor scale changed since `setup_style` last ran.
pub(super) fn scale_changed(ctx: &egui::Context) -> bool {
    (PIXELS_PER_POINT.with(|p| p.get()) - ctx.pixels_per_point()).abs() > f32::EPSILON
}
/// Decorative rules and card outlines.
pub(super) fn border() -> Stroke {
    thin_stroke(1., EDGE)
}
/// Outline of anything the user can operate.
pub(super) fn control_border() -> Stroke {
    thin_stroke(1., EDGE_CONTROL)
}
pub(super) fn setup_style(ctx: &egui::Context) {
    PIXELS_PER_POINT.with(|p| p.set(ctx.pixels_per_point()));
    ctx.set_theme(egui::Theme::Light);
    let mut v = egui::Visuals::light();
    v.override_text_color = Some(c(palette::INK));
    v.panel_fill = c(palette::PAPER);
    v.window_fill = c(palette::CARD);
    v.faint_bg_color = HOVER;
    v.extreme_bg_color = Color32::WHITE;
    v.hyperlink_color = c(palette::TEAL);
    v.selection.bg_fill = Color32::from_rgb(214, 240, 228);
    v.selection.stroke = thin_stroke(1.5, c(palette::TEAL));
    v.widgets.noninteractive.bg_stroke = border();
    v.widgets.inactive.bg_stroke = control_border();
    v.widgets.inactive.weak_bg_fill = c(palette::CARD);
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = thin_stroke(1., c(palette::TEAL));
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
            Color32::WHITE
        } else {
            c(palette::INK)
        });
    egui::Button::new(text)
        .fill(if primary {
            c(palette::TEAL)
        } else {
            c(palette::CARD)
        })
        .stroke(if primary {
            Stroke::NONE
        } else {
            control_border()
        })
        .corner_radius(21)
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
    Gear,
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
        Glyph::Gear => {
            p.circle_stroke(center, size * 0.30, s);
            p.circle_filled(center, size * 0.09, col);
            for (x1, y1, x2, y2) in [
                (12., 1.5, 12., 5.),
                (12., 19., 12., 22.5),
                (1.5, 12., 5., 12.),
                (19., 12., 22.5, 12.),
                (4.6, 4.6, 7.1, 7.1),
                (16.9, 16.9, 19.4, 19.4),
                (19.4, 4.6, 16.9, 7.1),
                (7.1, 16.9, 4.6, 19.4),
            ] {
                p.line(vec![xy(x1, y1), xy(x2, y2)], s);
            }
        }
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
                        Color32::from_rgb(214, 240, 228)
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

    fn hero(&mut self, ui: &mut egui::Ui) {
        let state = self.vm.resident();
        let lang = self.vm.lang;
        // B redesign: big left-aligned state word, green when protected,
        // ink when unprotected, red when blocked.
        let word_color = match state {
            Some(Resident::Protected) => c(palette::TEAL),
            Some(Resident::Blocked(_)) => c(palette::OCHRE_RED),
            _ => c(palette::INK),
        };
        ui.add_space(3.);
        ui.label(
            RichText::new(self.vm.state_word().text(lang))
                .size(38.)
                .strong()
                .color(word_color),
        );
        if let Some(line) = self.vm.state_line() {
            ui.label(
                RichText::new(line.text(lang))
                    .size(14.)
                    .color(c(palette::MUTED)),
            );
        }
        if let Some(b) = self.vm.banner() {
            egui::Frame::new()
                .fill(c(b.fill()))
                .corner_radius(12)
                .inner_margin(Margin::symmetric(12, 8))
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
        self.flow_steps(ui);
    }

    /// Home connection flow: 选出口 -> 前置加速 -> 建隧道 -> 验出口,
    /// lit from the real resident state (never ahead of it).
    fn flow_steps(&self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let has_exit =
            self.vm.meta.landing_file.is_some() || self.vm.meta.landing_protocol.is_some();
        // done = steps completed; cur = step in progress.
        let (done, cur): (usize, Option<usize>) = match self.vm.resident() {
            Some(Resident::Protected) => (4, None),
            Some(Resident::Connecting) => (2, Some(2)),
            Some(Resident::Blocked(_)) => (2, Some(2)),
            Some(Resident::Unprotected) if has_exit => (1, Some(1)),
            _ => (0, Some(0)),
        };
        let labels = [
            Key::FlowExit,
            Key::FlowFront,
            Key::FlowTunnel,
            Key::FlowCheck,
        ];
        ui.add_space(4.);
        ui.columns(4, |cols| {
            for (i, label) in labels.iter().enumerate() {
                let is_done = i < done;
                let is_cur = cur == Some(i);
                let fill = if is_done {
                    c(palette::TEAL)
                } else if is_cur {
                    c(palette::INK)
                } else {
                    Color32::from_rgb(236, 236, 229)
                };
                let text_col = if is_done {
                    c(palette::TEAL)
                } else if is_cur {
                    c(palette::INK)
                } else {
                    c(palette::STONE)
                };
                cols[i].vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(24.), Sense::hover());
                    let p = ui.painter();
                    p.circle_filled(r.center(), r.width() / 2., fill);
                    let mark = if is_done {
                        "\u{2713}".to_string()
                    } else {
                        (i + 1).to_string()
                    };
                    p.text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        mark,
                        FontId::proportional(13.),
                        if is_done || is_cur {
                            Color32::WHITE
                        } else {
                            c(palette::STONE)
                        },
                    );
                    ui.label(RichText::new(label.text(lang)).size(11.).color(text_col));
                });
            }
        });
    }

    /// Bottom navigation: 主 / 出口 / 加速 / 诊断 / 设置. Drawn over
    /// the page bottom; pages reserve space for it in `draw_ui`.
    pub(super) fn bottom_nav(&mut self, ctx: &egui::Context) {
        let lang = self.vm.lang;
        let view = self.vm.view();
        let items: [(Glyph, Key, View); 5] = [
            (Glyph::Shield, Key::NavHome, View::Main),
            (Glyph::Server, Key::CardExit, View::ExitPanel),
            (Glyph::Speed, Key::ActionAccel, View::AccelPanel),
            (Glyph::Diag, Key::ActDiagnostics, View::Diagnostics),
            (Glyph::Gear, Key::NavSettings, View::Settings),
        ];
        let mut go: Option<View> = None;
        egui::Area::new(Id::unique("nextfo-bottom-nav"))
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0., -14.))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .stroke(border())
                    .corner_radius(18)
                    .inner_margin(Margin::symmetric(10, 7))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 3],
                        blur: 14,
                        spread: 0,
                        color: Color32::from_black_alpha(28),
                    })
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.;
                            for (glyph, label, target) in items {
                                let on = view == target;
                                let col = if on {
                                    c(palette::TEAL)
                                } else {
                                    c(palette::STONE)
                                };
                                let (r, resp) =
                                    ui.allocate_exact_size(vec2(65., 44.), Sense::click());
                                let p = ui.painter();
                                draw_glyph(p, r.center() - vec2(0., 9.), 19., glyph, col);
                                p.text(
                                    r.center() + vec2(0., 13.),
                                    Align2::CENTER_CENTER,
                                    label.text(lang),
                                    FontId::proportional(12.),
                                    col,
                                );
                                resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        true,
                                        label.text(lang),
                                    )
                                });
                                if resp.clicked() && !on {
                                    go = Some(target);
                                }
                            }
                        });
                    });
            });
        if let Some(target) = go {
            self.dispatch_nav(target);
        }
    }

    fn dispatch_nav(&mut self, target: View) {
        match target {
            View::AccelPanel => {
                self.vm.show(View::AccelPanel);
                self.sub_input.clear();
                self.list_fronts();
            }
            View::Diagnostics => {
                self.vm.show(View::Diagnostics);
                self.refresh();
            }
            other => self.vm.show(other),
        }
    }

    /// One round floating action button; returns true when clicked.
    pub(super) fn fab(
        ctx: &egui::Context,
        id: &'static str,
        bottom: f32,
        glyph: Glyph,
        primary: bool,
        label: &str,
        enabled: bool,
    ) -> bool {
        let mut clicked = false;
        egui::Area::new(Id::unique(id))
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-18., -bottom))
            .show(ctx, |ui| {
                let fill = if primary {
                    c(palette::INK)
                } else {
                    Color32::WHITE
                };
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(48.), Sense::click());
                let p = ui.painter();
                p.circle_filled(
                    r.center() + vec2(0., 2.),
                    24.,
                    Color32::from_black_alpha(26),
                );
                p.circle_filled(r.center(), 24., fill);
                if !primary {
                    p.circle_stroke(r.center(), 24., border());
                }
                draw_glyph(
                    p,
                    r.center(),
                    21.,
                    glyph,
                    if primary {
                        Color32::WHITE
                    } else if enabled {
                        c(palette::INK)
                    } else {
                        c(palette::STONE)
                    },
                );
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
                clicked = enabled && resp.clicked();
                resp.on_hover_text(label);
            });
        clicked
    }

    /// Settings page: real actions only (language, log
    /// folder, emergency unlock, about). No decorative switches.
    pub(super) fn settings_panel(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let t = |k: Key| k.text(lang);
        ui.label(
            RichText::new(t(Key::NavSettings))
                .size(24.)
                .strong()
                .color(c(palette::INK)),
        );
        ui.add_space(12.);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(t(Key::LangLabel)).size(15.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (l, label) in [(Lang::En, "EN"), (Lang::Zh, "ZH")] {
                        let selected = l == self.vm.lang;
                        let b = egui::Button::new(RichText::new(label).size(12.).strong().color(
                            if selected {
                                c(palette::TEAL)
                            } else {
                                c(palette::MUTED)
                            },
                        ))
                        .fill(if selected {
                            Color32::from_rgb(214, 240, 228)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(7)
                        .min_size(vec2(40., 27.));
                        if ui.add(b).clicked() {
                            self.vm.lang = l;
                        }
                    }
                });
            });
        });
        ui.add_space(10.);
        let log = self.secondary_action(SecondaryAction::Send(Command::OpenLogDir));
        let unlock = self.secondary_action(SecondaryAction::OpenUnlock);
        let mut clicked: Option<Secondary> = None;
        for (glyph, s) in [(Glyph::Folder, log), (Glyph::Unlock, unlock)] {
            let label = s.label.text(lang);
            let color = if s.danger {
                c(palette::OCHRE_RED)
            } else {
                c(palette::INK)
            };
            let w = ui.available_width();
            let btn = egui::Button::new("")
                .fill(Color32::WHITE)
                .stroke(border())
                .corner_radius(14)
                .min_size(vec2(w, 52.));
            let resp = ui.add_enabled(s.enabled, btn);
            let r = resp.rect;
            draw_glyph(
                ui.painter(),
                r.left_center() + vec2(24., 0.),
                19.,
                glyph,
                if s.enabled { color } else { c(palette::STONE) },
            );
            ui.painter().text(
                r.left_center() + vec2(44., 0.),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(15.),
                if s.enabled { color } else { c(palette::STONE) },
            );
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, s.enabled, label));
            if resp.clicked() {
                clicked = Some(s);
            }
            ui.add_space(10.);
        }
        card(ui, |ui| {
            kv_row(ui, t(Key::AboutRow), t(Key::Brand));
            kv_row(ui, t(Key::GuardReady), t(Key::FooterProtected));
        });
        if let Some(s) = clicked {
            self.dispatch_secondary(s);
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

    fn sources(&mut self, ui: &mut egui::Ui) {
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
                m.landing_file
                    .as_deref()
                    .unwrap_or(t(if m.landing_protocol.is_some() {
                        Key::LandingStored
                    } else {
                        Key::MetaNoFile
                    })),
                file_extra.as_str(),
                self.secondary_action(SecondaryAction::ExitFilePanel),
                m.landing_file.is_some() || m.landing_protocol.is_some(),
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
        let mut clicked = None;
        let w = ui.available_width();
        let last = entries.len() - 1;
        ui.vertical(|ui| {
            // One joined list: rows touch and overlap by their 1px border,
            // so there is a single divider between them, and only the outer
            // corners are rounded.
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (i, (g, title, value, extra, s, good)) in entries.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(-1.);
                }
                let top: u8 = if i == 0 { 12 } else { 0 };
                let bottom: u8 = if i == last { 12 } else { 0 };
                let button = egui::Button::new("")
                    .fill(c(palette::CARD))
                    .stroke(border())
                    .corner_radius(CornerRadius {
                        nw: top,
                        ne: top,
                        sw: bottom,
                        se: bottom,
                    })
                    .min_size(vec2(w, 36.));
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
                    pos2(x, y),
                    Align2::LEFT_CENTER,
                    t(title),
                    FontId::proportional(12.),
                    c(palette::MUTED),
                );
                let area =
                    Rect::from_min_max(pos2(x + 103., r.top()), pos2(r.right() - 38., r.bottom()));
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
                let px = (area.right() - galley.size().x).max(area.left());
                p.with_clip_rect(clip).galley(
                    pos2(px, y - galley.size().y / 2.),
                    galley,
                    c(palette::INK),
                );
                if overflow {
                    p.text(
                        pos2(area.right(), y),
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
                        thin_stroke(1.4, c(palette::MUTED)),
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
        });
        if let Some(s) = clicked {
            self.dispatch_secondary(s);
        }
    }

    /// Home keeps only the emergency unlock: exit file, acceleration
    /// and diagnostics live in the bottom navigation, and the safety
    /// action must stay one tap from home.
    fn secondary_rows(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let s = self.secondary_action(SecondaryAction::OpenUnlock);
        let label = s.label;
        let color = if s.danger {
            c(palette::OCHRE_RED)
        } else {
            c(palette::INK)
        };
        let w = ui.available_width();
        let btn = egui::Button::new(RichText::new(label.text(lang)).size(13.).color(color))
            .min_size(vec2(w, 37.))
            .fill(Color32::TRANSPARENT)
            .stroke(control_border())
            .corner_radius(8);
        let response = ui.add_enabled(s.enabled, btn);
        draw_glyph(
            ui.painter(),
            response.rect.left_center() + vec2(18., 0.),
            16.,
            Glyph::Unlock,
            if s.enabled { color } else { c(palette::STONE) },
        );
        #[cfg(test)]
        ui_submit_integration_tests::record_hit(
            ui,
            ui_submit_integration_tests::Control::Open,
            &response,
        );
        if response.clicked() {
            self.dispatch_secondary(s);
        }
    }
    pub(super) fn dashboard(&mut self, ui: &mut egui::Ui) {
        let gap = 3.;
        ui.spacing_mut().item_spacing.y = gap;
        self.hero(ui);
        self.main_button(ui);
        ui.add_space(gap);
        egui::ScrollArea::vertical()
            .id_salt("dashboard-body")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.failure_line(ui);
                self.sources(ui);
                // Set the list apart from the action buttons below it; the
                // joined list above is ~10px shorter than three cards.
                ui.add_space(gap);
                self.secondary_rows(ui);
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

#[cfg(test)]
mod thin_stroke_tests {
    use super::*;

    #[test]
    fn thin_widths_snap_to_whole_physical_pixels() {
        for (ppp, want) in [(1.0, 1.0), (1.25, 0.8), (1.5, 4.0 / 3.0), (2.0, 1.0)] {
            PIXELS_PER_POINT.with(|p| p.set(ppp));
            assert_eq!(border().width, want, "ppp {ppp}");
            assert!((border().width * ppp).fract().abs() < 1e-6);
        }
        PIXELS_PER_POINT.with(|p| p.set(1.0));
    }
}
