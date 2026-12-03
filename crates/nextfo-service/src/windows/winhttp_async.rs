//! Shared async sequencing and close ownership, independent of network I/O.
use crate::http::FetchError;
use nextfo_core::operation::{Clock, OperationContext};
use std::cell::UnsafeCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(super) const READ_CAPACITY: usize = 16 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Send,
    Receive,
    Read,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Completion {
    Sent,
    Headers,
    Read(usize),
    Failed,
    Closing,
}

#[derive(Default)]
struct Progress {
    operation: Option<Operation>,
    returned: bool,
    in_api: bool,
    completion: Option<Completion>,
    failed: bool,
    closing: bool,
    closed: bool,
    readable: Option<usize>,
}

pub(super) struct State {
    progress: Mutex<Progress>,
    changed: Condvar,
    buffer: UnsafeCell<[u8; READ_CAPACITY]>,
}
// SAFETY: the sole worker issues at most one operation. WinHTTP writes only
// buffer, only during Read. Completion callback publishes that the write has
// ended under progress; the worker reads after both completion and API return.
// Callback threads never access buffer contents or issue another operation.
unsafe impl Send for State {}
unsafe impl Sync for State {}
impl State {
    #[cfg(test)]
    pub fn prepared_for_callback_test(operation: Operation) -> Arc<Self> {
        let state = Self::new();
        state.begin(operation).unwrap();
        state.returned(true);
        state
    }
    #[cfg(test)]
    pub fn callback_result_for_test(&self) -> Option<Result<Completion, FetchError>> {
        self.take()
    }
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            progress: Mutex::new(Progress::default()),
            changed: Condvar::new(),
            buffer: UnsafeCell::new([0; READ_CAPACITY]),
        })
    }
    pub fn buffer_ptr(&self) -> *mut u8 {
        self.buffer.get().cast()
    }
    /// # Safety
    /// Read completion must come from the engine's actual completed read;
    /// Closing must confirm no further native buffer access can start/remain
    /// (or an initialization path which issued no I/O). Fabricated success
    /// could otherwise permit body access or release while OS writes persist.
    pub unsafe fn notify(&self, event: Completion) {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if event == Completion::Closing {
            p.closed = true;
            self.changed.notify_all();
            return;
        }
        if p.closing || p.closed {
            return;
        }
        let valid = matches!(
            (p.operation, event),
            (Some(Operation::Send), Completion::Sent)
                | (Some(Operation::Receive), Completion::Headers)
                | (Some(Operation::Read), Completion::Read(_))
        );
        if !valid || p.completion.is_some() || event == Completion::Failed {
            p.failed = true;
        } else {
            p.completion = Some(event);
        }
        self.changed.notify_all();
    }
    fn begin(&self, operation: Operation) -> Result<(), FetchError> {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if p.operation.is_some() || p.in_api || p.closing || p.closed || p.failed {
            return Err(FetchError::Network);
        }
        p.operation = Some(operation);
        p.returned = false;
        p.completion = None;
        p.readable = None;
        Ok(())
    }
    fn returned(&self, success: bool) {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        p.returned = true;
        if !success {
            p.failed = true;
        }
        self.changed.notify_all();
    }
    fn take(&self) -> Option<Result<Completion, FetchError>> {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if p.in_api || !p.returned {
            return None;
        }
        if p.failed || p.closed {
            return Some(Err(FetchError::Network));
        }
        let event = p.completion.take()?;
        p.operation = None;
        if let Completion::Read(count) = event {
            p.readable = Some(count);
        }
        Some(Ok(event))
    }
    pub fn body(&self, count: usize) -> Result<Vec<u8>, FetchError> {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        if p.in_api
            || p.operation.is_some()
            || p.readable != Some(count)
            || count > READ_CAPACITY
            || p.closing
            || p.closed
        {
            return Err(FetchError::Network);
        }
        p.readable = None;
        // SAFETY: completion + API return have ended the external write; no
        // subsequent Read may be issued by this sole worker until body returns.
        Ok(unsafe { std::slice::from_raw_parts(self.buffer_ptr(), count) }.to_vec())
    }
    pub fn wait(&self, duration: Duration) {
        let p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        let _ = self
            .changed
            .wait_timeout(p, duration)
            .unwrap_or_else(|e| e.into_inner());
    }
    pub fn start_close(&self) {
        let mut p = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        debug_assert!(!p.in_api, "close must follow the API's return");
        p.closing = true;
    }
    pub fn closed(&self) -> bool {
        self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed
    }
}

