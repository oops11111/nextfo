// Full production-frame regression. Two fixed warm frames settle font/modal
// layout; the third frame is measured at the native fixture's observed 1.25.
fn painted_texts(
    scene: Scene,
    lang: Lang,
    filename: Option<&str>,
) -> Vec<(String, egui::Rect, egui::Rect)> {
    render_at(
        scene,
        lang,
        filename,
        Vec2::from(WINDOW_SIZE),
        1.25,
        FrameView::Initial,
    )
}

enum FrameView {
    Unified,
    Initial,
    Dashboard(UiState),
    ListBottom,
    Selected(UiState),
}

fn render_at(
    scene: Scene,
    lang: Lang,
    filename: Option<&str>,
    size: Vec2,
    scale: f32,
    view: FrameView,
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
            fr.import_finished(Ok(LandingSummary {
                check_url_present: None,
                check_url_plaintext_http: false,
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
    let scroll = matches!(view, FrameView::ListBottom | FrameView::Selected(_));
    let chosen = if let FrameView::Selected(state) = view {
        let id = fronts().fronts.pop().unwrap().id;
        app.vm.apply_status(Some(crate::model::tests::status(state, 2)));
        if state == UiState::Protected {
            app.vm.apply_diagnostic(0, crate::model::tests::diagnostic(1, 1));
        }
        if let Some(fr) = &mut app.first_run {
            fr.choose_front(Some(id.clone()));
        } else {
            assert!(app.vm.select_front(Some(id.clone())));
        }
        Some(id)
    } else { None };
if matches!(view, FrameView::Unified) {
        app.exits.routes.details = false;
    }
    if let FrameView::Dashboard(state) = view {
        app.vm.show(View::Main);
        app.vm
            .apply_status(Some(crate::model::tests::status(state, 2)));
    }
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    setup_style(&ctx);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    let mut painted = Vec::new();
    let last_frame = if scroll { 24 } else { 2 };
    for frame in 0..=last_frame {
        let mut input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(frame as f64 / if scroll { 15.0 } else { 60.0 }),
            ..Default::default()
        };
        let viewport = input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
        viewport.native_pixels_per_point = Some(scale);
        viewport.inner_rect = Some(screen);
        if scroll && (2..18).contains(&frame) {
            // Scroll the outer panel, then the nested node list under the pointer.
            let y = if frame < 5 { 260. } else { 390. };
            input
                .events
                .push(egui::Event::PointerMoved(egui::pos2(238., y)));
            input.events.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Page,
                delta: Vec2::new(0., -2.),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            });
        }
        let mut output = ctx.run_ui(input, |ui| app.draw_ui(ui));
        if frame == last_frame {
            for shape in &output.shapes {
                collect(&shape.shape, shape.clip_rect, &mut painted);
            }
        }
        output.textures_delta.clear();
    }
    assert!(jobs.try_recv().is_err());
    if let Some(fr) = &app.first_run {
        assert_eq!(fr.chosen(),chosen.as_deref());
        assert!(app.vm.meta.front_ref.is_none());
    } else {
        assert_eq!(app.vm.meta.front_ref,chosen);
    }
    assert!(!painted.is_empty(), "production frame must contain text");
    painted
}

#[test]
fn native_window_is_locked_to_the_previous_minimum() {
    let viewport = window_viewport();
    let fixed = Some(Vec2::new(420., 640.));
    assert_eq!(viewport.inner_size, fixed);
    assert_eq!(viewport.min_inner_size, fixed);
    assert_eq!(viewport.max_inner_size, fixed);
    assert_eq!(viewport.resizable, Some(false));
    assert_eq!(viewport.maximize_button, Some(false));
    assert_ne!(viewport.maximized, Some(true));
    assert_ne!(viewport.minimize_button, Some(false));
}

