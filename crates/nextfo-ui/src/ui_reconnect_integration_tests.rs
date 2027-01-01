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
const LIMIT: u64 = 120_000;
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
    outcome: Option<(u64, Command, OutcomeClass, u64)>,
    diagnostic_serial: u64,
}
#[derive(Clone, Copy)]
enum OutcomeClass {
    Done,
    Failed,
    Unknown,
}
impl OutcomeClass {
    fn label(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }
}
#[derive(Clone, Copy)]
enum FirstFailure {
    Deadline,
    Outcome,
    Unknown,
    Instance,
    Generation,
    Hit,
    Clock,
    Capture,
    ExternalClose,
    Window,
    WorkerJoin,
}
impl FirstFailure {
    fn label(self) -> &'static str {
        match self {
            Self::Deadline => "deadline",
            Self::Outcome => "rejected_outcome",
            Self::Unknown => "unknown_outcome",
            Self::Instance => "instance_changed",
            Self::Generation => "generation_reversed",
            Self::Hit => "hit_geometry_or_enabled",
            Self::Clock => "clock",
            Self::Capture => "capture",
            Self::ExternalClose => "external_close",
            Self::Window => "window_return_error",
            Self::WorkerJoin => "worker_join_unconfirmed",
        }
    }
}
#[derive(Clone, Default)]
struct Phase {
    press_ms: Option<u64>,
    release_ms: Option<u64>,
    post_draw: Option<(u64, bool)>,
    pending_observed: bool,
    outcome: Option<(u64, OutcomeClass)>,
    fresh_post_status: bool,
    fresh_post_diagnostic: bool,
    snapshot: Option<serde_json::Value>,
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
                p.diagnostic_serial = p.diagnostic_serial.saturating_add(1);
                p.diagnostic = r
                    .stamp
                    .clone()
                    .map(|s| (ticket, s, r.session, r.guard, p.now));
            }
            Update::Diagnostic(_) => p.diagnostic = None,
            Update::Outcome(Outcome::Done(c)) => {
                p.done = Some((ticket, *c, p.status.as_ref().map_or(0, |s| s.serial)));
                p.outcome = Some((ticket, *c, OutcomeClass::Done, p.diagnostic_serial));
            }
            Update::Outcome(Outcome::Failed(c, f)) => {
                p.unknown |= matches!(f, Failure::Unknown | Failure::Unconfirmed);
                p.rejected = true;
                p.outcome = Some((
                    ticket,
                    *c,
                    if matches!(f, Failure::Unknown | Failure::Unconfirmed) {
                        OutcomeClass::Unknown
                    } else {
                        OutcomeClass::Failed
                    },
                    p.diagnostic_serial,
                ));
            }
            _ => {}
        }
        v.insert_temp(key(), p);
    });
}
#[derive(Clone, Default)]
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
    phases: [Phase; 4],
    first_failure: Option<(FirstFailure, u64)>,
    observed_ms: u64,
}
const ACTIONS: [Command; 4] = [
    Command::Connect,
    Command::Disconnect,
    Command::Retry,
    Command::Disconnect,
];
impl Flow {
    fn after_return(&mut self, window_ok: bool, joined: bool) {
        if !window_ok {
            self.fail(FirstFailure::Window, self.observed_ms);
        }
        if !joined {
            self.fail(FirstFailure::WorkerJoin, self.observed_ms);
        }
    }
    fn fail(&mut self, kind: FirstFailure, ms: u64) {
        self.first_failure.get_or_insert((kind, ms));
        self.failed = true;
        self.accepted = false;
    }
    fn after_draw(&mut self, ticket: u64, pending: bool) {
        if let Some(index) = self.action.checked_sub(1).filter(|i| *i < 4) {
            let phase = &mut self.phases[index];
            if phase.release_ms.is_some() {
                phase.post_draw.get_or_insert((ticket, pending));
                phase.pending_observed |= pending;
            }
        }
    }
    fn observe_phase(&mut self, p: &Probe, ms: u64) {
        let Some(index) = self.action.checked_sub(1).filter(|i| *i < 4) else {
            return;
        };
        let expected = self.ticket;
        let instance = self.instance.as_ref();
        let phase = &mut self.phases[index];
        if let Some((ticket, command, outcome, _)) = p.outcome {
            if Some(ticket) == expected && command == ACTIONS[index] {
                phase.outcome = Some((ticket, outcome));
            }
        }
        let status = p.status.as_ref().map(|s| {
            let age = ms.checked_sub(s.ms);
            if let Some((ticket, command, serial)) = p.done {
                phase.fresh_post_status |= Some(ticket) == expected && command == ACTIONS[index]
                    && s.ticket == ticket && s.serial > serial && s.valid
                    && age.is_some_and(|a| a <= 2000);
            }
            let state = match s.ui { UiState::Unprotected => "unprotected", UiState::Protected => "protected", UiState::Blocked { .. } => "blocked", _ => "other" };
            serde_json::json!({"ticket":s.ticket,"serial":s.serial,"valid":s.valid,"state":state,"age_ms":age})
        });
        let diagnostic = p.diagnostic.as_ref().map(|(ticket, stamp, session, guard, at)| {
            let same = instance.is_some_and(|i| i == &stamp.instance);
            let age = ms.checked_sub(*at);
            // Accepted Detailed here already means Current and !cleanup_pending.
            phase.fresh_post_diagnostic |= phase.outcome.is_some_and(|(t, o)| Some(t) == expected && matches!(o, OutcomeClass::Done))
                && p.outcome.is_some_and(|(_,_,_,serial)| p.diagnostic_serial > serial)
                && Some(*ticket) == expected && same && age.is_some_and(|a| a <= 2000);
            let session = match session { d::DiagnosticSession::Idle => "idle", d::DiagnosticSession::Active => "active", _ => "other" };
            let guard = match guard { d::GuardObservation::Clean => "clean", d::GuardObservation::Blocking => "blocking", _ => "other" };
            serde_json::json!({"ticket":ticket,"generation":stamp.generation,"instance_same":same,"current_no_pending":true,"session":session,"guard":guard,"age_ms":age})
        });
        phase.snapshot = Some(serde_json::json!({"status":status,"diagnostic":diagnostic}));
    }
    fn summary(&self, joined: bool, returned: bool) -> serde_json::Value {
        let phases: Vec<_> = self.phases.iter().enumerate().map(|(i,p)| serde_json::json!({
            "action":match ACTIONS[i] {Command::Connect=>"connect",Command::Retry=>"retry",_=>"disconnect"},
            "press_prepared_ms":p.press_ms,"release_prepared_ms":p.release_ms,
            "post_draw_ticket":p.post_draw.map(|v|v.0),"post_draw_pending":p.post_draw.map(|v|v.1),
            "pending_observed":p.pending_observed,"accepted_outcome_ticket":p.outcome.map(|v|v.0),
            "accepted_outcome":p.outcome.map(|v|v.1.label()),"fresh_post_status_observed":p.fresh_post_status,
            "fresh_post_diagnostic_observed":p.fresh_post_diagnostic,"last_observation":p.snapshot
        })).collect();
        serde_json::json!({"schema":1,"class":"fixed_reconnect_phase_summary","actions_prepared":self.action,
            "captures":self.captures,"capture_pending":self.in_capture,"failed":self.failed,"accepted":self.accepted,
            "first_failure":self.first_failure.map(|v|v.0.label()),"first_failure_ms":self.first_failure.map(|v|v.1),
            "elapsed_observed_ms":self.observed_ms,"manual_boundary":self.manual,"window_returned":returned,
            "worker_joined":joined && !self.manual,"phases":phases})
    }
    fn check(&mut self, p: &Probe, ms: u64) {
        self.observed_ms = ms;
        self.observe_phase(p, ms);
        self.manual |= p.unknown;
        if self.manual {
            self.fail(FirstFailure::Unknown, ms);
        } else if p.rejected {
            self.fail(FirstFailure::Outcome, ms);
        } else if ms > LIMIT {
            self.fail(FirstFailure::Deadline, ms);
        }
        if self.failed {
            self.accepted = false;
            return;
        }
        if let Some((_, s, _, _, at)) = &p.diagnostic {
            if self.instance.as_ref().is_some_and(|i| i != &s.instance)
                || s.generation < self.generation
            {
                self.fail(
                    if self.instance.as_ref().is_some_and(|i| i != &s.instance) {
                        FirstFailure::Instance
                    } else {
                        FirstFailure::Generation
                    },
                    ms,
                );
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
            self.fail(FirstFailure::Hit, ms);
            return None;
        }
        if let Some(held) = self.pressed.take() {
            if held.rect != h.rect || h.frame <= held.frame {
                self.fail(FirstFailure::Hit, ms);
                return None;
            }
            self.ticket = ticket.checked_add(1);
            if self.ticket.is_none() {
                self.fail(FirstFailure::Hit, ms);
                return None;
            }
            self.action += 1;
            self.phases[self.action - 1].release_ms = Some(ms);
            Some((held.rect.center(), false))
        } else {
            self.pressed = Some(h);
            self.phases[self.action].press_ms.get_or_insert(ms);
            Some((h.rect.center(), true))
        }
    }
    fn close(&mut self, external: bool, pending: bool) -> bool {
        let own_close = self.closing;
        if external && !self.accepted {
            self.fail(FirstFailure::ExternalClose, self.observed_ms)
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
    summary: Arc<std::sync::Mutex<Option<Flow>>>,
}
impl Drop for Window {
    fn drop(&mut self) {
        if let Ok(mut summary) = self.summary.lock() {
            *summary = Some(self.flow.clone());
        }
    }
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
            _ => self.flow.fail(FirstFailure::Clock, self.ms()),
        }
        while let Ok(s) = self.shots.try_recv() {
            if self.save_capture(&s).is_err() || !self.flow.captured(s.index) {
                self.flow.fail(FirstFailure::Capture, self.ms())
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
        self.flow
            .after_draw(self.app.vm.ticket(), self.app.vm.pending().is_some());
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
                self.flow.fail(FirstFailure::Clock, self.ms());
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
fn summary_bytes(flow: &Flow, joined: bool, returned: bool) -> Result<Vec<u8>, ()> {
    let bytes = serde_json::to_vec(&flow.summary(joined, returned)).map_err(|_| ())?;
    if bytes.len() > 16_384 {
        return Err(());
    }
    Ok(bytes)
}
fn native() -> Result<(), ()> {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    selection_none()?;
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/d-live/ui-reconnect-own-window-native");
    super::create_capture_dir(&directory).map_err(|_| ())?;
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
    let summary_path = directory.join("phase-summary.json");
    let summary = Arc::new(std::sync::Mutex::new(None));
    let window_summary = summary.clone();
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
                summary: window_summary,
            }))
        }),
    );
    // First actual Stop/join, never a second finish() with an already empty handle.
    let joined = owner.finish();
    let mut flow = summary.lock().map_err(|_| ())?.take().unwrap_or_default();
    flow.after_return(window.is_ok(), joined);
    let summary_saved = (|| {
        let bytes = summary_bytes(&flow, joined, true)?;
        let mut file = std::fs::File::create_new(summary_path).map_err(|_| ())?;
        file.write_all(&bytes).map_err(|_| ())?;
        file.sync_all().map_err(|_| ())
    })();
    if summary_saved.is_err() {
        // Do not replace an earlier phase failure with a write error or dump I/O details.
        println!(
            "phase_summary_write_failed first_failure={}",
            flow.first_failure.map_or("unrecorded", |v| v.0.label())
        );
        return Err(());
    }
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

