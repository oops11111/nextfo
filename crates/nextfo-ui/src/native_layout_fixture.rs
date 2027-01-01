//! Manual Windows layout fixture. No production constructor, worker, logic,
//! metadata, tray callbacks or real backend is installed. Only system fonts and
//! the native graphics/window runtime are read by this test.
use super::*;
use nextfo_service::protocol::{BlockReason, FrontEntry, LandingSummary, UiState};

impl NextfoApp {
    pub(super) fn suppress_fixture_effect(&self, effect: &'static str) -> bool {
        let Some(effects) = &self.fixture_effects else {
            return false;
        };
        *effects.borrow_mut().entry(effect).or_default() += 1;
        true
    }
}

#[derive(Clone, Copy, Debug)]
enum Scene {
    AccelEmpty,
    AccelFirst150,
    AccelResident150,
    ExitFirstLong,
    ReadyLong,
    ExitResidentLong,
    FirstError,
    BlockStartup,
    BlockUnreadable,
    BlockSubscription,
    Unlock,
    Cleanup,
    Diagnostics,
    FirstGuard,
    FirstPromise,
    FirstChooseExit,
}
const SCENES: [Scene; 16] = [
    Scene::AccelEmpty,
    Scene::AccelFirst150,
    Scene::AccelResident150,
    Scene::ExitFirstLong,
    Scene::ReadyLong,
    Scene::ExitResidentLong,
    Scene::FirstError,
    Scene::BlockStartup,
    Scene::BlockUnreadable,
    Scene::BlockSubscription,
    Scene::Unlock,
    Scene::Cleanup,
    Scene::Diagnostics,
    Scene::FirstGuard,
    Scene::FirstPromise,
    Scene::FirstChooseExit,
];

fn fronts() -> FrontsView {
    FrontsView {
        fronts: (0..150)
            .map(|i| FrontEntry {
                id: format!("fixture-{i}"),
                name: format!("{i:03}{}", "合成节点".repeat(12))
                    .chars()
                    .take(48)
                    .collect(),
                protocol: "vless".into(),
            })
            .collect(),
        skipped: 0,
        unlisted: 0,
    }
}

fn long_file_name() -> String {
    // UI metadata accepts at most 120 characters; no file is read or created.
    format!(
        "{}.yaml",
        "synthetic-long-name-"
            .repeat(7)
            .chars()
            .take(115)
            .collect::<String>()
    )
}

fn first_exit() -> FirstRun {
    let mut fr = FirstRun::new();
    fr.on_service(Some(&crate::first_run::blocking_status()));
    fr.understood();
    assert!(fr.pick_exit_file().is_some());
    let path = std::env::temp_dir().join(long_file_name());
    assert!(fr.file_picked(Some(path)).is_some());
    fr.import_finished(Ok(LandingSummary {
        check_url_present: None,
        check_url_plaintext_http: false,
        protocol: "vless-reality".into(),
        connect_ready: true,
    }));
    fr
}

