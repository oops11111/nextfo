//! Fixed input aid for one ignored, separately authorized native libtest.
//! This module is absent unless BOTH cfg(test) and the explicit feature apply.
use super::*;

const ACK: &str = "FIXED_PUBLIC_SUBSCRIPTION_INPUT_ONLY";
const SUCCESS: &str = "https://raw.githubusercontent.com/oops11111/nextfo/60b1bb190323ea6d1043855bba9e8c96af1c128a/fixtures/sub/clash-anytls-fronts.yaml";
const BROKEN: &str = "https://raw.githubusercontent.com/oops11111/nextfo/60b1bb190323ea6d1043855bba9e8c96af1c128a/fixtures/sub/broken.yaml";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Corpus {
    Success,
    Broken,
    Stored,
}
impl Corpus {
    fn input(self) -> &'static str {
        match self {
            Self::Success => SUCCESS,
            Self::Broken => BROKEN,
            Self::Stored => "",
        }
    }
}
#[derive(Clone)]
struct State {
    corpus: Corpus,
    filled: bool,
    waiting: bool,
    stopped: bool,
    finished: bool,
    rect: Option<egui::Rect>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            corpus: Corpus::Success,
            filled: false,
            waiting: false,
            stopped: false,
            finished: false,
            rect: None,
        }
    }
}
impl State {
    fn fill(&mut self, idle: bool, input: &mut String) {
        if idle && !self.filled && !self.waiting && !self.stopped {
            // Never overwrite an operator's existing input.
            if !input.is_empty() {
                self.stopped = true;
                return;
            }
            *input = self.corpus.input().to_owned();
            self.filled = true;
        }
    }
    fn submit(&mut self, input: &str) {
        if self.stopped || !self.filled || self.waiting || input != self.corpus.input() {
            self.stopped = true;
            return;
        }
        self.waiting = true;
    }
    fn complete(&mut self, success: bool) {
        if self.stopped || !self.waiting {
            self.stopped = true;
            self.finished = false;
            return;
        }
        self.waiting = false;
        self.filled = false;
        match (self.corpus, success) {
            (Corpus::Success, true) => self.corpus = Corpus::Broken,
            (Corpus::Broken, false) => self.corpus = Corpus::Stored,
            (Corpus::Stored, true) => {
                self.finished = true;
                self.stopped = true;
            }
            _ => self.stopped = true,
        }
    }
}
fn key() -> Id {
    Id::unique("fixed-subscription-input-harness")
}
fn edit(ctx: &egui::Context, f: impl FnOnce(&mut State)) {
    ctx.data_mut(|d| {
        if let Some(mut state) = d.get_temp::<State>(key()) {
            f(&mut state);
            d.insert_temp(key(), state);
        }
    });
}
pub(super) fn prefill(ctx: &egui::Context, idle: bool, input: &mut String) {
    edit(ctx, |s| s.fill(idle, input));
}
pub(super) fn submitted(ctx: &egui::Context, input: &str) {
    edit(ctx, |s| s.submit(input));
}
pub(super) fn completed(ctx: &egui::Context, success: bool) {
    edit(ctx, |s| s.complete(success));
}
pub(super) fn update_rect(ctx: &egui::Context, rect: egui::Rect) {
    edit(ctx, |s| s.rect = Some(rect));
}

pub(super) fn on_window_close(ctx: &egui::Context, app: &mut NextfoApp) {
    let finished = ctx.data_mut(|d| d.get_temp::<State>(key()).is_some_and(|s| s.finished));
    if finished
        && !app.exiting
        && app.first_run.is_none()
        && app.vm.pending().is_none()
        && app.vm.panel_busy().is_none()
        && ctx.input(|i| i.viewport().close_requested())
    {
        // Explicit native window Close only, never an automatic action. Use
        // exactly the tray path; Stop enqueue is not a worker-join assertion.
        app.exit_ui(ctx);
    }
}

fn with_ack<T>(ack: Option<&str>, work: impl FnOnce() -> T) -> Result<T, ()> {
    if ack != Some(ACK) {
        return Err(());
    }
    Ok(work())
}

