//! Direct CLI TUN sessions have no WFP protection to fall back on.
//! A missed notification subscription or failed refresh ends the session.
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use nextfo_core::operation::OperationContext;
use nextfo_dataplane::windows_helper::{enter_cleanup, enter_context, ContextScope};
use nextfo_netwatch::{windows::ChangeNotifier, Debouncer};
use nextfo_session::{windows::WindowsTunSteps, TunSteps};

#[derive(Clone, Default)]
pub(super) struct Stop(Arc<AtomicBool>);

impl Stop {
    fn request(&self) {
        self.0.store(true, Ordering::Release);
    }
    fn requested(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
    pub(super) fn context(&self) -> OperationContext {
        let stop = self.clone();
        OperationContext::setup(Arc::new(move || stop.requested()))
    }
}

pub(super) fn run(
    steps: &mut WindowsTunSteps,
    stop: Stop,
    setup_scope: ContextScope,
    ready: impl FnOnce(),
) -> ExitCode {
    // Subscribe before any TUN mutation. One queued wake preserves changes
    // during setup, while a sticky stop wins even when the queue is full.
    let (tx, rx) = mpsc::sync_channel(1);
    let ctrl = stop.clone();
    let wake = tx.clone();
    if ctrlc::set_handler(move || {
        ctrl.request();
        let _ = wake.try_send(());
    })
    .is_err()
    {
        eprintln!("nextfo-cli: failed to install Ctrl+C handler");
        return ExitCode::FAILURE;
    }
    let registration = ChangeNotifier::register(Box::new(move || {
        let _ = tx.try_send(());
    }))
    .map_err(|failure| failure.owner);
    // Preserve any cleanup deadline installed by a failed sidecar start.
    let mut setup_scope = Some(setup_scope);
    let outcome = supervise(
        steps,
        registration,
        &stop,
        |steps| {
            steps.start_unguarded()?;
            if stop.requested() {
                return Err("startup interrupted".into());
            }
            steps.finish_setup()?;
            drop(setup_scope.take());
            if stop.requested() {
                return Err("startup interrupted".into());
            }
            ready();
            let start = Instant::now();
            wait(steps, &stop, |timeout| {
                let changed = match rx.recv_timeout(timeout) {
                    Ok(()) => true,
                    Err(mpsc::RecvTimeoutError::Timeout) => false,
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        return Err("notification channel closed".into())
                    }
                };
                Ok((changed, start.elapsed().as_millis() as u64))
            })
        },
        |owner, _| owner.shutdown_once(),
    );
    match outcome {
        Ok(code) => code,
        Err(_owner) => loop {
            eprintln!("nextfo-cli: notification shutdown unresolved. Holding callback resources without guard protection. Terminate this process to end the hold.");
            std::thread::park_timeout(Duration::from_secs(60));
        },
    }
}

fn supervise<S: TunSteps, N>(
    steps: &mut S,
    registration: Result<N, Option<N>>,
    stop: &Stop,
    run: impl FnOnce(&mut S) -> Result<(), String>,
    shutdown: impl FnOnce(&mut N, &S) -> bool,
) -> Result<ExitCode, N> {
    let (owner, result) = match registration {
        Err(owner) => (
            owner,
            Err("network-change notifications unavailable. Refusing to start unguarded TUN".into()),
        ),
        Ok(owner) if stop.requested() => (Some(owner), Err("startup interrupted".into())),
        Ok(owner) => (Some(owner), run(steps)),
    };
    if let Err(error) = &result {
        eprintln!("nextfo-cli: {error}");
    }
    let _cleanup = enter_cleanup();
    let restored = steps.restore();
    if let Err(error) = &restored {
        eprintln!("nextfo-cli: failed to restore routes/DNS: {error}");
    }
    if let Some(mut owner) = owner {
        if !shutdown(&mut owner, steps) {
            return Err(owner);
        }
    }
    if restored.is_err() || result.is_err() {
        return Ok(ExitCode::FAILURE);
    }
    println!("stopped; TUN, routes, and DNS restored; temporary clash-rs profile deleted.");
    Ok(ExitCode::SUCCESS)
}

