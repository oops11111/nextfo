//! The eframe / egui window and the tray icon (Windows only). This module
//! only draws what [`crate::model::ViewModel`] says; all decisions live
//! there and are unit-tested.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Id, Layout, Margin,
    RichText, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2, ViewportCommand,
};
use tray_icon::menu::{IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::backend::{run_worker, Backend, Job, PipeBackend, Update, POLL_INTERVAL};
use crate::copy::{Key, Lang};
use crate::fonts;
use crate::icons;
use crate::model::{
    palette, ButtonStyle, Command, MainAction, Outcome, OverlayButton, Rgb, SecondaryAction, Shape,
    TrayEffect, TrayEntry, TrayId, ViewModel,
};

/// Logical window size (spec: about 380×520, fixed).
pub const WINDOW_SIZE: [f32; 2] = [380.0, 520.0];

/// Which backend the UI talks to.
pub enum BackendChoice {
    /// The real service pipe.
    Pipe,
    /// No service at all (every call fails as unreachable); for a local
    /// smoke check of the window without touching the service.
    None,
}

struct NoService;

impl Backend for NoService {
    fn call(
        &mut self,
        _request: nextfo_service::protocol::Request,
    ) -> Result<nextfo_service::protocol::Response, crate::model::Failure> {
        Err(crate::model::Failure::Unreachable)
    }
}

fn c(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

/// Runs the UI until the tray「退出」 (or the window, when no tray could be
/// created) closes it.
pub fn run(backend: BackendChoice) -> eframe::Result {
    let icon = egui::IconData {
        rgba: icons::render(Shape::SolidShield, 64),
        width: 64,
        height: 64,
    };
    let viewport = egui::ViewportBuilder::default()
        .with_title(format!("{} {}", Key::TitleMain.zh(), Key::TitleSmall.zh()))
        .with_inner_size(WINDOW_SIZE)
        .with_min_inner_size(WINDOW_SIZE)
        .with_max_inner_size(WINDOW_SIZE)
        .with_resizable(false)
        .with_maximize_button(false)
        .with_icon(Arc::new(icon));
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "nextfo-ui",
        options,
        Box::new(move |cc| Ok(Box::new(NextfoApp::new(cc, backend)))),
    )
}

fn install_fonts(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let dir = fonts::windows_font_dir();
    let read = |p: &std::path::Path| -> std::io::Result<Vec<u8>> {
        let meta = std::fs::metadata(p)?;
        if meta.len() > fonts::MAX_FONT_BYTES {
            return Err(std::io::Error::other("font too large"));
        }
        std::fs::read(p)
    };
    if let Some(font) = fonts::load_first(&dir, &read) {
        let data = FontData::from_blob(Arc::new(font.bytes), font.candidate.index);
        defs.font_data.insert("system-cjk".into(), Arc::new(data));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            defs.families
                .entry(family)
                .or_default()
                .insert(0, "system-cjk".into());
        }
    }
    // With no system font at all egui draws placeholder boxes; it does not
    // fail.
    ctx.set_fonts(defs);
}

struct Tray {
    icon: TrayIcon,
    entries: Vec<TrayEntry>,
    lang: Lang,
    shape: Shape,
}

fn tray_menu(entries: &[TrayEntry], lang: Lang) -> Menu {
    let menu = Menu::new();
    let mut items: Vec<Box<dyn IsMenuItem>> = Vec::new();
    for e in entries {
        match *e {
            TrayEntry::Item { id, label, enabled } => {
                items.push(Box::new(MenuItem::with_id(
                    id.as_str(),
                    label.text(lang),
                    enabled,
                    None,
                )));
            }
            TrayEntry::Subtitle(k) => {
                items.push(Box::new(MenuItem::new(
                    format!("    {}", k.text(lang)),
                    false,
                    None,
                )));
            }
            TrayEntry::Separator => items.push(Box::new(PredefinedMenuItem::separator())),
        }
    }
    let refs: Vec<&dyn IsMenuItem> = items.iter().map(|b| b.as_ref()).collect();
    let _ = menu.append_items(&refs);
    menu
}

fn tray_icon(shape: Shape) -> Option<Icon> {
    Icon::from_rgba(icons::tray_icon(shape), icons::TRAY_SIZE, icons::TRAY_SIZE).ok()
}

fn tooltip(vm: &ViewModel) -> String {
    format!(
        "{} {} · {}",
        Key::TitleMain.text(vm.lang),
        Key::TitleSmall.text(vm.lang),
        vm.state_word().text(vm.lang)
    )
}

/// Events forwarded from the tray callbacks.
enum TrayMsg {
    Menu(String),
    DoubleClick,
}

