// Full production-frame regression. Two fixed warm frames settle font/modal
// layout; the third frame is measured at the native fixture's observed 1.25.
fn painted_texts(
    scene: Scene,
    lang: Lang,
    filename: Option<&str>,
) -> Vec<(String, egui::Rect, egui::Rect)> {
    fn collect(
        shape: &egui::epaint::Shape,
        clip: egui::Rect,
        out: &mut Vec<(String, egui::Rect, egui::Rect)>,
    ) {
        match shape {
            egui::epaint::Shape::Text(text) => out.push((
                text.galley.job.text.clone(),
                text.visual_bounding_rect(),
                clip,
            )),
            egui::epaint::Shape::Vec(children) => {
                for child in children {
                    collect(child, clip, out);
                }
            }
            _ => {}
        }
    }
    let (mut app, jobs) = fixture(scene, lang);
    if let Some(filename) = filename {
        if matches!(scene, Scene::ExitResidentLong) {
            app.vm.meta.landing_file = Some(filename.into());
        } else {
            assert!(matches!(scene, Scene::ExitFirstLong | Scene::ReadyLong));
            let mut fr = FirstRun::new();
            fr.on_service(Some(&crate::first_run::blocking_status()));
            fr.understood();
            assert!(fr.pick_exit_file().is_some());
            assert!(fr
                .file_picked(Some(std::env::temp_dir().join(filename)))
                .is_some());
            fr.import_finished(Ok(LandingSummary { check_url_present: None,
                protocol: "vless-reality".into(),
                connect_ready: true,
            }));
            if matches!(scene, Scene::ReadyLong) {
                fr.exit_continue();
                fr.skip_accel();
            }
            app.first_run = Some(fr);
        }
    }
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::from(WINDOW_SIZE));
    let mut painted = Vec::new();
    for frame in 0..3 {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(frame as f64 / 60.0),
            ..Default::default()
        };
        let viewport = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
        viewport.native_pixels_per_point = Some(1.25);
        viewport.inner_rect = Some(screen);
        let mut output = ctx.run_ui(input, |ui| app.draw_ui(ui));
        if frame == 2 {
            for shape in &output.shapes {
                collect(&shape.shape, shape.clip_rect, &mut painted);
            }
        }
        output.textures_delta.clear();
    }
    assert!(jobs.try_recv().is_err());
    assert!(app.vm.meta.front_ref.is_none());
    if let Some(fr) = &app.first_run {
        assert!(fr.chosen().is_none());
    }
    assert!(!painted.is_empty(), "production frame must contain text");
    painted
}

fn required_labels(scene: Scene) -> Vec<Key> {
    match scene {
        Scene::AccelEmpty => vec![Key::FrUpdateSub, Key::FrSkipAccel],
        Scene::FirstError => vec![Key::FrUpdateSub, Key::FrSkipAccel, Key::ErrUnconfirmed],
        Scene::AccelFirst150 => vec![Key::FrUpdateSub, Key::FrContinue, Key::FrSkipAccel],
        Scene::AccelResident150 => vec![Key::PanelBack, Key::FrUpdateSub],
        Scene::ExitFirstLong => vec![
            Key::FrFileName,
            Key::FrProtocol,
            Key::FrChooseAgain,
            Key::FrContinue,
        ],
        Scene::ReadyLong => vec![Key::RowLanding, Key::RowAccel, Key::BtnEnableConnect],
        Scene::ExitResidentLong => vec![
            Key::PanelBack,
            Key::FrFileName,
            Key::FrProtocol,
            Key::FrChooseAgain,
        ],
        Scene::BlockStartup | Scene::BlockUnreadable | Scene::BlockSubscription => {
            let app = fixture(scene, Lang::Zh).0;
            vec![app.vm.main_button().label]
        }
        Scene::Unlock => vec![Key::UnlockCancel, Key::UnlockConfirm, Key::UnlockAck],
        Scene::Cleanup => vec![
            Key::DiagCleanupCancel,
            Key::DiagCleanup,
            Key::DiagCleanupConsent,
        ],
        Scene::Diagnostics => vec![Key::PanelBack, Key::DiagRefresh, Key::DiagCleanup],
    }
}

fn frame_failures(index: usize, scene: Scene, lang: Lang, filename: Option<&str>) -> Vec<String> {
    // Test relevant principal text, not decorative paint strokes or off-screen
    // scroll-list rows. Missing text fails, rather than vacuously filtering it out.
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::from(WINDOW_SIZE));
    let mut failures = Vec::new();
    let painted = painted_texts(scene, lang, filename);
    let keys = required_labels(scene);
    assert!(!keys.is_empty());
    let mut required: Vec<(&str, String)> = keys
        .iter()
        .map(|key| ("action_or_key", key.text(lang).to_string()))
        .collect();
    if matches!(
        scene,
        Scene::ExitFirstLong | Scene::ReadyLong | Scene::ExitResidentLong
    ) {
        required.push((
            "whole_filename",
            filename.map(str::to_string).unwrap_or_else(long_file_name),
        ));
    }
    for (kind, text) in required {
        let matches: Vec<_> = painted
            .iter()
            .filter(|(actual, _, _)| {
                if kind == "whole_filename" {
                    actual.contains(&text)
                } else {
                    actual == &text
                }
            })
            .collect();
        let visible = matches.iter().any(|(_, bounds, clip)| {
            screen.expand(1.5).contains_rect(*bounds) && clip.expand(1.5).contains_rect(*bounds)
        });
        if !visible {
            failures.push(format!(
                "scene={index} lang={lang:?} required={kind} matching_count={}",
                matches.len()
            ));
        }
    }
    failures
}

#[test]
fn fixed_window_required_actions_and_long_values_are_present_and_unclipped() {
    let mut failures = Vec::new();
    for (index, scene) in SCENES.into_iter().enumerate() {
        for lang in [Lang::Zh, Lang::En] {
            failures.extend(frame_failures(index, scene, lang, None));
        }
    }
    assert!(
        failures.is_empty(),
        "fixed_window_required_text_failure: {}",
        failures.join("; ")
    );
}

#[test]
fn fixed_window_unbroken_120_character_filename_keeps_value_keys_and_actions_visible() {
    let filename = format!("{}.yaml", "a".repeat(115));
    assert_eq!(filename.chars().count(), 120);
    let mut failures = Vec::new();
    for (index, scene) in SCENES.into_iter().enumerate() {
        if matches!(
            scene,
            Scene::ExitFirstLong | Scene::ReadyLong | Scene::ExitResidentLong
        ) {
            for lang in [Lang::Zh, Lang::En] {
                failures.extend(frame_failures(index, scene, lang, Some(&filename)));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "unbroken_filename_required_text_failure: {}",
        failures.join("; ")
    );
}
