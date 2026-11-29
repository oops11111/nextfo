//! Explicit two-process read-only diagnostic, never run by default tests.
#![cfg_attr(not(windows), allow(dead_code))]
#[allow(dead_code)]
#[path = "../../nextfo-cli/examples/support/overlap_measurement.rs"]
mod m;
#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Usage,
    Parent(String),
    Worker(m::Role, String),
}
fn mode(args: &[String]) -> Mode {
    let marker_ok = |s: &str| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit());
    match args {
        [flag, marker] if flag == "--run-live-service-correlation" && marker_ok(marker) => {
            Mode::Parent(marker.clone())
        }
        [flag, role, marker] if flag == "--service-timing-worker" && marker_ok(marker) => {
            m::Role::parse(role).map_or(Mode::Usage, |r| Mode::Worker(r, marker.clone()))
        }
        _ => Mode::Usage,
    }
}
#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("windows_only_no_requests");
    std::process::ExitCode::from(2)
}
#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let ok = match mode(&args) {
        Mode::Parent(marker) => manual::parent(&marker),
        Mode::Worker(role, marker) => manual::worker(role, &marker),
        Mode::Usage => {
            eprintln!("explicit_manual_gate_required_no_requests");
            return std::process::ExitCode::from(2);
        }
    };
    if ok {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::from(1)
    }
}
fn replies_complete(count: usize, all_ok: bool) -> bool {
    count == 2 && all_ok
}
fn read_output(
    mut reader: impl std::io::BufRead,
    mut emit: impl FnMut(Option<m::Wire>) -> bool,
) -> m::Drain {
    let mut frames = 0;
    loop {
        match m::bounded_line(&mut reader) {
            Ok(Some(line)) => {
                frames += 1;
                let wire = m::parse_wire(&line);
                let invalid = frames > 3
                    || !matches!(
                        wire,
                        Some(m::Wire::Ready(..) | m::Wire::Sample(..) | m::Wire::Done(..))
                    );
                let sent = emit(if invalid { None } else { wire });
                if invalid || !sent {
                    let mut d = m::drain(reader);
                    d.failed |= invalid;
                    return d;
                }
            }
            Ok(None) => return m::Drain::default(),
            Err(_) => {
                let _ = emit(None);
                let mut d = m::drain(reader);
                d.failed = true;
                return d;
            }
        }
    }
}
#[cfg(windows)]
mod manual {
    use super::{m, read_output, replies_complete};
    use m::{Role, Sample, Wire};
    use std::fs::{File, OpenOptions};
    use std::io::{self, BufReader, IsTerminal, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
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
            eprintln!("service_correlation_output_unconfirmed; measurement_accepted=false");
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
        let name = format!("nextfo-status-timing-v1:{token}:{}", role.text());
        let mut output = io::stdout().lock();
        let ready = format!("READY 1 {} {}", role.text(), clock.frequency);
        if send(&mut output, &ready).is_err() {
            return false;
        }
        for round in 0..1 {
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
                .args(["--service-timing-worker", role.text(), token])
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
                    .spawn(move || read_output(BufReader::new(stdout), |row| tx.send(row).is_ok()))
                    .ok()?,
            );
            worker.stderr = Some(
                thread::Builder::new()
                    .name("overlap-error-drain".into())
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
                        eprintln!("service_correlation_owner_exit_unconfirmed; retaining owner");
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

    pub fn parent(marker: &str) -> bool {
        let Ok(mut file) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open("manual-service-correlation.txt")
        else {
            eprintln!("new_output_required_no_requests");
            return false;
        };
        if !record(
            &mut file,
            "RUN roles=2 attempts_per_role=1 ui_poll_count=not_measured",
        ) {
            return false;
        }
        let mut workers: Vec<Worker> = Vec::new();
        for role in [Role::A, Role::B] {
            let Some(worker) = Worker::spawn(role, marker) else {
                for worker in &mut workers {
                    let _ = worker.finish();
                }
                let _ = record(
                    &mut file,
                    "SUMMARY collector_failure=worker_start_failed measurement_complete=false",
                );
                return false;
            };
            workers.push(worker);
        }
        let distinct = workers[0].child.id() != workers[1].child.id();
        let mut ok = distinct;
        for worker in &mut workers {
            ok &= worker.send(&format!("HELLO 1 {marker}"));
        }
        let mut frequency = None;
        for (worker, role) in workers.iter().zip([Role::A, Role::B]) {
            match worker.receive() {
                Some(Wire::Ready(r, f)) if r == role => {
                    if let Some(previous) = frequency {
                        ok &= previous == f;
                    } else {
                        frequency = Some(f);
                    }
                }
                _ => ok = false,
            }
        }
        let mut all_ok = true;
        let mut complete = 0;
        if ok {
            for worker in &mut workers {
                ok &= worker.send("GO 1 0");
            }
            if ok {
                for (worker, role) in workers.iter().zip([Role::A, Role::B]) {
                    match worker.receive() {
                        Some(Wire::Sample(r, s)) if r == role && s.round == 0 => {
                            complete += 1;
                            all_ok &= s.class.outcome == m::Outcome::Ok;
                            ok &= record(&mut file, &m::sample_line(r, s));
                        }
                        _ => ok = false,
                    }
                    if worker.receive() != Some(Wire::Done(role)) {
                        ok = false;
                    }
                }
            }
        }
        let mut children_ok = true;
        for worker in &mut workers {
            children_ok &= worker.finish();
        }
        let exited = workers.iter().all(|w| w.finished);
        ok &= children_ok && exited && complete == 2 && frequency.is_some();
        let all_ok = replies_complete(complete, all_ok);
        let saved=record(&mut file,&format!("SUMMARY complete={complete} frequency={} distinct_os_workers={distinct} owners_exited={exited} children_ok={children_ok} measurement_complete={ok} replies_all_ok={all_ok} ui_poll_count=not_measured",frequency.unwrap_or(0)));
        ok && saved
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_gate_and_worker_inputs_only() {
        assert!(!replies_complete(0, true));
        assert!(!replies_complete(1, true));
        assert!(!replies_complete(2, false));
        assert!(replies_complete(2, true));
        for args in [
            vec![],
            vec!["--help"],
            vec!["--run-live-service-correlation", "bad"],
            vec![
                "--service-timing-worker",
                "unknown",
                "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ],
        ] {
            assert_eq!(
                mode(&args.into_iter().map(String::from).collect::<Vec<_>>()),
                Mode::Usage
            );
        }
        assert!(matches!(
            mode(&["--run-live-service-correlation".into(), "a".repeat(32)]),
            Mode::Parent(_)
        ));
    }
    #[test]
    fn three_frame_cap_and_malformed_tail_stay_failed() {
        let prefix = b"READY 1 A 1000\nSAMPLE 1 A 0 1 2 ok none none none 0\nDONE 1 A\n";
        for tail in [&b"DONE 1 A\n"[..], &[255, b'\n'][..], &b"partial"[..]] {
            let mut input = prefix.to_vec();
            input.extend_from_slice(tail);
            let d = read_output(std::io::Cursor::new(input), |row| row.is_some());
            assert!(d.failed);
        }
        assert!(!read_output(std::io::Cursor::new(prefix), |_| true).failed);
    }
}
