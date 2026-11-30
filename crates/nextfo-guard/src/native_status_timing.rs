//! Fixed RAM capture. The standalone native entry remains test-only, ignored and gated.
#![cfg_attr(not(windows), allow(dead_code))]
#[cfg(test)]
use crate::engine::GuardError;
use std::cell::{Cell, RefCell};
use std::marker::PhantomData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub(super) enum Stage {
    EngineOpen,
    ProviderLookup,
    SublayerLookup,
    EnumCreate,
    EnumBatches,
    FilterProjection,
    EnumDestroy,
    EngineClose,
    MemoryFree,
    StatusTotal,
}
impl Stage {
    const ALL: [Self; 10] = [
        Self::EngineOpen,
        Self::ProviderLookup,
        Self::SublayerLookup,
        Self::EnumCreate,
        Self::EnumBatches,
        Self::FilterProjection,
        Self::EnumDestroy,
        Self::EngineClose,
        Self::MemoryFree,
        Self::StatusTotal,
    ];
    #[cfg(test)]
    fn text(self) -> &'static str {
        match self {
            Self::EngineOpen => "engine_open",
            Self::ProviderLookup => "provider_lookup",
            Self::SublayerLookup => "sublayer_lookup",
            Self::EnumCreate => "enum_create",
            Self::EnumBatches => "enum_batches",
            Self::FilterProjection => "filter_projection",
            Self::EnumDestroy => "enum_destroy",
            Self::EngineClose => "engine_close",
            Self::MemoryFree => "memory_free",
            Self::StatusTotal => "status_total",
        }
    }
}
#[derive(Clone, Copy, Default)]
struct Slot {
    calls: u64,
    ticks: u64,
    invalid_clock: u64,
    returned: u64,
    rc_samples: u64,
    last_rc: Option<u32>,
    first_nonzero_rc: Option<u32>,
    saturated: bool,
}
fn add(target: &mut u64, value: u64, saturated: &mut bool) {
    if let Some(sum) = target.checked_add(value) {
        *target = sum;
    } else {
        *target = u64::MAX;
        *saturated = true;
    }
}
impl Slot {
    fn record(&mut self, start: Option<u64>, end: Option<u64>, rc: Option<u32>, returned: u64) {
        add(&mut self.calls, 1, &mut self.saturated);
        match start.zip(end).and_then(|(a, z)| z.checked_sub(a)) {
            Some(ticks) => add(&mut self.ticks, ticks, &mut self.saturated),
            None => add(&mut self.invalid_clock, 1, &mut self.saturated),
        }
        add(&mut self.returned, returned, &mut self.saturated);
        if let Some(rc) = rc {
            add(&mut self.rc_samples, 1, &mut self.saturated);
            self.last_rc = Some(rc);
            if rc != 0 && self.first_nonzero_rc.is_none() {
                self.first_nonzero_rc = Some(rc);
            }
        }
    }
}
/// Fixed failure of capture, independent of the original native/business result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimingFailure {
    Busy,
    Borrow,
    Clock,
    Incomplete,
}
/// One aggregate in the fixed stage order documented on StatusTiming.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StageTiming {
    pub calls: u64,
    pub elapsed_ticks: Option<u64>,
    pub invalid_clock: u64,
    pub returned_objects: u64,
    pub rc_samples: u64,
    pub last_rc: Option<u32>,
    pub first_nonzero_rc: Option<u32>,
    pub saturated: bool,
}
/// Numeric-only DTO, without serde or raw native payloads. Stages, in order:
/// engine_open, provider_lookup, sublayer_lookup, enum_create, enum_batches,
/// filter_projection, enum_destroy, engine_close, memory_free, status_total.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusTiming {
    pub frequency: u64,
    pub measurement_complete: bool,
    pub failure: Option<TimingFailure>,
    pub stages: [StageTiming; 10],
    pub cleanup_nonzero_observed: bool,
}
impl StatusTiming {
    fn unavailable(frequency: u64, failure: TimingFailure) -> Self {
        Self {
            frequency,
            measurement_complete: false,
            failure: Some(failure),
            stages: [StageTiming::default(); 10],
            cleanup_nonzero_observed: false,
        }
    }
}
struct Capture {
    frequency: u64,
    slots: [Slot; 10],
    clock: fn() -> Option<u64>,
    last_tick: Option<u64>,
    clock_nonmonotonic: bool,
    failure: Option<TimingFailure>,
}
impl Capture {
    fn new(frequency: u64, clock: fn() -> Option<u64>) -> Self {
        Self {
            frequency,
            slots: [Slot::default(); 10],
            clock,
            last_tick: None,
            clock_nonmonotonic: false,
            failure: None,
        }
    }
    fn sample(&mut self) -> Option<u64> {
        let tick = (self.clock)();
        if tick
            .zip(self.last_tick)
            .is_some_and(|(now, previous)| now < previous)
        {
            self.clock_nonmonotonic = true;
            return None;
        }
        if let Some(tick) = tick {
            self.last_tick = Some(tick);
        }
        tick
    }
    fn cleanup_nonzero_observed(&self) -> bool {
        [Stage::EnumDestroy, Stage::EngineClose]
            .into_iter()
            .any(|stage| self.slots[stage as usize].first_nonzero_rc.is_some())
    }
    fn valid(&self) -> bool {
        self.failure.is_none()
            && self.frequency > 0
            && !self.clock_nonmonotonic
            && self
                .slots
                .iter()
                .all(|s| s.invalid_clock == 0 && !s.saturated)
            && self.slots[Stage::StatusTotal as usize].calls == 1
    }
    fn summary(&self) -> StatusTiming {
        let stages = Stage::ALL.map(|stage| {
            let s = self.slots[stage as usize];
            StageTiming {
                calls: s.calls,
                elapsed_ticks: (s.calls > 0 && s.invalid_clock == 0 && !s.saturated)
                    .then_some(s.ticks),
                invalid_clock: s.invalid_clock,
                returned_objects: s.returned,
                rc_samples: s.rc_samples,
                last_rc: s.last_rc,
                first_nonzero_rc: s.first_nonzero_rc,
                saturated: s.saturated,
            }
        });
        let failure = self.failure.or_else(|| {
            if self.frequency == 0
                || self.clock_nonmonotonic
                || self
                    .slots
                    .iter()
                    .any(|s| s.invalid_clock > 0 || s.saturated)
            {
                Some(TimingFailure::Clock)
            } else if self.slots[Stage::StatusTotal as usize].calls != 1 {
                Some(TimingFailure::Incomplete)
            } else {
                None
            }
        });
        StatusTiming {
            frequency: self.frequency,
            measurement_complete: self.valid(),
            failure,
            stages,
            cleanup_nonzero_observed: self.cleanup_nonzero_observed(),
        }
    }
    #[cfg(test)]
    fn output(&self, outcome: Outcome) -> String {
        let mut text=format!("NATIVE_STATUS schema=1 calls=1 frequency={} measurement_complete={} native_outcome={} native_rc={} cleanup_nonzero_observed={} cleanup_confirmation=not_independently_confirmed token=external_root_evidence thread_impersonation=unknown source_hash=external_root_pin\n",self.frequency,self.valid(),outcome.text(),number(outcome.code()),self.cleanup_nonzero_observed());
        for stage in Stage::ALL {
            let s = self.slots[stage as usize];
            let elapsed = (s.calls > 0 && s.invalid_clock == 0 && !s.saturated).then_some(s.ticks);
            text.push_str(&format!("STAGE name={} calls={} elapsed_ticks={} invalid_clock={} returned_objects={} rc_samples={} last_rc={} first_nonzero_rc={} saturated={}\n",stage.text(),s.calls,number(elapsed),s.invalid_clock,s.returned,s.rc_samples,number(s.last_rc),number(s.first_nonzero_rc),s.saturated));
        }
        text
    }
}
#[cfg(test)]
fn number<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "null".into(), |v| v.to_string())
}
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Ok,
    AccessDenied(u32),
    NativeFailure(u32),
    Unexpected,
}
#[cfg(test)]
impl Outcome {
    fn from_result<T>(result: &Result<T, GuardError>) -> Self {
        match result {
            Ok(_) => Self::Ok,
            Err(e @ GuardError::Wfp { code, .. }) => {
                if e.is_access_denied() {
                    Self::AccessDenied(*code)
                } else {
                    Self::NativeFailure(*code)
                }
            }
            Err(_) => Self::Unexpected,
        }
    }
    fn text(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::AccessDenied(_) => "access_denied",
            Self::NativeFailure(_) => "native_failure",
            Self::Unexpected => "unexpected_error",
        }
    }
    fn code(self) -> Option<u32> {
        match self {
            Self::AccessDenied(c) | Self::NativeFailure(c) => Some(c),
            _ => None,
        }
    }
}
thread_local! {
    static ACTIVE: RefCell<Option<Capture>> = const { RefCell::new(None) };
    // Separate liveness flag: even a borrowed/stale payload can NEVER keep hooks armed.
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static OWNED: Cell<bool> = const { Cell::new(false) };
    static FAULT: Cell<Option<TimingFailure>> = const { Cell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}
fn fail_capture(failure: TimingFailure) {
    FAULT.with(|f| {
        if f.get().is_none() {
            f.set(Some(failure));
        }
    });
}
struct Session {
    generation: u64,
    _same_thread: PhantomData<*mut ()>,
}
impl Session {
    fn start(frequency: u64, clock: fn() -> Option<u64>) -> Option<Self> {
        if OWNED.with(Cell::get) {
            fail_capture(TimingFailure::Busy);
            return None;
        }
        // A new attempt owns its diagnostic reason; a nested attempt must not reset it.
        FAULT.with(|f| f.set(None));
        ACTIVE.with(|a| {
            let Ok(mut a) = a.try_borrow_mut() else {
                fail_capture(TimingFailure::Borrow);
                return None;
            };
            let Some(generation) = GENERATION.with(Cell::get).checked_add(1) else {
                fail_capture(TimingFailure::Incomplete);
                return None;
            };
            *a = Some(Capture::new(frequency, clock));
            GENERATION.with(|g| g.set(generation));
            FAULT.with(|f| f.set(None));
            OWNED.with(|v| v.set(true));
            ENABLED.with(|v| v.set(true));
            Some(Self {
                generation,
                _same_thread: PhantomData,
            })
        })
    }
    fn finish(self) -> Option<Capture> {
        OWNED.with(|v| v.set(false));
        ENABLED.with(|v| v.set(false));
        ACTIVE
            .with(|a| {
                let Ok(mut a) = a.try_borrow_mut() else {
                    fail_capture(TimingFailure::Borrow);
                    return None;
                };
                let capture = a.take();
                if capture.is_none() {
                    fail_capture(TimingFailure::Incomplete);
                }
                capture
            })
            .map(|mut c| {
                c.failure = FAULT.with(Cell::get);
                c
            })
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if GENERATION.with(Cell::get) == self.generation {
            OWNED.with(|v| v.set(false));
            ENABLED.with(|v| v.set(false));
            ACTIVE.with(|a| {
                if let Ok(mut a) = a.try_borrow_mut() {
                    a.take();
                }
            });
        }
    }
}
pub(crate) fn capture_call<T>(
    frequency: u64,
    clock: fn() -> Option<u64>,
    run: impl FnOnce() -> T,
) -> (T, StatusTiming) {
    let session = Session::start(frequency, clock);
    let start_failure = session
        .is_none()
        .then(|| FAULT.with(Cell::get).unwrap_or(TimingFailure::Incomplete));
    let result = run(); // exactly once, even when capture cannot start/finish
    let summary = session.and_then(Session::finish).map_or_else(
        || {
            StatusTiming::unavailable(
                frequency,
                start_failure
                    .unwrap_or_else(|| FAULT.with(Cell::get).unwrap_or(TimingFailure::Incomplete)),
            )
        },
        |c| c.summary(),
    );
    (result, summary)
}
pub(super) struct Scope {
    stage: Stage,
    start: Option<u64>,
    active: bool,
    generation: u64,
    _same_thread: PhantomData<*mut ()>,
}
pub(super) fn begin(stage: Stage) -> Scope {
    let mut scope = Scope {
        stage,
        start: None,
        active: false,
        generation: GENERATION.with(Cell::get),
        _same_thread: PhantomData,
    };
    if !ENABLED.with(Cell::get) {
        return scope;
    }
    ACTIVE.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            if let Some(c) = a.as_mut() {
                scope.start = c.sample();
                scope.active = ENABLED.with(Cell::get);
            }
        } else {
            fail_capture(TimingFailure::Borrow);
            ENABLED.with(|v| v.set(false));
        }
    });
    scope
}
impl Scope {
    pub(super) fn finish(mut self, rc: Option<u32>, returned: u64) {
        self.record(rc, returned);
    }
    fn record(&mut self, rc: Option<u32>, returned: u64) {
        if !std::mem::replace(&mut self.active, false)
            || !ENABLED.with(Cell::get)
            || self.generation != GENERATION.with(Cell::get)
        {
            return;
        }
        ACTIVE.with(|a| {
            if let Ok(mut a) = a.try_borrow_mut() {
                if let Some(c) = a.as_mut() {
                    let end = c.sample();
                    c.slots[self.stage as usize].record(self.start, end, rc, returned);
                }
            } else {
                fail_capture(TimingFailure::Borrow);
                ENABLED.with(|v| v.set(false));
            }
        });
    }
}
impl Drop for Scope {
    fn drop(&mut self) {
        self.record(None, 0);
    }
}
#[cfg(test)]
fn manual_allowed(value: Option<&std::ffi::OsStr>) -> bool {
    value == Some(std::ffi::OsStr::new("ONE_READ_ONLY_STATUS"))
}