fn wait(
    steps: &mut dyn TunSteps,
    stop: &Stop,
    mut receive: impl FnMut(Duration) -> Result<(bool, u64), String>,
) -> Result<(), String> {
    let mut debounce = Debouncer::default();
    let mut now = 0;
    loop {
        steps.check_dataplane()?;
        if stop.requested() {
            return Ok(());
        }
        let delay = debounce
            .deadline()
            .map_or(250, |d| d.saturating_sub(now).min(250));
        let (changed, time) = receive(Duration::from_millis(delay))?;
        now = time;
        if stop.requested() {
            return steps.check_dataplane();
        }
        if changed {
            steps.network_event();
            debounce.event(now);
        }
        if debounce.fire_if_due(now) {
            let _scope = enter_context(stop.context());
            steps.check_dataplane()?;
            if stop.requested() {
                return Ok(());
            }
            steps.begin_refresh().map_err(|_| {
                "network change: DNS or connection plan refresh failed. Stopping unguarded session".to_string()
            })?;
            steps.refresh_succeeded();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        events: Vec<&'static str>,
        exited: bool,
        refresh_error: bool,
        restore_error: bool,
    }

    impl TunSteps for Fake {
        fn start_tun(&mut self) -> Result<u64, String> {
            panic!("unexpected guarded start")
        }
        fn finish_setup(&mut self) -> Result<(), String> {
            panic!("fake start owns setup")
        }
        fn check_dataplane(&mut self) -> Result<(), String> {
            if self.exited {
                Err("child exited".into())
            } else {
                Ok(())
            }
        }
        fn network_event(&mut self) {
            self.events.push("net");
        }
        fn begin_refresh(&mut self) -> Result<(), String> {
            self.events.push("refresh");
            if self.refresh_error {
                Err("would retry".into())
            } else {
                Ok(())
            }
        }
        fn refresh_succeeded(&mut self) {
            self.events.push("success");
        }
        fn restore(&mut self) -> Result<(), String> {
            self.events.push("restore");
            if self.restore_error {
                Err("failed".into())
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn queued_changes_coalesce_and_stop_wake_never_becomes_network() {
        let mut fake = Fake::default();
        let stop = Stop::default();
        let mut ticks = [(true, 0), (true, 10), (false, 2010), (true, 2011)].into_iter();
        wait(&mut fake, &stop, |timeout| {
            assert!(timeout <= Duration::from_millis(250));
            let item = ticks.next().unwrap();
            if item.1 == 2011 {
                stop.request();
            }
            Ok(item)
        })
        .unwrap();
        assert_eq!(fake.events, ["net", "net", "refresh", "success"]);
    }

    #[test]
    fn continuous_burst_cannot_postpone_refresh_indefinitely() {
        let mut fake = Fake::default();
        let stop = Stop::default();
        let mut ticks = (0..=11).map(|n| n * 1000);
        wait(&mut fake, &stop, |_| {
            let ms = ticks.next().unwrap();
            if ms > 10_000 {
                stop.request();
            }
            Ok((true, ms))
        })
        .unwrap();
        assert_eq!(&fake.events[11..], ["refresh", "success"]);
    }

    #[test]
    fn refresh_error_never_retries_or_claims_retry() {
        let mut fake = Fake {
            refresh_error: true,
            ..Fake::default()
        };
        let mut ticks = [(true, 0), (false, 2000)].into_iter();
        let err = wait(&mut fake, &Stop::default(), |_| Ok(ticks.next().unwrap())).unwrap_err();
        assert!(err.contains("DNS"));
        assert!(!err.contains("retry"));
        assert_eq!(fake.events, ["net", "refresh"]);
    }

    #[test]
    fn child_exit_or_channel_loss_ends_wait() {
        let mut fake = Fake {
            exited: true,
            ..Fake::default()
        };
        assert!(wait(&mut fake, &Stop::default(), |_| panic!()).is_err());
        fake.exited = false;
        assert!(wait(&mut fake, &Stop::default(), |_| Err("closed".into())).is_err());
        assert!(fake.events.is_empty());
    }

    #[test]
    fn registration_failure_or_startup_stop_never_starts() {
        for registration in [Err(None), Err(Some(1)), Ok(1)] {
            let mut fake = Fake::default();
            let stop = Stop::default();
            if registration.is_ok() {
                stop.request();
            }
            let result = supervise(&mut fake, registration, &stop, |_| panic!(), |_, _| true);
            assert_eq!(result, Ok(ExitCode::FAILURE));
            assert_eq!(fake.events, ["restore"]);
        }
    }

    #[test]
    fn cleanup_is_ordered_and_unresolved_owner_is_returned_once() {
        for registration in [Err(Some(7)), Ok(7)] {
            let mut fake = Fake {
                restore_error: true,
                ..Fake::default()
            };
            let result = supervise(
                &mut fake,
                registration,
                &Stop::default(),
                |_| Err("failed".into()),
                |owner, steps| {
                    assert_eq!(steps.events, ["restore"]);
                    *owner += 1;
                    false
                },
            );
            assert_eq!(result, Err(8));
        }
    }

    #[test]
    fn session_and_restore_must_both_succeed() {
        for (run_ok, restore_error) in [(true, false), (false, false), (true, true)] {
            let mut fake = Fake {
                restore_error,
                ..Fake::default()
            };
            let result = supervise(
                &mut fake,
                Ok(()),
                &Stop::default(),
                |_| {
                    if run_ok {
                        Ok(())
                    } else {
                        Err("setup failed".into())
                    }
                },
                |_, steps| {
                    assert_eq!(steps.events, ["restore"]);
                    true
                },
            );
            assert_eq!(
                result,
                Ok(if run_ok && !restore_error {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                })
            );
        }
    }
}