/// A callback may run before the API returns. Never let its notification
/// initiate a second operation or Close while the first API is on the stack.
/// Entering while another API call is on the stack is a programming error:
/// it returns an error instead of panicking (S-3/S-15), and the caller must
/// abandon the request — the state machine already refuses `begin` while
/// `in_api`, so the request cannot be reused after this.
pub(super) struct ApiCall(Arc<State>);
impl ApiCall {
    pub fn try_new(state: Arc<State>) -> Result<Self, FetchError> {
        {
            let mut p = state.progress.lock().unwrap_or_else(|e| e.into_inner());
            if p.in_api {
                return Err(FetchError::Network);
            }
            p.in_api = true;
        }
        Ok(Self(state))
    }
}
impl Drop for ApiCall {
    fn drop(&mut self) {
        self.0
            .progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .in_api = false;
    }
}

static REGISTRY: OnceLock<Mutex<HashMap<usize, Arc<State>>>> = OnceLock::new();
static NEXT_TOKEN: AtomicUsize = AtomicUsize::new(1);
fn registry() -> &'static Mutex<HashMap<usize, Arc<State>>> {
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}
fn allocate_token(next: &AtomicUsize) -> Result<usize, FetchError> {
    let mut observed = next.load(Ordering::Relaxed);
    loop {
        // Refuse zero and exhaustion; never wrap into a retired token.
        if observed == 0 {
            return Err(FetchError::Network);
        }
        let successor = observed.checked_add(1).ok_or(FetchError::Network)?;
        match next.compare_exchange_weak(observed, successor, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => return Ok(observed),
            Err(current) => observed = current,
        }
    }
}
pub(super) fn register(state: Arc<State>) -> Result<usize, FetchError> {
    let token = allocate_token(&NEXT_TOKEN)?;
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(token, state);
    Ok(token)
}
pub(super) fn lookup(token: usize) -> Option<Arc<State>> {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&token)
        .cloned()
}
pub(super) fn unregister(token: usize) {
    registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&token);
}

pub(super) trait Engine {
    fn state(&self) -> Arc<State>;
    /// Must return only after the actual native API returned; no API on a
    /// callback thread or detached task may still be executing on the handle.
    fn issue(&mut self, operation: Operation) -> Result<(), FetchError>;
    fn status(&mut self) -> Result<u16, FetchError>;
    fn wait(&mut self, duration: Duration);
    fn close_once(&mut self);
    fn expects_closing(&self) -> bool;
    fn retired(&self) -> bool;
    fn retire(&mut self);
}

/// Bounded close: waits at most [`CLOSE_DRAIN_BUDGET`] for the closing
/// notification, then abandons the stack via `retire` instead of hanging
/// the worker forever (S-3). Returns `true` when the close was observed
/// clean, `false` when the budget ran out: the caller must record the
/// failure (in `execute`, a timed-out drain fails the fetch) rather than
/// silently keep a wedged stack. Abandonment is safe for buffer lifetime
/// here because a paused callback owns its `Arc<State>`, and `notify`
/// ignores every event once `closing`/`closed` is set, so a late callback
/// can neither touch a released buffer nor resurrect the request.
/// Whether a late WinHTTP callback can still fire after its handle was
/// closed is not established by this code; it is unverified on a live
/// machine.
const CLOSE_DRAIN_BUDGET: Duration = Duration::from_secs(5);

pub(super) fn close_and_drain(engine: &mut dyn Engine) -> bool {
    if engine.retired() {
        return true;
    }
    engine.state().start_close();
    engine.close_once();
    let deadline = Instant::now() + CLOSE_DRAIN_BUDGET;
    while engine.expects_closing() && !engine.state().closed() {
        if Instant::now() >= deadline {
            engine.retire();
            return false;
        }
        engine.wait(Duration::from_millis(10));
    }
    engine.retire();
    true
}

