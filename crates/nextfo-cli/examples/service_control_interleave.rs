//! Explicit two-role manual worker; ordinary tests never open the installed pipe.
#[path = "support/control_interleave.rs"]
pub mod measurement;

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let Some(mode) = measurement::mode(&args) else {
        eprintln!("control_interleave_explicit_role_and_ack_required; no I/O performed");
        return std::process::ExitCode::from(2);
    };
    run(mode)
}
#[cfg(not(windows))]
fn run(_: measurement::Mode) -> std::process::ExitCode {
    eprintln!("control_interleave_windows_only; no I/O performed");
    std::process::ExitCode::from(2)
}
#[cfg(windows)]
fn run(mode: measurement::Mode) -> std::process::ExitCode {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        eprintln!("control_interleave_fixed_stdin_required; no pipe opened");
        return std::process::ExitCode::from(2);
    }
    let mut clock = NativeClock::new();
    let name = format!("nextfo-cli {}", env!("CARGO_PKG_VERSION"));
    // call_pipe itself supplies the original request-specific production budget.
    let result = measurement::worker(
        &mode,
        &mut std::io::stdin().lock(),
        &mut std::io::stdout().lock(),
        &mut clock,
        |request| nextfo_service::client::call_pipe(request, &name),
    );
    match result {
        Ok(Some(sample)) if sample.clock_valid() && sample.class.outcome == "ok" => {
            std::process::ExitCode::SUCCESS
        }
        _ => {
            eprintln!("control_interleave_worker_unconfirmed; no replay");
            std::process::ExitCode::from(1)
        }
    }
}
#[cfg(windows)]
struct NativeClock {
    frequency: Option<u64>,
}
#[cfg(windows)]
impl NativeClock {
    fn new() -> Self {
        let mut frequency = 0i64;
        // SAFETY: scalar aligned output, kernel32 retains no pointer.
        let known = unsafe { QueryPerformanceFrequency(&mut frequency) } != 0 && frequency > 0;
        Self {
            frequency: known.then_some(frequency as u64),
        }
    }
}
#[cfg(windows)]
impl measurement::Clock for NativeClock {
    fn frequency(&self) -> Option<u64> {
        self.frequency
    }
    fn now(&mut self) -> Option<u64> {
        let mut qpc = 0i64;
        // SAFETY: scalar aligned output, kernel32 retains no pointer.
        (unsafe { QueryPerformanceCounter(&mut qpc) } != 0 && qpc >= 0).then_some(qpc as u64)
    }
}
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
}
