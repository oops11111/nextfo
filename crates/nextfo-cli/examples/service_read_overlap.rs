//! Explicit, read-only manual entry. Never run by ordinary tests.
#[cfg(windows)]
#[path = "support/overlap_measurement.rs"]
mod measurement;

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("manual_overlap_windows_only; no I/O performed");
    std::process::ExitCode::from(2)
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use measurement::Mode;
    let args: Vec<_> = std::env::args().skip(1).collect();
    let result = match measurement::mode(&args) {
        Mode::Usage => {
            eprintln!("explicit --run-live-status-baseline required; no I/O performed");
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
    use super::measurement::{self as m, Role, Sample, Wire, ROUNDS};
    use std::fs::{File, OpenOptions};
    use std::io::{self, BufReader, IsTerminal, Read, Write};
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
            eprintln!("manual_overlap_output_unconfirmed; measurement_accepted=false");
            return false;
        }
        println!("{line}");
        true
    }

    pub fn worker(role: Role, token: &str) -> bool {
        // A bare worker invocation at a console cannot produce a request.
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
        let name = format!("nextfo-cli {}", env!("CARGO_PKG_VERSION"));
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
            let request = nextfo_service::protocol::Request::Status;
            let Some(start) = clock.now() else {
                return false;
            };
            // Exactly the production CLI pipe path: open, hello, Status, reply.
            let result = nextfo_service::client::call_pipe(request, &name);
            let Some(end) = clock.now() else {
                return false;
            };
            let completed = Instant::now();
            if end < start {
                return false;
            }
            let sample = Sample {
                round,
                start,
                end,
                class: m::classify(&result),
            };
            drop(result); // No response/ProtocolError.message enters stdout or Debug.
            if send(&mut output, &m::sample_line(role, sample)).is_err() {
                return false;
            }
            thread::sleep(Duration::from_millis(100).saturating_sub(completed.elapsed()));
            if round + 1 != ROUNDS && send(&mut output, &ready).is_err() {
                return false;
            }
        }
        send(&mut output, &format!("DONE 1 {}", role.text())).is_ok()
    }

    #[derive(Default)]
    struct Drain {
        bytes: u64,
        failed: bool,
    }
    fn drain(mut reader: impl Read) -> Drain {
        let mut result = Drain::default();
        let mut buffer = [0u8; 4096];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => return result,
                Ok(n) => result.bytes = result.bytes.saturating_add(n as u64),
                Err(_) => {
                    result.failed = true;
                    return result;
                }
            }
        }
    }
    struct Worker {
        child: Child,
        input: Option<ChildStdin>,
        rx: Option<Receiver<Option<Wire>>>,
        stdout: Option<JoinHandle<Drain>>,
        stderr: Option<JoinHandle<Drain>>,
        finished: bool,
    }
    impl Worker {
        fn spawn(role: Role, token: &str) -> Option<Self> {
            let child = Command::new(std::env::current_exe().ok()?)
                .args(["--live-status-worker", role.text(), token])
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
                    .name("overlap-output".into())
                    .spawn(move || {
                        let mut reader = BufReader::new(stdout);
                        let mut messages = 0;
                        loop {
                            match m::bounded_line(&mut reader) {
                                Ok(Some(line)) => {
                                    messages += 1;
                                    if messages > 2 * ROUNDS + 1 {
                                        let _ = tx.send(None);
                                        let mut discarded = drain(reader);
                                        discarded.failed = true;
                                        return discarded;
                                    }
                                    let parsed = m::parse_wire(&line);
                                    let valid = parsed.is_some();
                                    if tx.send(parsed).is_err() || !valid {
                                        let mut discarded = drain(reader);
                                        discarded.failed |= !valid;
                                        return discarded;
                                    }
                                }
                                Ok(None) => return Drain::default(),
                                Err(_) => {
                                    let _ = tx.send(None);
                                    return drain(reader);
                                }
                            }
                        }
                    })
                    .ok()?,
            );
            worker.stderr = Some(
                thread::Builder::new()
                    .name("overlap-error-drain".into())
                    .spawn(move || drain(stderr))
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
                        eprintln!("manual_overlap_owner_exit_unconfirmed; retaining owner");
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
        samples: &mut [Vec<Sample>; 2],
        frequency: &mut Option<u64>,
        offered: &mut usize,
        file: &mut File,
    ) -> bool {
        if !ready(&workers[0], Role::A, frequency) || !ready(&workers[1], Role::B, frequency) {
            return false;
        }
        for round in 0..ROUNDS {
            *offered += 1;
            for w in workers.iter_mut() {
                if !w.send(&format!("GO 1 {round}")) {
                    return false;
                }
            }
            for (index, role) in [Role::A, Role::B].into_iter().enumerate() {
                match workers[index].receive() {
                    Some(Wire::Sample(r, sample)) if r == role && sample.round == round => {
                        samples[index].push(sample);
                        if !record(file, &m::sample_line(r, sample)) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            if round + 1 == ROUNDS {
                for (w, role) in workers.iter().zip([Role::A, Role::B]) {
                    if w.receive() != Some(Wire::Done(role)) {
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
    fn report(samples: &[Sample], role: Role, frequency: u64, file: &mut File) -> bool {
        let mut saved = true;
        for outcome in m::Outcome::ALL {
            let mut durations: Vec<_> = samples
                .iter()
                .filter(|s| s.class.outcome == outcome)
                .filter_map(|s| m::micros(s.end - s.start, frequency))
                .collect();
            let count = durations.len();
            if let Some((p50, p95, max)) = m::distribution(&mut durations) {
                saved &= record(file, &format!("CLASS role={} outcome={} count={count} p50_us={p50} p95_us={p95} max_us={max}", role.text(), outcome.text()));
            } else {
                saved &= record(
                    file,
                    &format!(
                        "CLASS role={} outcome={} count={count}",
                        role.text(),
                        outcome.text()
                    ),
                );
            }
        }
        saved
    }
    pub fn parent() -> bool {
        let Ok(mut file) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open("manual-overlap-result.txt")
        else {
            eprintln!("manual_overlap_new_output_required; no clients started");
            return false;
        };
        if !record(&mut file, "RUN schema=1 cli_kind=production_client_helper_os_processes ui_poll_count=not_measured") { return false; }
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
        let mut offered = 0;
        if transport_ok {
            transport_ok = rounds(
                &mut workers,
                &mut samples,
                &mut frequency,
                &mut offered,
                &mut file,
            );
        }
        let mut children_exited_ok = true;
        for worker in &mut workers {
            children_exited_ok &= worker.finish();
        }
        let frequency = frequency.unwrap_or(0);
        for (s, r) in samples.iter().zip([Role::A, Role::B]) {
            transport_ok &= report(s, r, frequency, &mut file);
        }
        let overlap = m::analyze(&samples[0], &samples[1]);
        let unknown = samples.iter().flatten().filter(|s| s.class.unknown).count();
        let mut accepted = false;
        let availability_all_ok = samples.iter().map(Vec::len).sum::<usize>() == 2 * ROUNDS
            && samples
                .iter()
                .flatten()
                .all(|s| s.class.outcome == m::Outcome::Ok);
        let cooldown_ok = samples.iter().all(|s| m::cooldown_valid(s, frequency));
        if let Ok(mut overlap) = overlap {
            accepted = transport_ok
                && children_exited_ok
                && cooldown_ok
                && frequency > 0
                && overlap.paired == ROUNDS
                && overlap.strict == ROUNDS
                && overlap.ambiguous == 0
                && unknown == 0;
            let mut us: Vec<_> = overlap
                .certified_ticks
                .drain(..)
                .filter_map(|v| m::micros(v, frequency))
                .collect();
            if let Some((p50, p95, max)) = m::distribution(&mut us) {
                accepted &= record(
                    &mut file,
                    &format!("OVERLAP p50_us={p50} p95_us={p95} max_us={max}"),
                );
            }
            accepted &= record(&mut file, &format!("SUMMARY offered={offered} paired={} strict={} certified={} ambiguous={} unknown={unknown} frequency={frequency} transport_ok={transport_ok} children_exited_ok={children_exited_ok} distinct_os_workers={distinct} cooldown_ok={cooldown_ok} availability_all_ok={availability_all_ok} ui_poll_count=not_measured measurement_accepted={accepted}", overlap.paired, overlap.strict, us.len(), overlap.ambiguous));
        } else {
            let _ = record(&mut file, &format!("SUMMARY offered={offered} samples_a={} samples_b={} measurement=incomplete transport_ok={transport_ok} children_exited_ok={children_exited_ok} unknown={unknown} measurement_accepted=false", samples[0].len(), samples[1].len()));
        }
        accepted
    }
}
