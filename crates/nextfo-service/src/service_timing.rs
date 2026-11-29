//! Private finite diagnostic. No runtime switch or wire/API is added.
#![cfg_attr(not(windows), allow(dead_code))]
use crate::authz::CallerIdentity;
use crate::protocol::{Request, Response, ResponseLine};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::sync::{Mutex, OnceLock};

pub(crate) fn startup_gate<T>(enabled: bool, run: impl FnOnce() -> T) -> Option<T> {
    enabled.then(run)
}
pub(crate) fn candidate_build() -> bool {
    matches!(option_env!("NEXTFO_SERVICE_TIMING_CANDIDATE"), Some("1"))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Control {
    pub v: u8,
    pub marker: String,
    pub candidate_sha256: String,
    pub caller_sid: String,
    pub expires_unix_ms: u64,
}
impl Control {
    pub fn valid(&self, now: u64) -> bool {
        self.v == 1
            && self.marker.len() == 32
            && self.marker.bytes().all(|b| b.is_ascii_hexdigit())
            && self.candidate_sha256.len() == 64
            && self.candidate_sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && crate::authz::sanitize_sid(&self.caller_sid) != "unknown"
            && self
                .caller_sid
                .split('-')
                .skip(1)
                .all(|p| !p.is_empty() && p.parse::<u64>().is_ok())
            && self.expires_unix_ms > now
            && self.expires_unix_ms - now <= 900_000
    }
    fn role(&self, name: &str, caller: Option<&CallerIdentity>) -> Option<usize> {
        if caller?.sid != self.caller_sid {
            return None;
        }
        let rest = name.strip_prefix("nextfo-status-timing-v1:")?;
        let (marker, role) = rest.split_once(':')?;
        if marker != self.marker {
            return None;
        }
        match role {
            "A" => Some(0),
            "B" => Some(1),
            _ => None,
        }
    }
}
fn conservative_window(
    expiry: u64,
    utc_before: u64,
    utc_after: u64,
    qpc_before: u64,
    qpc_after: u64,
    frequency: u64,
) -> Option<(u64, u64)> {
    if utc_after < utc_before || expiry <= utc_after || qpc_after < qpc_before || frequency == 0 {
        return None;
    }
    let ticks = frequency.checked_mul((expiry - utc_after).min(120_000))? / 1000;
    (ticks > 0 && qpc_before.checked_add(ticks).is_some()).then_some((qpc_before, ticks))
}
fn publish_ready(ready: impl FnOnce() -> bool, activate: impl FnOnce() -> bool) -> bool {
    ready() && activate()
}
#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct Identity {
    pub is_system: Option<bool>,
    pub elevated: Option<bool>,
    pub error: Option<u32>,
}
#[derive(Clone, Copy, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ThreadState {
    None,
    Present,
    #[default]
    QueryError,
}
#[derive(Clone, Copy, Default, Serialize)]
pub(crate) struct Tokens {
    pub process: Identity,
    pub thread_state: ThreadState,
    pub thread: Identity,
    pub thread_error: Option<u32>,
}
impl Tokens {
    pub fn effective_system(self) -> Option<bool> {
        match self.thread_state {
            ThreadState::None => {
                if self.process.error.is_none() {
                    self.process.is_system
                } else {
                    None
                }
            }
            ThreadState::Present => {
                if self.thread.error.is_none() {
                    self.thread.is_system
                } else {
                    None
                }
            }
            ThreadState::QueryError => None,
        }
    }
}
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Failure {
    Clock,
    Expired,
    Duplicate,
    Nested,
    Incomplete,
    Send,
    Guard,
    TokenUnknown,
    Publication,
    SelectionRejected,
    Poisoned,
}
#[derive(Clone, Default, Serialize)]
struct Row {
    role: u8,
    points: [Option<u64>; 9],
    guard_calls: u8,
    native_rc: Option<u32>,
    token_before: Option<Tokens>,
    token_after: Option<Tokens>,
    effective_before: Option<bool>,
    effective_after: Option<bool>,
    guard_ok: Option<bool>,
    send_ok: Option<bool>,
    complete: bool,
}
#[derive(Serialize)]
struct Report {
    schema: u8,
    process_id: u32,
    process_creation: Option<u64>,
    start_qpc: u64,
    window_ticks: u64,
    candidate_sha256: String,
    control_digest: String,
    frequency: u64,
    rows: [Option<Row>; 2],
    first_failure: Option<Failure>,
    worker_joined: bool,
    core_cleaned: bool,
}
pub(crate) struct Capture {
    process_id: u32,
    process_creation: Option<u64>,
    control: Control,
    control_digest: String,
    frequency: u64,
    start: u64,
    window_ticks: u64,
    rows: [Option<Row>; 2],
    failure: Option<Failure>,
}
impl Capture {
    pub fn new(control: Control, frequency: u64, start: u64, remaining_ms: u64) -> Option<Self> {
        let window_ticks = frequency.checked_mul(remaining_ms.min(120_000))? / 1000;
        (frequency > 0 && window_ticks > 0 && start.checked_add(window_ticks).is_some()).then_some(
            Self {
                control,
                process_id: 0,
                process_creation: None,
                control_digest: String::new(),
                frequency,
                start,
                window_ticks,
                rows: [None, None],
                failure: None,
            },
        )
    }
    fn fail(&mut self, f: Failure) {
        if self.failure.is_none() {
            self.failure = Some(f);
        }
    }
    fn reserve(&mut self, role: usize, tick: Option<u64>) -> bool {
        let Some(tick) = tick else {
            self.fail(Failure::Clock);
            return false;
        };
        if tick < self.start || tick - self.start > self.window_ticks {
            self.fail(Failure::Expired);
            return false;
        }
        if role >= 2 || self.rows[role].is_some() {
            self.fail(Failure::Duplicate);
            return false;
        }
        let mut row = Row {
            role: role as u8,
            ..Row::default()
        };
        row.points[0] = Some(tick);
        self.rows[role] = Some(row);
        true
    }
    fn point(&mut self, role: usize, index: usize, tick: Option<u64>) {
        let Some(row) = self.rows.get_mut(role).and_then(Option::as_mut) else {
            self.fail(Failure::Incomplete);
            return;
        };
        if tick.is_none() {
            self.fail(Failure::Clock);
            return;
        }
        if row.points[index].is_some() {
            self.fail(Failure::Duplicate);
            return;
        }
        row.points[index] = tick;
    }
    fn output(&mut self, worker_joined: bool, core_cleaned: bool) -> Option<Vec<u8>> {
        if !worker_joined
            || !core_cleaned
            || self
                .rows
                .iter()
                .any(|r| r.as_ref().is_none_or(|r| !r.complete || r.guard_calls != 1))
        {
            self.fail(Failure::Incomplete);
        }
        let ordered = [0, 1, 2, 5, 6, 3, 4, 7, 8];
        if self.rows.iter().flatten().any(|row| {
            ordered.windows(2).any(|w| {
                row.points[w[0]]
                    .zip(row.points[w[1]])
                    .is_none_or(|(a, z)| a > z)
            })
        }) {
            self.fail(Failure::Clock);
        }
        let bytes = serde_json::to_vec(&Report {
            schema: 1,
            process_id: self.process_id,
            process_creation: self.process_creation,
            start_qpc: self.start,
            window_ticks: self.window_ticks,
            candidate_sha256: self.control.candidate_sha256.clone(),
            control_digest: self.control_digest.clone(),
            frequency: self.frequency,
            rows: self.rows.clone(),
            first_failure: self.failure,
            worker_joined,
            core_cleaned,
        })
        .ok()?;
        (bytes.len() <= 16 * 1024).then_some(bytes)
    }
}
static CAPTURE: OnceLock<Mutex<Capture>> = OnceLock::new();
thread_local! {static ROLE:Cell<Option<usize>>=const{Cell::new(None)};}
fn capture() -> Option<&'static Mutex<Capture>> {
    if !candidate_build() {
        return None;
    }
    CAPTURE.get()
}
#[cfg(test)]
thread_local! {
    static FAKE_ACTIVE:Cell<bool>=const{Cell::new(false)};
    static FAKE:std::cell::RefCell<Option<Capture>>=const{std::cell::RefCell::new(None)};
    static FAKE_TICK:Cell<u64>=const{Cell::new(100)};
    static FAKE_TOKEN_CALLS:Cell<usize>=const{Cell::new(0)};
    static FAKE_TOKENS:Cell<Tokens>=const{Cell::new(Tokens{process:Identity{is_system:Some(true),elevated:Some(true),error:None},thread_state:ThreadState::None,thread:Identity{is_system:None,elevated:None,error:None},thread_error:None})};
}
fn available() -> bool {
    #[cfg(test)]
    if FAKE.with(|f| f.borrow().is_some()) {
        return true;
    }
    capture().is_some()
}
fn update<T>(f: impl FnOnce(&mut Capture) -> T) -> Option<T> {
    #[cfg(test)]
    if FAKE.with(|c| c.borrow().is_some()) {
        return FAKE.with(|c| Some(f(c.borrow_mut().as_mut().expect("scoped fake"))));
    }
    let mutex = capture()?;
    let mut c = mutex.lock().unwrap_or_else(|p| {
        let mut c = p.into_inner();
        c.fail(Failure::Poisoned);
        c
    });
    Some(f(&mut c))
}
#[cfg(windows)]
fn now() -> Option<u64> {
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
    }
    #[cfg(test)]
    if let Some(tick) = fake_now() {
        return Some(tick);
    }
    let mut value = 0i64;
    // SAFETY: valid scalar output; no pointer retained.
    (unsafe { QueryPerformanceCounter(&mut value) } != 0 && value >= 0).then_some(value as u64)
}
#[cfg(not(windows))]
fn now() -> Option<u64> {
    #[cfg(test)]
    if let Some(tick) = fake_now() {
        return Some(tick);
    }
    None
}
#[cfg(test)]
fn fake_now() -> Option<u64> {
    FAKE_ACTIVE.with(|active| {
        active.get().then(|| {
            FAKE_TICK.with(|tick| {
                let now = tick.get() + 1;
                tick.set(now);
                now
            })
        })
    })
}
fn token_sample() -> Tokens {
    #[cfg(test)]
    if FAKE.with(|f| f.borrow().is_some()) {
        FAKE_TOKEN_CALLS.with(|c| c.set(c.get() + 1));
        return FAKE_TOKENS.with(Cell::get);
    }
    #[cfg(windows)]
    {
        crate::windows::pipe::timing_tokens()
    }
    #[cfg(not(windows))]
    {
        Tokens::default()
    }
}
#[derive(Default)]
pub(crate) struct ConnectionTag {
    role: Option<usize>,
}
impl ConnectionTag {
    pub fn hello_candidate(&self, req: &Request, caller: Option<&CallerIdentity>) -> Option<usize> {
        if !available() {
            return None;
        }
        if let Request::Hello { client, .. } = req {
            if !client.starts_with("nextfo-status-timing-v1:") {
                return None;
            }
            update(|c| {
                let role = c.control.role(client, caller);
                if role.is_none() {
                    c.fail(Failure::SelectionRejected);
                }
                role
            })
            .flatten()
        } else {
            None
        }
    }
    pub fn after_hello(&mut self, role: Option<usize>, line: &ResponseLine) {
        if matches!(line.result, Some(Response::Hello { .. })) {
            self.role = role;
        }
    }
    pub fn status(&self, req: &Request) -> Option<RequestScope> {
        if !matches!(req, Request::Status) {
            return None;
        }
        let role = self.role?;
        if ROLE.with(Cell::get).is_some() {
            update(|c| c.fail(Failure::Nested));
            return None;
        }
        if !update(|c| c.reserve(role, now())).unwrap_or(false) {
            return None;
        }
        ROLE.with(|r| r.set(Some(role)));
        Some(RequestScope {
            role,
            finished: false,
        })
    }
}
fn point(index: usize) {
    if let Some(role) = ROLE.with(Cell::get) {
        update(|c| c.point(role, index, now()));
    }
}
pub(crate) fn handler_end() {
    point(3);
}
pub(crate) fn lock_released() {
    point(4);
}
pub(crate) fn lock_wait() {
    point(1);
}
pub(crate) fn lock_acquired() {
    point(2);
}
pub(crate) struct RequestScope {
    role: usize,
    finished: bool,
}
impl RequestScope {
    pub fn sending(&self) {
        point(7);
    }
    pub fn finish(mut self, ok: bool) {
        point(8);
        update(|c| {
            if !ok {
                c.fail(Failure::Send);
            }
            if let Some(r) = c.rows[self.role].as_mut() {
                r.send_ok = Some(ok);
                r.complete = true;
            }
        });
        self.finished = true;
    }
}
impl Drop for RequestScope {
    fn drop(&mut self) {
        if !self.finished {
            update(|c| c.fail(Failure::Incomplete));
        }
        ROLE.with(|r| r.set(None));
    }
}
pub(crate) fn guard<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let Some(role) = ROLE.with(Cell::get) else {
        return run();
    };
    let before = token_sample();
    point(5);
    let result = run();
    point(6);
    let after = token_sample();
    update(|c| {
        if !result.is_ok() {
            c.fail(Failure::Guard);
        }
        if before.process.is_system.is_none()
            || after.process.is_system.is_none()
            || before.effective_system().is_none()
            || after.effective_system().is_none()
        {
            c.fail(Failure::TokenUnknown);
        }
        if let Some(row) = c.rows[role].as_mut() {
            row.guard_calls = row.guard_calls.saturating_add(1);
            row.guard_ok = Some(result.is_ok());
            row.effective_before = before.effective_system();
            row.effective_after = after.effective_system();
            row.token_before = Some(before);
            row.token_after = Some(after);
        }
    });
    result
}
pub(crate) fn observe_native<T>(result: &Result<T, nextfo_guard::GuardError>) {
    if let Some(role) = ROLE.with(Cell::get) {
        update(|c| {
            if let Some(row) = c.rows[role].as_mut() {
                if let Err(nextfo_guard::GuardError::Wfp { code, .. }) = result {
                    row.native_rc = Some(*code);
                }
            }
        });
    }
}
#[cfg(windows)]
#[path = "windows/service_timing_io.rs"]
mod native;
#[cfg(windows)]
pub(crate) use native::{initialize, publish};

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    fn control() -> Control {
        Control {
            v: 1,
            marker: "a".repeat(32),
            candidate_sha256: "b".repeat(64),
            caller_sid: "S-1-5-21-1-2-3-1000".into(),
            expires_unix_ms: 60_000,
        }
    }
    fn caller() -> CallerIdentity {
        CallerIdentity {
            sid: control().caller_sid,
            is_admin_member: false,
            is_elevated: false,
        }
    }
    fn capture_fake() -> Capture {
        Capture::new(control(), 1000, 100, 10_000).unwrap()
    }
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ROLE.with(|r| r.set(None));
            FAKE_ACTIVE.with(|active| active.set(false));
            FAKE.with(|f| f.borrow_mut().take());
        }
    }
    fn scoped(run: impl FnOnce()) {
        FAKE.with(|f| *f.borrow_mut() = Some(capture_fake()));
        FAKE_ACTIVE.with(|active| active.set(true));
        FAKE_TICK.with(|t| t.set(100));
        FAKE_TOKEN_CALLS.with(|t| t.set(0));
        let _reset = Reset;
        run();
    }
    fn tag(role: &str) -> ConnectionTag {
        let mut tag = ConnectionTag::default();
        let req = Request::Hello {
            version: crate::protocol::PROTOCOL_VERSION,
            client: format!("nextfo-status-timing-v1:{}:{role}", control().marker),
        };
        let role = tag.hello_candidate(&req, Some(&caller()));
        assert!(tag.status(&Request::Status).is_none()); // tentative Hello cannot arm
        tag.after_hello(
            role,
            &ResponseLine::ok(
                1,
                Response::Hello {
                    server: "synthetic".into(),
                    version: crate::protocol::PROTOCOL_VERSION,
                },
            ),
        );
        tag
    }
    #[test]
    fn disabled_gate_has_zero_io_clock_token_actions() {
        let count = Cell::new(0);
        assert_eq!(
            startup_gate(false, || {
                count.set(count.get() + 1);
                42
            }),
            None
        );
        assert_eq!(count.get(), 0);
        if option_env!("NEXTFO_SERVICE_TIMING_CANDIDATE").is_none() {
            assert!(!candidate_build());
        }
        let calls = Cell::new(0);
        assert_eq!(
            guard(|| {
                calls.set(calls.get() + 1);
                Ok::<_, String>(7)
            }),
            Ok(7)
        );
        assert_eq!(calls.get(), 1);
        assert!(ConnectionTag::default().status(&Request::Status).is_none());
    }
    #[test]
    fn invalid_control_expiry_and_failed_readiness_never_activate() {
        let mut c = control();
        assert!(c.valid(1000));
        c.caller_sid = "S-1---".into();
        assert!(!c.valid(1000));
        c = control();
        c.marker = "PRIVATE_URL".into();
        assert!(!c.valid(1000));
        assert!(!control().valid(60_000));
        assert_eq!(conservative_window(2000, 1000, 2000, 10, 11, 1000), None); // expired during hash
        assert_eq!(
            conservative_window(2000, 1000, 1500, 10, 11, 1000),
            Some((10, 500))
        );
        assert_eq!(conservative_window(2000, 1500, 1000, 10, 11, 1000), None);
        let activated = Cell::new(0);
        assert!(!publish_ready(
            || false,
            || {
                activated.set(1);
                true
            }
        ));
        assert_eq!(activated.get(), 0);
        assert!(publish_ready(
            || true,
            || {
                activated.set(2);
                true
            }
        ));
        assert_eq!(activated.get(), 2);
    }
    #[test]
    fn two_selected_scopes_call_backend_once_each_and_preserve_native_code() {
        scoped(|| {
            let calls = Cell::new(0);
            for role in ["A", "B"] {
                let tag = tag(role);
                let scope = tag.status(&Request::Status).unwrap();
                lock_wait();
                lock_acquired();
                let result = guard(|| {
                    calls.set(calls.get() + 1);
                    let native: Result<(), nextfo_guard::GuardError> = if role == "A" {
                        Ok(())
                    } else {
                        Err(nextfo_guard::GuardError::Wfp {
                            op: "SECRET_NATIVE_TEXT",
                            code: 5,
                        })
                    };
                    observe_native(&native);
                    native.map_err(|_| "SECRET_ERROR".into())
                });
                assert_eq!(result.is_ok(), role == "A");
                handler_end();
                lock_released();
                scope.sending();
                scope.finish(true);
            }
            assert_eq!(calls.get(), 2);
            assert_eq!(FAKE_TOKEN_CALLS.with(Cell::get), 4);
            let bytes = update(|c| c.output(true, true).unwrap()).unwrap();
            let text = String::from_utf8(bytes).unwrap();
            assert!(!text.contains("SECRET"));
            assert!(!text.contains(&control().marker));
            assert!(!text.contains(&control().caller_sid));
            let value: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(value["rows"][1]["native_rc"], 5);
            assert_eq!(value["first_failure"], "guard");
            assert_eq!(value["rows"][0]["guard_calls"], 1);
        });
    }
    #[test]
    fn wrong_caller_marker_duplicate_and_expiry_cannot_create_extra_slots() {
        scoped(|| {
            let mut wrong = caller();
            wrong.sid = "S-1-5-21-9".into();
            let req = Request::Hello {
                version: 2,
                client: format!("nextfo-status-timing-v1:{}:A", control().marker),
            };
            assert!(ConnectionTag::default()
                .hello_candidate(&req, Some(&wrong))
                .is_none());
            let tag = tag("A");
            let scope = tag.status(&Request::Status).unwrap();
            drop(scope);
            assert!(tag.status(&Request::Status).is_none());
            assert_eq!(update(|c| c.rows.iter().flatten().count()), Some(1));
            let mut c = capture_fake();
            assert!(!c.reserve(0, Some(20_000)));
            assert!(!c.reserve(0, None));
            assert!(matches!(c.failure, Some(Failure::Expired)));
        });
    }
    #[test]
    fn stop_incomplete_and_send_failure_are_sticky_and_distinct() {
        scoped(|| {
            let a = tag("A");
            drop(a.status(&Request::Status).unwrap());
            assert!(matches!(
                update(|c| c.failure).flatten(),
                Some(Failure::Incomplete)
            ));
            let b = tag("B");
            let scope = b.status(&Request::Status).unwrap();
            lock_wait();
            lock_acquired();
            let _ = guard(|| Ok::<_, String>(()));
            handler_end();
            lock_released();
            scope.sending();
            scope.finish(false);
            assert!(matches!(
                update(|c| c.failure).flatten(),
                Some(Failure::Incomplete)
            ));
            assert_eq!(
                update(|c| c.rows[1].as_ref().unwrap().send_ok),
                Some(Some(false))
            );
        });
        scoped(|| {
            let t = tag("A");
            let s = t.status(&Request::Status).unwrap();
            s.sending();
            s.finish(false);
            assert!(matches!(
                update(|c| c.failure).flatten(),
                Some(Failure::Send)
            ));
        });
    }
    #[test]
    fn token_none_query_denied_and_present_have_different_effective_identity() {
        let system = Identity {
            is_system: Some(true),
            elevated: Some(true),
            error: None,
        };
        let mut t = Tokens {
            process: system,
            thread_state: ThreadState::None,
            ..Tokens::default()
        };
        assert_eq!(t.effective_system(), Some(true));
        t.thread_state = ThreadState::QueryError;
        t.thread_error = Some(5);
        assert_eq!(t.effective_system(), None);
        t.thread_state = ThreadState::Present;
        t.thread = Identity {
            is_system: Some(false),
            ..system
        };
        assert_eq!(t.effective_system(), Some(false));
        t.thread.error = Some(5);
        assert_eq!(t.effective_system(), None);
    }
    #[test]
    fn clock_order_bounds_and_incomplete_publication_fail_without_raw_data() {
        let mut c = capture_fake();
        assert!(c.reserve(0, Some(101)));
        c.point(0, 1, None);
        let bytes = c.output(false, false).unwrap();
        assert!(bytes.len() < 16384);
        assert!(matches!(c.failure, Some(Failure::Clock)));
        assert!(Capture::new(control(), u64::MAX, 100, 120_000).is_none());
        assert!(conservative_window(10000, 1, 2, u64::MAX, 0, 1000).is_none());
    }
    fn framed(
        role: Option<&str>,
        writer: &mut impl std::io::Write,
        calls: &Cell<usize>,
    ) -> std::io::Result<()> {
        use crate::core::{GuardBackend, ServiceCore, UnlockSummary};
        use crate::protocol::{encode_request, GuardSummary, RequestLine};
        struct Traced<'a>(&'a Cell<usize>);
        impl GuardBackend for Traced<'_> {
            fn status(&mut self) -> Result<GuardSummary, String> {
                guard(|| {
                    self.0.set(self.0.get() + 1);
                    Ok(GuardSummary {
                        provider_present: false,
                        sublayer_present: false,
                        permit_filters: 0,
                        block_filters: 0,
                    })
                })
            }
            fn unlock(&mut self) -> Result<UnlockSummary, String> {
                panic!("no control in readonly fixture")
            }
        }
        let name = role.map_or_else(
            || "ordinary-ui".into(),
            |role| format!("nextfo-status-timing-v1:{}:{role}", control().marker),
        );
        let input = encode_request(&RequestLine::new(
            1,
            Request::Hello {
                version: crate::protocol::PROTOCOL_VERSION,
                client: name,
            },
        )) + &encode_request(&RequestLine::new(2, Request::Status));
        let core = Mutex::new(ServiceCore::new(
            Traced(calls),
            crate::core::fakes::FakeSession::default(),
        ));
        crate::server::serve_connection(
            &core,
            std::io::Cursor::new(input.into_bytes()),
            writer,
            || Some(caller()),
        )
    }
    #[test]
    fn real_framing_captures_two_marked_statuses_and_unmarked_has_no_probe_work() {
        scoped(|| {
            let calls = Cell::new(0);
            let mut output = Vec::new();
            framed(None, &mut output, &calls).unwrap();
            assert_eq!(calls.get(), 1);
            assert_eq!(FAKE_TICK.with(Cell::get), 100);
            assert_eq!(FAKE_TOKEN_CALLS.with(Cell::get), 0);
            assert_eq!(update(|c| c.rows.iter().flatten().count()), Some(0));
            for role in ["A", "B"] {
                framed(Some(role), &mut output, &calls).unwrap();
            }
            assert_eq!(calls.get(), 3);
            assert_eq!(FAKE_TOKEN_CALLS.with(Cell::get), 4);
            let bytes = update(|c| c.output(true, true).unwrap()).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert!(value["first_failure"].is_null());
            for row in value["rows"].as_array().unwrap() {
                assert_eq!(row["guard_calls"], 1);
                assert_eq!(row["complete"], true);
            }
        });
    }
    #[test]
    fn real_framing_writer_error_keeps_incomplete_send_fact() {
        scoped(|| {
            struct Broken {
                writes: usize,
            }
            impl std::io::Write for Broken {
                fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                    self.writes += 1;
                    if self.writes > 1 {
                        Err(std::io::ErrorKind::BrokenPipe.into())
                    } else {
                        Ok(b.len())
                    }
                }
                fn flush(&mut self) -> std::io::Result<()> {
                    Ok(())
                }
            }
            let calls = Cell::new(0);
            assert!(framed(Some("A"), &mut Broken { writes: 0 }, &calls).is_err());
            assert_eq!(calls.get(), 1);
            assert!(matches!(
                update(|c| c.failure).flatten(),
                Some(Failure::Send)
            ));
            assert_eq!(
                update(|c| c.rows[0].as_ref().unwrap().send_ok),
                Some(Some(false))
            );
        });
    }
}