#[test]
fn summary_preserves_first_failure_and_only_fixed_private_projection() {
    let mut flow = Flow {
        action: 1,
        ticket: Some(7),
        instance: Some(d::InstanceId::from_bytes([9; 16])),
        ..Default::default()
    };
    flow.phases[0].release_ms = Some(10);
    assert!(
        flow.phases[0].post_draw.is_none(),
        "prepared input is not an observed pending"
    );
    flow.after_draw(7, true);
    let p = Probe {
        status: Some(Seen {
            serial: 2,
            ticket: 7,
            ui: UiState::Protected,
            valid: true,
            ms: 11,
        }),
        diagnostic: Some((
            7,
            crate::model::tests::stamp(9, 4),
            d::DiagnosticSession::Active,
            d::GuardObservation::Blocking,
            11,
        )),
        diagnostic_serial: 2,
        outcome: Some((7, Command::Connect, OutcomeClass::Done, 1)),
        done: Some((7, Command::Connect, 1)),
        ..Default::default()
    };
    flow.observe_phase(&p, 12);
    flow.fail(FirstFailure::Capture, 13);
    flow.after_return(true, false);
    flow.check(
        &Probe {
            unknown: true,
            ..p.clone()
        },
        LIMIT + 1,
    );
    let bytes = summary_bytes(&flow, true, true).unwrap();
    assert!(bytes.len() <= 16_384);
    let row: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(row["first_failure"], "capture");
    assert_eq!(row["first_failure_ms"], 13);
    assert_eq!(row["worker_joined"], false);
    assert_eq!(row["manual_boundary"], true);
    assert_eq!(row["phases"][0]["post_draw_ticket"], 7);
    assert_eq!(row["phases"][0]["post_draw_pending"], true);
    assert_eq!(row["phases"][0]["accepted_outcome"], "done");
    assert!(row["phases"][0]["last_observation"]["diagnostic"]["instance_same"].is_boolean());
    let allowed_keys = [
        "schema",
        "class",
        "actions_prepared",
        "captures",
        "capture_pending",
        "failed",
        "accepted",
        "first_failure",
        "first_failure_ms",
        "elapsed_observed_ms",
        "manual_boundary",
        "window_returned",
        "worker_joined",
        "phases",
        "action",
        "press_prepared_ms",
        "release_prepared_ms",
        "post_draw_ticket",
        "post_draw_pending",
        "pending_observed",
        "accepted_outcome_ticket",
        "accepted_outcome",
        "fresh_post_status_observed",
        "fresh_post_diagnostic_observed",
        "last_observation",
        "status",
        "diagnostic",
        "ticket",
        "serial",
        "valid",
        "state",
        "age_ms",
        "generation",
        "instance_same",
        "current_no_pending",
        "session",
        "guard",
    ];
    let allowed_values = [
        "fixed_reconnect_phase_summary",
        "connect",
        "disconnect",
        "retry",
        "done",
        "capture",
        "protected",
        "active",
        "blocking",
    ];
    fn audit(v: &serde_json::Value, keys: &[&str], values: &[&str]) {
        match v {
            serde_json::Value::Object(map) => {
                for (key, value) in map {
                    assert!(keys.contains(&key.as_str()), "unexpected summary key");
                    audit(value, keys, values)
                }
            }
            serde_json::Value::Array(rows) => {
                for row in rows {
                    audit(row, keys, values)
                }
            }
            serde_json::Value::String(s) => {
                assert!(values.contains(&s.as_str()), "unexpected summary string")
            }
            _ => {}
        }
    }
    audit(&row, &allowed_keys, &allowed_values);
    let mut isolated = Flow {
        accepted: true,
        ..Default::default()
    };
    isolated.after_return(true, false);
    let row = isolated.summary(false, true);
    assert_eq!(row["first_failure"], "worker_join_unconfirmed");
    assert_eq!(row["failed"], true);
    assert_eq!(row["accepted"], false);
}

