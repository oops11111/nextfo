#[test]
fn release_requires_affirmative_idle_and_clean_readback() {
    use nextfo_service::protocol::GuardSummary;
    struct Release(usize, StatusReport);
    impl Backend for Release {
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            assert!(matches!(request, Request::Status));
            Ok(Response::Status {
                status: self.1.clone(),
            })
        }
        fn release_protection(&mut self) -> Result<(), Failure> {
            self.0 += 1;
            Ok(())
        }
    }
    let mut b = Release(0, status(UiState::Unprotected, 1));
    assert_eq!(
        release_once(&mut b),
        Outcome::Failed(Command::Unlock, Failure::Unknown)
    );
    b.1.guard = Some(GuardSummary {
        provider_present: false,
        sublayer_present: false,
        block_filters: 0,
        permit_filters: 0,
    });
    assert_eq!(release_once(&mut b), Outcome::Done(Command::Unlock));
    b.1.guard_error = Some("invalid".into());
    assert_eq!(
        release_once(&mut b),
        Outcome::Failed(Command::Unlock, Failure::Unknown)
    );
    assert_eq!(b.0, 3);
    assert_eq!(
        PipeBackend.call(Request::ReleaseProtection {
            confirm: UNLOCK_CONFIRM.into()
        }),
        Err(Failure::Protocol)
    );
}

struct ExplicitUnlockBackend {
    elevated: usize,
    ordinary_unlock: usize,
    result: Result<u32, crate::elevate::ElevateError>,
}
impl Backend for ExplicitUnlockBackend {
    fn call(&mut self, request: Request) -> Result<Response, Failure> {
        if matches!(request, Request::Unlock { .. }) {
            self.ordinary_unlock += 1;
            Ok(Response::Unlocked {
                filters_deleted: 0,
                was_noop: true,
            })
        } else if matches!(request, Request::Status) {
            Ok(Response::Status {
                status: status(UiState::Unprotected, 2),
            })
        } else {
            Err(Failure::Unreachable)
        }
    }
    fn unlock(&mut self) -> Result<(), Failure> {
        self.elevated += 1;
        struct FixedElevator(Result<u32, crate::elevate::ElevateError>);
        impl crate::elevate::Elevator for FixedElevator {
            fn run_elevated(
                &self,
                program: &std::path::Path,
                parameters: &str,
                _budget: std::time::Duration,
            ) -> Result<u32, crate::elevate::ElevateError> {
                assert!(program.ends_with("nextfo-cli.exe"));
                assert_eq!(parameters, "guard unlock --i-understand --via-service");
                self.0
            }
        }
        let exe = if cfg!(windows) {
            std::path::Path::new("C:/Nextfo/nextfo-ui.exe")
        } else {
            std::path::Path::new("/opt/nextfo/nextfo-ui.exe")
        };
        crate::elevate::unlock_guard(&FixedElevator(self.result), exe, &|_| true)
    }
}
#[test]
fn confirmed_unlock_dispatch_never_uses_ordinary_pipe() {
    let mut backend = ExplicitUnlockBackend {
        elevated: 0,
        ordinary_unlock: 0,
        result: Ok(0),
    };
    assert_eq!(
        run_command(&mut backend, Command::Unlock, None),
        Outcome::Done(Command::Unlock)
    );
    assert_eq!(
        backend.ordinary_unlock, 0,
        "confirmed Unlock must use the privileged dispatch"
    );
    assert_eq!(backend.elevated, 1);
}