struct Request<E: Engine>(E);
impl<E: Engine> Drop for Request<E> {
    fn drop(&mut self) {
        // The fetch result is already decided; a timed-out drain here can
        // only abandon the stack, never change the outcome.
        let _ = close_and_drain(&mut self.0);
    }
}

fn step(
    engine: &mut dyn Engine,
    operation: Operation,
    context: &OperationContext,
    clock: &dyn Clock,
) -> Result<Completion, FetchError> {
    context
        .remaining_at(clock.now())
        .map_err(|_| FetchError::Network)?;
    let state = engine.state();
    state.begin(operation)?;
    let call = ApiCall::try_new(state.clone())?;
    let result = engine.issue(operation);
    drop(call); // also runs before Request Drop if issue panics
    state.returned(result.is_ok());
    result?;
    loop {
        let remaining = context
            .remaining_at(clock.now())
            .map_err(|_| FetchError::Network)?;
        if let Some(event) = state.take() {
            return event;
        }
        engine.wait(remaining.min(Duration::from_millis(10)));
    }
}

pub(super) fn execute<E: Engine>(
    engine: E,
    context: &OperationContext,
    clock: &dyn Clock,
    max_bytes: usize,
) -> Result<Vec<u8>, FetchError> {
    let mut request = Request(engine);
    let result = (|| {
        step(&mut request.0, Operation::Send, context, clock)?;
        step(&mut request.0, Operation::Receive, context, clock)?;
        context
            .remaining_at(clock.now())
            .map_err(|_| FetchError::Network)?;
        let call = ApiCall::try_new(request.0.state())?;
        let status = request.0.status();
        drop(call);
        let status = status?;
        if status != 200 {
            return Err(FetchError::HttpStatus(status));
        }
        let mut body = Vec::new();
        loop {
            let Completion::Read(count) = step(&mut request.0, Operation::Read, context, clock)?
            else {
                return Err(FetchError::Network);
            };
            if count == 0 {
                return Ok(body);
            }
            if count > READ_CAPACITY || body.len().checked_add(count).is_none_or(|n| n > max_bytes)
            {
                return Err(FetchError::TooLarge);
            }
            body.extend_from_slice(&request.0.state().body(count)?);
        }
    })();
    let drained = close_and_drain(&mut request.0);
    context
        .remaining_at(clock.now())
        .map_err(|_| FetchError::Network)?;
    if !drained {
        // The close itself timed out and the stack was abandoned: record
        // the failure instead of reporting a fetch whose teardown wedged.
        return Err(FetchError::Network);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    #[test]
    fn token_allocator_refuses_zero_and_overflow_without_reusing_values() {
        let zero = AtomicUsize::new(0);
        assert_eq!(allocate_token(&zero), Err(FetchError::Network));
        assert_eq!(zero.load(Ordering::Relaxed), 0);
        let end = AtomicUsize::new(usize::MAX - 1);
        assert_eq!(allocate_token(&end), Ok(usize::MAX - 1));
        for _ in 0..2 {
            assert_eq!(allocate_token(&end), Err(FetchError::Network));
        }
        assert_eq!(end.load(Ordering::Relaxed), usize::MAX);
        let shared = Arc::new(AtomicUsize::new(1));
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let shared = shared.clone();
                std::thread::spawn(move || {
                    (0..100)
                        .map(|_| allocate_token(&shared).unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut values: Vec<_> = workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect();
        values.sort_unstable();
        assert_eq!(values, (1..=400).collect::<Vec<_>>());
    }

    struct TestClock(Mutex<Instant>);
    impl TestClock {
        fn new() -> Arc<Self> {
            Arc::new(Self(Mutex::new(Instant::now())))
        }
        fn advance(&self, d: Duration) {
            *self.0.lock().unwrap() += d;
        }
    }
    impl Clock for TestClock {
        fn now(&self) -> Instant {
            *self.0.lock().unwrap()
        }
        fn sleep(&self, d: Duration) {
            self.advance(d);
        }
    }
    struct Action {
        operation: Operation,
        event: Completion,
        body: Vec<u8>,
        delay: Duration,
        early: bool,
    }
    impl Action {
        fn new(operation: Operation, event: Completion) -> Self {
            Self {
                operation,
                event,
                body: Vec::new(),
                delay: Duration::ZERO,
                early: true,
            }
        }
        fn body(bytes: &[u8], delay: Duration) -> Self {
            Self {
                operation: Operation::Read,
                event: Completion::Read(bytes.len()),
                body: bytes.into(),
                delay,
                early: delay.is_zero(),
            }
        }
    }
    #[derive(Default)]
    struct Trace {
        issued: Vec<Operation>,
        closes: usize,
        waits_after_close: usize,
        waits_before_close: usize,
        retired: bool,
        early_was_blocked: usize,
    }
    struct Fake {
        state: Arc<State>,
        token: usize,
        clock: Arc<TestClock>,
        actions: VecDeque<Action>,
        pending: Option<Action>,
        trace: Arc<Mutex<Trace>>,
        close_started: bool,
        retired: bool,
        close_ticks: usize,
        status: u16,
        cancel: Option<(Operation, Arc<AtomicBool>)>,
        panic_on: Option<Operation>,
        fail_api: Option<Operation>,
        configured: bool,
    }
    impl Fake {
        fn new(clock: Arc<TestClock>) -> Self {
            let state = State::new();
            let token = register(state.clone()).unwrap();
            Self {
                state,
                token,
                clock,
                actions: VecDeque::new(),
                pending: None,
                trace: Arc::new(Mutex::new(Trace::default())),
                close_started: false,
                retired: false,
                close_ticks: 2,
                status: 200,
                cancel: None,
                panic_on: None,
                fail_api: None,
                configured: true,
            }
        }
        fn standard(clock: Arc<TestClock>) -> Self {
            let mut fake = Self::new(clock);
            fake.actions = [
                Action::new(Operation::Send, Completion::Sent),
                Action::new(Operation::Receive, Completion::Headers),
                Action::body(b"abc", Duration::ZERO),
                Action::body(b"", Duration::ZERO),
            ]
            .into();
            fake
        }
        fn deliver(&self, action: &Action) {
            if !action.body.is_empty() {
                assert!(action.body.len() <= READ_CAPACITY);
                // Fake external write before notifying Read completion.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        action.body.as_ptr(),
                        self.state.buffer_ptr(),
                        action.body.len(),
                    );
                }
            }
            unsafe {
                self.state.notify(action.event);
            }
        }
    }
    impl Engine for Fake {
        fn state(&self) -> Arc<State> {
            self.state.clone()
        }
        fn issue(&mut self, operation: Operation) -> Result<(), FetchError> {
            self.trace.lock().unwrap().issued.push(operation);
            if self.panic_on == Some(operation) {
                panic!("synthetic API unwind");
            }
            if self.fail_api == Some(operation) {
                return Err(FetchError::Network);
            }
            let action = self.actions.pop_front().expect("fixture action missing");
            assert_eq!(action.operation, operation);
            if self.cancel.as_ref().is_some_and(|(at, _)| *at == operation) {
                self.pending = Some(action);
            } else if action.early {
                self.deliver(&action);
                assert!(
                    self.state.take().is_none(),
                    "callback cannot finish before API return"
                );
                self.trace.lock().unwrap().early_was_blocked += 1;
            } else {
                self.pending = Some(action);
            }
            Ok(())
        }
        fn status(&mut self) -> Result<u16, FetchError> {
            Ok(self.status)
        }
        fn wait(&mut self, _: Duration) {
            if self.close_started {
                assert!(
                    lookup(self.token).is_some(),
                    "token must survive final callbacks"
                );
                self.trace.lock().unwrap().waits_after_close += 1;
                if let Some(action) = self.pending.take() {
                    self.deliver(&action);
                }
                self.close_ticks = self.close_ticks.saturating_sub(1);
                if self.close_ticks == 0 {
                    unsafe {
                        self.state.notify(Completion::Closing);
                    }
                }
            } else if let Some(action) = self.pending.take() {
                self.trace.lock().unwrap().waits_before_close += 1;
                if let Some((at, flag)) = &self.cancel {
                    if *at == action.operation {
                        assert!(!self.state.progress.lock().unwrap().in_api);
                        action_wait_cancel(flag);
                        self.pending = Some(action);
                        return;
                    }
                }
                self.clock.advance(action.delay);
                self.deliver(&action);
            } else {
                panic!("fake lost its completion event");
            }
        }
        fn close_once(&mut self) {
            if self.close_started {
                return;
            }
            assert!(
                !self.state.progress.lock().unwrap().in_api,
                "Close cannot overlap issuing API"
            );
            self.trace.lock().unwrap().closes += 1;
            self.close_started = true;
            if !self.configured {
                assert!(self.trace.lock().unwrap().issued.is_empty());
            }
        }
        fn expects_closing(&self) -> bool {
            self.configured
        }
        fn retired(&self) -> bool {
            self.retired
        }
        fn retire(&mut self) {
            unregister(self.token);
            self.retired = true;
            self.trace.lock().unwrap().retired = true;
        }
    }
    fn action_wait_cancel(flag: &AtomicBool) {
        flag.store(true, Ordering::SeqCst);
    }
    impl Drop for Fake {
        fn drop(&mut self) {
            close_and_drain(self);
        }
    }
    fn context(clock: &TestClock, budget: Duration) -> OperationContext {
        OperationContext::with_budget(budget, Arc::new(|| false)).capped(clock.now() + budget)
    }

    #[test]
    fn early_completions_still_wait_for_api_return_and_close_drains_last_callback() {
        let clock = TestClock::new();
        let fake = Fake::standard(clock.clone());
        let trace = fake.trace.clone();
        let token = fake.token;
        assert_eq!(
            execute(
                fake,
                &context(&clock, Duration::from_secs(1)),
                clock.as_ref(),
                3
            )
            .unwrap(),
            b"abc"
        );
        let trace = trace.lock().unwrap();
        assert_eq!(trace.early_was_blocked, 4);
        assert_eq!(trace.closes, 1);
        assert_eq!(trace.waits_after_close, 2);
        assert!(trace.retired);
        assert!(lookup(token).is_none());
    }
    #[test]
    fn send_receive_and_read_cancel_without_replay_and_keep_context_until_closed() {
        for operation in [Operation::Send, Operation::Receive, Operation::Read] {
            let clock = TestClock::new();
            let mut fake = Fake::standard(clock.clone());
            let trace = fake.trace.clone();
            let flag = Arc::new(AtomicBool::new(false));
            let observe = flag.clone();
            fake.cancel = Some((operation, flag));
            let context = OperationContext::with_budget(
                Duration::from_secs(1),
                Arc::new(move || observe.load(Ordering::SeqCst)),
            );
            assert_eq!(
                execute(fake, &context, clock.as_ref(), 100),
                Err(FetchError::Network)
            );
            let trace = trace.lock().unwrap();
            assert_eq!(
                trace.issued.iter().filter(|op| **op == operation).count(),
                1
            );
            assert_eq!(trace.closes, 1);
            assert_eq!(trace.waits_before_close, 1);
            assert!(trace.retired);
        }
    }
    #[test]
    fn slow_body_cannot_reset_the_aggregate_budget() {
        let clock = TestClock::new();
        let mut fake = Fake::standard(clock.clone());
        let trace = fake.trace.clone();
        fake.actions = [
            Action::new(Operation::Send, Completion::Sent),
            Action::new(Operation::Receive, Completion::Headers),
            Action::body(b"a", Duration::from_millis(30)),
            Action::body(b"b", Duration::from_millis(30)),
            Action::body(b"c", Duration::from_millis(30)),
            Action::body(b"", Duration::ZERO),
        ]
        .into();
        assert_eq!(
            execute(
                fake,
                &context(&clock, Duration::from_millis(70)),
                clock.as_ref(),
                100
            ),
            Err(FetchError::Network)
        );
        assert_eq!(
            trace
                .lock()
                .unwrap()
                .issued
                .iter()
                .filter(|op| **op == Operation::Read)
                .count(),
            3
        );
    }
    #[test]
    fn error_status_size_and_api_failures_all_close_and_retire() {
        for mode in ["status", "size", "send", "receive", "read"] {
            let clock = TestClock::new();
            let mut fake = Fake::standard(clock.clone());
            let trace = fake.trace.clone();
            if mode == "status" {
                fake.status = 503;
            }
            fake.fail_api = match mode {
                "send" => Some(Operation::Send),
                "receive" => Some(Operation::Receive),
                "read" => Some(Operation::Read),
                _ => None,
            };
            let expected = match mode {
                "status" => FetchError::HttpStatus(503),
                "size" => FetchError::TooLarge,
                _ => FetchError::Network,
            };
            assert_eq!(
                execute(
                    fake,
                    &context(&clock, Duration::from_secs(1)),
                    clock.as_ref(),
                    if mode == "size" { 2 } else { 100 }
                ),
                Err(expected)
            );
            let trace = trace.lock().unwrap();
            assert_eq!(trace.closes, 1);
            assert!(trace.retired);
        }
    }
    #[test]
    fn failed_callbacks_at_every_stage_close_and_drain() {
        for operation in [Operation::Send, Operation::Receive, Operation::Read] {
            let clock = TestClock::new();
            let mut fake = Fake::standard(clock.clone());
            let trace = fake.trace.clone();
            fake.actions
                .iter_mut()
                .find(|a| a.operation == operation)
                .unwrap()
                .event = Completion::Failed;
            assert_eq!(
                execute(
                    fake,
                    &context(&clock, Duration::from_secs(1)),
                    clock.as_ref(),
                    100
                ),
                Err(FetchError::Network)
            );
            let trace = trace.lock().unwrap();
            assert_eq!(trace.closes, 1);
            assert!(trace.retired);
        }
    }
    #[test]
    fn api_unwind_closes_after_api_guard_and_drains_before_context_release() {
        for operation in [Operation::Send, Operation::Receive, Operation::Read] {
            let clock = TestClock::new();
            let mut fake = Fake::standard(clock.clone());
            let trace = fake.trace.clone();
            let token = fake.token;
            fake.panic_on = Some(operation);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                execute(
                    fake,
                    &context(&clock, Duration::from_secs(1)),
                    clock.as_ref(),
                    100,
                )
            }));
            assert!(result.is_err());
            let trace = trace.lock().unwrap();
            assert_eq!(trace.closes, 1);
            assert_eq!(trace.waits_after_close, 2);
            assert!(lookup(token).is_none());
        }
    }
    #[test]
    fn paused_callback_arc_survives_token_retirement_and_tokens_never_repeat() {
        let clock = TestClock::new();
        let fake = Fake::standard(clock.clone());
        let token = fake.token;
        let weak = Arc::downgrade(&fake.state);
        let (acquired_tx, acquired) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        let paused = std::thread::spawn(move || {
            let callback = lookup(token).unwrap();
            acquired_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            unsafe {
                callback.notify(Completion::Failed);
            }
        });
        acquired.recv().unwrap();
        assert!(execute(
            fake,
            &context(&clock, Duration::from_secs(1)),
            clock.as_ref(),
            100
        )
        .is_ok());
        assert!(lookup(token).is_none());
        assert!(weak.upgrade().is_some());
        release.send(()).unwrap();
        paused.join().unwrap(); // late callback saw a closed state through Arc
        assert!(weak.upgrade().is_none());
        let next = register(State::new()).unwrap();
        assert!(next > token && next != 0);
        unregister(next);
    }
    #[test]
    fn initialization_without_callback_or_io_does_not_wait_for_a_nonexistent_event() {
        let clock = TestClock::new();
        let mut fake = Fake::new(clock);
        let trace = fake.trace.clone();
        let token = fake.token;
        fake.configured = false;
        drop(fake);
        let trace = trace.lock().unwrap();
        assert_eq!(trace.closes, 1);
        assert_eq!(trace.waits_after_close, 0);
        assert!(lookup(token).is_none());
    }
}