fn fixture(scene: Scene, lang: Lang) -> (NextfoApp, Receiver<Ticketed<Job>>) {
    let (jobs, job_rx) = mpsc::channel();
    let (_, updates) = mpsc::channel();
    let (_, tray_rx) = mpsc::channel();
    let (side_tx, side_rx) = mpsc::channel();
    let mut vm = ViewModel::new();
    vm.lang = lang;
    vm.apply_status(Some(crate::model::tests::status(UiState::Unprotected, 1)));
    let mut app = NextfoApp {
        landing: Default::default(),
        exits: Default::default(),
        login: Default::default(),
        filter: Default::default(),
        watch: Default::default(),
        backend_started: true,
        live: None,
        accepted: None,
        vm,
        jobs,
        updates,
        tray_rx,
        tray: None,
        exiting: false,
        first_run: None,
        marker: None,
        side_tx,
        side_rx,
        sub_input: String::new(),
        meta_path: None,
        saved_meta: Meta::default(),
        fixture_effects: Some(Default::default()),
        pending_since: None,
    };
    app.exits.routes.details = matches!(scene, Scene::AccelResident150 | Scene::ExitResidentLong);
    match scene {
        Scene::FirstGuard | Scene::FirstPromise | Scene::FirstChooseExit => {
            let mut fr = FirstRun::new();
            if !matches!(scene, Scene::FirstGuard) {
                fr.on_service(Some(&crate::first_run::blocking_status()));
            }
            if matches!(scene, Scene::FirstChooseExit) {
                fr.understood();
            }
            app.first_run = Some(fr);
        }
        Scene::AccelEmpty | Scene::AccelFirst150 => {
            let mut fr = first_exit();
            fr.exit_continue();
            if matches!(scene, Scene::AccelFirst150) {
                assert!(fr.subscribe("https://synthetic.invalid/sub").is_some());
                fr.subscribe_finished(Ok((150, 0)));
                fr.fronts_finished(Ok(fronts()));
            }
            app.first_run = Some(fr);
        }
        Scene::AccelResident150 => {
            app.vm.meta.sub_updated_at = Some(0);
            app.vm.apply_fronts(Ok(fronts()));
            app.vm.show(View::AccelPanel);
        }
        Scene::ExitFirstLong => app.first_run = Some(first_exit()),
        Scene::ReadyLong => {
            let mut fr = first_exit();
            fr.exit_continue();
            fr.skip_accel();
            app.first_run = Some(fr);
        }
        Scene::ExitResidentLong => {
            app.vm.meta.landing_file = Some(long_file_name());
            app.vm.meta.landing_protocol = Some("vless-reality".into());
            app.vm.show(View::ExitPanel);
        }
        Scene::FirstError => {
            let mut fr = first_exit();
            fr.exit_continue();
            fr.subscribe("https://synthetic.invalid/sub");
            fr.subscribe_finished(Err(crate::model::Failure::Unconfirmed));
            app.first_run = Some(fr);
        }
        Scene::BlockStartup | Scene::BlockUnreadable | Scene::BlockSubscription | Scene::Unlock => {
            app.vm.apply_status(Some(crate::model::tests::status(
                UiState::Blocked {
                    reason: if matches!(scene, Scene::BlockStartup) {
                        BlockReason::FoundAtStartup
                    } else if matches!(scene, Scene::BlockUnreadable) {
                        BlockReason::GuardUnreadable
                    } else {
                        BlockReason::KeptAfterDisconnect
                    },
                },
                2,
            )));
            if matches!(scene, Scene::BlockSubscription) {
                app.vm.meta.sub_failed = true;
            }
            if matches!(scene, Scene::Unlock) {
                app.vm.open_unlock();
            }
        }
        Scene::Cleanup | Scene::Diagnostics => {
            app.vm.apply_diagnostic(
                app.vm.ticket(),
                crate::model::tests::pending_diagnostic(true),
            );
            if matches!(scene, Scene::Cleanup) {
                app.vm.open_cleanup_confirmation();
            } else {
                app.vm.show(View::Diagnostics);
            }
        }
    }
    (app, job_rx)
}

