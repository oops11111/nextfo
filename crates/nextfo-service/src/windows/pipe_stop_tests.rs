//! Explicit native tests, all on unique local test pipes and fake cores.
use super::*;
use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Barrier};

use crate::core::{
    fakes::{FakeGuard, FakeSession},
    ServiceCore,
};
use crate::protocol::{
    decode_response, encode_request, ErrorCode, Request, RequestLine, Response, PROTOCOL_VERSION,
};

fn fixture() -> (String, StopSignal, PipeServer) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let name = format!(
        r"\\.\pipe\NextfoTestStop-{}-{nonce}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    assert_ne!(name, PIPE_NAME);
    let stop = StopSignal::new().unwrap();
    let server = PipeServer::create_named(&name, stop.clone()).unwrap();
    (name, stop, server)
}

#[test]
#[ignore = "requires elevated admin for second production-DACL instance on unique test pipes"]
fn isolated_lanes_have_independent_capacity_and_fail_together() {
    let (name, stop, original) = fixture();
    drop(original);
    let status = format!("{name}.Status");
    let emergency = format!("{name}.Emergency");
    let names = [name.as_str(), status.as_str(), emergency.as_str()];
    let occupied = PipeServer::create_named(&emergency, stop.clone()).unwrap();
    assert!(PipeServer::lanes_named(names, stop.clone()).is_err());
    drop(occupied);
    // Recreating all three proves the failed attempt released earlier handles.
    let servers = PipeServer::lanes_named(names, stop.clone()).unwrap();
    let _ordinary = [open(&name), open(&name)];
    let _passive = [open(&status), open(&status)];
    let _recovery = [open(&emergency), open(&emergency)];
    assert!(matches!(servers[0].1, Lane::Normal));
    assert!(matches!(servers[2].1, Lane::Status));
    assert!(matches!(servers[4].1, Lane::Emergency));
    stop.request();
    assert!(servers.iter().all(|(server, _)| server.stop.is_requested()));
}

#[test]
#[ignore = "requires elevated admin for second production-DACL instance on a unique test pipe"]
fn isolated_server_unlock_while_one_peer_is_idle() {
    let (name, stop, original) = fixture();
    assert!(PipeServer::pair_named(&name, stop.clone()).is_err());
    drop(original);
    let servers = PipeServer::pair_named(&name, stop.clone()).unwrap();
    let shared = Arc::new(core());
    let workers = servers.map(|server| {
        let shared = shared.clone();
        std::thread::spawn(move || server.serve(&shared))
    });
    let idle = open(&name);
    let mut peer = open(&name);
    peer.write_all(hello(PROTOCOL_VERSION).as_bytes()).unwrap();
    assert!(matches!(reply(&peer).result, Some(Response::Hello { .. })));
    peer.write_all(
        encode_request(&RequestLine::new(
            2,
            Request::Unlock {
                confirm: crate::protocol::UNLOCK_CONFIRM.into(),
            },
        ))
        .as_bytes(),
    )
    .unwrap();
    assert!(matches!(
        reply(&peer).result,
        Some(Response::Unlocked { .. })
    ));
    stop.request();
    for worker in workers {
        worker.join().unwrap();
    }
    drop(idle);
}

fn open(name: &str) -> File {
    assert!(name.starts_with(r"\\.\pipe\NextfoTestStop-"));
    OpenOptions::new()
        .access_mode(crate::pipe_security::CLIENT_ACCESS_MASK)
        .open(name)
        .unwrap()
}

fn core() -> Mutex<ServiceCore<FakeGuard, FakeSession>> {
    Mutex::new(ServiceCore::new(
        FakeGuard {
            installed: true,
            ..Default::default()
        },
        FakeSession::default(),
    ))
}

fn handles() -> u32 {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};
    let mut count = 0;
    // SAFETY: current process pseudo-handle and valid output pointer.
    assert_ne!(
        unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut count) },
        0
    );
    count
}

fn hello(version: u32) -> String {
    encode_request(&RequestLine::new(
        1,
        Request::Hello {
            version,
            client: "test".into(),
        },
    ))
}

