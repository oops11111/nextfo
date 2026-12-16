//! Opt-in developer build only. No pipe or runtime configuration, no disk
//! output. Fixed stage identifiers and monotonic clock values only.
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Debug, Copy, Clone)]
pub enum Stage {
    StartRequested,
    StartReturned,
    Dispatcher,
    ServiceEntry,
    Handler,
    ProcessRights,
    VerificationRights,
    PipeSecurity,
    PipeCreated,
    RootReady,
    LogsReady,
    RunReady,
    ConfigReady,
    WorkdirCleanup,
    CoreReady,
    PrivateTimingReady,
    WorkerStart,
    AcceptIssued,
    RunningBegin,
    RunningEnd,
    NotifyBegin,
    NotifyEnd,
    OpenBegin,
    OpenEnd,
    PeerVerified,
    Hello,
    StatusReply,
    StatusAccepted,
    UiAdvanced,
}
#[derive(Debug, Copy, Clone)]
pub enum Counter {
    AclCheck,
    AclWrite,
    DirectoryScan,
}

const LIMIT: u32 = 256;
static TRACE: StartupTrace = StartupTrace::new();

struct StartupTrace {
    sequence: AtomicU32,
    counts: [AtomicU32; 3],
}

impl StartupTrace {
    const fn new() -> Self {
        Self {
            sequence: AtomicU32::new(0),
            counts: [const { AtomicU32::new(0) }; 3],
        }
    }
    fn count(&self, counter: Counter) {
        self.counts[counter as usize].fetch_add(1, Ordering::Relaxed);
    }
    fn record(
        &self,
        stage: Stage,
        ok: bool,
        now: impl FnOnce() -> Option<u64>,
        emit: impl FnOnce(&str),
    ) {
        let Ok(seq) = self
            .sequence
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < LIMIT).then_some(n + 1)
            })
        else {
            return;
        };
        let tick = now();
        let [checks, writes, scans] = self.counts.each_ref().map(|x| x.load(Ordering::Relaxed));
        emit(&format!("NextfoStartup/1 seq={seq} stage={stage:?} ok={ok} qpc={tick:?} checks={checks} writes={writes} scans={scans}"));
    }
}

const ENABLED: bool = match option_env!("NEXTFO_STARTUP_TIMING_CANDIDATE") {
    Some(v) => matches!(v.as_bytes(), b"1"),
    None => false,
};

#[inline]
pub fn count(counter: Counter) {
    if ENABLED {
        TRACE.count(counter);
    }
}

#[inline]
pub fn mark(stage: Stage, ok: bool) {
    if ENABLED {
        TRACE.record(stage, ok, crate::service_timing::now, publish);
    }
}

#[cfg(windows)]
fn publish(line: &str) {
    use std::sync::OnceLock;
    #[link(name = "kernel32")]
    extern "system" {
        fn OutputDebugStringW(message: *const u16);
        fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
    }
    static FREQUENCY: OnceLock<Option<i64>> = OnceLock::new();
    let frequency = FREQUENCY.get_or_init(|| {
        let mut f = 0;
        // SAFETY: the scalar lives for the duration of the call.
        (unsafe { QueryPerformanceFrequency(&mut f) } != 0 && f > 0).then_some(f)
    });
    let wide: Vec<u16> = format!("{line} hz={frequency:?}\n")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    // SAFETY: terminated UTF-16 string valid until the synchronous call returns.
    unsafe { OutputDebugStringW(wide.as_ptr()) }
}
#[cfg(not(windows))]
fn publish(_: &str) {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_trace_counts_without_paths_and_bounds_output() {
        let t = StartupTrace::new();
        t.count(Counter::AclCheck);
        t.count(Counter::DirectoryScan);
        t.record(Stage::RootReady,true,||Some(9),|s|assert_eq!(s,"NextfoStartup/1 seq=0 stage=RootReady ok=true qpc=Some(9) checks=1 writes=0 scans=1"));
        t.count(Counter::AclWrite);
        t.record(Stage::LogsReady,false,||None,|s|assert_eq!(s,"NextfoStartup/1 seq=1 stage=LogsReady ok=false qpc=None checks=1 writes=1 scans=1"));
        t.sequence.store(LIMIT, Ordering::Relaxed);
        t.record(Stage::OpenBegin, true, || panic!(), |_| panic!());
    }
    #[test]
    fn production_trace_does_not_touch_state() {
        if !ENABLED {
            mark(Stage::Handler, true);
            count(Counter::AclWrite);
            assert_eq!(TRACE.sequence.load(Ordering::Relaxed), 0);
            assert!(TRACE.counts.iter().all(|c| c.load(Ordering::Relaxed) == 0));
        }
    }
}