#[test]
fn dashboard_keeps_compact_rows_and_primary_action_at_all_scales() {
    // Larger synthetic surfaces exercise the old breakpoints. The native
    // window only uses the first size, regardless of the monitor's DPI.
    for (width, height, dpi) in [
        (420., 640., 1.0),
        (420., 640., 1.25),
        (420., 640., 1.5),
        (420., 640., 2.0),
        (519., 580., 1.5),
        (520., 670., 1.25),
        (719., 670., 1.5),
        (720., 640., 2.),
        (840., 670., 1.25),
    ] {
        for lang in [Lang::Zh, Lang::En] {
            let size = Vec2::new(width, height);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for (state, title, action) in [
                (UiState::Protected, Key::StateProtected, Key::BtnDisconnect),
                (
                    UiState::Unprotected,
                    Key::StateUnprotected,
                    Key::FrStepConnect,
                ),
                (
                    UiState::Connecting,
                    Key::StateConnecting,
                    Key::BtnDisconnect,
                ),
            ] {
                let painted = render_at(
                    Scene::ExitResidentLong,
                    lang,
                    None,
                    size,
                    dpi,
                    FrameView::Dashboard(state),
                );
                let find = |key: Key| {
                    painted
                        .iter()
                        .find(|(t, b, clip)| {
                            t == key.text(lang)
                                && screen.expand(1.5).contains_rect(*b)
                                && clip.expand(1.5).contains_rect(*b)
                        })
                        .unwrap_or_else(|| panic!("missing {key:?} at {size:?} {lang:?} {state:?}"))
                        .1
                };
                let primary = find(action);
                let emergency = find(Key::ActUnlock);
                let exit = find(Key::HomeLocation);
                let config = find(Key::HomeConfig);
                let accel = find(Key::FlowFront);
                assert!(exit.bottom()<config.top() && config.bottom()<accel.top());
                assert!(accel.bottom()<primary.top() && primary.right()<emergency.left());
                assert!(primary.center().x < width*0.35 && emergency.center().x > width*0.65);
                assert!((primary.center().y-emergency.center().y).abs()<3.);
                assert!(emergency.bottom()<find(Key::NavHome).top());
                assert!(find(Key::NavRoutes).right()<find(Key::NavSettings).left());
                for removed in [title, Key::LoginConnect, Key::CheckPassed] {
                    assert!(!painted.iter().any(|(text,_,_)| text==removed.text(lang)));
                }
            }
        }
    }
}

#[test]
fn fixed_panel_actions_and_confirmations_survive_dpi_and_list_overflow() {
    for lang in [Lang::En, Lang::Zh] {
        for scene in SCENES {
            let size = Vec2::from(WINDOW_SIZE);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let painted = render_at(scene, lang, None, size, 1.5, FrameView::Initial);
            for key in required_labels(scene) {
                assert!(
                    painted.iter().any(|(text, b, clip)| text == key.text(lang)
                        && screen.expand(2.).contains_rect(*b)
                        && clip.expand(2.).contains_rect(*b)),
                    "{scene:?} {key:?} {lang:?}"
                );
            }
        }
    }
}

#[test]
fn scrolling_reaches_the_last_node_without_moving_footer_actions_offscreen() {
    let size = Vec2::from(WINDOW_SIZE);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    let nodes = fronts();
    let last = &nodes.fronts.last().unwrap().name;
    for lang in [Lang::Zh, Lang::En] {
        for (scene, action) in [
            (Scene::AccelFirst150, Key::FrContinue),
            (Scene::AccelResident150, Key::FrUpdateSub),
        ] {
            let painted = render_at(scene, lang, None, size, 1.25, FrameView::ListBottom);
            for label in [last.as_str(), action.text(lang)] {
                assert!(
                    painted
                        .iter()
                        .any(|(text, rect, clip)| text.starts_with(label)
                            && screen.expand(2.).contains_rect(*rect)
                            && clip.expand(2.).contains_rect(*rect)),
                    "Missing last node or footer at {scene:?} {lang:?}. Matched bounds and clips {:?}, last painted row {:?}",
                    painted.iter().filter(|(text, _, _)| text.starts_with(label))
                        .map(|(_, rect, clip)| (rect, clip)).collect::<Vec<_>>(),
                    painted.iter().rev().find_map(|(text, rect, clip)| {
                        let row = text.get(..3)?.parse::<usize>().ok()?;
                        Some((row, rect, clip))
                    })
                );
            }
        }
    }
}