fn reply(file: &File) -> crate::protocol::ResponseLine {
    let mut bytes = Vec::new();
    crate::server::read_line_limited(&mut BufReader::new(file), &mut bytes).unwrap();
    decode_response(&bytes).unwrap()
}

#[test]
#[ignore = "explicit native stop tests on unique test pipes, never NextfoGuard"]
fn isolated_server_stop_wakes_idle_accept_and_closes_owned_handles() {
    let baseline = handles();
    for _ in 0..8 {
        let (_name, stop, server) = fixture();
        let (started, ready) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            started.send(()).unwrap();
            server.accept()
        });
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        let start = Instant::now();
        stop.request();
        assert_eq!(
            worker.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::ConnectionAborted
        );
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    assert!(
        handles() <= baseline + 2,
        "all pipe/event/worker handles must be released"
    );
}

#[test]
#[ignore = "explicit native stop tests on unique test pipes, never NextfoGuard"]
fn isolated_server_stop_cancels_an_incomplete_frame() {
    struct Notify<'a> {
        io: PipeIo<'a>,
        first: Option<mpsc::Sender<()>>,
    }
    impl Read for Notify<'_> {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            let n = self.io.read(bytes)?;
            if n != 0 {
                if let Some(first) = self.first.take() {
                    first.send(()).unwrap();
                }
            }
            Ok(n)
        }
    }
    let (name, stop, server) = fixture();
    let (first, read) = mpsc::channel();
    let worker = std::thread::spawn(move || {
        server.accept().unwrap();
        crate::server::serve_connection_until(
            &core(),
            BufReader::new(Notify {
                io: server.io(),
                first: Some(first),
            }),
            server.io(),
            || panic!("partial frame cannot resolve identity"),
            || server.stop.is_requested(),
        )
    });
    let mut client = open(&name);
    client.write_all(b"{partial").unwrap();
    read.recv_timeout(Duration::from_secs(1)).unwrap();
    stop.request();
    assert_eq!(
        worker.join().unwrap().unwrap_err().kind(),
        io::ErrorKind::ConnectionAborted
    );
}

#[test]
#[ignore = "explicit native stop tests on unique test pipes, never NextfoGuard"]
fn isolated_server_stop_cancels_a_write_to_a_peer_which_never_reads() {
    let baseline = handles();
    for _ in 0..4 {
        let (name, stop, server) = fixture();
        let (started, ready) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            server.accept().unwrap();
            started.send(()).unwrap();
            server.io().write_all(&vec![b'x'; 256 * 1024])
        });
        let _client = open(&name);
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        std::thread::sleep(Duration::from_millis(40));
        let start = Instant::now();
        stop.request();
        assert_eq!(
            worker.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::ConnectionAborted
        );
        assert!(start.elapsed() < Duration::from_secs(1));
    }
    assert!(handles() <= baseline + 2);
}

#[test]
#[ignore = "explicit native stop tests on unique test pipes, never NextfoGuard"]
fn isolated_server_stop_between_check_and_io_issue_is_not_lost() {
    for _ in 0..8 {
        let (_name, stop, server) = fixture();
        assert_eq!(
            server
                .accept_after_check(|| stop.request())
                .unwrap_err()
                .kind(),
            io::ErrorKind::ConnectionAborted
        );
    }
    for write in [false, true] {
        let (name, stop, server) = fixture();
        let (accepted, ready) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            server.accept().unwrap();
            accepted.send(()).unwrap();
            let mut bytes = vec![b'x'; if write { 256 * 1024 } else { 16 }];
            server.io().transfer_after_check(
                if write {
                    Buffer::Write(&bytes)
                } else {
                    Buffer::Read(&mut bytes)
                },
                || server.stop.request(),
            )
        });
        let _client = open(&name);
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(
            worker.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::ConnectionAborted
        );
        assert!(stop.is_requested());
    }
}

