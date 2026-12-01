//! Fixed own-widget reconnect sequence; explicit ignored native entry only.
use super::ui_submit_integration_tests::{own_app, ppm, stamp, Stamp, WorkerOwner};
use super::*;
use crate::model::Failure;
use nextfo_service::{
    diagnostic_client::DiagnosticRead,
    diagnostics as d,
    protocol::{BlockReason, SessionState, UiState},
};
use std::{
    io::{Read, Write},
    time::{Duration, Instant},
};
const ACK: &str = "own-viewport-fixed-reconnect-v1";
const LIMIT: u64 = 60_000;
#[derive(Clone, Copy)]
struct Hit {
    rect: egui::Rect,
    enabled: bool,
    frame: u64,
    viewport: egui::ViewportId,
}
#[derive(Clone)]
struct Seen {
    serial: u64,
    ticket: u64,
    ui: UiState,
    valid: bool,
    ms: u64,
}
#[derive(Clone, Default)]
struct Probe {
    now: u64,
    frame: u64,
    hit: Option<Hit>,
    status: Option<Seen>,
    diagnostic: Option<(
        u64,
        d::SnapshotStamp,
        d::DiagnosticSession,
        d::GuardObservation,
        u64,
    )>,
    done: Option<(u64, Command, u64)>,
    unknown: bool,
    rejected: bool,
}
fn key() -> Id {
    Id::unique("own-reconnect-only")
}
fn probe(ctx: &egui::Context) -> Probe {
    ctx.data(|v| v.get_temp::<Probe>(key())).unwrap_or_default()
}
pub(super) fn record_hit(ui: &egui::Ui, response: &egui::Response) {
    let viewport = ui.ctx().viewport_id();
    let visible = ui.clip_rect().contains_rect(response.rect);
    ui.ctx().data_mut(|v| {
        if let Some(mut p) = v.get_temp::<Probe>(key()) {
            p.hit = Some(Hit {
                rect: response.rect,
                enabled: response.enabled() && visible,
                frame: p.frame,
                viewport,
            });
            v.insert_temp(key(), p);
        }
    });
}
pub(super) fn record_update(ctx: &egui::Context, ticket: u64, update: &Update) {
    ctx.data_mut(|v| {
        let Some(mut p) = v.get_temp::<Probe>(key()) else {
            return;
        };
        match update {
            Update::Status(value) => {
                let serial = p.status.as_ref().map_or(1, |s| s.serial + 1);
                p.status = Some(match value {
                    Ok(s) => Seen {
                        serial,
                        ticket,
                        ui: s.ui,
                        ms: p.now,
                        valid: s.guard_error.is_none()
                            && s.guard.as_ref().is_some_and(|g| match s.ui {
                                UiState::Unprotected => {
                                    s.session == SessionState::Idle && g.is_clean()
                                }
                                UiState::Protected => {
                                    s.session == SessionState::Connected
                                        && g.provider_present
                                        && g.sublayer_present
                                        && g.block_filters > 0
                                }
                                UiState::Blocked { .. } => {
                                    s.session == SessionState::Idle
                                        && g.provider_present
                                        && g.sublayer_present
                                        && g.block_filters > 0
                                }
                                _ => false,
                            }),
                    },
                    Err(_) => Seen {
                        serial,
                        ticket,
                        ui: UiState::Connecting,
                        valid: false,
                        ms: p.now,
                    },
                });
            }
            Update::Diagnostic(DiagnosticRead::Detailed(r))
                if r.freshness == d::Freshness::Current && !r.cleanup_pending =>
            {
                p.diagnostic = r
                    .stamp
                    .clone()
                    .map(|s| (ticket, s, r.session, r.guard, p.now));
            }
            Update::Diagnostic(_) => p.diagnostic = None,
            Update::Outcome(Outcome::Done(c)) => {
                p.done = Some((ticket, *c, p.status.as_ref().map_or(0, |s| s.serial)))
            }
            Update::Outcome(Outcome::Failed(_, f)) => {
                p.unknown |= matches!(f, Failure::Unknown | Failure::Unconfirmed);
                p.rejected = true;
            }
            _ => {}
        }
        v.insert_temp(key(), p);
    });
}
#[derive(Default)]
struct Flow {
    ready: bool,
    instance: Option<d::InstanceId>,
    generation: u64,
    action: usize,
    captures: usize,
    in_capture: Option<usize>,
    pressed: Option<Hit>,
    ticket: Option<u64>,
    failed: bool,
    manual: bool,
    accepted: bool,
    closing: bool,
}
const ACTIONS: [Command; 4] = [
    Command::Connect,
    Command::Disconnect,
    Command::Retry,
    Command::Disconnect,
];
impl Flow {
    fn check(&mut self, p: &Probe, ms: u64) {
        self.manual |= p.unknown;
        self.failed |= p.rejected || self.manual || ms > LIMIT;
        if self.failed {
            self.accepted = false;
            return;
        }
        if let Some((_, s, _, _, at)) = &p.diagnostic {
            if self.instance.as_ref().is_some_and(|i| i != &s.instance)
                || s.generation < self.generation
            {
                self.failed = true;
                self.accepted = false;
                return;
            }
            if ms >= *at && ms - *at <= 2000 {
                self.generation = s.generation;
            }
        }
        if !self.ready && self.current(p, ms, UiState::Unprotected) {
            let s = &p.diagnostic.as_ref().unwrap().1;
            self.instance = Some(s.instance.clone());
            self.generation = s.generation;
            self.ready = true;
        }
        if self.action == 4 {
            self.accepted = self.stage(p, ms);
        }
    }
    fn current(&self, p: &Probe, ms: u64, ui: UiState) -> bool {
        let (Some(s), Some((ticket, stamp, session, guard, at))) = (&p.status, &p.diagnostic)
        else {
            return false;
        };
        s.valid
            && s.ui == ui
            && s.ticket == *ticket
            && ms >= s.ms
            && ms - s.ms <= 2000
            && ms >= *at
            && ms - *at <= 2000
            && self.instance.as_ref().is_none_or(|i| i == &stamp.instance)
            && stamp.generation >= self.generation
            && match ui {
                UiState::Unprotected => {
                    *session == d::DiagnosticSession::Idle && *guard == d::GuardObservation::Clean
                }
                UiState::Protected => {
                    *session == d::DiagnosticSession::Active
                        && *guard == d::GuardObservation::Blocking
                }
                UiState::Blocked { .. } => {
                    *session == d::DiagnosticSession::Idle
                        && *guard == d::GuardObservation::Blocking
                }
                _ => false,
            }
    }
    fn stage(&self, p: &Probe, ms: u64) -> bool {
        if !self.ready {
            return false;
        }
        let ui = match self.action {
            0 => UiState::Blocked {
                reason: BlockReason::FoundAtStartup,
            },
            1 | 3 => UiState::Protected,
            _ => UiState::Blocked {
                reason: BlockReason::KeptAfterDisconnect,
            },
        };
        self.current(p, ms, ui)
            && (self.action == 0
                || p.done.is_some_and(|(ticket, c, serial)| {
                    Some(ticket) == self.ticket
                        && c == ACTIONS[self.action - 1]
                        && p.status
                            .as_ref()
                            .is_some_and(|s| s.ticket == ticket && s.serial > serial)
                }))
    }
    fn capture(&mut self, p: &Probe, ms: u64, pending: bool) -> Option<usize> {
        if !self.failed
            && !pending
            && self.action < 4
            && self.in_capture.is_none()
            && self.captures == self.action
            && self.stage(p, ms)
        {
            self.in_capture = Some(self.action);
            return self.in_capture;
        }
        None
    }
    fn captured(&mut self, index: usize) -> bool {
        if self.in_capture != Some(index) || index != self.captures || self.failed {
            return false;
        }
        self.in_capture = None;
        self.captures += 1;
        true
    }
    fn input(
        &mut self,
        p: &Probe,
        ms: u64,
        ticket: u64,
        pending: bool,
        viewport: egui::ViewportId,
    ) -> Option<(egui::Pos2, bool)> {
        if self.failed
            || self.action >= 4
            || pending
            || self.captures != self.action + 1
            || !self.stage(p, ms)
        {
            return None;
        }
        let h = p.hit?;
        if !h.enabled
            || h.frame != p.frame
            || viewport != egui::ViewportId::ROOT
            || h.viewport != viewport
        {
            self.failed = true;
            return None;
        }
        if let Some(held) = self.pressed.take() {
            if held.rect != h.rect || h.frame <= held.frame {
                self.failed = true;
                return None;
            }
            self.ticket = ticket.checked_add(1);
            if self.ticket.is_none() {
                self.failed = true;
                return None;
            }
            self.action += 1;
            Some((held.rect.center(), false))
        } else {
            self.pressed = Some(h);
            Some((h.rect.center(), true))
        }
    }
    fn close(&mut self, external: bool, pending: bool) -> bool {
        let own_close = self.closing;
        if external && !self.accepted {
            self.failed = true
        }
        if pending || self.manual && (!external || own_close) {
            self.closing = false;
            return false;
        }
        self.closing = self.accepted || self.failed;
        self.closing
    }
}
fn admitted_text(text: &str) -> bool {
    text.len() <= 4096 && !text.contains('\r') && {
        let m = Meta::from_text(text);
        m.front_ref.is_none() && m.to_text() == text
    }
}
fn selection_none() -> Result<(), ()> {
    // One admission read only. Future runtime also requires no other UI and
    // identical before/after meta hashes; this does not certify those facts.
    use std::os::windows::fs::MetadataExt;
    let path = crate::meta::meta_path(std::env::var_os("LOCALAPPDATA").as_deref()).ok_or(())?;
    for ancestor in path.ancestors() {
        let m = std::fs::symlink_metadata(ancestor).map_err(|_| ())?;
        if m.file_attributes() & 0x400 != 0 {
            return Err(());
        }
    }
    let file = std::fs::File::open(&path).map_err(|_| ())?;
    let m = file.metadata().map_err(|_| ())?;
    if !m.is_file() || m.len() > 4096 {
        return Err(());
    }
    let mut text = String::new();
    file.take(4097).read_to_string(&mut text).map_err(|_| ())?;
    if !admitted_text(&text) {
        return Err(());
    }
    println!("selection_none=true canonical_meta=true");
    Ok(())
}
struct Shot {
    index: usize,
    image: Arc<egui::ColorImage>,
    request: Stamp,
    callback: Option<Stamp>,
    request_frame: u64,
    callback_frame: u64,
}
struct Window {
    app: NextfoApp,
    flow: Flow,
    started: Instant,
    last: Option<Stamp>,
    directory: PathBuf,
    shots: Receiver<Shot>,
    tx: Sender<Shot>,
    result: Arc<std::sync::atomic::AtomicBool>,
    manual_announced: bool,
    ready_announced: bool,
}
impl Window {
    fn ms(&self) -> u64 {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }
    fn save_capture(&self, s: &Shot) -> Result<(), ()> {
        let c = s.callback.ok_or(())?;
        if s.index >= 4
            || c.frequency != s.request.frequency
            || c.qpc < s.request.qpc
            || c.utc_ns < s.request.utc_ns
            || s.callback_frame < s.request_frame
        {
            return Err(());
        }
        let bytes = ppm(&s.image)?;
        let mut f =
            std::fs::File::create_new(self.directory.join(format!("captured-{}.ppm", s.index)))
                .map_err(|_| ())?;
        f.write_all(&bytes).map_err(|_| ())?;
        f.sync_all().map_err(|_| ())?;
        let row = serde_json::json!({"class":"captured","index":s.index,"request_utc_unix_ns":s.request.utc_ns.to_string(),"callback_utc_unix_ns":c.utc_ns.to_string(),"request_qpc":s.request.qpc,"callback_qpc":c.qpc,"frequency":c.frequency,"request_frame":s.request_frame,"callback_frame":s.callback_frame,"width":s.image.size[0],"height":s.image.size[1]});
        let mut f =
            std::fs::File::create_new(self.directory.join(format!("captured-{}.json", s.index)))
                .map_err(|_| ())?;
        f.write_all(row.to_string().as_bytes()).map_err(|_| ())?;
        f.sync_all().map_err(|_| ())
    }
}
impl eframe::App for Window {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        raw.events.clear();
        raw.dropped_files.clear();
        raw.hovered_files.clear();
        let p = probe(ctx);
        self.flow.check(&p, self.ms());
        if let Some((pos, pressed)) = self.flow.input(
            &p,
            self.ms(),
            self.app.vm.ticket(),
            self.app.vm.pending().is_some(),
            raw.viewport_id,
        ) {
            raw.events.extend([
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
    }
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let mut p = probe(ctx);
        p.now = self.ms();
        ctx.data_mut(|v| v.insert_temp(key(), p));
        eframe::App::logic(&mut self.app, ctx, frame);
        match stamp() {
            Some(now)
                if self.last.is_none_or(|old| {
                    now.frequency == old.frequency && now.qpc >= old.qpc && now.utc_ns >= old.utc_ns
                }) =>
            {
                self.last = Some(now)
            }
            _ => self.flow.failed = true,
        }
        while let Ok(s) = self.shots.try_recv() {
            if self.save_capture(&s).is_err() || !self.flow.captured(s.index) {
                self.flow.failed = true
            }
        }
        self.flow.check(&probe(ctx), self.ms());
        if self.flow.failed {
            self.result
                .store(false, std::sync::atomic::Ordering::SeqCst);
        }
        if !self.ready_announced && self.flow.ready {
            self.ready_announced = true;
            println!(
                "UI_RECONNECT_READY test-owned-window; actual IdleClean/current instance bound"
            )
        }
        if self.app.vm.pending().is_some() || self.flow.manual {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let mut p = probe(&ctx);
        p.frame += 1;
        p.hit = None;
        ctx.data_mut(|v| v.insert_temp(key(), p));
        eframe::App::ui(&mut self.app, ui, frame);
        let external = ctx.input(|i| i.viewport().close_requested());
        if self.flow.manual && !self.manual_announced {
            println!("manual_boundary=true retain owner; no replay");
            self.manual_announced = true;
        }
        if self.flow.close(external, self.app.vm.pending().is_some()) {
            self.result.store(
                self.flow.accepted && !self.flow.failed,
                std::sync::atomic::Ordering::SeqCst,
            );
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if self.app.vm.pending().is_some() || self.flow.manual {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if let Some(index) =
            self.flow
                .capture(&probe(&ctx), self.ms(), self.app.vm.pending().is_some())
        {
            let Some(request) = stamp() else {
                self.flow.failed = true;
                return;
            };
            let tx = self.tx.clone();
            let request_frame = ctx.cumulative_frame_nr();
            let callback_ctx = ctx.clone();
            ctx.request_screenshot(move |image| {
                let _ = tx.send(Shot {
                    index,
                    image,
                    request,
                    callback: stamp(),
                    request_frame,
                    callback_frame: callback_ctx.cumulative_frame_nr(),
                });
            });
        }
    }
}
fn with_ack(ack: Option<&str>, body: impl FnOnce() -> Result<(), ()>) -> Result<(), ()> {
    if ack != Some(ACK) {
        return Err(());
    }
    body()
}
fn native() -> Result<(), ()> {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    selection_none()?;
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/d-live/ui-reconnect-own-window-native");
    std::fs::create_dir(&directory).map_err(|_| ())?;
    let (jobs, rx) = mpsc::channel();
    let (updates, up) = mpsc::channel();
    // Both the Vm and worker retain the admitted None, never an implicit error fallback.
    jobs.send(Ticketed {
        ticket: 0,
        value: Job::SetFront(None),
    })
    .map_err(|_| ())?;
    let handle = std::thread::Builder::new()
        .name("reconnect-production-worker".into())
        .spawn(move || run_worker(&mut PipeBackend, &rx, &updates, &|| {}, POLL_INTERVAL))
        .map_err(|_| ())?;
    let mut owner = WorkerOwner {
        jobs: jobs.clone(),
        handle: Some(handle),
        stop_attempted: false,
    };
    let app = own_app(jobs, up);
    let result = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let accepted = result.clone();
    let (tx, shots) = mpsc::channel();
    let options = eframe::NativeOptions {
        viewport: window_viewport(),
        run_and_return: true,
        persist_window: false,
        event_loop_builder: Some(Box::new(|b| {
            b.with_any_thread(true);
        })),
        ..Default::default()
    };
    let terminal = directory.join("terminal.json");
    let window = eframe::run_native(
        "own-viewport-reconnect",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            cc.egui_ctx
                .data_mut(|v| v.insert_temp(key(), Probe::default()));
            Ok(Box::new(Window {
                app,
                flow: Flow::default(),
                started: Instant::now(),
                last: None,
                directory,
                shots,
                tx,
                result,
                manual_announced: false,
                ready_announced: false,
            }))
        }),
    );
    let joined = owner.finish();
    if window.is_ok() && joined && accepted.load(std::sync::atomic::Ordering::SeqCst) {
        let mut file = std::fs::File::create_new(terminal).map_err(|_| ())?;
        file.write_all(br#"{"class":"fixed_reconnect_complete","actions":4,"captures":4,"final_idle_blocking":true,"cleanup_pending":false,"accepted_same_instance":true,"worker_joined":true,"selection_none":true,"root_observed":false}"#).map_err(|_| ())?;
        file.sync_all().map_err(|_| ())?;
        Ok(())
    } else {
        Err(())
    }
}
#[test]
#[ignore = "actual window/pipe/session; Root recovery review required"]
fn ui_reconnect_own_window_native() {
    let ack = std::env::var("NEXTFO_UI_RECONNECT_NATIVE_ACK").ok();
    assert!(
        with_ack(ack.as_deref(), native).is_ok(),
        "own-window reconnect fixed failure"
    );
}
#[test]
fn ack_and_canonical_selection_refuse_ambiguity() {
    for a in [None, Some("wrong")] {
        assert!(with_ack(a, || panic!("must not reach native IO")).is_err());
    }
    assert!(with_ack(Some(ACK), || Ok(())).is_ok());
    assert!(admitted_text(""));
    assert!(admitted_text("sub_failed=1\n"));
    for s in [
        "front_ref=x\n",
        "front_ref=\n",
        "unknown=1\n",
        "sub_failed=no\n",
        "sub_failed=1\nsub_failed=1\n",
    ] {
        assert!(!admitted_text(s));
    }
}

#[test]
fn late_unknown_generation_capture_and_close_boundaries() {
    let mut p = Probe {
        unknown: true,
        ..Default::default()
    };
    let mut f = Flow {
        accepted: true,
        closing: true,
        ..Default::default()
    };
    f.check(&p, LIMIT + 1);
    assert!(f.manual && f.failed && !f.accepted);
    assert!(
        !f.close(true, false),
        "our queued Close is not manual authorization"
    );
    assert!(!f.close(false, true));
    let mut f = Flow::default();
    p = Probe::default();
    p.diagnostic = Some((
        0,
        crate::model::tests::stamp(1, 9),
        d::DiagnosticSession::Idle,
        d::GuardObservation::Clean,
        0,
    ));
    f.check(&p, 0);
    assert_eq!(f.generation, 9);
    p.diagnostic.as_mut().unwrap().1.generation = 8;
    f.check(&p, 1);
    assert!(f.failed);
    let mut f = Flow {
        instance: Some(d::InstanceId::from_bytes([2; 16])),
        ..Default::default()
    };
    f.check(&p, 1);
    assert!(f.failed);
    let mut f = Flow {
        in_capture: Some(0),
        ..Default::default()
    };
    assert!(!f.captured(1));
    assert_eq!(f.captures, 0);
    f.check(&Probe::default(), LIMIT + 1);
    assert!(!f.captured(0));
}

fn pointer_run(deadline_release: bool) {
    use nextfo_service::{Request, Response};
    use std::sync::Mutex;
    struct Fake(Arc<Mutex<(u8, Vec<Command>)>>);
    impl Backend for Fake {
        fn diagnose(&mut self) -> DiagnosticRead {
            let phase = self.0.lock().unwrap().0;
            let mut read = crate::model::tests::diagnostic(1, u64::from(phase) + 1);
            if let DiagnosticRead::Detailed(r) = &mut read {
                r.session = if matches!(phase, 2 | 4) {
                    d::DiagnosticSession::Active
                } else {
                    d::DiagnosticSession::Idle
                };
                r.guard = if phase == 0 {
                    d::GuardObservation::Clean
                } else {
                    d::GuardObservation::Blocking
                };
            }
            read
        }
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            let mut data = self.0.lock().unwrap();
            let (command, next) = match request {
                Request::Connect { params } => {
                    assert!(
                        params.imported_landing
                            && params.front_ref.is_none()
                            && !params.stored_subscription
                            && !params.unlock_on_exit
                    );
                    assert_eq!(data.0, 1);
                    (Command::Connect, 2)
                }
                Request::Disconnect => {
                    assert!(matches!(data.0, 2 | 4));
                    (Command::Disconnect, if data.0 == 2 { 3 } else { 5 })
                }
                Request::Retry => {
                    assert_eq!(data.0, 3);
                    (Command::Retry, 4)
                }
                Request::Status => {
                    let ui = match data.0 {
                        0 => UiState::Unprotected,
                        1 => UiState::Blocked {
                            reason: BlockReason::FoundAtStartup,
                        },
                        2 | 4 => UiState::Protected,
                        _ => UiState::Blocked {
                            reason: BlockReason::KeptAfterDisconnect,
                        },
                    };
                    let mut s = crate::model::tests::status(ui, u64::from(data.0));
                    s.guard = Some(if data.0 == 0 {
                        Default::default()
                    } else {
                        nextfo_service::protocol::GuardSummary {
                            provider_present: true,
                            sublayer_present: true,
                            permit_filters: 1,
                            block_filters: 1,
                        }
                    });
                    return Ok(Response::Status { status: s });
                }
                _ => panic!("unexpected fake request"),
            };
            data.0 = next;
            data.1.push(command);
            Ok(if command == Command::Disconnect {
                Response::Disconnected { block_kept: true }
            } else {
                Response::Connected
            })
        }
    }
    let state = Arc::new(Mutex::new((0, Vec::new())));
    let fake = state.clone();
    let (jobs, rx) = mpsc::channel();
    let (up, updates) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        run_worker(&mut Fake(fake), &rx, &up, &|| {}, Duration::from_millis(1))
    });
    let mut owner = WorkerOwner {
        jobs: jobs.clone(),
        handle: Some(handle),
        stop_attempted: false,
    };
    let mut app = own_app(jobs, updates);
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    ctx.data_mut(|v| v.insert_temp(key(), Probe::default()));
    let mut flow = Flow::default();
    let mut shots = Vec::new();
    let mut raced = false;
    for frame in 0..300 {
        let ms = frame * 16;
        let mut p = probe(&ctx);
        p.now = ms;
        ctx.data_mut(|v| v.insert_temp(key(), p));
        while let Ok(Ticketed { ticket, value }) = app.updates.try_recv() {
            if !app.vm.accepts_ticket(ticket) {
                continue;
            }
            record_update(&ctx, ticket, &value);
            match value {
                Update::Status(s) => {
                    app.vm.apply_poll(s);
                }
                Update::Diagnostic(r) => app.vm.apply_diagnostic(ticket, r),
                Update::Outcome(o) => app.handle_outcome(o),
                Update::RecoveryFinished => app.vm.recovery_finished(),
                Update::Data(_) => panic!("unexpected fake data"),
            };
        }
        flow.check(&probe(&ctx), ms);
        if flow.ready && state.lock().unwrap().0 == 0 {
            state.lock().unwrap().0 = 1;
        }
        let input = flow.input(
            &probe(&ctx),
            ms,
            app.vm.ticket(),
            app.vm.pending().is_some(),
            egui::ViewportId::ROOT,
        );
        let race = deadline_release && matches!(input, Some((_, false))) && flow.action == 1;
        if race {
            flow.check(&probe(&ctx), LIMIT + 1);
        }
        let events = input.map_or_else(Vec::new, |(pos, pressed)| {
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        });
        let mut p = probe(&ctx);
        p.frame += 1;
        p.hit = None;
        ctx.data_mut(|v| v.insert_temp(key(), p));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::from(WINDOW_SIZE),
                )),
                time: Some(ms as f64 / 1000.),
                events,
                ..Default::default()
            },
            |ui| app.draw_ui(ui),
        );
        output.textures_delta.clear();
        if race {
            assert!(app.vm.pending().is_some());
            assert!(!flow.close(false, true));
            raced = true;
            break;
        }
        if let Some(index) = flow.capture(&probe(&ctx), ms, app.vm.pending().is_some()) {
            shots.push(index);
            assert!(flow.captured(index));
        }
        if flow.accepted || flow.failed {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(owner.finish());
    let data = state.lock().unwrap();
    if deadline_release {
        assert!(raced && flow.failed && !flow.accepted);
        assert_eq!(data.1, [Command::Connect]);
    } else {
        assert!(
            !flow.failed && flow.accepted,
            "fixed fake pointer sequence did not complete"
        );
        assert_eq!(data.1, ACTIONS);
        assert_eq!(shots, [0, 1, 2, 3]);
        assert!(flow.close(false, false));
    }
}
#[test]
fn actual_primary_pointer_frames_drive_four_production_requests() {
    pointer_run(false)
}
#[test]
fn queued_release_deadline_draws_pending_before_close_without_replay() {
    pointer_run(true)
}