#[test]
fn elevated_unlock_exit_zero_is_verified_against_service_status() {
    // P1-41: exit 0 from the elevated CLI is not success by itself;
    // the service must report Unprotected with a clean guard.
    struct VerifyBackend {
        status_reply: Result<Response, Failure>,
    }
    impl Backend for VerifyBackend {
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            assert!(matches!(request, Request::Status));
            self.status_reply.clone()
        }
        fn unlock(&mut self) -> Result<(), Failure> {
            Ok(())
        }
    }
    let mut dirty = status(UiState::Unprotected, 2);
    dirty.guard = Some(nextfo_service::protocol::GuardSummary {
        provider_present: true,
        sublayer_present: true,
        permit_filters: 0,
        block_filters: 3,
    });
    for (reply, expected) in [
        (
            Ok(Response::Status {
                status: status(UiState::Unprotected, 2),
            }),
            Outcome::Done(Command::Unlock),
        ),
        (
            Ok(Response::Status {
                status: status(
                    UiState::Blocked {
                        reason: BlockReason::KeptAfterDisconnect,
                    },
                    2,
                ),
            }),
            Outcome::Failed(Command::Unlock, Failure::Unknown),
        ),
        (
            Ok(Response::Status { status: dirty }),
            Outcome::Failed(Command::Unlock, Failure::Unknown),
        ),
        (
            Err(Failure::Unreachable),
            Outcome::Failed(Command::Unlock, Failure::Unknown),
        ),
    ] {
        let mut backend = VerifyBackend {
            status_reply: reply,
        };
        assert_eq!(run_command(&mut backend, Command::Unlock, None), expected);
    }
}

#[test]
fn ordinary_pipe_backend_rejects_unlock_before_any_io() {
    assert_eq!(
        PipeBackend.call(request_for(Command::Unlock, None)),
        Err(Failure::Protocol)
    );
}

#[test]
fn unlock_worker_preserves_ticket_and_never_replays_unknown() {
    struct UnknownBackend {
        unlocks: usize,
        reads: usize,
    }
    impl Backend for UnknownBackend {
        fn call(&mut self, request: Request) -> Result<Response, Failure> {
            assert!(matches!(request, Request::Status));
            self.reads += 1;
            Ok(Response::Status {
                status: status(UiState::Unprotected, 2),
            })
        }
        fn unlock(&mut self) -> Result<(), Failure> {
            self.unlocks += 1;
            Err(Failure::Unknown)
        }
    }
    let (tx, rx) = mpsc::channel();
    let (up, updates) = mpsc::channel();
    tx.send(Ticketed {
        ticket: 7,
        value: Job::Run(Command::Unlock),
    })
    .unwrap();
    let wakes = std::cell::Cell::new(0);
    let mut backend = UnknownBackend {
        unlocks: 0,
        reads: 0,
    };
    run_worker(
        &mut backend,
        &rx,
        &up,
        &|| {
            let n = wakes.get() + 1;
            wakes.set(n);
            if n == 2 {
                tx.send(Ticketed {
                    ticket: 7,
                    value: Job::Stop,
                })
                .unwrap();
            }
        },
        Duration::ZERO,
    );
    let out: Vec<_> = updates.try_iter().collect();
    assert!(matches!(
        &out[..],
        [
            Ticketed {
                ticket: 7,
                value: Update::Outcome(Outcome::Failed(Command::Unlock, Failure::Unknown))
            },
            Ticketed {
                ticket: 7,
                value: Update::Status(Ok(_))
            },
            Ticketed {
                ticket: 7,
                value: Update::RecoveryFinished
            }
        ]
    ));
    assert_eq!((backend.unlocks, backend.reads), (1, 1));
}

#[test]
fn elevated_unlock_failure_never_falls_back_to_ordinary_pipe() {
    use crate::elevate::ElevateError;
    for (result, expected) in [
        (Ok(1), Failure::Unknown),
        (Err(ElevateError::StartedUnknown), Failure::Unknown),
        (Err(ElevateError::Cancelled), Failure::ElevationCancelled),
        (Err(ElevateError::Os(5)), Failure::ElevationFailed),
    ] {
        let mut backend = ExplicitUnlockBackend {
            elevated: 0,
            ordinary_unlock: 0,
            result,
        };
        assert_eq!(
            run_command(&mut backend, Command::Unlock, None),
            Outcome::Failed(Command::Unlock, expected)
        );
        assert_eq!((backend.elevated, backend.ordinary_unlock), (1, 0));
    }
}
