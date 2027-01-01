//! Dashboard drawing is state-derived. All actions retain ViewModel gates.
use super::*;
use crate::model::{HomeSignal, Secondary};
use egui::{pos2, vec2, Align2, FontId, Pos2, Rect, Sense};

const VIOLET: Color32 = Color32::from_rgb(40, 48, 56);
const EDGE: Color32 = Color32::from_rgb(225, 229, 234);
const HOVER: Color32 = Color32::from_rgb(242, 244, 247);
// Outline of interactive controls (outline buttons, checkboxes, text fields).
// EDGE is only 1.4:1 against CARD, too faint to find a control by; this grey
// is 3.6:1 on CARD and 4.0:1 on PAPER (WCAG 1.4.11 asks for 3:1).
const EDGE_CONTROL: Color32 = Color32::from_rgb(131, 140, 151);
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
    v.selection.bg_fill = Color32::from_rgb(226, 232, 239);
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
    Globe,
    Home,
    Power,
    Emergency,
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
        Glyph::Home => {
            p.add(egui::Shape::convex_polygon(
                vec![
                    xy(2., 10.),
                    xy(12., 2.),
                    xy(22., 10.),
                    xy(22., 21.),
                    xy(2., 21.),
                ],
                col,
                Stroke::NONE,
            ));
            p.rect_filled(rect(10., 15., 4., 7.), 1, Color32::WHITE);
        }
        Glyph::Power => {
            p.line(
                (0..=32)
                    .map(|i| {
                        let a = 0.75 + i as f32 * (std::f32::consts::TAU - 1.5) / 32.;
                        xy(12. + 9. * a.sin(), 13. - 9. * a.cos())
                    })
                    .collect(),
                s,
            );
            path(&[(12., 1.), (12., 12.)]);
        }
        Glyph::Emergency => {
            path(&[
                (2., 5.),
                (12., 1.),
                (22., 5.),
                (21., 13.),
                (18., 18.),
                (12., 23.),
                (6., 18.),
                (3., 13.),
                (2., 5.),
            ]);
            path(&[(6., 7.), (18., 18.)]);
        }
        Glyph::Globe => {
            p.circle_stroke(center, size * 0.45, s);
            p.add(egui::Shape::ellipse_stroke(
                center,
                vec2(size * 0.2, size * 0.45),
                s,
            ));
            path(&[(2., 9.), (22., 9.)]);
            path(&[(2., 15.), (22., 15.)]);
        }
        Glyph::Brand | Glyph::Shield => {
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
            if matches!(g, Glyph::Brand) {
                let points = vec![xy(8., 15.5), xy(8., 7.8), xy(16., 15.5), xy(16., 7.8)];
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
                self.language_tab(ui);
            });
        });
        ui.separator();
    }

    fn language_tab(&mut self, ui: &mut egui::Ui) {
        let (r, response) = ui.allocate_exact_size(vec2(76., 28.), Sense::click());
        let top = r.center_top() + vec2(6., 0.);
        let bottom = r.center_bottom() - vec2(6., 0.);
        if response.clicked() {
            self.vm.lang = if let Some(pos) = response.interact_pointer_pos() {
                let cut = egui::lerp(top.x..=bottom.x, (pos.y - r.top()) / r.height());
                if pos.x < cut {
                    Lang::Zh
                } else {
                    Lang::En
                }
            } else {
                self.vm.lang.toggled()
            };
        }
        let p = ui.painter();
        let ink = c(palette::INK);
        for (lang, text, points, dx) in [
            (
                Lang::Zh,
                "中",
                vec![r.left_top(), top, bottom, r.left_bottom()],
                -19.,
            ),
            (
                Lang::En,
                "英",
                vec![top, r.right_top(), r.right_bottom(), bottom],
                19.,
            ),
        ] {
            let on = self.vm.lang == lang;
            p.add(egui::Shape::convex_polygon(
                points,
                if on { ink } else { Color32::WHITE },
                thin_stroke(if response.has_focus() { 1.6 } else { 1. }, ink),
            ));
            p.text(
                r.center() + vec2(dx, -1.),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(14.),
                if on { Color32::WHITE } else { ink },
            );
        }
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, Key::LangLabel.text(self.vm.lang))
        });
    }

    fn lights(&self, ui: &mut egui::Ui) {
        let signal = self.vm.home_signal();
        #[cfg(windows)]
        let signal = if signal == HomeSignal::Verified {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
            if crate::backend::shared_display::permits_green(&self.vm) {
                signal
            } else {
                HomeSignal::Offline
            }
        } else {
            signal
        };
        let (active, next) = signal.frame(ui.input(|i| (i.time * 1000.) as u64));
        if let Some(ms) = next {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(ms));
        }
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 174.), Sense::hover());
        let p = ui.painter();
        let colors = [
            Color32::from_rgb(235, 44, 37),
            Color32::from_rgb(255, 186, 0),
            Color32::from_rgb(0, 193, 70),
        ];
        let dim = [
            Color32::from_rgb(255, 190, 190),
            Color32::from_rgb(255, 237, 155),
            Color32::from_rgb(188, 249, 198),
        ];
        for i in 0..3 {
            let center = pos2(r.left() + r.width() * (i as f32 + 0.5) / 3., r.center().y);
            if active == Some(i) {
                for j in (1..=12).rev() {
                    p.circle_filled(
                        center,
                        26. + j as f32 * 1.6,
                        colors[i].gamma_multiply(0.045),
                    );
                }
            }
            p.circle_filled(
                center,
                26.,
                if active == Some(i) { colors[i] } else { dim[i] },
            );
        }
        let label = match signal {
            HomeSignal::Initial => Key::StateUnprotected,
            HomeSignal::Offline if matches!(self.vm.link(), crate::model::Link::Starting) => {
                Key::SyncingStatus
            }
            HomeSignal::Offline if self.vm.resident().is_some() => Key::ReasonGuardUnreadable,
            HomeSignal::Offline => self.vm.state_word(),
            HomeSignal::Connecting => Key::StateConnecting,
            HomeSignal::Verifying => Key::HomeVerifying,
            HomeSignal::Restoring if self.vm.cleanup_may_be_pending() => Key::DiagPending,
            HomeSignal::Restoring => Key::HomeRestoring,
            HomeSignal::CheckFailed if self.vm.check_url_absent() => Key::CheckNoUrl,
            HomeSignal::CheckFailed => self
                .vm
                .check_line()
                .filter(|line| *line != crate::model::CheckLine::Passed)
                .map(|line| line.key())
                .unwrap_or(Key::CheckIncomplete),
            HomeSignal::Blocked => self.vm.banner().map_or(Key::StateBlocked, |b| b.reason),
            HomeSignal::Verified => Key::StateProtected,
        }
        .text(self.vm.lang);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
        resp.on_hover_text(label);
    }

    pub(super) fn bottom_nav(&mut self, ctx: &egui::Context) {
        let lang = self.vm.lang;
        let view = self.vm.view();
        let items: [(Glyph, Key, View); 3] = [
            (Glyph::Home, Key::NavHome, View::Main),
            (Glyph::Server, Key::NavRoutes, View::AccelPanel),
            (Glyph::Gear, Key::NavSettings, View::Settings),
        ];
        let mut go: Option<View> = None;
        egui::Area::new(Id::unique("nextfo-bottom-nav"))
            .fade_in(false)
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0., -14.))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(Color32::from_rgb(247, 248, 250))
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
                                let on = view == target
                                    || (view == View::ExitPanel && target == View::AccelPanel);
                                let col = if on {
                                    c(palette::TEAL)
                                } else {
                                    c(palette::STONE)
                                };
                                let (r, resp) = ui.allocate_exact_size(
                                    vec2((ctx.content_rect().width() - 36. - 22. - 8.) / 3., 44.),
                                    Sense::click(),
                                );
                                let p = ui.painter();
                                if on {
                                    p.rect_filled(r, 14, Color32::WHITE);
                                }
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
        self.exits.routes.details = false;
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
        self.smart_settings(ui);
        let log = self.secondary_action(SecondaryAction::Send(Command::OpenLogDir));
        let unlock = self.secondary_action(SecondaryAction::OpenUnlock);
        let mut clicked: Option<Secondary> = None;

        self.failure_line(ui);
        let diag = self.secondary_action(SecondaryAction::Diagnostics);
        for (glyph, s) in [
            (Glyph::Diag, diag),
            (Glyph::Folder, log),
            (Glyph::Unlock, unlock),
        ] {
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
            SecondaryAction::ExitFilePanel => self.dispatch_nav(View::AccelPanel),
            SecondaryAction::AccelPanel => {
                self.exits.routes.details = false;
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
        let status = exit
            .as_ref()
            .and_then(|e| e.country.as_ref())
            .map_or("—", |cc| cc.as_str());
        let front = if m.front_ref.is_some() {
            self.vm
                .chosen_front_name()
                .unwrap_or(t(Key::LabelUnavailable))
        } else {
            t(Key::MetaDirect)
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
                Glyph::Globe,
                Key::HomeLocation,
                status,
                t(Key::CardEstimate),
                self.secondary_action(SecondaryAction::Send(Command::Check)),
            ),
            (
                Glyph::File,
                Key::HomeConfig,
                m.landing_file
                    .as_deref()
                    .unwrap_or(t(if m.landing_protocol.is_some() {
                        Key::LandingStored
                    } else {
                        Key::MetaNoFile
                    })),
                file_extra.as_str(),
                self.secondary_action(SecondaryAction::ExitFilePanel),
            ),
            (
                Glyph::Speed,
                Key::FlowFront,
                front,
                sub_extra.as_str(),
                self.secondary_action(SecondaryAction::AccelPanel),
            ),
        ];
        let mut clicked = None;
        let w = ui.available_width();
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for (i, (g, title, value, extra, s)) in entries.into_iter().enumerate() {
                let button = egui::Button::new("")
                    .fill(Color32::WHITE)
                    .stroke(Stroke::NONE)
                    .min_size(vec2(w, 54.));
                let resp = ui.add_enabled(s.enabled, button);
                let r = resp.rect;
                let p = ui.painter();
                let accent = Color32::from_rgb(90, 96, 104);
                draw_glyph(p, r.left_center() + vec2(16., 0.), 22., g, accent);
                p.hline(
                    r.x_range(),
                    r.bottom() - 1.,
                    thin_stroke(1., Color32::from_rgb(221, 228, 235)),
                );
                let x = r.left() + 36.;
                let y = r.center().y;
                p.text(
                    pos2(x, y),
                    Align2::LEFT_CENTER,
                    t(title),
                    FontId::proportional(15.),
                    accent,
                );
                let area = Rect::from_min_max(
                    pos2(x + 90., r.top()),
                    pos2(r.right() - if i == 0 { 6. } else { 20. }, r.bottom()),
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
                let tip = pos2(r.right() - 7., y);
                if i != 0 {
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

    fn home_actions(&mut self, ui: &mut egui::Ui) {
        let main = self.vm.main_button();
        let emergency = self.secondary_action(SecondaryAction::OpenUnlock);
        let release = self.release_action();
        let interrupt = release == Some(Key::CancelAndRelease);
        let lang = self.vm.lang;
        let primary = if main.label == Key::BtnEnableConnect {
            Key::FrStepConnect
        } else {
            main.label
        };
        let danger = c(palette::OCHRE_RED);
        let fill = match main.style {
            ButtonStyle::Solid(palette::TEAL) => Color32::from_rgb(0, 137, 40),
            ButtonStyle::Solid(rgb) => c(rgb),
            ButtonStyle::Outline => c(palette::INK),
        };
        let w = if lang == Lang::Zh { 124. } else { 154. };
        let gap = (ui.available_width() - 2. * w).max(6.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            let action = |ui: &mut egui::Ui,
                          key: Key,
                          g: Glyph,
                          color: Color32,
                          solid: bool,
                          enabled: bool| {
                let label = key.text(lang);
                let button = egui::Button::new("")
                    .corner_radius(8)
                    .min_size(vec2(w, 45.))
                    .fill(if solid { color } else { Color32::WHITE })
                    .stroke(if solid {
                        Stroke::NONE
                    } else {
                        thin_stroke(1., color)
                    });
                let resp = ui.add_enabled(enabled, button);
                let fg = if solid { Color32::WHITE } else { color };
                let font = FontId::proportional(if lang == Lang::En || label.chars().count() > 5 {
                    12.
                } else {
                    15.
                });
                let p = ui.painter();
                let galley = p.layout_no_wrap(label.into(), font, fg);
                let left = resp.rect.center() - vec2((galley.size().x + 24.) / 2., 0.);
                draw_glyph(p, left + vec2(10., 0.), 20., g, fg);
                p.galley(left + vec2(24., -galley.size().y / 2.), galley, fg);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
                resp
            };
            let resp = action(
                ui,
                primary,
                Glyph::Power,
                fill,
                true,
                self.vm.main_enabled(),
            );
            #[cfg(test)]
            ui_reconnect_integration_tests::record_hit(ui, &resp);
            if resp.clicked() {
                self.run_main_action(main.action);
            }
            if let Some(key) = main.hint {
                resp.on_hover_text(key.text(lang))
                    .on_disabled_hover_text(key.text(lang));
            }
            let resp = action(
                ui,
                emergency.label,
                Glyph::Emergency,
                danger,
                false,
                emergency.enabled || interrupt,
            );
            #[cfg(test)]
            ui_submit_integration_tests::record_hit(
                ui,
                ui_submit_integration_tests::Control::Open,
                &resp,
            );
            if resp.clicked() {
                if interrupt {
                    self.release_now();
                } else {
                    self.dispatch_secondary(emergency);
                }
            }
            if let Some(key) = release {
                if !interrupt {
                    resp.context_menu(|ui| {
                        if ui.button(key.text(lang)).clicked() {
                            ui.close();
                            self.release_now();
                        }
                    });
                }
                resp.on_hover_text(key.text(lang));
            }
        });
    }

    pub(super) fn dashboard(&mut self, ui: &mut egui::Ui) {
        ui.spacing_mut().item_spacing.y = 0.;
        self.lights(ui);
        egui::Frame::new()
            .fill(Color32::WHITE)
            .stroke(thin_stroke(1., Color32::from_rgb(210, 222, 234)))
            .corner_radius(12)
            .inner_margin(Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.sources(ui);
                ui.add_space(14.);
                self.home_actions(ui);
                ui.add_space(8.);
            });
    }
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

#[cfg(test)]
#[test]
fn language_fold_switches_both_ways_without_dispatch() {
    let (tx, rx) = mpsc::channel();
    let (_, updates) = mpsc::channel();
    let mut app = super::ui_submit_integration_tests::own_app(tx, updates);
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let mut draw = |events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| app.language_tab(ui),
        );
        output.textures_delta.clear();
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == "英" => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap();
        (app.vm.lang, pos)
    };
    let (lang, pos) = draw(vec![]);
    assert_eq!(lang, Lang::Zh);
    for expected in [Lang::En, Lang::En, Lang::Zh] {
        let pos = if expected == Lang::Zh {
            pos - vec2(38., 0.)
        } else {
            pos
        };
        for pressed in [true, false] {
            let (lang, _) = draw(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ]);
            if !pressed {
                assert_eq!(lang, expected);
            }
        }
    }
    assert!(rx.try_recv().is_err());
}
