//! Explicit, read-only manual entry. Never run by ordinary tests.
#[cfg(windows)]
#[path = "support/client_phases.rs"]
mod measurement;

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("client_phases_windows_only; no I/O performed");
    std::process::ExitCode::from(2)
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use measurement::Mode;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = match measurement::mode(&args) {
        Mode::Usage => {
            eprintln!("explicit --run-live-client-phases required; no I/O performed");
            return std::process::ExitCode::from(2);
        }
        Mode::Parent => manual::parent(),
        Mode::Worker(role, token) => manual::worker(role, &token),
    };
    if result {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(1)
    }
}

#[cfg(windows)]
mod manual {
    use super::measurement::{self as m, Role, Wire, ROUNDS};
    use std::fs::{File, OpenOptions};
    use std::io::{self, BufReader, IsTerminal, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    #[link(name = "kernel32")]
    extern "system" {
        fn QueryPerformanceCounter(value: *mut i64) -> i32;
        fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    }
    struct Clock {
        frequency: u64,
    }
    impl Clock {
        fn new() -> Option<Self> {
            let mut frequency = 0i64;
            // SAFETY: a valid, aligned writable i64; kernel32 retains no pointer.
            if unsafe { QueryPerformanceFrequency(&mut frequency) } == 0 || frequency <= 0 {
                return None;
            }
            Some(Self {
                frequency: frequency as u64,
            })
        }
        fn now(&self) -> Option<u64> {
            let mut value = 0i64;
            // SAFETY: same scalar out-parameter contract as above.
            (unsafe { QueryPerformanceCounter(&mut value) } != 0 && value >= 0)
                .then_some(value as u64)
        }
    }

    fn send(writer: &mut impl Write, line: &str) -> io::Result<()> {
        writeln!(writer, "{line}")?;
        writer.flush()
    }
    fn record(file: &mut File, line: &str) -> bool {
        if send(file, line).and_then(|()| file.sync_data()).is_err() {
            eprintln!("client_phases_output_unconfirmed; measurement_accepted=false");
            return false;
        }
        println!("{line}");
        true
    }

    struct ProductionCalls<'a> {
        clock: &'a Clock,
        epoch: Instant,
        client: Option<nextfo_service::client::PipeClient>,
        name: String,
    }
    enum CallResult {
        Open(io::Result<nextfo_service::client::PipeClient>),
        Hello(Result<String, nextfo_service::client::ClientError>),
        Status(Result<nextfo_service::protocol::Response, nextfo_service::client::ClientError>),
    }
    impl m::Calls for ProductionCalls<'_> {
        type Result = CallResult;
        fn mark(&mut self) -> Option<m::Mark> {
            Some(m::Mark {
                qpc: self.clock.now()?,
                ns: u64::try_from(self.epoch.elapsed().as_nanos()).ok()?,
            })
        }
        fn close(&mut self) {
            self.client.take();
        }
        fn call(&mut self, phase: m::Phase) -> CallResult {
            match phase {
                m::Phase::Open => CallResult::Open(nextfo_service::client::connect_pipe()),
                m::Phase::Hello => CallResult::Hello(
                    self.client
                        .as_mut()
                        .expect("open succeeded")
                        .hello(&self.name),
                ),
                m::Phase::Status => CallResult::Status(
                    self.client
                        .as_mut()
                        .expect("hello succeeded")
                        .call(nextfo_service::protocol::Request::Status),
                ),
            }
        }
        fn classify(&mut self, result: CallResult) -> m::Class {
            use nextfo_service::client::{ClientError, ClientFailure, FailureStage};
            match result {
                CallResult::Open(Ok(c)) => {
                    self.client = Some(c);
                    m::OK
                }
                CallResult::Open(Err(e)) => m::classify(&Err(ClientError::Failed(
                    ClientFailure::from_io(FailureStage::Open, &e, false),
                ))),
                CallResult::Hello(Ok(_)) => m::OK,
                CallResult::Hello(Err(e)) => m::classify(&Err(e)),
                CallResult::Status(result) => m::classify(&result),
            }
        }
    }
    pub fn worker(role: Role, token: &str) -> bool {
        if io::stdin().is_terminal() {
            return false;
        }
        let mut input = io::stdin().lock();
        if m::bounded_line(&mut input).ok().flatten().as_deref()
            != Some(&format!("HELLO 1 {token}"))
        {
            return false;
        }
        let Some(clock) = Clock::new() else {
            return false;
        };
        let mut output = io::stdout().lock();
        let ready = format!("READY 1 {} {}", role.text(), clock.frequency);
        if send(&mut output, &ready).is_err() {
            return false;
        }
        for round in 0..ROUNDS {
            if m::bounded_line(&mut input).ok().flatten().as_deref()
                != Some(&format!("GO 1 {round}"))
            {
                return false;
            }
            let mut calls = ProductionCalls {
                clock: &clock,
                epoch: Instant::now(),
                client: None,
                name: format!("nextfo-cli {}", env!("CARGO_PKG_VERSION")),
            };
            let mut completed = None;
            let result = m::collect_attempt(&mut calls, round, |attempt| {
                completed = Some(Instant::now());
                for (p, s) in m::Phase::ALL.into_iter().zip(attempt.phases) {
                    if send(&mut output, &m::phase_line(role, p, round, s)).is_err() {
                        return false;
                    }
                }
                send(&mut output, &m::budget_line(role, round, attempt.remaining)).is_ok()
            });
            drop(calls);
            match result {
                Ok(true) => {}
                Ok(false) => return false,
                Err(reason) => {
                    let _ = send(&mut output, &format!("FAILED 1 {} {reason}", role.text()));
                    return false;
                }
            }
            let completed = completed.expect("successful attempt publication");
            thread::sleep(Duration::from_millis(100).saturating_sub(completed.elapsed()));
            if round + 1 != ROUNDS && send(&mut output, &ready).is_err() {
                return false;
            }
        }
        send(&mut output, &format!("DONE 1 {}", role.text())).is_ok()
    }
    struct Worker {
        child: Child,
        input: Option<ChildStdin>,
        rx: Option<Receiver<Option<Wire>>>,
        stdout: Option<JoinHandle<m::Drain>>,
        stderr: Option<JoinHandle<m::Drain>>,
        finished: bool,
    }
    impl Worker {
        fn spawn(role: Role, token: &str) -> Option<Self> {
            let child = Command::new(std::env::current_exe().ok()?)
                .args(["--client-phases-worker", role.text(), token])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .ok()?;
            // Establish ownership immediately, including all setup error paths.
            let mut worker = Self {
                child,
                input: None,
                rx: None,
                stdout: None,
                stderr: None,
                finished: false,
            };
            worker.input = worker.child.stdin.take();
            let stdout = worker.child.stdout.take()?;
            let stderr = worker.child.stderr.take()?;
            let (tx, rx) = mpsc::sync_channel(4);
            worker.rx = Some(rx);
            worker.stdout = Some(
                thread::Builder::new()
                    .name("client-phases-output".into())
                    .spawn(move || {
                        m::read_worker_output(BufReader::new(stdout), |row| tx.send(row).is_ok())
                    })
                    .ok()?,
            );
            worker.stderr = Some(
                thread::Builder::new()
                    .name("client-phases-error-drain".into())
                    .spawn(move || m::drain(stderr))
                    .ok()?,
            );
            Some(worker)
        }
        fn send(&mut self, line: &str) -> bool {
            self.input
                .as_mut()
                .is_some_and(|input| send(input, line).is_ok())
        }
        fn receive(&self) -> Option<Wire> {
            self.rx.as_ref()?.recv().ok()?
        }
        fn finish(&mut self) -> bool {
            self.input.take(); // EOF: never asks the worker to perform another call.
            self.rx.take(); // Release a bounded reader send before waiting.
            let status = loop {
                match self.child.wait() {
                    Ok(status) => break status,
                    Err(_) => {
                        eprintln!("client_phases_owner_exit_unconfirmed; retaining owner");
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            };
            let out = self.stdout.take().and_then(|t| t.join().ok());
            let err = self.stderr.take().and_then(|t| t.join().ok());
            self.finished = true;
            status.success()
                && out.is_some_and(|d| !d.failed && d.bytes == 0)
                && err.is_some_and(|d| !d.failed && d.bytes == 0)
        }
    }
    impl Drop for Worker {
        fn drop(&mut self) {
            if !self.finished {
                let _ = self.finish();
            }
        }
    }

    fn ready(worker: &Worker, role: Role, frequency: &mut Option<u64>) -> bool {
        match worker.receive() {
            Some(Wire::Ready(r, f)) if r == role => match *frequency {
                Some(previous) => previous == f,
                None => {
                    *frequency = Some(f);
                    true
                }
            },
            _ => false,
        }
    }
    fn rounds(
        workers: &mut [Worker],
        samples: &mut [Vec<m::Attempt>; 2],
        frequency: &mut Option<u64>,
        file: &mut File,
        failure: &mut &'static str,
    ) -> bool {
        if !ready(&workers[0], Role::A, frequency) || !ready(&workers[1], Role::B, frequency) {
            return false;
        }
        for round in 0..ROUNDS {
            for w in workers.iter_mut() {
                if !w.send(&format!("GO 1 {round}")) {
                    return false;
                }
            }
            for (index, role) in [Role::A, Role::B].into_iter().enumerate() {
                let mut attempt = m::Attempt {
                    phases: [None; 3],
                    remaining: None,
                };
                for (i, phase) in m::Phase::ALL.into_iter().enumerate() {
                    match workers[index].receive() {
                        Some(Wire::Phase(r, p, s, n)) if r == role && p == phase && n == round => {
                            attempt.phases[i] = s;
                            if !record(file, &m::phase_line(role, p, round, s)) {
                                return false;
                            }
                        }
                        Some(Wire::Failed(r, reason)) if r == role => {
                            *failure = reason.text();
                            return false;
                        }
                        _ => return false,
                    }
                }
                match workers[index].receive() {
                    Some(Wire::Budget(r, n, b)) if r == role && n == round => {
                        attempt.remaining = b;
                        if !record(file, &m::budget_line(r, n, b)) {
                            return false;
                        }
                    }
                    _ => return false,
                }
                if !m::valid_attempt(&attempt, round) {
                    return false;
                }
                samples[index].push(attempt);
            }
            if round + 1 == ROUNDS {
                for (w, r) in workers.iter().zip([Role::A, Role::B]) {
                    if w.receive() != Some(Wire::Done(r)) {
                        return false;
                    }
                }
            } else if !ready(&workers[0], Role::A, frequency)
                || !ready(&workers[1], Role::B, frequency)
            {
                return false;
            }
        }
        true
    }
    pub fn parent() -> bool {
        let Ok(mut file) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open("manual-client-phases-result.txt")
        else {
            eprintln!("client_phases_new_output_required; no clients started");
            return false;
        };
        if !record(&mut file, "RUN schema=1 attempts_per_role=3 phases=open,hello,status remaining_exact=null remaining_basis=internal_creation_bracket ui_poll_count=not_measured") { return false; }
        let token = format!(
            "{:032x}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |v| v.as_nanos())
                ^ u128::from(std::process::id())
        );
        let mut workers: Vec<Worker> = Vec::new();
        for role in [Role::A, Role::B] {
            let Some(worker) = Worker::spawn(role, &token) else {
                for worker in &mut workers {
                    let _: bool = worker.finish();
                }
                let _ = record(
                    &mut file,
                    "SUMMARY worker_start_failed=true measurement_accepted=false",
                );
                return false;
            };
            workers.push(worker);
        }
        let distinct = workers[0].child.id() != workers[1].child.id();
        let mut transport_ok = distinct;
        for w in &mut workers {
            transport_ok &= w.send(&format!("HELLO 1 {token}"));
        }
        let mut samples = [Vec::new(), Vec::new()];
        let mut frequency = None;
        let mut collector_failure = "ipc_or_owner_unconfirmed";
        if transport_ok {
            transport_ok = rounds(
                &mut workers,
                &mut samples,
                &mut frequency,
                &mut file,
                &mut collector_failure,
            );
        }
        let mut children_exited_ok = true;
        for worker in &mut workers {
            children_exited_ok &= worker.finish();
        }
        let frequency = frequency.unwrap_or(0);
        let complete = transport_ok && samples.iter().all(|s| s.len() == ROUNDS);
        let cooldown_ok = samples.iter().all(|s| m::cooldown_valid(s, frequency));
        let availability_all_ok = complete
            && samples.iter().flatten().all(|a| {
                a.phases
                    .iter()
                    .all(|s| s.is_some_and(|s| s.class.outcome == m::Outcome::Ok))
            });
        let mut accepted = complete && children_exited_ok && cooldown_ok && frequency > 0;
        for phase in m::Phase::ALL {
            let index = match phase {
                m::Phase::Open => 0,
                m::Phase::Hello => 1,
                m::Phase::Status => 2,
            };
            let skipped = samples
                .iter()
                .flatten()
                .filter(|a| a.phases[index].is_none())
                .count();
            accepted &= record(
                &mut file,
                &format!("SKIPPED phase={} count={skipped}", phase.text()),
            );
            for outcome in m::Outcome::ALL {
                let count = samples
                    .iter()
                    .flatten()
                    .filter(|a| a.phases[index].is_some_and(|s| s.class.outcome == outcome))
                    .count();
                accepted &= record(
                    &mut file,
                    &format!(
                        "CLASS phase={} outcome={} count={count}",
                        phase.text(),
                        outcome.text()
                    ),
                );
            }
        }
        if accepted {
            collector_failure = "none";
        }
        let saved=record(&mut file,&format!("SUMMARY attempts_a={} attempts_b={} frequency={frequency} collector_failure={collector_failure} distinct_os_workers={distinct} transport_ok={transport_ok} children_exited_ok={children_exited_ok} cooldown_ok={cooldown_ok} availability_all_ok={availability_all_ok} measurement_accepted={accepted} remaining_exact=null ui_poll_count=not_measured",samples[0].len(),samples[1].len()));
        accepted && saved
    }
}