struct NativeFixture {
    app: NextfoApp,
    index: usize,
    last_metric: Option<(usize, u32, u32, u32, Option<u32>)>,
}
impl eframe::App for NativeFixture {
    // Deliberately do not forward NextfoApp::logic: no worker/tray events.
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let forward = ctx.input(|i| i.key_pressed(egui::Key::F7));
        let backward = ctx.input(|i| i.key_pressed(egui::Key::F6));
        if forward || backward {
            let count = SCENES.len() * 2;
            self.index = if forward {
                (self.index + 1) % count
            } else {
                (self.index + count - 1) % count
            };
            self.app = fixture(
                SCENES[self.index / 2],
                if self.index.is_multiple_of(2) {
                    Lang::Zh
                } else {
                    Lang::En
                },
            )
            .0;
        }
        ctx.send_viewport_cmd(ViewportCommand::Title(format!(
            "Fixture {}/{} {:?} {:?} F6/F7",
            self.index + 1,
            SCENES.len() * 2,
            SCENES[self.index / 2],
            self.app.vm.lang
        )));
        if let Some(rect) = ctx.input(|i| i.viewport().inner_rect) {
            let metric = (
                self.index,
                rect.width().round() as u32,
                rect.height().round() as u32,
                (ctx.pixels_per_point() * 1000.0).round() as u32,
                ctx.native_pixels_per_point()
                    .map(|scale| (scale * 1000.0).round() as u32),
            );
            if self.last_metric != Some(metric) {
                println!(
                    "{}",
                    serde_json::json!({
                        "event": "native_layout_metric", "scenario_index": metric.0,
                        "scenario": format!("{:?}", SCENES[self.index / 2]),
                        "lang": if self.index.is_multiple_of(2) { "zh" } else { "en" },
                        "logical_width_rounded": metric.1, "logical_height_rounded": metric.2,
                        "effective_scale_milli": metric.3, "native_scale_milli": metric.4,
                    })
                );
                self.last_metric = Some(metric);
            }
        }
        eframe::App::ui(&mut self.app, ui, frame);
    }
}

#[test]
#[ignore = "manual native window; root review and onsite approval required"]
fn native_layout_fixture() {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    let options = eframe::NativeOptions {
        viewport: window_viewport(),
        run_and_return: true,
        persist_window: false,
        event_loop_builder: Some(Box::new(|builder| {
            builder.with_any_thread(true);
        })),
        ..Default::default()
    };
    eframe::run_native(
        "nextfo-layout-fixture",
        options,
        Box::new(|cc| {
            install_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            Ok(Box::new(NativeFixture {
                app: fixture(SCENES[0], Lang::Zh).0,
                index: 0,
                last_metric: None,
            }))
        }),
    )
    .expect("native fixture window failed");
}

#[test]
fn fixture_effect_entries_fail_closed_without_constructor_or_worker() {
    let ctx = egui::Context::default();
    let (mut app, jobs) = fixture(Scene::ReadyLong, Lang::En);
    for action in [
        Action::Install,
        Action::PickExitFile,
        Action::Import(PathBuf::from("synthetic.yaml")),
        Action::Subscribe("synthetic".into()),
        Action::ListFronts,
        Action::Connect(None),
    ] {
        app.perform(&ctx, action);
    }
    app.pick_file(&ctx);
    app.persist_meta();
    app.handle_outcome(Outcome::LogDir("synthetic".into()));
    app.queue(Job::Stop).unwrap();
    assert!(jobs.try_recv().is_err());
    assert!(app.marker.is_none() && app.meta_path.is_none() && app.tray.is_none());
    let effects = app.fixture_effects.as_ref().unwrap().borrow();
    assert_eq!(effects["first_run_action"], 6);
    for effect in ["file_dialog", "metadata", "explorer", "job"] {
        assert_eq!(effects[effect], 1);
    }
}

#[test]
fn all_synthetic_scenes_use_production_draw_without_actions() {
    for scene in SCENES {
        for lang in [Lang::Zh, Lang::En] {
            let (mut app, jobs) = fixture(scene, lang);
            let ctx = egui::Context::default();
            install_fonts(&ctx);
            // The same production methods are used, with no App::logic/Frame required.
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        Vec2::from(WINDOW_SIZE),
                    )),
                    ..Default::default()
                },
                |ui| app.draw_ui(ui),
            );
            output.textures_delta.clear();
            assert!(jobs.try_recv().is_err());
        }
    }
    let list = fronts();
    assert_eq!(long_file_name().chars().count(), 120);
    assert_eq!(list.fronts.len(), 150);
    assert!(list
        .fronts
        .iter()
        .all(|entry| entry.name.chars().count() == 48));
}

include!("fixed_layout_tests.rs");