#[cfg(all(test, windows))]
mod native_clock {
    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    }
    pub(super) fn frequency() -> Option<u64> {
        let mut v = 0i64;
        // SAFETY: aligned writable scalar; kernel32 does not retain the pointer.
        (unsafe { QueryPerformanceFrequency(&mut v) } != 0 && v > 0).then_some(v as u64)
    }
    pub(super) fn now() -> Option<u64> {
        let mut v = 0i64;
        // SAFETY: same scalar out-parameter contract.
        (unsafe { QueryPerformanceCounter(&mut v) } != 0 && v >= 0).then_some(v as u64)
    }
}

#[cfg(windows)]
#[test]
#[ignore = "manual one-shot native WFP read; Root approval and explicit environment gate required"]
fn manual_one_native_status_timing() {
    use std::io::Write;
    assert!(
        manual_allowed(std::env::var_os("NEXTFO_MANUAL_WFP_STATUS_TIMING").as_deref()),
        "explicit_one_read_gate_required"
    );
    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open("manual-native-status-timing.txt")
    else {
        panic!("new_output_required_no_native_call");
    };
    let Some(frequency) = native_clock::frequency() else {
        let saved = file
            .write_all(b"NATIVE_STATUS schema=1 calls=0 collector_failure=clock_unconfirmed\n")
            .and_then(|()| file.sync_all())
            .is_ok();
        assert!(saved, "fixed_output_write_failed");
        panic!("clock_unconfirmed_no_native_call");
    };
    let Some(session) = Session::start(frequency, native_clock::now) else {
        panic!("capture_already_active_no_native_call");
    };
    // The one existing algorithm, not a copied enumerator or facade with retries.
    let result = crate::wfp_windows::status();
    let outcome = Outcome::from_result(&result);
    drop(result); // No raw GuardStatus/Error is formatted or persisted.
    let Some(capture) = session.finish() else {
        panic!("capture_finish_unconfirmed");
    };
    // The status stack and all original cleanup calls have finished before publish.
    let saved = file
        .write_all(capture.output(outcome).as_bytes())
        .and_then(|()| file.sync_all())
        .is_ok();
    assert!(saved, "fixed_output_write_failed");
    assert!(capture.valid(), "clock_or_count_unconfirmed");
    assert!(
        !capture.cleanup_nonzero_observed(),
        "cleanup_nonzero_fixed_output_preserved"
    );
    // A denied/failed read is retained, never retried/escalated by this entry.
    assert_eq!(
        outcome,
        Outcome::Ok,
        "native_read_not_successful_fixed_output_preserved"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    thread_local! {static TICK:Cell<u64>=const{Cell::new(0)};}
    fn fake_clock() -> Option<u64> {
        TICK.with(|v| {
            let n = v.get();
            v.set(n + 1);
            Some(n)
        })
    }
    #[test]
    fn missing_or_wrong_gate_has_no_selected_live_action() {
        for value in [
            None,
            Some(std::ffi::OsStr::new("")),
            Some(std::ffi::OsStr::new("one_read_only_status")),
            Some(std::ffi::OsStr::new("ONE_READ_ONLY_STATUS extra")),
        ] {
            assert!(!manual_allowed(value));
        }
        assert!(manual_allowed(Some(std::ffi::OsStr::new(
            "ONE_READ_ONLY_STATUS"
        ))));
    }
    #[test]
    fn timing_is_fixed_bounded_and_null_is_not_zero() {
        let mut c = Capture::new(10, fake_clock);
        c.slots[Stage::StatusTotal as usize].record(Some(0), Some(10), None, 0);
        c.slots[Stage::EnumBatches as usize].record(Some(1), Some(4), Some(0), 256);
        c.slots[Stage::EnumBatches as usize].record(Some(4), Some(8), Some(0), 3);
        c.slots[Stage::MemoryFree as usize].record(Some(8), Some(9), None, 0);
        assert!(c.valid());
        let out = c.output(Outcome::Ok);
        assert_eq!(out.lines().count(), 11);
        assert!(out.contains(
            "name=enum_batches calls=2 elapsed_ticks=7 invalid_clock=0 returned_objects=259"
        ));
        assert!(out.contains("name=engine_close calls=0 elapsed_ticks=null"));
        assert!(out.contains("name=memory_free calls=1 elapsed_ticks=1 invalid_clock=0 returned_objects=0 rc_samples=0 last_rc=null"));
        assert!(out.contains("name=status_total calls=1 elapsed_ticks=10 invalid_clock=0 returned_objects=0 rc_samples=0 last_rc=null"));
    }
    #[test]
    fn invalid_clock_and_saturation_reject_measurement_without_reset() {
        let mut c = Capture::new(0, fake_clock);
        c.slots[Stage::StatusTotal as usize].record(None, Some(1), None, 0);
        assert!(!c.valid());
        c.frequency = 10;
        c.slots[0].record(Some(3), Some(2), Some(0), 0);
        assert!(!c.valid());
        let mut s = Slot {
            calls: u64::MAX,
            ticks: u64::MAX,
            returned: u64::MAX,
            ..Slot::default()
        };
        s.record(Some(0), Some(1), Some(5), 1);
        assert!(s.saturated);
        assert_eq!(s.calls, u64::MAX);
        s.record(Some(0), Some(0), Some(0), 0);
        assert!(s.saturated);
        assert_eq!(s.first_nonzero_rc, Some(5));
        c.slots.fill(s);
        assert!(c.output(Outcome::Unexpected).len() < 4096);
        c.last_tick = Some(u64::MAX);
        assert_eq!(c.sample(), None);
        assert!(c.clock_nonmonotonic);
    }
    #[test]
    fn nonzero_rc_is_preserved_even_after_later_success() {
        let mut s = Slot::default();
        s.record(Some(0), Some(1), Some(5), 0);
        s.record(Some(1), Some(2), Some(0), 0);
        assert_eq!(s.first_nonzero_rc, Some(5));
        assert_eq!(s.last_rc, Some(0));
        assert_eq!(s.rc_samples, 2);
    }
    #[test]
    fn session_is_thread_local_inactive_hooks_do_not_read_clock() {
        let inactive = begin(Stage::EngineOpen);
        inactive.finish(Some(0), 0);
        let session = Session::start(10, fake_clock).unwrap();
        assert!(Session::start(10, fake_clock).is_none());
        let total = begin(Stage::StatusTotal);
        begin(Stage::EngineOpen).finish(Some(0), 0);
        drop(total);
        let c = session.finish().unwrap();
        assert!(!c.valid());
        assert_eq!(c.failure, Some(TimingFailure::Busy));
        assert_eq!(c.slots[0].calls, 1);
        assert_eq!(c.slots[Stage::StatusTotal as usize].calls, 1);
        assert!(ACTIVE.with(|a| a.borrow().is_none()));
    }
    #[test]
    fn original_raii_order_finishes_cleanup_before_total_and_publish() {
        struct FakeEngine;
        impl Drop for FakeEngine {
            fn drop(&mut self) {
                begin(Stage::EngineClose).finish(Some(123), 0);
            }
        }
        fn fake_status() -> Result<(), GuardError> {
            let _total = begin(Stage::StatusTotal);
            let _engine = FakeEngine;
            let enum_scope = begin(Stage::EnumDestroy);
            enum_scope.finish(Some(456), 0);
            Err(GuardError::Wfp {
                op: "SECRET_INTERNAL_OP",
                code: 5,
            })
        }
        let session = Session::start(10, fake_clock).unwrap();
        let result = fake_status();
        let c = session.finish().unwrap();
        let output = c.output(Outcome::from_result(&result));
        assert!(c.cleanup_nonzero_observed());
        assert!(output.contains("cleanup_confirmation=not_independently_confirmed"));
        assert!(c.valid());
        assert_eq!(c.slots[7].last_rc, Some(123));
        assert_eq!(c.slots[6].last_rc, Some(456));
        assert!(c.slots[Stage::StatusTotal as usize].ticks > c.slots[7].ticks + c.slots[6].ticks);
        assert!(output.contains("native_outcome=access_denied native_rc=5"));
        assert!(!output.contains("SECRET_INTERNAL_OP"));
    }
    #[test]
    fn status_and_nested_error_private_payload_never_enters_output() {
        let secret = "SECRET_NODE_GUID_URL_ADDRESS";
        let c = Capture::new(10, fake_clock);
        let ok: Result<&str, GuardError> = Ok(secret);
        let error: Result<(), GuardError> = Err(GuardError::Wfp {
            op: secret,
            code: 123,
        });
        let nested: Result<(), GuardError> = Err(GuardError::KeptPrevious {
            cause: Box::new(GuardError::Wfp {
                op: secret,
                code: 5,
            }),
        });
        for text in [
            c.output(Outcome::from_result(&ok)),
            c.output(Outcome::from_result(&error)),
            c.output(Outcome::from_result(&nested)),
        ] {
            assert!(!text.contains(secret));
            assert!(text.len() < 4096);
        }
        assert_eq!(Outcome::from_result(&error), Outcome::NativeFailure(123));
        assert_eq!(Outcome::from_result(&nested), Outcome::Unexpected);
    }
    fn assert_unmarked_has_no_clock() {
        let before = TICK.with(Cell::get);
        begin(Stage::EngineOpen).finish(Some(0), 0);
        assert_eq!(TICK.with(Cell::get), before);
        assert!(!ENABLED.with(Cell::get));
        assert!(!OWNED.with(Cell::get));
    }
    #[test]
    fn bridge_executes_once_and_clears_on_success_error_and_early_return() {
        for fail in [false, true] {
            let calls = Cell::new(0);
            let (result, summary) = capture_call(1000, fake_clock, || {
                calls.set(calls.get() + 1);
                let _total = begin(Stage::StatusTotal);
                begin(Stage::EngineOpen).finish(Some(if fail { 5 } else { 0 }), 0);
                if fail {
                    return Err(5u32);
                }
                Ok(())
            });
            assert_eq!(calls.get(), 1);
            assert_eq!(result.is_err(), fail);
            assert!(summary.measurement_complete);
            assert_eq!(summary.stages[9].calls, 1);
            assert_eq!(summary.stages[8].elapsed_ticks, None);
            assert_eq!(summary.stages[0].first_nonzero_rc, fail.then_some(5));
            assert_unmarked_has_no_clock();
        }
        let (_, invalid) = capture_call(0, fake_clock, || {
            let _t = begin(Stage::StatusTotal);
        });
        assert_eq!(invalid.failure, Some(TimingFailure::Clock));
        assert!(!invalid.measurement_complete);
        assert_unmarked_has_no_clock();
    }
    #[test]
    fn nested_bridge_cannot_steal_outer_owner_and_both_business_calls_run_once() {
        let calls = Cell::new(0);
        let (_, outer) = capture_call(1000, fake_clock, || {
            calls.set(calls.get() + 1);
            let _total = begin(Stage::StatusTotal);
            let (value, inner) = capture_call(1000, fake_clock, || {
                calls.set(calls.get() + 1);
                7
            });
            assert_eq!(value, 7);
            assert_eq!(inner.failure, Some(TimingFailure::Busy));
            assert!(OWNED.with(Cell::get));
        });
        assert_eq!(calls.get(), 2);
        assert_eq!(outer.failure, Some(TimingFailure::Busy));
        assert_unmarked_has_no_clock();
    }
    #[test]
    fn borrowed_payload_drop_disarms_hooks_without_stealing_or_panicking() {
        let session = Session::start(1000, fake_clock).unwrap();
        ACTIVE.with(|a| {
            let held = a.borrow_mut();
            begin(Stage::EngineOpen).finish(Some(0), 0);
            assert!(!ENABLED.with(Cell::get));
            assert!(Session::start(1000, fake_clock).is_none());
            assert!(OWNED.with(Cell::get));
            assert!(session.finish().is_none());
            assert_eq!(FAULT.with(Cell::get), Some(TimingFailure::Borrow));
            drop(held);
        });
        assert_unmarked_has_no_clock(); // stale payload exists but cannot sample
        let (_, next) = capture_call(1000, fake_clock, || {
            let _t = begin(Stage::StatusTotal);
        });
        assert!(next.measurement_complete);
        assert_unmarked_has_no_clock();
    }
    #[test]
    fn missing_payload_and_generation_overflow_are_not_reported_as_borrow() {
        let (value, summary) = capture_call(1000, fake_clock, || {
            ACTIVE.with(|a| {
                a.borrow_mut().take();
            });
            42
        });
        assert_eq!(value, 42);
        assert_eq!(summary.failure, Some(TimingFailure::Incomplete));
        assert_unmarked_has_no_clock();
        let previous = GENERATION.with(|g| g.replace(u64::MAX));
        FAULT.with(|f| f.set(None));
        let (value, summary) = capture_call(1000, fake_clock, || 43);
        GENERATION.with(|g| g.set(previous));
        assert_eq!(value, 43);
        assert_eq!(summary.failure, Some(TimingFailure::Incomplete));
        assert_unmarked_has_no_clock();
    }
    #[test]
    fn unwind_and_old_scope_drop_leave_no_timing_for_next_request() {
        let result = std::panic::catch_unwind(|| {
            capture_call(1000, fake_clock, || {
                let _t = begin(Stage::StatusTotal);
                panic!("synthetic_business_panic");
            })
        });
        assert!(result.is_err());
        assert_unmarked_has_no_clock();
        let session = Session::start(1000, fake_clock).unwrap();
        let old = begin(Stage::EngineOpen);
        let _ = session.finish();
        let (_, next) = capture_call(1000, fake_clock, || {
            let before = TICK.with(Cell::get);
            drop(old);
            assert_eq!(TICK.with(Cell::get), before);
            let _t = begin(Stage::StatusTotal);
        });
        assert_eq!(next.stages[0].calls, 0);
        assert!(next.measurement_complete);
        assert_unmarked_has_no_clock();
    }
    #[test]
    fn new_attempt_borrow_failure_does_not_inherit_old_failure() {
        let (_, previous) = capture_call(1000, fake_clock, || {
            ACTIVE.with(|a| {
                a.borrow_mut().take();
            });
        });
        assert_eq!(previous.failure, Some(TimingFailure::Incomplete));
        ACTIVE.with(|a| {
            let held = a.borrow_mut();
            let (value, next) = capture_call(1000, fake_clock, || 17);
            assert_eq!(value, 17);
            assert_eq!(next.failure, Some(TimingFailure::Borrow));
            assert_eq!(previous.failure, Some(TimingFailure::Incomplete));
            drop(held);
        });
        assert_unmarked_has_no_clock();
    }
}