struct NextfoApp {
    vm: ViewModel,
    jobs: Sender<Job>,
    updates: Receiver<Update>,
    tray_rx: Receiver<TrayMsg>,
    tray: Option<Tray>,
    exiting: bool,
    textures: Vec<(Shape, TextureHandle)>,
}

impl NextfoApp {
    fn new(cc: &eframe::CreationContext<'_>, backend: BackendChoice) -> Self {
        let ctx = cc.egui_ctx.clone();
        install_fonts(&ctx);
        ctx.set_visuals(egui::Visuals::light());

        let (job_tx, job_rx) = mpsc::channel();
        let (up_tx, up_rx) = mpsc::channel();
        let wake_ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("nextfo-ui-worker".into())
            .spawn(move || {
                let mut pipe = PipeBackend;
                let mut none = NoService;
                let backend: &mut dyn Backend = match backend {
                    BackendChoice::Pipe => &mut pipe,
                    BackendChoice::None => &mut none,
                };
                run_worker(
                    backend,
                    &job_rx,
                    &up_tx,
                    &|| wake_ctx.request_repaint(),
                    POLL_INTERVAL,
                );
            });

        // Tray callbacks run on the UI thread's message loop; forward them
        // and wake `logic`, which also runs while the window is hidden.
        let (tray_tx, tray_rx) = mpsc::channel();
        let menu_tx = tray_tx.clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
            let _ = menu_tx.send(TrayMsg::Menu(e.id.0));
            menu_ctx.request_repaint();
        })));
        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if matches!(e, TrayIconEvent::DoubleClick { .. }) {
                let _ = tray_tx.send(TrayMsg::DoubleClick);
                click_ctx.request_repaint();
            }
        }));

        let vm = ViewModel::new();
        let entries = vm.tray_entries();
        let shape = vm.tray_shape();
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(tray_menu(&entries, vm.lang)))
            .with_tooltip(tooltip(&vm))
            .with_icon(tray_icon(shape).unwrap_or_else(|| {
                Icon::from_rgba(vec![0; 16 * 16 * 4], 16, 16).expect("blank icon")
            }))
            .build()
            .ok()
            .map(|icon| Tray {
                icon,
                entries,
                lang: vm.lang,
                shape,
            });

        Self {
            vm,
            jobs: job_tx,
            updates: up_rx,
            tray_rx,
            tray,
            exiting: false,
            textures: Vec::new(),
        }
    }

    fn send(&mut self, cmd: Command) {
        self.vm.start(cmd);
        let _ = self.jobs.send(Job::Run(cmd));
    }

    fn refresh(&self) {
        let _ = self.jobs.send(Job::Refresh);
    }

    fn show_window(ctx: &egui::Context) {
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }

    fn exit_ui(&mut self, ctx: &egui::Context) {
        // Closes only the UI process. The block is the service's business
        // and stays after shutdown, restart or a crash.
        self.exiting = true;
        let _ = self.jobs.send(Job::Stop);
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn sync_tray(&mut self) {
        let Some(tray) = &mut self.tray else { return };
        let entries = self.vm.tray_entries();
        if entries != tray.entries || tray.lang != self.vm.lang {
            tray.icon
                .set_menu(Some(Box::new(tray_menu(&entries, self.vm.lang))));
            tray.entries = entries;
            tray.lang = self.vm.lang;
        }
        let shape = self.vm.tray_shape();
        if shape != tray.shape {
            let _ = tray.icon.set_icon(tray_icon(shape));
            tray.shape = shape;
        }
        let _ = tray.icon.set_tooltip(Some(tooltip(&self.vm)));
    }

    fn texture(&mut self, ctx: &egui::Context, shape: Shape) -> TextureHandle {
        if let Some((_, t)) = self.textures.iter().find(|(s, _)| *s == shape) {
            return t.clone();
        }
        let size = 96u32;
        let img = egui::ColorImage::from_rgba_unmultiplied(
            [size as usize, size as usize],
            &icons::render(shape, size),
        );
        let t = ctx.load_texture(format!("shape-{shape:?}"), img, TextureOptions::LINEAR);
        self.textures.push((shape, t.clone()));
        t
    }

    fn handle_outcome(&mut self, outcome: Outcome) {
        if let Outcome::LogDir(path) = &outcome {
            let p = std::path::Path::new(path);
            if p.is_absolute() && p.is_dir() {
                let _ = std::process::Command::new("explorer.exe").arg(p).spawn();
            }
        }
        self.vm.apply_outcome(outcome);
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(Key::TitleMain.text(lang))
                    .size(20.0)
                    .strong()
                    .color(c(palette::INK)),
            );
            ui.label(
                RichText::new(Key::TitleSmall.text(lang))
                    .size(12.0)
                    .color(c(palette::MUTED)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(egui::Button::selectable(
                        lang == Lang::En,
                        Key::LangEn.text(lang),
                    ))
                    .clicked()
                {
                    self.vm.lang = Lang::En;
                }
                if ui
                    .add(egui::Button::selectable(
                        lang == Lang::Zh,
                        Key::LangZh.text(lang),
                    ))
                    .clicked()
                {
                    self.vm.lang = Lang::Zh;
                }
            });
        });
    }

    fn state_block(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let shape = self
            .vm
            .resident()
            .map(|r| r.shape())
            .unwrap_or(Shape::HollowCircle);
        let color = shape.color();
        let tex = self.texture(ui.ctx(), shape);
        ui.horizontal(|ui| {
            ui.add(egui::Image::new((tex.id(), Vec2::splat(44.0))));
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(self.vm.state_word().text(lang))
                        .size(22.0)
                        .strong()
                        .color(c(color)),
                );
                if let Some(line) = self.vm.state_line() {
                    ui.label(RichText::new(line.text(lang)).color(c(palette::MUTED)));
                }
            });
        });
        if let Some(banner) = self.vm.banner() {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(c(banner.fill()))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            banner.reason.text(lang),
                            banner.suffix.text(lang)
                        ))
                        .color(c(banner.text_color()))
                        .strong(),
                    );
                });
        }
        if let Some(check) = self.vm.check_line() {
            ui.add_space(4.0);
            ui.label(RichText::new(check.key().text(lang)).color(c(palette::INK)));
        }
    }

    fn source_rows(&self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        egui::Frame::new()
            .fill(c(palette::CARD))
            .stroke(Stroke::new(1.0, Color32::from_rgb(0xE2, 0xDA, 0xCB)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (row, source) in [
                    (Key::RowLanding, Key::RowLandingSource),
                    (Key::RowAccel, Key::RowAccelSource),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(row.text(lang)).strong());
                        ui.label(
                            RichText::new(source.text(lang))
                                .size(11.0)
                                .color(c(palette::MUTED)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(Key::RowEmpty.text(lang));
                        });
                    });
                }
            });
    }

    fn main_button(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let b = self.vm.main_button();
        let (fill, text, stroke) = match b.style {
            ButtonStyle::Solid(rgb) => (c(rgb), Color32::WHITE, Stroke::new(1.0, c(rgb))),
            ButtonStyle::Outline => (
                Color32::TRANSPARENT,
                c(palette::INK),
                Stroke::new(1.5, c(palette::INK)),
            ),
        };
        let width = ui.available_width();
        let button = egui::Button::new(RichText::new(b.label.text(lang)).size(16.0).color(text))
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(width, 44.0));
        if ui.add_enabled(self.vm.main_enabled(), button).clicked() {
            match b.action {
                MainAction::Send(cmd) => self.send(cmd),
                MainAction::Refresh => self.refresh(),
            }
        }
        if let Some(hint) = b.hint {
            ui.vertical_centered(|ui| {
                ui.label(
                    RichText::new(hint.text(lang))
                        .size(11.0)
                        .color(c(palette::MUTED)),
                );
            });
        }
    }

    fn failure_line(&self, ui: &mut egui::Ui) {
        if let Some(f) = self.vm.last_failure() {
            let lang = self.vm.lang;
            let text = match f.code() {
                Some(code) => format!("{} ({code})", f.key().text(lang)),
                None => f.key().text(lang).to_string(),
            };
            ui.label(RichText::new(text).size(12.0).color(c(palette::OCHRE_RED)));
        }
    }

    fn secondary_row(&mut self, ui: &mut egui::Ui) {
        let lang = self.vm.lang;
        let row = self.vm.secondary();
        let mut clicked = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for s in row {
                let color = if s.danger {
                    c(palette::OCHRE_RED)
                } else {
                    c(palette::INK)
                };
                let button =
                    egui::Button::new(RichText::new(s.label.text(lang)).size(12.0).color(color))
                        .frame(false);
                if ui.add_enabled(s.enabled, button).clicked() {
                    clicked = Some(s.action);
                }
            }
        });
        match clicked {
            Some(SecondaryAction::Send(cmd)) => self.send(cmd),
            Some(SecondaryAction::OpenUnlock) => self.vm.open_unlock(),
            // Panels arrive in PR-b / PR-c; the entries stay disabled.
            Some(SecondaryAction::ExitFilePanel | SecondaryAction::AccelPanel) | None => {}
        }
    }

    fn unlock_overlay(&mut self, ctx: &egui::Context) {
        if self.vm.overlay().is_none() {
            return;
        }
        let lang = self.vm.lang;
        let tex = self.texture(ctx, Shape::WarningTriangle);
        let failure = self.vm.last_failure();
        let mut cancel = false;
        let mut confirm = false;
        let modal = egui::Modal::new(Id::unique("nextfo-unlock"))
            .backdrop_color(Color32::from_black_alpha(110))
            .show(ctx, |ui| {
                ui.set_width(300.0);
                let Some(overlay) = self.vm.overlay_mut() else {
                    return;
                };
                ui.horizontal(|ui| {
                    ui.add(egui::Image::new((tex.id(), Vec2::splat(22.0))));
                    ui.label(
                        RichText::new(Key::UnlockTitle.text(lang))
                            .size(18.0)
                            .strong(),
                    );
                });
                ui.label(Key::UnlockBody.text(lang));
                ui.add_space(6.0);
                ui.checkbox(overlay.acknowledged_mut(), Key::UnlockAck.text(lang));
                ui.add_space(6.0);
                let enabled = overlay.confirm_enabled();
                ui.horizontal(|ui| {
                    let cancel_btn = egui::Button::new(
                        RichText::new(Key::UnlockCancel.text(lang)).color(Color32::WHITE),
                    )
                    .fill(c(palette::INK))
                    .min_size(Vec2::new(140.0, 34.0));
                    let cancel_resp = ui.add(cancel_btn);
                    if overlay.take_initial_focus()
                        && overlay.default_focus() == OverlayButton::Cancel
                    {
                        cancel_resp.request_focus();
                    }
                    if cancel_resp.has_focus() {
                        ui.painter().rect_stroke(
                            cancel_resp.rect.expand(2.0),
                            CornerRadius::same(5),
                            Stroke::new(2.0, c(palette::FOCUS_BLUE)),
                            StrokeKind::Outside,
                        );
                    }
                    if cancel_resp.clicked() {
                        cancel = true;
                    }
                    let confirm_btn = egui::Button::new(
                        RichText::new(Key::UnlockConfirm.text(lang)).color(if enabled {
                            Color32::WHITE
                        } else {
                            c(palette::MUTED)
                        }),
                    )
                    .fill(if enabled {
                        c(palette::OCHRE_RED)
                    } else {
                        Color32::from_rgb(0xE6, 0xE2, 0xDA)
                    })
                    .min_size(Vec2::new(120.0, 34.0));
                    if ui.add_enabled(enabled, confirm_btn).clicked() {
                        confirm = true;
                    }
                });
                if let Some(hint) = overlay.hint() {
                    ui.label(
                        RichText::new(hint.text(lang))
                            .size(11.0)
                            .color(c(palette::MUTED)),
                    );
                }
                if let Some(f) = failure {
                    ui.label(
                        RichText::new(f.key().text(lang))
                            .size(12.0)
                            .color(c(palette::OCHRE_RED)),
                    );
                }
            });
        if cancel || modal.should_close() {
            self.vm.cancel_unlock();
        } else if confirm {
            if let Some(cmd) = self.vm.confirm_unlock() {
                self.send(cmd);
            }
        }
    }
}