fn pointer_run(deadline_release: bool, late_result: bool) {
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
                            block_filters: 2,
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
    let mut virtual_offset = 0;
    let mut delayed_reads = Vec::new();
    let mut late_done_without_reads = false;
    for frame in 0..300 {
        // Virtual elapsed time only: no wall-clock wait for a slow command.
        if late_result && flow.action == 3 {
            virtual_offset = 70_000;
        }
        let ms = frame * 16 + virtual_offset;
        let mut p = probe(&ctx);
        p.now = ms;
        ctx.data_mut(|v| v.insert_temp(key(), p));
        let mut batch: Vec<_> = app.updates.try_iter().collect();
        if late_done_without_reads {
            let mut held = std::mem::take(&mut delayed_reads);
            held.append(&mut batch);
            batch = held;
        }
        for Ticketed { ticket, value } in batch {
            if !app.vm.accepts_ticket(ticket) {
                continue;
            }
            // Hold actual fake-worker post-reads for one further draw frame;
            // do not manufacture VM state, a reply, or a production receiver hook.
            if late_result
                && ticket == 3
                && !late_done_without_reads
                && matches!(value, Update::Status(_) | Update::Diagnostic(_))
            {
                delayed_reads.push(Ticketed { ticket, value });
                continue;
            }
            record_update(&ctx, ticket, &value);
            match value {
                Update::Status(s) => {
                    app.vm.apply_poll(s);
                }
                Update::Diagnostic(r) => app.vm.apply_diagnostic(ticket, r),
                Update::Accepted(id) => app.accepted = Some((ticket, id)),
                Update::Outcome(o) => app.handle_outcome(o),
                Update::RecoveryFinished => app.vm.recovery_finished(),
                Update::Tested(..)
                | Update::FrontChecked(..)
                | Update::SavedLanding(..)
                | Update::Exits(..)
                | Update::Observations(..)
                | Update::Watched(_)
                | Update::Data(_) => {
                    panic!("unexpected fake data")
                }
            };
        }
        flow.check(&probe(&ctx), ms);
        if late_result
            && !late_done_without_reads
            && !delayed_reads.is_empty()
            && flow.phases[2]
                .outcome
                .is_some_and(|(_, o)| matches!(o, OutcomeClass::Done))
        {
            assert!(ms > 60_000 && ms < 120_000);
            assert!(app.vm.pending().is_none());
            assert!(
                !flow.stage(&probe(&ctx), ms),
                "Done alone cannot confirm the new Protected state"
            );
            assert!(flow.capture(&probe(&ctx), ms, false).is_none());
            assert_eq!(shots, [0, 1, 2]);
            late_done_without_reads = true;
        }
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
        if matches!(input, Some((_, false))) {
            assert!(
                flow.phases[flow.action - 1].post_draw.is_none(),
                "prepared release cannot predict VM application"
            );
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
        flow.after_draw(app.vm.ticket(), app.vm.pending().is_some());
        if race {
            assert!(app.vm.pending().is_some());
            assert_eq!(flow.phases[0].post_draw, Some((app.vm.ticket(), true)));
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
            !late_result || late_done_without_reads,
            "late accepted result and deferred real post-reads were not observed"
        );
        assert!(
            !flow.failed && flow.accepted,
            "fixed fake pointer sequence did not complete"
        );
        assert_eq!(data.1, ACTIONS);
        assert_eq!(shots, [0, 1, 2, 3]);
        for phase in &flow.phases {
            assert!(phase.post_draw.is_some_and(|(_, pending)| pending));
            assert!(
                phase.pending_observed
                    && phase
                        .outcome
                        .is_some_and(|(_, o)| matches!(o, OutcomeClass::Done))
            );
            assert!(phase.fresh_post_status && phase.fresh_post_diagnostic);
        }
        assert!(flow.close(false, false));
    }
}
#[test]
fn actual_primary_pointer_frames_drive_four_production_requests() {
    pointer_run(false, false)
}
#[test]
fn queued_release_deadline_draws_pending_before_close_without_replay() {
    pointer_run(true, false)
}
#[test]
fn virtual_late_retry_still_needs_real_post_reads_before_next_pointer() {
    pointer_run(false, true)
}