#[test]
fn selected_node_actions_fit_above_the_footer_when_scrolled() {
    let size = Vec2::from(WINDOW_SIZE);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    for lang in [Lang::Zh, Lang::En] {
        for (scene,state,keys) in [
            (Scene::AccelFirst150,UiState::Unprotected,vec![Key::FrontPort, Key::FrContinue]),
            (Scene::AccelResident150,UiState::Unprotected,vec![Key::FrontPort, Key::FrontConnect,Key::FrUpdateSub]),
            (Scene::AccelResident150,UiState::Protected,vec![Key::FrontCheck,Key::FrUpdateSub]),
        ] {
            let painted = render_at(scene,lang,None,size,1.25,FrameView::Selected(state));
            for key in keys {
                let label=key.text(lang);
                assert!(painted.iter().any(|(s,r,c)|s==label && screen.expand(2.).contains_rect(*r) && c.expand(2.).contains_rect(*r)),
                    "{scene:?} {lang:?} {key:?} {:?}",painted.iter().filter(|(s,_,_)|s==label).collect::<Vec<_>>());
            }
        }
    }
}

fn required_labels(scene: Scene) -> Vec<Key> {
    match scene {
        Scene::FirstGuard => vec![Key::FrInstall],
        Scene::FirstPromise => vec![Key::FrPromiseDo, Key::FrPromiseDont, Key::FrUnderstood],
        Scene::FirstChooseExit => vec![Key::FrChooseFile, Key::FrExitBody,Key::LandingReload],
        Scene::AccelEmpty => vec![Key::ImportSubscription, Key::FrUpdateSub, Key::FrSkipAccel],
        Scene::FirstError => vec![
            Key::ImportSubscription,
            Key::FrUpdateSub,
            Key::FrSkipAccel,
            Key::ErrUnconfirmed,
        ],
        Scene::AccelFirst150 => vec![
            Key::ImportSubscription,
            Key::FrUpdateSub,
            Key::FrContinue,
            Key::FrSkipAccel,
        ],
        Scene::AccelResident150 => vec![
            Key::PanelBack,
            Key::ImportSubscription,
            Key::FrUpdateSub,
            Key::FilterRefresh,
        ],
        Scene::ExitFirstLong => vec![
            Key::LandingReload,
            Key::FrFileName,
            Key::FrProtocol,
            Key::FrChooseAgain,
            Key::FrContinue,
        ],
        Scene::ReadyLong => vec![Key::RowLanding, Key::RowAccel, Key::BtnEnableConnect],
        Scene::ExitResidentLong => vec![Key::ExitPaste,Key::ExitsImportLink,Key::ExitsImportFile,
            Key::LandingReload,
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
        Scene::Diagnostics => vec![
            Key::PanelBack,
            Key::DiagCopy,
            Key::DiagRefresh,
            Key::DiagCleanup,
        ],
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

#[test]
fn route_table_and_apply_fit_at_supported_scales() {
    let size = Vec2::from(WINDOW_SIZE);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    for lang in [Lang::Zh, Lang::En] {
        for scale in [1., 1.25, 1.5] {
            let painted = render_at(
                Scene::AccelResident150,
                lang,
                None,
                size,
                scale,
                FrameView::Unified,
            );
            for key in [
                Key::RoutesFile,
                Key::RoutesUrl,
                Key::RoutesShare,
                Key::RoutesApply,
                Key::RoutesName,
                Key::RoutesTest,
            ] {
                let label = key.text(lang);
                assert!(
                    painted.iter().any(|(text, rect, clip)| text == label
                        && screen.expand(2.).contains_rect(*rect)
                        && clip.expand(2.).contains_rect(*rect)),
                    "missing {label} {scale} {:?}",
                    painted
                        .iter()
                        .filter(|(text, _, _)| text.starts_with(label))
                        .collect::<Vec<_>>()
                );
            }
        }
    }
}