#[test]
#[ignore = "real production constructor, profile/tray/pipe; separately reviewed recovery and authorization required"]
fn subscription_fixed_input_native() {
    // The ONLY environment input is this fixed ACK. No URL, path, selector or
    // command comes from environment. Refuse before any window/worker/file I/O.
    let ack = std::env::var("NEXTFO_SUBSCRIPTION_INPUT_ACK").ok();
    let result = with_ack(ack.as_deref(), || {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        let options = eframe::NativeOptions {
            viewport: window_viewport(),
            run_and_return: true,
            event_loop_builder: Some(Box::new(|builder| {
                builder.with_any_thread(true);
            })),
            ..Default::default()
        };
        eframe::run_native(
            "fixed-subscription-input",
            options,
            Box::new(|cc| {
                // The real constructor retains its profile, tray, worker and
                // first-run gates. Nothing opens the subscription panel for it.
                let app = NextfoApp::new(cc, BackendChoice::Pipe, false);
                cc.egui_ctx
                    .data_mut(|d| d.insert_temp(key(), State::default()));
                Ok(Box::new(app))
            }),
        )
    });
    match result {
        Err(()) => panic!("fixed input stage=ack_required"),
        Ok(Err(error)) => panic!("fixed input stage={}", crate::fixture_window_error(&error)),
        Ok(Ok(())) => {}
    }
    // Window return is NOT subscription, worker-join or safety acceptance.
}

#[test]
fn ack_rejects_before_work() {
    for ack in [
        None,
        Some(""),
        Some("wrong"),
        Some("FIXED_PUBLIC_SUBSCRIPTION_INPUT_ONLY "),
    ] {
        assert!(with_ack(ack, || panic!("work before ACK")).is_err());
    }
    assert_eq!(with_ack(Some(ACK), || 7), Ok(7));
}

#[test]
fn fixed_sequence_is_once_only_and_requires_matching_submission_and_result() {
    let mut state = State::default();
    let mut input = String::new();
    state.fill(false, &mut input);
    assert!(input.is_empty());
    for (corpus, success) in [
        (Corpus::Success, true),
        (Corpus::Broken, false),
        (Corpus::Stored, true),
    ] {
        assert_eq!(state.corpus, corpus);
        state.fill(true, &mut input);
        assert_eq!(input, corpus.input());
        input.clear();
        state.fill(true, &mut input);
        assert!(input.is_empty(), "no refill/replay after taking input");
        assert!(!state.waiting, "prefill is not a request");
        state.submit(corpus.input());
        assert!(state.waiting);
        state.complete(success);
    }
    assert!(state.stopped);
    assert!(state.finished);
    state.fill(true, &mut input);
    assert!(input.is_empty());
    let mut state = State::default();
    state.complete(true);
    assert!(state.stopped, "unsolicited result cannot advance");
    let mut state = State::default();
    state.fill(true, &mut String::new());
    state.submit("operator-edited-input");
    assert!(state.stopped && !state.waiting);
    let mut failed = State::default();
    for success in [true, false, false] {
        let mut input = String::new();
        failed.fill(true, &mut input);
        failed.submit(&input);
        failed.complete(success);
    }
    assert!(
        failed.stopped && !failed.finished,
        "failed final refresh cannot enable exit"
    );
}

#[test]
fn completed_harness_requires_real_close_and_uses_tray_exit_once() {
    let (jobs, requests) = mpsc::channel();
    let (_, updates) = mpsc::channel();
    let mut app = ui_submit_integration_tests::own_app(jobs, updates);
    let ctx = egui::Context::default();
    ctx.data_mut(|d| d.insert_temp(key(), State::default()));
    let frame = |app: &mut NextfoApp, close| {
        let mut input = egui::RawInput::default();
        if close {
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        let mut output = ctx.run_ui(input, |_| on_window_close(&ctx, app));
        output.textures_delta.clear();
    };
    frame(&mut app, true);
    assert!(!app.exiting && requests.try_recv().is_err());
    for (corpus, success) in [
        (Corpus::Success, true),
        (Corpus::Broken, false),
        (Corpus::Stored, true),
    ] {
        let mut input = String::new();
        prefill(&ctx, true, &mut input);
        assert_eq!(input, corpus.input());
        submitted(&ctx, &input);
        frame(&mut app, true);
        assert!(
            !app.exiting && requests.try_recv().is_err(),
            "waiting cannot exit"
        );
        completed(&ctx, success);
    }
    frame(&mut app, false);
    assert!(
        !app.exiting && requests.try_recv().is_err(),
        "never auto-close"
    );
    app.vm.start_list();
    frame(&mut app, true);
    assert!(
        !app.exiting && requests.try_recv().is_err(),
        "post-reply list still busy"
    );
    app.vm.apply_fronts(Ok(FrontsView {
        fronts: vec![],
        skipped: 0,
        unlisted: 0,
    }));
    frame(&mut app, true);
    assert!(
        app.exiting,
        "three expected replies permit explicit window exit"
    );
    assert!(matches!(requests.try_recv().unwrap().value, Job::Stop));
    frame(&mut app, true);
    assert!(
        requests.try_recv().is_err(),
        "same exit_ui path queues Stop once"
    );
}

#[test]
fn actual_panel_prefill_waits_for_real_update_pointer_click() {
    let (jobs, requests) = mpsc::channel();
    let (_, updates) = mpsc::channel();
    let mut app = ui_submit_integration_tests::own_app(jobs, updates);
    app.vm.apply_poll(Ok(crate::model::tests::status(
        nextfo_service::protocol::UiState::Unprotected,
        1,
    )));
    let ctx = egui::Context::default();
    install_fonts(&ctx); // Reuse the existing configured font setup.
    ctx.data_mut(|d| d.insert_temp(key(), State::default()));
    let mut frame = 0;
    let mut draw = |app: &mut NextfoApp, events| {
        frame += 1;
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(475.0, 650.0),
                )),
                events,
                time: Some(f64::from(frame) / 30.0),
                ..Default::default()
            },
            |ui| app.draw_ui(ui),
        );
        output.textures_delta.clear();
    };
    draw(&mut app, vec![]);
    assert!(app.sub_input.is_empty(), "main view is not the panel");
    assert!(requests.try_recv().is_err());
    app.vm.show(View::AccelPanel);
    draw(&mut app, vec![]);
    assert_eq!(app.sub_input, SUCCESS);
    assert!(
        requests.try_recv().is_err(),
        "opening/prefill never submits"
    );
    for _ in 0..10 {
        draw(&mut app, vec![]);
    }
    let rect = ctx.data_mut(|d| d.get_temp::<State>(key()).unwrap().rect.unwrap());
    for pressed in [true, false] {
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(rect.center()),
                egui::Event::PointerButton {
                    pos: rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        if pressed {
            assert!(requests.try_recv().is_err());
        }
    }
    let request = requests.try_recv().expect("real release queues request");
    assert!(matches!(
        request.value,
        Job::Data(DataCall::Subscribe(Some(_)))
    ));
    assert!(requests.try_recv().is_err());
    assert!(app.sub_input.is_empty());
    draw(&mut app, vec![]);
    assert!(requests.try_recv().is_err(), "no automatic next request");
}