impl eframe::App for NextfoApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        while let Ok(update) = self.updates.try_recv() {
            match update {
                Update::Status(s) => {
                    self.vm.apply_status(s);
                }
                Update::Outcome(o) => self.handle_outcome(o),
            }
        }
        while let Ok(msg) = self.tray_rx.try_recv() {
            let effect = match msg {
                TrayMsg::DoubleClick => TrayEffect::ShowWindow,
                TrayMsg::Menu(id) => match TrayId::parse(&id) {
                    Some(id) => self.vm.on_tray(id),
                    None => TrayEffect::None,
                },
            };
            match effect {
                TrayEffect::None => {}
                TrayEffect::Send(cmd) => self.send(cmd),
                TrayEffect::Refresh => self.refresh(),
                TrayEffect::ShowWindow | TrayEffect::ShowUnlock => Self::show_window(ctx),
                TrayEffect::ExitUi => self.exit_ui(ctx),
            }
        }
        // Closing the window only hides it to the tray (when there is one).
        if ctx.input(|i| i.viewport().close_requested()) && !self.exiting && self.tray.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        self.sync_tray();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Frame::new()
            .fill(c(palette::PAPER))
            .inner_margin(Margin::same(16))
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                self.header(ui);
                ui.add_space(12.0);
                self.state_block(ui);
                ui.add_space(12.0);
                self.source_rows(ui);
                ui.add_space(16.0);
                self.main_button(ui);
                self.failure_line(ui);
                ui.add_space(8.0);
                self.secondary_row(ui);
                if let Some(footer) = self.vm.footer() {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(footer.text(self.vm.lang))
                            .size(11.0)
                            .color(c(palette::MUTED)),
                    );
                }
            });
        self.unlock_overlay(&ctx);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.vm.overlay().is_some() {
            self.vm.cancel_unlock();
        }
    }
}