#[test]
#[ignore = "explicit native stop tests on unique test pipes, never NextfoGuard"]
fn isolated_server_rejection_reply_is_readable_before_disconnect() {
    for oversized in [false, true] {
        let (name, stop, server) = fixture();
        let worker = std::thread::spawn(move || server.serve(&core()));
        let mut client = open(&name);
        if oversized {
            client
                .write_all(&vec![b'x'; crate::protocol::MAX_LINE_BYTES + 3])
                .unwrap();
        } else {
            client
                .write_all(hello(PROTOCOL_VERSION + 1).as_bytes())
                .unwrap();
        }
        let received = reply(&client);
        assert_eq!(
            received.error.unwrap().code,
            if oversized {
                ErrorCode::LineTooLong
            } else {
                ErrorCode::VersionMismatch
            }
        );
        drop(client);
        stop.request();
        worker.join().unwrap();
    }
}

#[test]
#[ignore = "explicit native stop tests on unique test pipes, never NextfoGuard"]
fn isolated_server_rejection_drain_is_bounded_even_with_continuous_input() {
    let (name, stop, server) = fixture();
    let core = Arc::new(core());
    let worker = {
        let core = Arc::clone(&core);
        std::thread::spawn(move || server.serve(&core))
    };
    let mut client = open(&name);
    client
        .write_all(hello(PROTOCOL_VERSION + 1).as_bytes())
        .unwrap();
    assert_eq!(
        reply(&client).error.unwrap().code,
        ErrorCode::VersionMismatch
    );
    let mut writer = client.try_clone().unwrap();
    let chatter = std::thread::spawn(move || {
        let data = hello(PROTOCOL_VERSION) + &encode_request(&RequestLine::new(2, Request::Status));
        while writer.write_all(data.as_bytes()).is_ok() {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let start = Instant::now();
    let mut next = loop {
        match OpenOptions::new()
            .access_mode(crate::pipe_security::CLIENT_ACCESS_MASK)
            .open(&name)
        {
            Ok(file) => break file,
            Err(error)
                if error.raw_os_error()
                    == Some(windows_sys::Win32::Foundation::ERROR_PIPE_BUSY as i32)
                    && start.elapsed() < Duration::from_secs(4) =>
            {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(error) => panic!("isolated test pipe did not recycle: {error:?}"),
        }
    };
    assert!(
        start.elapsed() >= Duration::from_millis(1500) && start.elapsed() < Duration::from_secs(4)
    );
    next.write_all(hello(PROTOCOL_VERSION).as_bytes()).unwrap();
    assert!(matches!(reply(&next).result, Some(Response::Hello { .. })));
    assert_eq!(
        core.lock().unwrap().guard().status_calls,
        0,
        "drained requests must never be dispatched"
    );
    drop(next);
    drop(client);
    chatter.join().unwrap();
    stop.request();
    worker.join().unwrap();
}

#[derive(Default)]
struct Stats {
    ok: usize,
    busy: usize,
    unreachable: usize,
    timeout: usize,
    protocol: usize,
    unknown: usize,
    samples: Vec<Sample>,
}

#[derive(Clone, Copy)]
enum SampleOutcome {
    Ok,
    Busy,
    Unreachable,
    Timeout,
    Protocol,
    Unknown,
}
struct Sample {
    round: usize,
    start: Instant,
    end: Instant,
    outcome: SampleOutcome,
}

struct Overlap {
    paired: usize,
    micros: Vec<u128>,
}
fn analyze_overlap(left: &[Sample], right: &[Sample]) -> Overlap {
    fn indexed(samples: &[Sample]) -> std::collections::BTreeMap<usize, &Sample> {
        let mut rounds = std::collections::BTreeMap::new();
        for sample in samples {
            assert!(
                rounds.insert(sample.round, sample).is_none(),
                "duplicate measurement round"
            );
        }
        rounds
    }
    let left = indexed(left);
    let right = indexed(right);
    assert!(
        left.keys().eq(right.keys()),
        "measurement rounds must match"
    );
    let mut micros = Vec::new();
    for (round, a) in &left {
        let b = right[round];
        let start = a.start.max(b.start);
        let end = a.end.min(b.end);
        if start < end {
            micros.push(end.duration_since(start).as_micros());
        }
    }
    Overlap {
        paired: left.len(),
        micros,
    }
}

impl Stats {
    fn read(&mut self, round: usize, name: &str, role: &str, request: Request) {
        use crate::client::{ClientError, ClientFailure, FailureKind, FailureStage, LOCAL_BUDGET};
        let diagnose = matches!(request, Request::Diagnose);
        let start = Instant::now();
        let result = super::super::pipe_client::connect_named(name, LOCAL_BUDGET)
            .map_err(|error| {
                ClientError::Failed(ClientFailure::from_io(FailureStage::Open, &error, false))
            })
            .and_then(|mut client| {
                client.hello(role)?;
                client.call(request)
            });
        let end = Instant::now();
        let outcome = match result {
            Ok(Response::Status { .. }) if !diagnose => SampleOutcome::Ok,
            Ok(Response::Diagnosed { .. }) if diagnose => SampleOutcome::Ok,
            Err(ClientError::Failed(f)) if f.outcome_unknown => SampleOutcome::Unknown,
            Err(ClientError::Failed(f)) => match f.kind {
                FailureKind::Busy => SampleOutcome::Busy,
                FailureKind::Unreachable => SampleOutcome::Unreachable,
                FailureKind::Timeout => SampleOutcome::Timeout,
                FailureKind::Protocol => SampleOutcome::Protocol,
            },
            _ => SampleOutcome::Protocol,
        };
        self.samples.push(Sample {
            round,
            start,
            end,
            outcome,
        });
        match outcome {
            SampleOutcome::Ok => self.ok += 1,
            SampleOutcome::Busy => self.busy += 1,
            SampleOutcome::Unreachable => self.unreachable += 1,
            SampleOutcome::Timeout => self.timeout += 1,
            SampleOutcome::Protocol => self.protocol += 1,
            SampleOutcome::Unknown => self.unknown += 1,
        }
    }

    fn report(&self, role: &str, expected: Option<usize>) {
        if let Some(expected) = expected {
            assert_eq!(self.samples.len(), expected);
        }
        assert_eq!(
            self.ok,
            self.samples.len(),
            "all fixture requests should succeed"
        );
        assert_eq!(
            self.ok,
            self.samples
                .iter()
                .filter(|s| matches!(s.outcome, SampleOutcome::Ok))
                .count()
        );
        let mut micros: Vec<_> = self
            .samples
            .iter()
            .map(|s| s.end.duration_since(s.start).as_micros())
            .collect();
        micros.sort_unstable();
        let p95 = micros[(micros.len() * 95 / 100).min(micros.len() - 1)];
        println!("{role}: ok={} busy={} unreachable={} timeout={} protocol={} unknown={} p50_us={} p95_us={p95} max_us={}",
            self.ok, self.busy, self.unreachable, self.timeout, self.protocol, self.unknown, micros[micros.len()/2], micros.last().unwrap());
    }
}

#[test]
#[ignore = "explicit 10s+ native load fixture on a unique test pipe, never NextfoGuard"]
fn isolated_server_two_cli_and_one_second_ui_polling_baseline() {
    let (name, stop, server) = fixture();
    let worker = std::thread::spawn(move || server.serve(&core()));
    let round = Arc::new(Barrier::new(2));
    let attempts = Arc::new(AtomicUsize::new(0));
    let paired_rounds = Arc::new(AtomicUsize::new(0));
    let clients: Vec<_> = (0..2)
        .map(|index| {
            let name = name.clone();
            let round = Arc::clone(&round);
            let attempts = Arc::clone(&attempts);
            let paired_rounds = Arc::clone(&paired_rounds);
            std::thread::spawn(move || {
                let mut stats = Stats::default();
                for round_id in 0..100 {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    if round.wait().is_leader() {
                        assert_eq!(attempts.load(Ordering::SeqCst), 2);
                        paired_rounds.fetch_add(1, Ordering::SeqCst);
                    }
                    // Timing begins inside read, after this round's barrier;
                    // waiting to offer demand is never counted as request I/O.
                    stats.read(round_id, &name, "test-cli", Request::Status);
                    round.wait();
                    attempts.fetch_sub(1, Ordering::SeqCst);
                    round.wait();
                    std::thread::sleep(Duration::from_millis(100));
                }
                stats.report(&format!("cli-{index}"), Some(100));
                stats
            })
        })
        .collect();
    let (finish, finished) = mpsc::channel();
    let ui = std::thread::spawn(move || {
        let mut diagnose = Stats::default();
        let mut status = Stats::default();
        let mut cycles = Vec::new();
        loop {
            let start = Instant::now();
            let round = cycles.len();
            diagnose.read(round, &name, "test-ui", Request::Diagnose);
            status.read(round, &name, "test-ui", Request::Status);
            cycles.push(start.elapsed().as_micros());
            match finished.recv_timeout(Duration::from_secs(1)) {
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                _ => break,
            }
        }
        assert!(cycles.len() >= 9);
        assert_eq!(diagnose.samples.len(), cycles.len());
        assert_eq!(status.samples.len(), cycles.len());
        diagnose.report("ui-diagnose-fixture", Some(cycles.len()));
        status.report("ui-status-fixture", Some(cycles.len()));
        cycles.sort_unstable();
        println!("ui_cycles={} ui_diagnose_requests={} ui_status_requests={} cycle_p50_us={} cycle_p95_us={} cycle_max_us={}",
            cycles.len(), diagnose.samples.len(), status.samples.len(), cycles[cycles.len()/2], cycles[(cycles.len()*95/100).min(cycles.len()-1)], cycles.last().unwrap());
    });
    let clients: Vec<_> = clients
        .into_iter()
        .map(|client| client.join().unwrap())
        .collect();
    finish.send(()).unwrap();
    ui.join().unwrap();
    assert_eq!(paired_rounds.load(Ordering::SeqCst), 100);
    let mut overlap = analyze_overlap(&clients[0].samples, &clients[1].samples);
    assert_eq!(overlap.paired, 100);
    overlap.micros.sort_unstable();
    let actual = overlap.micros.len();
    println!("offered_cli_rounds=100 measured_cli_rounds={} actual_overlap_rounds={actual} nonoverlap_rounds={} cli_interval_ms=100 ui_interval_ms=1000 overlap_acceptance={}", overlap.paired, overlap.paired-actual, if actual == 100 { "met" } else { "insufficient_coverage" });
    if !overlap.micros.is_empty() {
        println!(
            "overlap_p50_us={} overlap_p95_us={} overlap_max_us={}",
            overlap.micros[actual / 2],
            overlap.micros[(actual * 95 / 100).min(actual - 1)],
            overlap.micros.last().unwrap()
        );
    }
    stop.request();
    worker.join().unwrap();
}

#[test]
fn overlap_measurement_uses_strict_intersection_and_round_ids() {
    let origin = Instant::now();
    let sample = |round, start, end| Sample {
        round,
        start: origin + Duration::from_millis(start),
        end: origin + Duration::from_millis(end),
        outcome: SampleOutcome::Ok,
    };
    let a = [sample(0, 0, 5), sample(1, 10, 15), sample(2, 20, 25)];
    let b = [sample(2, 26, 30), sample(0, 3, 8), sample(1, 15, 19)];
    let overlap = analyze_overlap(&a, &b);
    assert_eq!(overlap.paired, 3);
    assert_eq!(overlap.micros, [2000]); // touching endpoints are not overlap
}

#[test]
#[ignore = "explicit local test, unique disposable pipe and fake service core"]
fn early_client_close_must_not_remove_listener() {
    let (name, stop, server) = fixture();
    // Service has created the pipe but has not entered accept yet.
    drop(open(&name));
    let worker = std::thread::spawn(move || server.serve(&core()));
    let result = super::super::pipe_client::connect_named(&name, Duration::from_secs(2))
        .map_err(|_| "listener lost")
        .and_then(|mut client| {
            client.hello("nextfo-test").map_err(|_| "hello failed")?;
            client.call(Request::Status).map_err(|_| "status failed")
        });
    stop.request();
    worker.join().unwrap();
    assert!(matches!(result.unwrap(), Response::Status { .. }));
}