#[test]
fn draw_observes_same_frame_update_before_considering_close() {
    let (jobs, requests) = mpsc::channel();
    let (_, updates) = mpsc::channel();
    let mut app = ui_submit_integration_tests::own_app(jobs, updates);
    app.vm.apply_poll(Ok(crate::model::tests::status(
        nextfo_service::protocol::UiState::Unprotected,
        1,
    )));
    app.vm.show(View::AccelPanel);
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    // Known-completed fake state: this test measures input/close ordering,
    // not real subscription or worker completion.
    app.sub_input = SUCCESS.to_owned();
    ctx.data_mut(|d| {
        d.insert_temp(
            key(),
            State {
                finished: true,
                stopped: true,
                ..Default::default()
            },
        )
    });
    let mut frame = 0;
    let mut draw = |app: &mut NextfoApp, events, close| {
        frame += 1;
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(475.0, 650.0),
            )),
            time: Some(f64::from(frame) / 30.0),
            events,
            ..Default::default()
        };
        if close {
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .events
                .push(egui::ViewportEvent::Close);
        }
        let mut output = ctx.run_ui(input, |ui| app.draw_ui(ui));
        output.textures_delta.clear();
    };
    for _ in 0..10 {
        draw(&mut app, vec![], false);
    }
    assert!(requests.try_recv().is_err());
    let rect = ctx.data_mut(|d| d.get_temp::<State>(key()).unwrap().rect.unwrap());
    for pressed in [true, false] {
        draw(
            &mut app,
            vec![
                egui::Event::PointerMoved(rect.center()),
                egui::Event::PointerButton {
                    pos: rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            !pressed,
        );
    }
    assert!(
        app.vm.panel_busy().is_some(),
        "real release creates pending work"
    );
    let observed: Vec<_> = requests.try_iter().collect();
    let stops = observed
        .iter()
        .filter(|request| matches!(request.value, Job::Stop))
        .count();
    let subscribes = observed
        .iter()
        .filter(|request| matches!(request.value, Job::Data(DataCall::Subscribe(Some(_)))))
        .count();
    assert!(
        !app.exiting && stops == 0,
        "same-frame pending forbids exit/Stop: exiting={}, stops={stops}, subscribes={subscribes}",
        app.exiting
    );
    assert_eq!(subscribes, 1, "real release queues exactly one update");
    assert_eq!(observed.len(), 1, "no other request follows it");

    // A separate idle app with that completed fake state must process a real
    // Close from production draw; the hook cannot merely be omitted.
    let (jobs, idle_requests) = mpsc::channel();
    let (_, updates) = mpsc::channel();
    let mut idle = ui_submit_integration_tests::own_app(jobs, updates);
    draw(&mut idle, vec![], true);
    assert!(
        idle.exiting,
        "completed idle Close is handled after drawing"
    );
    assert!(matches!(idle_requests.try_recv().unwrap().value, Job::Stop));
    assert!(idle_requests.try_recv().is_err());
}
