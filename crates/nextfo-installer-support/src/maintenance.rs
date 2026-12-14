//! Shared, fail-closed ordering for the journaled start barrier.
//!
//! The Windows entrypoint supplies a real protected journal and a single
//! retained SCM service handle. This private seam lets tests exercise the same
//! ordering without opening SCM or the protected system journal.

use nextfo_payload_manifest_contract::journal::{Operation, OperationResult};

use crate::config_profile::{
    matches_fixed_profile_with_start, ProfileFields, SERVICE_AUTO_START, SERVICE_DISABLED,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum JournalFailureKind {
    ActorUnavailable,
    ActorRejected,
    Busy,
    Cancelled,
    ExistingStateRequiresReview,
    CreationMayRemain,
    PendingUnknown,
    InvalidManifestOrScope,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarrierCause {
    CancelledBeforeEffect,
    ProfileChangedBeforeEffect,
    CommandChangedBeforeEffect,
    CommandReadbackMismatch,
    ChangeFailureAndReadbackUnavailable,
    ChangeFailureWithDisabledReadback,
    ChangeFailureWithOtherReadback,
    ReadbackUnavailable,
    ReadbackMismatch,
    ConfirmedEffectCouldNotBeRecorded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartBarrierFailure {
    UnsupportedPlatform,
    ServiceUnavailable,
    MalformedConfiguration,
    ConfigurationMismatch,
    CommandMismatch,
    Cancelled,
    StorageRefused(JournalFailureKind),
    Rejected {
        cause: BarrierCause,
        result_error: Option<JournalFailureKind>,
    },
    Unknown {
        cause: BarrierCause,
        result_error: Option<JournalFailureKind>,
    },
    CancelledAfterConfirmation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) enum ServiceReadFailure {
    Unavailable,
    Malformed,
}

#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) trait JournalPort {
    type Receipt;

    fn record_intent(&mut self, operation: Operation) -> Result<Self::Receipt, JournalFailureKind>;
    fn record_result(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
    ) -> Result<(), JournalFailureKind>;

    #[cfg(feature = "i2-owner-stop")]
    fn record_result_with_check(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
        should_abort: &mut dyn FnMut() -> bool,
    ) -> Result<(), JournalFailureKind> {
        if should_abort() {
            return Err(JournalFailureKind::Cancelled);
        }
        self.record_result(receipt, result)
    }
}

#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) trait ServiceConfigPort {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure>;
    fn disable_start_mode(&mut self) -> Result<(), ()>;

    fn verify_bound_old_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
        Ok(true)
    }
}

#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn check_bound_old_image_command<S: ServiceConfigPort>(
    service: &mut S,
) -> Result<(), StartBarrierFailure> {
    match service.verify_bound_old_image_command() {
        Ok(true) => Ok(()),
        Ok(false) => Err(StartBarrierFailure::CommandMismatch),
        Err(error) => Err(map_read_failure(error)),
    }
}

#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn match_start_type(
    fields: ProfileFields,
    expected_start_type: u32,
) -> Result<(), StartBarrierFailure> {
    matches_fixed_profile_with_start(fields, expected_start_type).map_err(|error| match error {
        crate::PreflightRefusal::MalformedConfiguration => {
            StartBarrierFailure::MalformedConfiguration
        }
        crate::PreflightRefusal::ConfigurationMismatch => {
            StartBarrierFailure::ConfigurationMismatch
        }
        crate::PreflightRefusal::Unavailable => StartBarrierFailure::ServiceUnavailable,
        crate::PreflightRefusal::UnsupportedPlatform => StartBarrierFailure::UnsupportedPlatform,
    })
}

#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn map_read_failure(error: ServiceReadFailure) -> StartBarrierFailure {
    match error {
        ServiceReadFailure::Unavailable => StartBarrierFailure::ServiceUnavailable,
        ServiceReadFailure::Malformed => StartBarrierFailure::MalformedConfiguration,
    }
}

#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn record_nonconfirmed<J: JournalPort>(
    journal: &mut J,
    receipt: J::Receipt,
    result: OperationResult,
    cause: BarrierCause,
) -> StartBarrierFailure {
    let result_error = journal.record_result(receipt, result).err();
    match result {
        OperationResult::Failed => StartBarrierFailure::Rejected {
            cause,
            result_error,
        },
        OperationResult::Unknown => StartBarrierFailure::Unknown {
            cause,
            result_error,
        },
        OperationResult::Confirmed => unreachable!("confirmed uses the success path"),
    }
}

/// Run the production ordering over a single service adapter and one writer.
/// The factory is deliberately invoked only after an initial read-only profile
/// check, so a plainly ineligible service does not consume a fresh journal leaf.
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) fn execute_start_barrier<J, S, F, C>(
    service: &mut S,
    create_journal: F,
    mut is_cancelled: C,
) -> Result<J, StartBarrierFailure>
where
    J: JournalPort,
    S: ServiceConfigPort,
    F: FnOnce() -> Result<J, JournalFailureKind>,
    C: FnMut() -> bool,
{
    if is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }
    let initial = service.read_profile().map_err(map_read_failure)?;
    match_start_type(initial, SERVICE_AUTO_START)?;
    check_bound_old_image_command(service)?;

    let mut journal = create_journal().map_err(StartBarrierFailure::StorageRefused)?;
    if is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }

    // Recheck the same retained handle after protected-writer creation and
    // before recording the intent. No service configuration has changed.
    let before_intent = service.read_profile().map_err(map_read_failure)?;
    match_start_type(before_intent, SERVICE_AUTO_START)?;
    check_bound_old_image_command(service)?;

    if is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }
    let receipt = journal
        .record_intent(Operation::AcquireStartBarrier)
        .map_err(StartBarrierFailure::StorageRefused)?;

    if is_cancelled() {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Failed,
            BarrierCause::CancelledBeforeEffect,
        ));
    }

    // Final same-handle check immediately before the synchronous SCM effect.
    let before_effect = match service.read_profile() {
        Ok(fields) if match_start_type(fields, SERVICE_AUTO_START).is_ok() => fields,
        Ok(_) => {
            return Err(record_nonconfirmed(
                &mut journal,
                receipt,
                OperationResult::Failed,
                BarrierCause::ProfileChangedBeforeEffect,
            ));
        }
        Err(_) => {
            return Err(record_nonconfirmed(
                &mut journal,
                receipt,
                OperationResult::Failed,
                BarrierCause::ReadbackUnavailable,
            ));
        }
    };
    if let Err(error) = check_bound_old_image_command(service) {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Failed,
            match error {
                StartBarrierFailure::CommandMismatch => BarrierCause::CommandChangedBeforeEffect,
                _ => BarrierCause::ReadbackUnavailable,
            },
        ));
    }
    debug_assert_eq!(before_effect.start_type, SERVICE_AUTO_START);

    if is_cancelled() {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Failed,
            BarrierCause::CancelledBeforeEffect,
        ));
    }

    // The native adapter is synchronous. If cancellation arrives once this
    // starts, it cannot interrupt the call; we always perform the readback.
    let change_succeeded = service.disable_start_mode().is_ok();
    let after_effect = match service.read_profile() {
        Ok(fields) => fields,
        Err(_) => {
            return Err(record_nonconfirmed(
                &mut journal,
                receipt,
                OperationResult::Unknown,
                if change_succeeded {
                    BarrierCause::ReadbackUnavailable
                } else {
                    BarrierCause::ChangeFailureAndReadbackUnavailable
                },
            ));
        }
    };
    let command_after_effect = service.verify_bound_old_image_command();
    if command_after_effect != Ok(true) {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Unknown,
            if !change_succeeded {
                match command_after_effect {
                    Ok(false) => BarrierCause::ChangeFailureWithOtherReadback,
                    Err(_) => BarrierCause::ChangeFailureAndReadbackUnavailable,
                    Ok(true) => unreachable!(),
                }
            } else {
                match command_after_effect {
                    Ok(false) => BarrierCause::CommandReadbackMismatch,
                    Err(_) => BarrierCause::ReadbackUnavailable,
                    Ok(true) => unreachable!(),
                }
            },
        ));
    }

    if !change_succeeded {
        let cause = if after_effect.start_type == SERVICE_DISABLED
            && match_start_type(after_effect, SERVICE_DISABLED).is_ok()
        {
            BarrierCause::ChangeFailureWithDisabledReadback
        } else {
            BarrierCause::ChangeFailureWithOtherReadback
        };
        // A failed synchronous mutation call plus a later config snapshot does
        // not prove that no effect occurred in between; always retain Unknown.
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Unknown,
            cause,
        ));
    }

    if match_start_type(after_effect, SERVICE_DISABLED).is_err() {
        return Err(record_nonconfirmed(
            &mut journal,
            receipt,
            OperationResult::Unknown,
            BarrierCause::ReadbackMismatch,
        ));
    }

    if let Err(error) = journal.record_result(receipt, OperationResult::Confirmed) {
        return Err(StartBarrierFailure::Unknown {
            cause: BarrierCause::ConfirmedEffectCouldNotBeRecorded,
            result_error: Some(error),
        });
    }
    if is_cancelled() {
        return Err(StartBarrierFailure::CancelledAfterConfirmation);
    }
    Ok(journal)
}

#[cfg(feature = "i2-owner-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnerStopFailureKind {
    DeadlineBeforeIntent,
    DeadlineBeforeStop,
    CancelledBeforeIntent,
    ServiceUnavailable,
    ConfigurationMismatch,
    CommandMismatch,
    PeerMismatch,
    JournalRefused,
    CancelledBeforeStop,
    StopOutcomeUnknown,
    ProcessWaitTimeout,
    ProcessWaitUnknown,
    ServiceNotStopped,
    ServiceExitFailed,
    /// I-8: upgrade requires the old service Running; a stopped old
    /// service is refused by name before any stop intent is journaled.
    ServiceNotRunning,
    ConfigurationNotDisabled,
    ResultUnknown,
}

#[cfg(feature = "i2-owner-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) struct OwnerStopOutcomeFailure {
    pub cause: OwnerStopFailureKind,
    pub journal_error: Option<JournalFailureKind>,
}

#[cfg(feature = "i2-owner-stop")]
impl From<OwnerStopFailureKind> for OwnerStopOutcomeFailure {
    fn from(cause: OwnerStopFailureKind) -> Self {
        Self {
            cause,
            journal_error: None,
        }
    }
}

#[cfg(feature = "i2-owner-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum OwnerServiceState {
    Running,
    #[cfg(any(windows, feature = "i2-image-stop"))]
    #[allow(dead_code)] // constructed only under i2-image-stop/tests
    StartPending,
    Stopped,
    Other,
}

#[cfg(feature = "i2-owner-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct OwnerServiceSnapshot {
    pub own_process: bool,
    pub state: OwnerServiceState,
    pub process_id: u32,
    /// Derived only from the documented Win32 exit code on STOPPED. The
    /// service-specific field is undefined for ordinary Win32 exit statuses.
    pub normal_exit: bool,
}

#[cfg(feature = "i2-owner-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) enum PeerWait {
    Signaled,
    Timeout,
    Unknown,
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) trait OwnerStopServicePort: ServiceConfigPort {
    fn query_owner_status(&mut self) -> Result<OwnerServiceSnapshot, ()>;
    fn stop_owner(&mut self) -> Result<(), ()>;
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) trait OwnerStopPeerPort {
    fn matches_service_process(&mut self, process_id: u32) -> Result<bool, ()>;
    fn wait_for_exit(&mut self, timeout_ms: u32) -> PeerWait;
}

#[cfg(feature = "i2-image-stop")]
pub(crate) trait ImageSwitchServicePort: ServiceConfigPort {
    fn change_binary_path(&mut self) -> Result<(), ()>;
    fn verify_bound_new_image_command(&mut self) -> Result<bool, ServiceReadFailure>;
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageSwitchFailureKind {
    Cancelled,
    ProfileMismatch,
    OldCommandMismatch,
    Journal(JournalFailureKind),
    ChangeOutcomeUnknown,
    ReadbackUnavailable,
    ReadbackMismatch,
    ResultUnknown,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ImageSwitchFailure {
    pub kind: ImageSwitchFailureKind,
    pub journal_error: Option<JournalFailureKind>,
}

#[cfg(feature = "i2-image-stop")]
fn switch_result<J: JournalPort>(
    journal: &mut J,
    receipt: J::Receipt,
    result: OperationResult,
    kind: ImageSwitchFailureKind,
    cancelled: &mut dyn FnMut() -> bool,
) -> ImageSwitchFailure {
    ImageSwitchFailure {
        kind,
        journal_error: journal
            .record_result_with_check(receipt, result, cancelled)
            .err(),
    }
}

/// Switch only the stored binary path after the prior stop capability has
/// been confirmed. The caller retains journal/service/image owners on every
/// path; an error after the mutation call begins is always recorded Unknown.
#[cfg(feature = "i2-image-stop")]
pub(crate) fn execute_staged_image_switch<J, S, V, C>(
    journal: &mut J,
    service: &mut S,
    mut verify_candidate: V,
    mut cancelled: C,
) -> Result<(), ImageSwitchFailure>
where
    J: JournalPort,
    S: ImageSwitchServicePort,
    V: FnMut() -> Result<(), ImageSwitchFailureKind>,
    C: FnMut() -> bool,
{
    let mut check_old = |service: &mut S| -> Result<(), ImageSwitchFailureKind> {
        match_start_type(
            service
                .read_profile()
                .map_err(|_| ImageSwitchFailureKind::ProfileMismatch)?,
            SERVICE_DISABLED,
        )
        .map_err(|_| ImageSwitchFailureKind::ProfileMismatch)?;
        match service.verify_bound_old_image_command() {
            Ok(true) => {}
            Ok(false) => return Err(ImageSwitchFailureKind::OldCommandMismatch),
            Err(_) => return Err(ImageSwitchFailureKind::ProfileMismatch),
        };
        verify_candidate()?;
        Ok(())
    };
    if cancelled() {
        return Err(ImageSwitchFailure {
            kind: ImageSwitchFailureKind::Cancelled,
            journal_error: None,
        });
    }
    check_old(service).map_err(|kind| ImageSwitchFailure {
        kind,
        journal_error: None,
    })?;
    let receipt = journal
        .record_intent(Operation::SwitchImage)
        .map_err(|error| ImageSwitchFailure {
            kind: ImageSwitchFailureKind::Journal(error),
            journal_error: Some(error),
        })?;
    if cancelled() {
        return Err(switch_result(
            journal,
            receipt,
            OperationResult::Failed,
            ImageSwitchFailureKind::Cancelled,
            &mut cancelled,
        ));
    }
    if let Err(kind) = check_old(service) {
        return Err(switch_result(
            journal,
            receipt,
            OperationResult::Failed,
            kind,
            &mut cancelled,
        ));
    }
    if cancelled() {
        return Err(switch_result(
            journal,
            receipt,
            OperationResult::Failed,
            ImageSwitchFailureKind::Cancelled,
            &mut cancelled,
        ));
    }
    let change_failed = service.change_binary_path().is_err();
    let readback = service.read_profile();
    let readback_result = match readback {
        Err(_) => Err(ImageSwitchFailureKind::ReadbackUnavailable),
        Ok(profile) if match_start_type(profile, SERVICE_DISABLED).is_err() => {
            Err(ImageSwitchFailureKind::ProfileMismatch)
        }
        Ok(_) => match service.verify_bound_new_image_command() {
            Ok(true) => Ok(()),
            Ok(false) => Err(ImageSwitchFailureKind::ReadbackMismatch),
            Err(_) => Err(ImageSwitchFailureKind::ReadbackUnavailable),
        },
    };
    if let Err(kind) = readback_result {
        return Err(switch_result(
            journal,
            receipt,
            OperationResult::Unknown,
            if change_failed {
                ImageSwitchFailureKind::ChangeOutcomeUnknown
            } else {
                kind
            },
            &mut cancelled,
        ));
    }
    let candidate_result = verify_candidate();
    if change_failed {
        return Err(switch_result(
            journal,
            receipt,
            OperationResult::Unknown,
            ImageSwitchFailureKind::ChangeOutcomeUnknown,
            &mut cancelled,
        ));
    }
    if let Err(kind) = candidate_result {
        return Err(switch_result(
            journal,
            receipt,
            OperationResult::Unknown,
            kind,
            &mut cancelled,
        ));
    }
    let mut abort = || cancelled();
    journal
        .record_result_with_check(receipt, OperationResult::Confirmed, &mut abort)
        .map_err(|error| ImageSwitchFailure {
            kind: ImageSwitchFailureKind::ResultUnknown,
            journal_error: Some(error),
        })
}

#[cfg(feature = "i2-image-stop")]
pub(crate) trait StartModeRestoreServicePort: ServiceConfigPort {
    fn restore_auto_start(&mut self) -> Result<(), ()>;
    fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure>;
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartModeRestoreFailureKind {
    Cancelled,
    ProfileMismatch,
    CommandMismatch,
    CandidateMismatch,
    Journal(JournalFailureKind),
    ChangeOutcomeUnknown,
    ReadbackUnavailable,
    ReadbackMismatch,
    ResultUnknown,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceStartState {
    Stopped,
    StartPending,
    Running,
    Other,
    Unknown,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceStartDisposition {
    /// The same service handle already observed a non-stopped state, so this
    /// call did not issue StartService and did not confirm a request.
    NotIssuedAlreadyActive,
    /// StartService returned success. This records request acceptance only;
    /// the observed state is not a health result.
    AcceptedByScm,
}

#[cfg(feature = "i2-image-stop")]
pub(crate) trait ServiceStartRequestPort: ServiceConfigPort {
    fn query_start_state(&mut self) -> Result<ServiceStartState, ()>;
    fn request_service_start(&mut self) -> StartServiceCall;
    fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure>;
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StartServiceCall {
    Accepted,
    AlreadyRunning,
    Failed,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceStartRequestFailureKind {
    Cancelled,
    StartAccessUnavailable,
    DeadlineBeforeIntent,
    DeadlineBeforeCall,
    RequestReturnedAfterDeadline,
    ProfileMismatch,
    CommandMismatch,
    CandidateMismatch,
    ServiceStateUnknown,
    ServiceAlreadyRunning,
    Journal(JournalFailureKind),
    RequestOutcomeUnknown,
    ReadbackUnavailable,
    ReadbackMismatch,
    ResultUnknown,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceHealthFailureKind {
    Cancelled,
    DeadlineBeforeIntent,
    DeadlineExpired,
    ProfileMismatch,
    CandidateMismatch,
    OldOwnerNotExited,
    ServiceUnavailable,
    ServiceNotRunning,
    PeerMismatch,
    Journal(JournalFailureKind),
    ResultUnknown,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ServiceHealthCheckFailure {
    pub kind: ServiceHealthFailureKind,
    pub journal_error: Option<JournalFailureKind>,
}

#[cfg(feature = "i2-image-stop")]
pub(crate) trait ServiceHealthPort: ServiceConfigPort {
    fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure>;
    fn query_health_status(&mut self) -> Result<OwnerServiceSnapshot, ()>;
    fn old_owner_is_signaled(&mut self) -> Result<bool, ()>;
    fn open_new_health_peer(&mut self, deadline: std::time::Instant) -> Result<(), ()>;
    fn new_peer_is_distinct_from_old(&mut self) -> Result<bool, ()>;
    fn new_peer_matches_service(&mut self, service_pid: u32) -> Result<bool, ()>;
    fn new_peer_matches_candidate(&mut self, service_pid: u32) -> Result<bool, ()>;
    fn wait_for_health_poll(&mut self, duration: std::time::Duration);
}

#[cfg(feature = "i2-image-stop")]
pub(crate) fn execute_staged_service_health<J, S, V, C>(
    journal: &mut J,
    service: &mut S,
    start_state: ServiceStartState,
    mut verify_candidate: V,
    mut cancelled: C,
    deadline: std::time::Instant,
    mut now: impl FnMut() -> std::time::Instant,
) -> Result<(), ServiceHealthCheckFailure>
where
    J: JournalPort,
    S: ServiceHealthPort,
    V: FnMut() -> Result<(), ServiceHealthFailureKind>,
    C: FnMut() -> bool,
{
    let refusal = |kind| ServiceHealthCheckFailure {
        kind,
        journal_error: None,
    };
    if cancelled() {
        return Err(refusal(ServiceHealthFailureKind::Cancelled));
    }
    if now() >= deadline {
        return Err(refusal(ServiceHealthFailureKind::DeadlineBeforeIntent));
    }
    if !matches!(
        start_state,
        ServiceStartState::Running | ServiceStartState::StartPending
    ) {
        return Err(refusal(ServiceHealthFailureKind::ServiceNotRunning));
    }
    if let Err(kind) = check_health_candidate_profile(service, &mut verify_candidate) {
        return Err(refusal(kind));
    }
    if service.old_owner_is_signaled() != Ok(true) {
        return Err(refusal(ServiceHealthFailureKind::OldOwnerNotExited));
    }
    if cancelled() {
        return Err(refusal(ServiceHealthFailureKind::Cancelled));
    }
    if now() >= deadline {
        return Err(refusal(ServiceHealthFailureKind::DeadlineBeforeIntent));
    }
    let receipt = journal
        .record_intent(Operation::CheckServiceHealth)
        .map_err(|error| ServiceHealthCheckFailure {
            kind: ServiceHealthFailureKind::Journal(error),
            journal_error: Some(error),
        })?;

    if let Err((kind, result)) = evaluate_staged_service_health(
        service,
        &mut verify_candidate,
        &mut cancelled,
        deadline,
        &mut now,
    ) {
        let mut abort = || cancelled() || now() >= deadline;
        let journal_error = journal
            .record_result_with_check(receipt, result, &mut abort)
            .err();
        return Err(ServiceHealthCheckFailure {
            kind,
            journal_error,
        });
    }
    let mut abort = || cancelled() || now() >= deadline;
    if let Err(error) =
        journal.record_result_with_check(receipt, OperationResult::Confirmed, &mut abort)
    {
        return Err(ServiceHealthCheckFailure {
            kind: ServiceHealthFailureKind::ResultUnknown,
            journal_error: Some(error),
        });
    }
    if cancelled() || now() >= deadline {
        return Err(ServiceHealthCheckFailure {
            kind: ServiceHealthFailureKind::ResultUnknown,
            journal_error: None,
        });
    }
    Ok(())
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommitImageFailureKind {
    Cancelled,
    Journal(JournalFailureKind),
    ResultUnknown,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CommitImageTransactionFailure {
    pub kind: CommitImageFailureKind,
    pub journal_error: Option<JournalFailureKind>,
}

/// Appends only the final CommitImage journal transition. It performs no
/// service, filesystem, or process operation. Any uncertain journal result
/// is returned as failure so the caller cannot report commit success.
#[cfg(feature = "i2-image-stop")]
pub(crate) fn execute_staged_image_commit<J, C>(
    journal: &mut J,
    mut cancelled: C,
) -> Result<(), CommitImageTransactionFailure>
where
    J: JournalPort,
    C: FnMut() -> bool,
{
    let refusal = |kind| CommitImageTransactionFailure {
        kind,
        journal_error: None,
    };
    if cancelled() {
        return Err(refusal(CommitImageFailureKind::Cancelled));
    }
    let receipt = journal
        .record_intent(Operation::CommitImage)
        .map_err(|error| CommitImageTransactionFailure {
            kind: CommitImageFailureKind::Journal(error),
            journal_error: Some(error),
        })?;

    if cancelled() {
        let mut abort = || cancelled();
        let journal_error = journal
            .record_result_with_check(receipt, OperationResult::Failed, &mut abort)
            .err();
        return Err(CommitImageTransactionFailure {
            kind: CommitImageFailureKind::Cancelled,
            journal_error,
        });
    }

    let mut abort = || cancelled();
    if let Err(error) =
        journal.record_result_with_check(receipt, OperationResult::Confirmed, &mut abort)
    {
        return Err(CommitImageTransactionFailure {
            kind: CommitImageFailureKind::ResultUnknown,
            journal_error: Some(error),
        });
    }
    if cancelled() {
        return Err(refusal(CommitImageFailureKind::ResultUnknown));
    }
    Ok(())
}

#[cfg(feature = "i2-image-stop")]
pub(crate) fn drop_owner_only_after_success<T, E>(
    owner: T,
    result: Result<(), E>,
) -> Result<(), (E, T)> {
    match result {
        Ok(()) => {
            drop(owner);
            Ok(())
        }
        Err(error) => Err((error, owner)),
    }
}

#[cfg(feature = "i2-image-stop")]
fn check_health_candidate_profile<S, V>(
    service: &mut S,
    verify_candidate: &mut V,
) -> Result<(), ServiceHealthFailureKind>
where
    S: ServiceHealthPort,
    V: FnMut() -> Result<(), ServiceHealthFailureKind>,
{
    match_start_type(
        service
            .read_profile()
            .map_err(|_| ServiceHealthFailureKind::ProfileMismatch)?,
        SERVICE_AUTO_START,
    )
    .map_err(|_| ServiceHealthFailureKind::ProfileMismatch)?;
    match service.verify_bound_candidate_command() {
        Ok(true) => {}
        Ok(false) | Err(_) => return Err(ServiceHealthFailureKind::ProfileMismatch),
    }
    verify_candidate()
}

#[cfg(feature = "i2-image-stop")]
fn evaluate_staged_service_health<S, V, C, N>(
    service: &mut S,
    verify_candidate: &mut V,
    cancelled: &mut C,
    deadline: std::time::Instant,
    now: &mut N,
) -> Result<(), (ServiceHealthFailureKind, OperationResult)>
where
    S: ServiceHealthPort,
    V: FnMut() -> Result<(), ServiceHealthFailureKind>,
    C: FnMut() -> bool,
    N: FnMut() -> std::time::Instant,
{
    macro_rules! fail {
        ($kind:expr, $result:expr) => {
            return Err(($kind, $result))
        };
    }
    macro_rules! unknown {
        ($kind:expr) => {
            fail!($kind, OperationResult::Unknown)
        };
    }

    let mut snapshot = match service.query_health_status() {
        Ok(snapshot) => snapshot,
        Err(()) => unknown!(ServiceHealthFailureKind::ServiceUnavailable),
    };
    while snapshot.state == OwnerServiceState::StartPending {
        if cancelled() {
            unknown!(ServiceHealthFailureKind::Cancelled);
        }
        let current = now();
        if current >= deadline {
            unknown!(ServiceHealthFailureKind::DeadlineExpired);
        }
        service.wait_for_health_poll(
            deadline
                .saturating_duration_since(current)
                .min(std::time::Duration::from_millis(100)),
        );
        if cancelled() {
            unknown!(ServiceHealthFailureKind::Cancelled);
        }
        if now() >= deadline {
            unknown!(ServiceHealthFailureKind::DeadlineExpired);
        }
        snapshot = match service.query_health_status() {
            Ok(snapshot) => snapshot,
            Err(()) => unknown!(ServiceHealthFailureKind::ServiceUnavailable),
        };
    }
    if snapshot.state != OwnerServiceState::Running
        || !snapshot.own_process
        || snapshot.process_id == 0
    {
        unknown!(ServiceHealthFailureKind::ServiceNotRunning);
    }
    let running_pid = snapshot.process_id;
    if cancelled() {
        unknown!(ServiceHealthFailureKind::Cancelled);
    }
    if now() >= deadline {
        unknown!(ServiceHealthFailureKind::DeadlineExpired);
    }
    if service.old_owner_is_signaled() != Ok(true) {
        unknown!(ServiceHealthFailureKind::OldOwnerNotExited);
    }
    if service.open_new_health_peer(deadline).is_err() {
        unknown!(ServiceHealthFailureKind::PeerMismatch);
    }
    if cancelled() {
        unknown!(ServiceHealthFailureKind::Cancelled);
    }
    if now() >= deadline {
        unknown!(ServiceHealthFailureKind::DeadlineExpired);
    }

    match service.new_peer_is_distinct_from_old() {
        Ok(true) => {}
        Ok(false) => fail!(
            ServiceHealthFailureKind::PeerMismatch,
            OperationResult::Failed
        ),
        Err(()) => unknown!(ServiceHealthFailureKind::PeerMismatch),
    }
    match service.new_peer_matches_service(running_pid) {
        Ok(true) => {}
        Ok(false) => fail!(
            ServiceHealthFailureKind::PeerMismatch,
            OperationResult::Failed
        ),
        Err(()) => unknown!(ServiceHealthFailureKind::PeerMismatch),
    }
    match service.new_peer_matches_candidate(running_pid) {
        Ok(true) => {}
        Ok(false) => fail!(
            ServiceHealthFailureKind::CandidateMismatch,
            OperationResult::Failed
        ),
        Err(()) => unknown!(ServiceHealthFailureKind::CandidateMismatch),
    }
    if cancelled() {
        unknown!(ServiceHealthFailureKind::Cancelled);
    }
    if now() >= deadline {
        unknown!(ServiceHealthFailureKind::DeadlineExpired);
    }

    if let Err(kind) = check_health_candidate_profile(service, verify_candidate) {
        unknown!(kind);
    }
    match service.query_health_status() {
        Ok(snapshot)
            if snapshot.state == OwnerServiceState::Running
                && snapshot.own_process
                && snapshot.process_id == running_pid => {}
        Ok(_) => unknown!(ServiceHealthFailureKind::ServiceNotRunning),
        Err(()) => unknown!(ServiceHealthFailureKind::ServiceUnavailable),
    }
    if service.old_owner_is_signaled() != Ok(true)
        || service.new_peer_matches_service(running_pid) != Ok(true)
        || service.new_peer_matches_candidate(running_pid) != Ok(true)
    {
        unknown!(ServiceHealthFailureKind::PeerMismatch);
    }
    if cancelled() {
        unknown!(ServiceHealthFailureKind::Cancelled);
    }
    if now() >= deadline {
        unknown!(ServiceHealthFailureKind::DeadlineExpired);
    }
    Ok(())
}

#[cfg(all(feature = "i2-image-stop", windows))]
pub(crate) const SERVICE_START_REQUEST_WAIT_MS: u64 = 30_000;

#[cfg(all(feature = "i2-image-stop", windows))]
pub(crate) const SERVICE_HEALTH_WAIT_MS: u64 = 30_000;

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ServiceStartRequestFailure {
    pub kind: ServiceStartRequestFailureKind,
    pub journal_error: Option<JournalFailureKind>,
    pub observed_state: Option<ServiceStartState>,
}

#[cfg(feature = "i2-image-stop")]
fn service_start_request_result<J: JournalPort>(
    journal: &mut J,
    receipt: J::Receipt,
    result: OperationResult,
    kind: ServiceStartRequestFailureKind,
    cancelled: &mut dyn FnMut() -> bool,
) -> ServiceStartRequestFailure {
    let journal_error = if result == OperationResult::Failed {
        journal.record_result(receipt, result).err()
    } else {
        journal
            .record_result_with_check(receipt, result, cancelled)
            .err()
    };
    ServiceStartRequestFailure {
        kind,
        journal_error,
        observed_state: None,
    }
}

/// Request startup only from the restored, stopped state. The journal records
/// acceptance of the synchronous SCM request, not service health. A service
/// already running or transitioning is returned as an observation without a
/// new request or a confirmed RequestServiceStart record.
#[cfg(feature = "i2-image-stop")]
pub(crate) fn execute_staged_service_start<J, S, V, C>(
    journal: &mut J,
    service: &mut S,
    mut verify_candidate: V,
    mut cancelled: C,
    deadline: std::time::Instant,
    mut now: impl FnMut() -> std::time::Instant,
) -> Result<(ServiceStartDisposition, ServiceStartState), ServiceStartRequestFailure>
where
    J: JournalPort,
    S: ServiceStartRequestPort,
    V: FnMut() -> Result<(), ServiceStartRequestFailureKind>,
    C: FnMut() -> bool,
{
    let mut check_restored_image = |service: &mut S| -> Result<(), ServiceStartRequestFailureKind> {
        match_start_type(
            service
                .read_profile()
                .map_err(|_| ServiceStartRequestFailureKind::ProfileMismatch)?,
            SERVICE_AUTO_START,
        )
        .map_err(|_| ServiceStartRequestFailureKind::ProfileMismatch)?;
        match service.verify_bound_candidate_command() {
            Ok(true) => {}
            Ok(false) => return Err(ServiceStartRequestFailureKind::CommandMismatch),
            Err(_) => return Err(ServiceStartRequestFailureKind::ProfileMismatch),
        }
        verify_candidate()
    };

    let refusal = |kind, observed_state| ServiceStartRequestFailure {
        kind,
        journal_error: None,
        observed_state,
    };
    if cancelled() {
        return Err(refusal(ServiceStartRequestFailureKind::Cancelled, None));
    }
    check_restored_image(service).map_err(|kind| refusal(kind, None))?;
    let initial_state = service
        .query_start_state()
        .map_err(|_| refusal(ServiceStartRequestFailureKind::ServiceStateUnknown, None))?;
    if now() >= deadline {
        return Err(refusal(
            ServiceStartRequestFailureKind::DeadlineBeforeIntent,
            Some(initial_state),
        ));
    }
    if matches!(
        initial_state,
        ServiceStartState::Running | ServiceStartState::StartPending
    ) {
        if cancelled() {
            return Err(refusal(
                ServiceStartRequestFailureKind::Cancelled,
                Some(initial_state),
            ));
        }
        return Ok((
            ServiceStartDisposition::NotIssuedAlreadyActive,
            initial_state,
        ));
    }
    if initial_state != ServiceStartState::Stopped {
        return Err(refusal(
            ServiceStartRequestFailureKind::ServiceStateUnknown,
            Some(initial_state),
        ));
    }
    if now() >= deadline {
        return Err(refusal(
            ServiceStartRequestFailureKind::DeadlineBeforeIntent,
            None,
        ));
    }
    if cancelled() {
        return Err(refusal(ServiceStartRequestFailureKind::Cancelled, None));
    }
    let receipt = journal
        .record_intent(Operation::RequestServiceStart)
        .map_err(|error| ServiceStartRequestFailure {
            kind: ServiceStartRequestFailureKind::Journal(error),
            journal_error: Some(error),
            observed_state: None,
        })?;
    let pre_call_check = if cancelled() {
        Err(ServiceStartRequestFailureKind::Cancelled)
    } else {
        check_restored_image(service)
    }
    .and_then(|()| match service.query_start_state() {
        Ok(ServiceStartState::Stopped) => Ok(()),
        Ok(ServiceStartState::Running | ServiceStartState::StartPending) => {
            Err(ServiceStartRequestFailureKind::ServiceAlreadyRunning)
        }
        Ok(_) | Err(_) => Err(ServiceStartRequestFailureKind::ServiceStateUnknown),
    })
    .and_then(|()| {
        if cancelled() {
            Err(ServiceStartRequestFailureKind::Cancelled)
        } else if now() >= deadline {
            Err(ServiceStartRequestFailureKind::DeadlineBeforeCall)
        } else {
            Ok(())
        }
    });
    if let Err(kind) = pre_call_check {
        let result = if kind == ServiceStartRequestFailureKind::ServiceAlreadyRunning {
            OperationResult::Unknown
        } else {
            OperationResult::Failed
        };
        return Err(service_start_request_result(
            journal,
            receipt,
            result,
            kind,
            &mut cancelled,
        ));
    }

    // This synchronous request cannot be interrupted. Always read back the
    // retained handle after it returns, even when the API reports failure.
    let request_outcome = service.request_service_start();
    let returned_late = now() >= deadline;
    let readback = check_restored_image(service);
    let observed_state = service.query_start_state();
    if returned_late {
        let mut failure = service_start_request_result(
            journal,
            receipt,
            OperationResult::Unknown,
            ServiceStartRequestFailureKind::RequestReturnedAfterDeadline,
            &mut cancelled,
        );
        failure.observed_state = observed_state.ok();
        return Err(failure);
    }
    if request_outcome != StartServiceCall::Accepted {
        let kind = match request_outcome {
            StartServiceCall::AlreadyRunning => {
                ServiceStartRequestFailureKind::ServiceAlreadyRunning
            }
            StartServiceCall::Failed => ServiceStartRequestFailureKind::RequestOutcomeUnknown,
            StartServiceCall::Accepted => unreachable!(),
        };
        let mut failure = service_start_request_result(
            journal,
            receipt,
            OperationResult::Unknown,
            kind,
            &mut cancelled,
        );
        failure.observed_state = observed_state.ok();
        return Err(failure);
    }
    if let Err(kind) = readback {
        let mut failure = service_start_request_result(
            journal,
            receipt,
            OperationResult::Unknown,
            kind,
            &mut cancelled,
        );
        failure.observed_state = observed_state.ok();
        return Err(failure);
    }
    let observed_state = match observed_state {
        Ok(state @ (ServiceStartState::Running | ServiceStartState::StartPending)) => state,
        observation => {
            let kind = if observation.is_err() {
                ServiceStartRequestFailureKind::ReadbackUnavailable
            } else {
                ServiceStartRequestFailureKind::ReadbackMismatch
            };
            let mut failure = service_start_request_result(
                journal,
                receipt,
                OperationResult::Unknown,
                kind,
                &mut cancelled,
            );
            failure.observed_state = observation.ok();
            return Err(failure);
        }
    };
    let mut abort = || cancelled() || now() >= deadline;
    if let Err(error) =
        journal.record_result_with_check(receipt, OperationResult::Confirmed, &mut abort)
    {
        return Err(ServiceStartRequestFailure {
            kind: ServiceStartRequestFailureKind::ResultUnknown,
            journal_error: Some(error),
            observed_state: Some(observed_state),
        });
    }
    if cancelled() || now() >= deadline {
        return Err(ServiceStartRequestFailure {
            kind: ServiceStartRequestFailureKind::ResultUnknown,
            journal_error: None,
            observed_state: Some(observed_state),
        });
    }
    Ok((ServiceStartDisposition::AcceptedByScm, observed_state))
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct StartModeRestoreFailure {
    pub kind: StartModeRestoreFailureKind,
    pub journal_error: Option<JournalFailureKind>,
}

#[cfg(feature = "i2-image-stop")]
fn restore_start_mode_result<J: JournalPort>(
    journal: &mut J,
    receipt: J::Receipt,
    result: OperationResult,
    kind: StartModeRestoreFailureKind,
    cancelled: &mut dyn FnMut() -> bool,
) -> StartModeRestoreFailure {
    let journal_error = if result == OperationResult::Failed {
        journal.record_result(receipt, result).err()
    } else {
        journal
            .record_result_with_check(receipt, result, cancelled)
            .err()
    };
    StartModeRestoreFailure {
        kind,
        journal_error,
    }
}

/// Restore only the stored automatic start type after a confirmed image
/// switch. A successful return means the fixed profile and image command were
/// read back through the same service handle; it does not mean the service
/// started or is healthy.
#[cfg(feature = "i2-image-stop")]
pub(crate) fn execute_staged_start_mode_restore<J, S, V, C>(
    journal: &mut J,
    service: &mut S,
    mut verify_candidate: V,
    mut cancelled: C,
) -> Result<(), StartModeRestoreFailure>
where
    J: JournalPort,
    S: StartModeRestoreServicePort,
    V: FnMut() -> Result<(), StartModeRestoreFailureKind>,
    C: FnMut() -> bool,
{
    let mut check_disabled_image = |service: &mut S| -> Result<(), StartModeRestoreFailureKind> {
        match_start_type(
            service
                .read_profile()
                .map_err(|_| StartModeRestoreFailureKind::ProfileMismatch)?,
            SERVICE_DISABLED,
        )
        .map_err(|_| StartModeRestoreFailureKind::ProfileMismatch)?;
        match service.verify_bound_candidate_command() {
            Ok(true) => {}
            Ok(false) => return Err(StartModeRestoreFailureKind::CommandMismatch),
            Err(_) => return Err(StartModeRestoreFailureKind::ProfileMismatch),
        }
        verify_candidate()
    };
    if cancelled() {
        return Err(StartModeRestoreFailure {
            kind: StartModeRestoreFailureKind::Cancelled,
            journal_error: None,
        });
    }
    check_disabled_image(service).map_err(|kind| StartModeRestoreFailure {
        kind,
        journal_error: None,
    })?;
    if cancelled() {
        return Err(StartModeRestoreFailure {
            kind: StartModeRestoreFailureKind::Cancelled,
            journal_error: None,
        });
    }
    let receipt = journal
        .record_intent(Operation::RestoreStartMode)
        .map_err(|error| StartModeRestoreFailure {
            kind: StartModeRestoreFailureKind::Journal(error),
            journal_error: Some(error),
        })?;
    if cancelled() {
        return Err(restore_start_mode_result(
            journal,
            receipt,
            OperationResult::Failed,
            StartModeRestoreFailureKind::Cancelled,
            &mut cancelled,
        ));
    }
    if let Err(kind) = check_disabled_image(service) {
        return Err(restore_start_mode_result(
            journal,
            receipt,
            OperationResult::Failed,
            kind,
            &mut cancelled,
        ));
    }
    if cancelled() {
        return Err(restore_start_mode_result(
            journal,
            receipt,
            OperationResult::Failed,
            StartModeRestoreFailureKind::Cancelled,
            &mut cancelled,
        ));
    }

    let change_failed = service.restore_auto_start().is_err();
    let readback = service.read_profile();
    let readback_result = match readback {
        Err(_) => Err(StartModeRestoreFailureKind::ReadbackUnavailable),
        Ok(profile) if match_start_type(profile, SERVICE_AUTO_START).is_err() => {
            Err(StartModeRestoreFailureKind::ProfileMismatch)
        }
        Ok(_) => match service.verify_bound_candidate_command() {
            Ok(true) => Ok(()),
            Ok(false) => Err(StartModeRestoreFailureKind::ReadbackMismatch),
            Err(_) => Err(StartModeRestoreFailureKind::ReadbackUnavailable),
        },
    };
    if let Err(kind) = readback_result {
        return Err(restore_start_mode_result(
            journal,
            receipt,
            OperationResult::Unknown,
            if change_failed {
                StartModeRestoreFailureKind::ChangeOutcomeUnknown
            } else {
                kind
            },
            &mut cancelled,
        ));
    }
    let candidate_result = verify_candidate();
    if change_failed {
        return Err(restore_start_mode_result(
            journal,
            receipt,
            OperationResult::Unknown,
            StartModeRestoreFailureKind::ChangeOutcomeUnknown,
            &mut cancelled,
        ));
    }
    if let Err(kind) = candidate_result {
        return Err(restore_start_mode_result(
            journal,
            receipt,
            OperationResult::Unknown,
            kind,
            &mut cancelled,
        ));
    }
    let mut abort = || cancelled();
    journal
        .record_result_with_check(receipt, OperationResult::Confirmed, &mut abort)
        .map_err(|error| StartModeRestoreFailure {
            kind: StartModeRestoreFailureKind::ResultUnknown,
            journal_error: Some(error),
        })
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) const OWNER_STOP_WAIT_MS: u32 = 30_000;

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StagedImageStopFailureKind {
    Barrier(StartBarrierFailure),
    Pipe(OwnerStopFailureKind),
    Owner(OwnerStopOutcomeFailure),
}

#[cfg(feature = "i2-image-stop")]
pub(crate) struct StagedImageStopFailure<J, P> {
    pub kind: StagedImageStopFailureKind,
    pub journal: Option<J>,
    pub peer: Option<P>,
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn is_running_owner(snapshot: OwnerServiceSnapshot) -> bool {
    snapshot.own_process && snapshot.state == OwnerServiceState::Running && snapshot.process_id != 0
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn verify_old_command<S: OwnerStopServicePort>(
    service: &mut S,
) -> Result<(), OwnerStopFailureKind> {
    match service.verify_bound_old_image_command() {
        Ok(true) => Ok(()),
        Ok(false) => Err(OwnerStopFailureKind::CommandMismatch),
        Err(_) => Err(OwnerStopFailureKind::ServiceUnavailable),
    }
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) fn open_owner_pipe_if_active<P>(
    cancelled: bool,
    open: impl FnOnce() -> Result<P, ()>,
) -> Result<P, OwnerStopFailureKind> {
    if cancelled {
        return Err(OwnerStopFailureKind::CancelledBeforeIntent);
    }
    open().map_err(|_| OwnerStopFailureKind::PeerMismatch)
}

/// Compose the existing start-disable and owner-stop ordering over one service
/// port and one journal capability. The caller retains the candidate and
/// native owners on either outcome; success returns the still-live capability
/// and the verified pipe peer for the following image-selection stage.
#[cfg(feature = "i2-image-stop")]
pub(crate) fn execute_staged_image_stop<J, S, P, F, O, C>(
    service: &mut S,
    create_journal: F,
    open_peer: O,
    mut is_cancelled: C,
    mut now: impl FnMut() -> std::time::Instant,
) -> Result<(J, P), StagedImageStopFailure<J, P>>
where
    J: JournalPort,
    S: OwnerStopServicePort,
    P: OwnerStopPeerPort,
    F: FnOnce() -> Result<J, JournalFailureKind>,
    O: FnOnce() -> Result<P, ()>,
    C: FnMut() -> bool,
{
    let mut journal = match execute_start_barrier(service, create_journal, &mut is_cancelled) {
        Ok(journal) => journal,
        Err(error) => {
            return Err(StagedImageStopFailure {
                kind: StagedImageStopFailureKind::Barrier(error),
                journal: None,
                peer: None,
            });
        }
    };
    let deadline = now() + std::time::Duration::from_millis(u64::from(OWNER_STOP_WAIT_MS));
    let mut peer = match open_owner_pipe_if_active(is_cancelled(), open_peer) {
        Ok(peer) => peer,
        Err(error) => {
            return Err(StagedImageStopFailure {
                kind: StagedImageStopFailureKind::Pipe(error),
                journal: Some(journal),
                peer: None,
            });
        }
    };
    if now() >= deadline {
        return Err(StagedImageStopFailure {
            kind: StagedImageStopFailureKind::Pipe(OwnerStopFailureKind::DeadlineBeforeIntent),
            journal: Some(journal),
            peer: Some(peer),
        });
    }
    if let Err(error) = execute_owner_stop(
        &mut journal,
        service,
        &mut peer,
        &mut is_cancelled,
        deadline,
        &mut now,
    ) {
        return Err(StagedImageStopFailure {
            kind: StagedImageStopFailureKind::Owner(error),
            journal: Some(journal),
            peer: Some(peer),
        });
    }
    Ok((journal, peer))
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn record_owner_stop_failure<J: JournalPort>(
    journal: &mut J,
    receipt: J::Receipt,
    result: OperationResult,
    failure: OwnerStopFailureKind,
    deadline: std::time::Instant,
    now: &mut impl FnMut() -> std::time::Instant,
) -> OwnerStopOutcomeFailure {
    let mut expired = || now() >= deadline;
    OwnerStopOutcomeFailure {
        cause: failure,
        journal_error: journal
            .record_result_with_check(receipt, result, &mut expired)
            .err(),
    }
}

/// Stop the fixed owner over production-used ports. The caller retains the
/// service, pipe-peer and journal owners around this function, including on
/// every error. Pre-effect refusals record Failed after intent; once the
/// synchronous STOP call begins, every unconfirmed path records Unknown.
#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
pub(crate) fn execute_owner_stop<J, S, P, C>(
    journal: &mut J,
    service: &mut S,
    peer: &mut P,
    mut is_cancelled: C,
    deadline: std::time::Instant,
    mut now: impl FnMut() -> std::time::Instant,
) -> Result<(), OwnerStopOutcomeFailure>
where
    J: JournalPort,
    S: OwnerStopServicePort,
    P: OwnerStopPeerPort,
    C: FnMut() -> bool,
{
    if now() >= deadline {
        return Err(OwnerStopFailureKind::DeadlineBeforeIntent.into());
    }
    if is_cancelled() {
        return Err(OwnerStopFailureKind::CancelledBeforeIntent.into());
    }
    match service.read_profile() {
        Ok(fields) if match_start_type(fields, SERVICE_DISABLED).is_ok() => {}
        Ok(_) => return Err(OwnerStopFailureKind::ConfigurationMismatch.into()),
        Err(_) => return Err(OwnerStopFailureKind::ServiceUnavailable.into()),
    }
    verify_old_command(service)?;
    let before = service
        .query_owner_status()
        .map_err(|_| OwnerStopFailureKind::ServiceUnavailable)?;
    if !is_running_owner(before) {
        return Err(OwnerStopFailureKind::ServiceNotRunning.into());
    }
    if !peer
        .matches_service_process(before.process_id)
        .map_err(|_| OwnerStopFailureKind::PeerMismatch)?
    {
        return Err(OwnerStopFailureKind::PeerMismatch.into());
    }
    // Profile/status/peer reads may be synchronous. Recheck immediately at
    // the intent boundary so a slow observation cannot create a late intent.
    if now() >= deadline {
        return Err(OwnerStopFailureKind::DeadlineBeforeIntent.into());
    }
    if is_cancelled() {
        return Err(OwnerStopFailureKind::CancelledBeforeIntent.into());
    }
    let receipt = journal
        .record_intent(Operation::StopOldOwner)
        .map_err(|error| OwnerStopOutcomeFailure {
            cause: OwnerStopFailureKind::JournalRefused,
            journal_error: Some(error),
        })?;

    if now() >= deadline {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Failed,
            OwnerStopFailureKind::DeadlineBeforeStop,
            deadline,
            &mut now,
        ));
    }

    if is_cancelled() {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Failed,
            OwnerStopFailureKind::CancelledBeforeStop,
            deadline,
            &mut now,
        ));
    }
    let profile = service.read_profile();
    let snapshot = service.query_owner_status();
    let command_matches = if profile.is_ok() {
        service.verify_bound_old_image_command()
    } else {
        Err(ServiceReadFailure::Unavailable)
    };
    let still_matches = match (&profile, &snapshot) {
        (Ok(fields), Ok(status))
            if match_start_type(*fields, SERVICE_DISABLED).is_ok()
                && is_running_owner(*status)
                && command_matches == Ok(true) =>
        {
            peer.matches_service_process(status.process_id)
                .unwrap_or(false)
        }
        _ => false,
    };
    if !still_matches || is_cancelled() {
        let cause = if is_cancelled() {
            OwnerStopFailureKind::CancelledBeforeStop
        } else if command_matches == Ok(false) {
            OwnerStopFailureKind::CommandMismatch
        } else if command_matches.is_err() {
            OwnerStopFailureKind::ServiceUnavailable
        } else if profile.is_ok() && snapshot.is_ok() {
            OwnerStopFailureKind::PeerMismatch
        } else {
            OwnerStopFailureKind::ServiceUnavailable
        };
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Failed,
            cause,
            deadline,
            &mut now,
        ));
    }
    if now() >= deadline {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Failed,
            OwnerStopFailureKind::DeadlineBeforeStop,
            deadline,
            &mut now,
        ));
    }

    // This synchronous control is issued exactly once. An error does not
    // prove that no stop effect was accepted, so it is always Unknown.
    if service.stop_owner().is_err() {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::StopOutcomeUnknown,
            deadline,
            &mut now,
        ));
    }
    if is_cancelled() || now() >= deadline {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::StopOutcomeUnknown,
            deadline,
            &mut now,
        ));
    }
    let Some(wait_ms) = remaining_ms(deadline, now()) else {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::StopOutcomeUnknown,
            deadline,
            &mut now,
        ));
    };
    match peer.wait_for_exit(wait_ms) {
        PeerWait::Timeout => {
            return Err(record_owner_stop_failure(
                journal,
                receipt,
                OperationResult::Unknown,
                OwnerStopFailureKind::ProcessWaitTimeout,
                deadline,
                &mut now,
            ));
        }
        PeerWait::Unknown => {
            return Err(record_owner_stop_failure(
                journal,
                receipt,
                OperationResult::Unknown,
                OwnerStopFailureKind::ProcessWaitUnknown,
                deadline,
                &mut now,
            ));
        }
        PeerWait::Signaled => {}
    }
    if is_cancelled() || now() >= deadline {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::StopOutcomeUnknown,
            deadline,
            &mut now,
        ));
    }
    let after = match service.query_owner_status() {
        Ok(status) => status,
        Err(_) => {
            return Err(record_owner_stop_failure(
                journal,
                receipt,
                OperationResult::Unknown,
                OwnerStopFailureKind::ServiceUnavailable,
                deadline,
                &mut now,
            ));
        }
    };
    if now() >= deadline {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::StopOutcomeUnknown,
            deadline,
            &mut now,
        ));
    }
    if !after.own_process || after.state != OwnerServiceState::Stopped {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::ServiceNotStopped,
            deadline,
            &mut now,
        ));
    }
    if !after.normal_exit {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::ServiceExitFailed,
            deadline,
            &mut now,
        ));
    }
    match service.read_profile() {
        Ok(fields) if match_start_type(fields, SERVICE_DISABLED).is_ok() => {}
        _ => {
            return Err(record_owner_stop_failure(
                journal,
                receipt,
                OperationResult::Unknown,
                OwnerStopFailureKind::ConfigurationNotDisabled,
                deadline,
                &mut now,
            ));
        }
    }
    match verify_old_command(service) {
        Ok(()) => {}
        Err(cause) => {
            return Err(record_owner_stop_failure(
                journal,
                receipt,
                OperationResult::Unknown,
                cause,
                deadline,
                &mut now,
            ));
        }
    }
    if is_cancelled() || now() >= deadline {
        return Err(record_owner_stop_failure(
            journal,
            receipt,
            OperationResult::Unknown,
            OwnerStopFailureKind::StopOutcomeUnknown,
            deadline,
            &mut now,
        ));
    }
    let mut expired = || now() >= deadline;
    journal
        .record_result_with_check(receipt, OperationResult::Confirmed, &mut expired)
        .map_err(|error| OwnerStopOutcomeFailure {
            cause: OwnerStopFailureKind::ResultUnknown,
            journal_error: Some(error),
        })
}

#[cfg(feature = "i2-owner-stop")]
#[allow(dead_code)] // seam retained for i2-image-stop; no entry under lesser features (I-4)
fn remaining_ms(deadline: std::time::Instant, now: std::time::Instant) -> Option<u32> {
    let remaining = deadline.checked_duration_since(now)?;
    if remaining.is_zero() {
        return None;
    }
    let rounded_up_ms = remaining.as_nanos().div_ceil(1_000_000);
    Some(rounded_up_ms.min(u32::MAX as u128 - 1) as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Event {
        Read(u8),
        FactoryEntered,
        Intent(Operation),
        Change(u8),
        Result(OperationResult),
    }

    #[derive(Debug, PartialEq, Eq)]
    struct FakeJournal {
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        cancellation: Rc<Cell<bool>>,
        fail_intent: bool,
        fail_result: bool,
    }

    impl JournalPort for FakeJournal {
        type Receipt = ();

        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Intent(operation));
            if self.fail_intent {
                Err(JournalFailureKind::Busy)
            } else {
                Ok(())
            }
        }

        fn record_result(
            &mut self,
            _receipt: Self::Receipt,
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Result(result));
            if self.cancellation.get() {
                return Err(JournalFailureKind::Cancelled);
            }
            if self.fail_result {
                return Err(JournalFailureKind::PendingUnknown);
            }
            if result != OperationResult::Confirmed {
                return Err(JournalFailureKind::PendingUnknown);
            }
            Ok(())
        }
    }

    struct FakeService {
        id: u8,
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        profiles: std::collections::VecDeque<Result<ProfileFields, ServiceReadFailure>>,
        change_result: Result<(), ()>,
        cancel_on_change: Option<Rc<Cell<bool>>>,
    }

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Read(self.id));
            self.profiles
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }

        fn disable_start_mode(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::Change(self.id));
            if let Some(cancel) = self.cancel_on_change.take() {
                cancel.set(true);
            }
            self.change_result
        }
    }

    fn profile(start_type: u32) -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type,
            error_control: 1,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    fn fake_service(
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        profiles: impl IntoIterator<Item = Result<ProfileFields, ServiceReadFailure>>,
    ) -> FakeService {
        FakeService {
            id: 7,
            events,
            profiles: profiles.into_iter().collect(),
            change_result: Ok(()),
            cancel_on_change: None,
        }
    }

    fn profiles(start_types: [u32; 4]) -> [Result<ProfileFields, ServiceReadFailure>; 4] {
        start_types.map(|start| Ok(profile(start)))
    }

    fn factory(
        events: Rc<std::cell::RefCell<Vec<Event>>>,
        cancellation: Rc<Cell<bool>>,
        fail_result: bool,
    ) -> impl FnOnce() -> Result<FakeJournal, JournalFailureKind> {
        move || {
            events.borrow_mut().push(Event::FactoryEntered);
            Ok(FakeJournal {
                events,
                cancellation,
                fail_intent: false,
                fail_result,
            })
        }
    }

    #[test]
    fn b3_intent_precedes_disable_and_all_config_calls_use_one_handle() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        let journal = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        )
        .unwrap();
        drop(journal);

        assert_eq!(
            *events.borrow(),
            [
                Event::Read(7),
                Event::FactoryEntered,
                Event::Read(7),
                Event::Intent(Operation::AcquireStartBarrier),
                Event::Read(7),
                Event::Change(7),
                Event::Read(7),
                Event::Result(OperationResult::Confirmed),
            ]
        );
    }

    #[test]
    fn b2_initial_profile_mismatch_does_not_create_writer_or_change_service() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), [Ok(profile(3))]);
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert_eq!(result, Err(StartBarrierFailure::ConfigurationMismatch));
        assert_eq!(*events.borrow(), [Event::Read(7)]);
    }

    #[test]
    fn b2_malformed_initial_profile_does_not_create_writer_or_change_service() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut service = fake_service(events.clone(), [Err(ServiceReadFailure::Malformed)]);
        let result = execute_start_barrier::<FakeJournal, _, _, _>(
            &mut service,
            || panic!("malformed initial profile must not create a writer"),
            || false,
        );

        assert_eq!(result, Err(StartBarrierFailure::MalformedConfiguration));
        assert_eq!(*events.borrow(), [Event::Read(7)]);
    }

    #[test]
    fn b2_every_writer_factory_refusal_preserves_raw_error_without_mutation() {
        let refusals = [
            JournalFailureKind::ActorUnavailable,
            JournalFailureKind::ActorRejected,
            JournalFailureKind::Busy,
            JournalFailureKind::Cancelled,
            JournalFailureKind::ExistingStateRequiresReview,
            JournalFailureKind::CreationMayRemain,
            JournalFailureKind::PendingUnknown,
            JournalFailureKind::InvalidManifestOrScope,
            JournalFailureKind::Other,
        ];

        for refusal in refusals {
            let events = Rc::new(std::cell::RefCell::new(Vec::new()));
            let mut service = fake_service(events.clone(), [Ok(profile(SERVICE_AUTO_START))]);
            let result = execute_start_barrier::<FakeJournal, _, _, _>(
                &mut service,
                {
                    let events = events.clone();
                    move || {
                        events.borrow_mut().push(Event::FactoryEntered);
                        Err(refusal)
                    }
                },
                || false,
            );

            assert_eq!(result, Err(StartBarrierFailure::StorageRefused(refusal)));
            assert_eq!(
                *events.borrow(),
                [Event::Read(7), Event::FactoryEntered],
                "factory refusal {refusal:?} must stop before intent or service mutation"
            );
        }
    }

    #[test]
    fn b2_profile_drift_after_writer_creation_refuses_before_intent() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), [Ok(profile(2)), Ok(profile(4))]);
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert_eq!(result, Err(StartBarrierFailure::ConfigurationMismatch));
        assert_eq!(
            *events.borrow(),
            [Event::Read(7), Event::FactoryEntered, Event::Read(7)]
        );
    }

    #[test]
    fn b4_cancellation_after_intent_does_not_issue_config_change() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        let check_count = Cell::new(0usize);
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || {
                let next = check_count.get() + 1;
                check_count.set(next);
                if next == 4 {
                    cancellation.set(true);
                }
                cancellation.get()
            },
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Rejected {
                cause: BarrierCause::CancelledBeforeEffect,
                ..
            })
        ));
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Change(_))));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Failed))
        );
    }

    #[test]
    fn b5_failed_change_with_unchanged_readback_still_records_unknown() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 2]));
        service.change_result = Err(());
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ChangeFailureWithOtherReadback,
                ..
            })
        ));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Unknown))
        );
    }

    #[test]
    fn b5_change_failure_with_disabled_readback_keeps_primary_failure_unknown() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        service.change_result = Err(());
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ChangeFailureWithDisabledReadback,
                ..
            })
        ));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Unknown))
        );
    }

    #[test]
    fn b3_intent_write_failure_stops_before_config_change_and_readback() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 2]));
        let result = execute_start_barrier(
            &mut service,
            {
                let events = events.clone();
                let cancellation = cancellation.clone();
                move || {
                    events.borrow_mut().push(Event::FactoryEntered);
                    Ok(FakeJournal {
                        events,
                        cancellation,
                        fail_intent: true,
                        fail_result: false,
                    })
                }
            },
            || cancellation.get(),
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::StorageRefused(
                JournalFailureKind::Busy
            ))
        );
        assert_eq!(
            *events.borrow(),
            [
                Event::Read(7),
                Event::FactoryEntered,
                Event::Read(7),
                Event::Intent(Operation::AcquireStartBarrier),
            ]
        );
    }

    #[test]
    fn b5_mismatched_readback_is_unknown_and_never_returns_writer() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 2]));
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert!(matches!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ReadbackMismatch,
                ..
            })
        ));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Unknown))
        );
    }

    #[test]
    fn b5_result_write_failure_after_disable_is_unknown() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), true),
            || cancellation.get(),
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ConfirmedEffectCouldNotBeRecorded,
                result_error: Some(JournalFailureKind::PendingUnknown),
            })
        );
    }

    #[test]
    fn b4_cancel_arriving_during_synchronous_change_finishes_readback_but_refuses_session() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let cancellation = Rc::new(Cell::new(false));
        let mut service = fake_service(events.clone(), profiles([2, 2, 2, 4]));
        service.cancel_on_change = Some(cancellation.clone());
        let result = execute_start_barrier(
            &mut service,
            factory(events.clone(), cancellation.clone(), false),
            || cancellation.get(),
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::Unknown {
                cause: BarrierCause::ConfirmedEffectCouldNotBeRecorded,
                result_error: Some(JournalFailureKind::Cancelled),
            })
        );
        assert!(events.borrow().contains(&Event::Read(7)));
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Confirmed))
        );
    }

    #[test]
    fn b6_existing_writer_refusal_never_changes_service() {
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut service = fake_service(events.clone(), [Ok(profile(2))]);
        let result = execute_start_barrier::<FakeJournal, _, _, _>(
            &mut service,
            || Err(JournalFailureKind::ExistingStateRequiresReview),
            || false,
        );
        assert_eq!(
            result,
            Err(StartBarrierFailure::StorageRefused(
                JournalFailureKind::ExistingStateRequiresReview
            ))
        );
        assert_eq!(*events.borrow(), [Event::Read(7)]);
    }
}

#[cfg(all(test, feature = "i2-owner-stop"))]
mod owner_stop_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Event {
        Profile,
        Status,
        PeerCheck,
        Intent(Operation),
        #[cfg(feature = "i2-image-stop")]
        ChangeBinaryPath,
        Stop,
        Wait(u32),
        Result(OperationResult),
    }

    #[derive(Clone)]
    struct FakeClock(Rc<Cell<u64>>);

    impl FakeClock {
        fn new() -> Self {
            Self(Rc::new(Cell::new(0)))
        }

        fn now(&self, base: Instant) -> Instant {
            base + Duration::from_millis(self.0.get())
        }

        fn advance(&self, milliseconds: u64) {
            self.0.set(self.0.get().saturating_add(milliseconds));
        }
    }

    struct FakeJournal {
        events: Rc<RefCell<Vec<Event>>>,
        clock: FakeClock,
        fail_intent: bool,
        fail_result: bool,
        slow_result_ms: u64,
        confirmed_persisted: bool,
    }

    impl JournalPort for FakeJournal {
        type Receipt = ();

        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Intent(operation));
            if self.fail_intent {
                Err(JournalFailureKind::Busy)
            } else {
                Ok(())
            }
        }

        fn record_result(
            &mut self,
            _receipt: Self::Receipt,
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Result(result));
            if result == OperationResult::Confirmed {
                self.confirmed_persisted = true;
            }
            if self.fail_result {
                Err(JournalFailureKind::PendingUnknown)
            } else {
                Ok(())
            }
        }

        fn record_result_with_check(
            &mut self,
            receipt: Self::Receipt,
            result: OperationResult,
            should_abort: &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalFailureKind> {
            if should_abort() {
                return Err(JournalFailureKind::Cancelled);
            }
            self.record_result(receipt, result)?;
            self.clock.advance(self.slow_result_ms);
            if should_abort() {
                // A result may have reached stable storage before a late
                // return. This models only the current call's uncertainty.
                Err(JournalFailureKind::PendingUnknown)
            } else {
                Ok(())
            }
        }
    }

    struct FakeService {
        events: Rc<RefCell<Vec<Event>>>,
        profiles: std::collections::VecDeque<Result<ProfileFields, ServiceReadFailure>>,
        statuses: std::collections::VecDeque<Result<OwnerServiceSnapshot, ()>>,
        clock: FakeClock,
        slow_status_ms: u64,
        stop_result: Result<(), ()>,
    }

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Profile);
            self.profiles
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }

        fn disable_start_mode(&mut self) -> Result<(), ()> {
            Err(())
        }
    }

    impl OwnerStopServicePort for FakeService {
        fn query_owner_status(&mut self) -> Result<OwnerServiceSnapshot, ()> {
            self.events.borrow_mut().push(Event::Status);
            self.clock.advance(self.slow_status_ms);
            self.statuses.pop_front().unwrap_or(Err(()))
        }

        fn stop_owner(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::Stop);
            self.stop_result
        }
    }

    struct FakePeer {
        events: Rc<RefCell<Vec<Event>>>,
        matches: bool,
        wait: PeerWait,
    }

    impl OwnerStopPeerPort for FakePeer {
        fn matches_service_process(&mut self, _process_id: u32) -> Result<bool, ()> {
            self.events.borrow_mut().push(Event::PeerCheck);
            Ok(self.matches)
        }

        fn wait_for_exit(&mut self, timeout_ms: u32) -> PeerWait {
            self.events.borrow_mut().push(Event::Wait(timeout_ms));
            self.wait
        }
    }

    fn fixed_profile() -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type: SERVICE_DISABLED,
            error_control: 1,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    fn running() -> OwnerServiceSnapshot {
        OwnerServiceSnapshot {
            own_process: true,
            state: OwnerServiceState::Running,
            process_id: 77,
            normal_exit: false,
        }
    }

    fn stopped() -> OwnerServiceSnapshot {
        OwnerServiceSnapshot {
            own_process: true,
            state: OwnerServiceState::Stopped,
            process_id: 0,
            normal_exit: true,
        }
    }

    fn fixture(
        slow_status_ms: u64,
        slow_result_ms: u64,
        stop_result: Result<(), ()>,
        fail_result: bool,
    ) -> (
        FakeJournal,
        FakeService,
        FakePeer,
        FakeClock,
        Rc<RefCell<Vec<Event>>>,
        Instant,
    ) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let clock = FakeClock::new();
        let base = Instant::now();
        (
            FakeJournal {
                events: events.clone(),
                clock: clock.clone(),
                fail_intent: false,
                fail_result,
                slow_result_ms,
                confirmed_persisted: false,
            },
            FakeService {
                events: events.clone(),
                profiles: [fixed_profile(), fixed_profile(), fixed_profile()]
                    .into_iter()
                    .map(Ok)
                    .collect(),
                statuses: [Ok(running()), Ok(running()), Ok(stopped())]
                    .into_iter()
                    .collect(),
                clock: clock.clone(),
                slow_status_ms,
                stop_result,
            },
            FakePeer {
                events: events.clone(),
                matches: true,
                wait: PeerWait::Signaled,
            },
            clock,
            events,
            base,
        )
    }

    fn run(
        journal: &mut FakeJournal,
        service: &mut FakeService,
        peer: &mut FakePeer,
        clock: &FakeClock,
        base: Instant,
        deadline_ms: u64,
    ) -> Result<(), OwnerStopOutcomeFailure> {
        execute_owner_stop(
            journal,
            service,
            peer,
            || false,
            base + Duration::from_millis(deadline_ms),
            || clock.now(base),
        )
    }

    #[cfg(feature = "i2-image-stop")]
    impl ImageSwitchServicePort for FakeService {
        fn change_binary_path(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::ChangeBinaryPath);
            Ok(())
        }

        fn verify_bound_new_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
            Ok(true)
        }
    }

    #[cfg(feature = "i2-image-stop")]
    #[test]
    fn late_switch_confirmation_keeps_the_current_call_unknown() {
        let (mut journal, mut service, _, clock, events, base) = fixture(0, 1, Ok(()), false);
        let result = execute_staged_image_switch(
            &mut journal,
            &mut service,
            || Ok(()),
            || clock.now(base) > base,
        );
        assert!(journal.confirmed_persisted);
        assert_eq!(
            result,
            Err(ImageSwitchFailure {
                kind: ImageSwitchFailureKind::ResultUnknown,
                journal_error: Some(JournalFailureKind::PendingUnknown),
            })
        );
        let changes = events
            .borrow()
            .iter()
            .filter(|event| **event == Event::ChangeBinaryPath)
            .count();
        assert_eq!(changes, 1);
    }

    #[test]
    fn slow_pre_intent_observation_writes_no_intent_and_never_stops() {
        let (mut journal, mut service, mut peer, clock, events, base) =
            fixture(30_001, 0, Ok(()), false);
        let result = run(&mut journal, &mut service, &mut peer, &clock, base, 30_000);
        assert!(matches!(
            result,
            Err(OwnerStopOutcomeFailure {
                cause: OwnerStopFailureKind::DeadlineBeforeIntent,
                ..
            })
        ));
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::Stop)));
    }

    #[test]
    fn stop_failure_remains_primary_when_journal_result_also_fails() {
        let (mut journal, mut service, mut peer, clock, events, base) =
            fixture(0, 0, Err(()), true);
        let result = run(&mut journal, &mut service, &mut peer, &clock, base, 30_000);
        assert_eq!(
            result,
            Err(OwnerStopOutcomeFailure {
                cause: OwnerStopFailureKind::StopOutcomeUnknown,
                journal_error: Some(JournalFailureKind::PendingUnknown),
            })
        );
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|event| **event == Event::Stop)
                .count(),
            1
        );
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Unknown))
        );
    }

    #[test]
    fn late_confirmed_write_returns_unknown_for_this_call() {
        let (mut journal, mut service, mut peer, clock, events, base) =
            fixture(0, 30_001, Ok(()), false);
        let result = run(&mut journal, &mut service, &mut peer, &clock, base, 30_000);
        assert_eq!(
            result,
            Err(OwnerStopOutcomeFailure {
                cause: OwnerStopFailureKind::ResultUnknown,
                journal_error: Some(JournalFailureKind::PendingUnknown),
            })
        );
        assert!(journal.confirmed_persisted);
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Confirmed))
        );
    }

    #[test]
    fn successful_stop_is_single_intent_single_control_and_confirmed_only_after_evidence() {
        let (mut journal, mut service, mut peer, clock, events, base) =
            fixture(0, 0, Ok(()), false);
        run(&mut journal, &mut service, &mut peer, &clock, base, 30_000).unwrap();
        let events = events.borrow();
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, Event::Intent(Operation::StopOldOwner)))
                .count(),
            1
        );
        assert_eq!(
            events.iter().filter(|event| **event == Event::Stop).count(),
            1
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| **event == Event::PeerCheck)
                .count(),
            2
        );
        let intent = events
            .iter()
            .position(|event| *event == Event::Intent(Operation::StopOldOwner))
            .unwrap();
        let stop = events
            .iter()
            .position(|event| *event == Event::Stop)
            .unwrap();
        let wait = events
            .iter()
            .position(|event| matches!(event, Event::Wait(_)))
            .unwrap();
        let result = events
            .iter()
            .position(|event| *event == Event::Result(OperationResult::Confirmed))
            .unwrap();
        assert!(intent < stop && stop < wait && wait < result);
        assert!(matches!(events[wait], Event::Wait(ms) if (1..=OWNER_STOP_WAIT_MS).contains(&ms)));
    }

    #[test]
    fn unconfirmed_wait_or_stopped_status_never_records_confirmation() {
        for (wait, final_state, normal_exit, expected_cause) in [
            (
                PeerWait::Timeout,
                OwnerServiceState::Stopped,
                true,
                OwnerStopFailureKind::ProcessWaitTimeout,
            ),
            (
                PeerWait::Unknown,
                OwnerServiceState::Stopped,
                true,
                OwnerStopFailureKind::ProcessWaitUnknown,
            ),
            (
                PeerWait::Signaled,
                OwnerServiceState::Other,
                true,
                OwnerStopFailureKind::ServiceNotStopped,
            ),
            (
                PeerWait::Signaled,
                OwnerServiceState::Stopped,
                false,
                OwnerStopFailureKind::ServiceExitFailed,
            ),
        ] {
            let (mut journal, mut service, mut peer, clock, events, base) =
                fixture(0, 0, Ok(()), false);
            peer.wait = wait;
            service.statuses = [
                Ok(running()),
                Ok(running()),
                Ok(OwnerServiceSnapshot {
                    state: final_state,
                    normal_exit,
                    ..stopped()
                }),
            ]
            .into_iter()
            .collect();
            let result = run(&mut journal, &mut service, &mut peer, &clock, base, 30_000);
            assert!(
                matches!(result, Err(OwnerStopOutcomeFailure { cause, .. }) if cause == expected_cause)
            );
            assert_eq!(
                events
                    .borrow()
                    .iter()
                    .filter(|event| **event == Event::Stop)
                    .count(),
                1
            );
            assert!(!events
                .borrow()
                .contains(&Event::Result(OperationResult::Confirmed)));
            assert_eq!(
                events.borrow().last(),
                Some(&Event::Result(OperationResult::Unknown))
            );
        }
    }

    #[test]
    fn remaining_wait_uses_ceil_without_adding_an_extra_millisecond() {
        let now = Instant::now();
        assert_eq!(
            remaining_ms(now + Duration::from_millis(30_000), now),
            Some(30_000)
        );
        assert_eq!(remaining_ms(now + Duration::from_nanos(1), now), Some(1));
        assert_eq!(remaining_ms(now, now), None);
        assert_eq!(remaining_ms(now - Duration::from_nanos(1), now), None);
    }

    #[test]
    fn cancelled_owner_barrier_does_not_open_maintenance_pipe() {
        let calls = Cell::new(0);
        let result = open_owner_pipe_if_active(true, || {
            calls.set(calls.get() + 1);
            Ok(())
        });
        assert_eq!(result, Err(OwnerStopFailureKind::CancelledBeforeIntent));
        assert_eq!(calls.get(), 0);
    }
}

#[cfg(all(test, feature = "i2-image-stop"))]
mod staged_image_stop_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Event {
        Read,
        Command,
        Intent(Operation),
        Disable,
        OpenPipe,
        Status,
        PeerCheck,
        Stop,
        Wait,
        Result(OperationResult),
    }

    struct FakeClock {
        base: Instant,
        elapsed_ms: Cell<u64>,
    }

    impl FakeClock {
        fn now(&self) -> Instant {
            self.base + Duration::from_millis(self.elapsed_ms.get())
        }

        fn advance(&self, ms: u64) {
            self.elapsed_ms
                .set(self.elapsed_ms.get().saturating_add(ms));
        }
    }

    struct FakeJournal(Rc<RefCell<Vec<Event>>>);

    impl JournalPort for FakeJournal {
        type Receipt = Operation;

        fn record_intent(&mut self, operation: Operation) -> Result<Operation, JournalFailureKind> {
            self.0.borrow_mut().push(Event::Intent(operation));
            Ok(operation)
        }

        fn record_result(
            &mut self,
            receipt: Operation,
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            assert!(matches!(
                receipt,
                Operation::AcquireStartBarrier | Operation::StopOldOwner
            ));
            self.0.borrow_mut().push(Event::Result(result));
            Ok(())
        }

        fn record_result_with_check(
            &mut self,
            receipt: Operation,
            result: OperationResult,
            should_abort: &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalFailureKind> {
            if should_abort() {
                return Err(JournalFailureKind::Cancelled);
            }
            self.record_result(receipt, result)
        }
    }

    struct FakeService {
        events: Rc<RefCell<Vec<Event>>>,
        profiles: VecDeque<Result<ProfileFields, ServiceReadFailure>>,
        commands: VecDeque<Result<bool, ServiceReadFailure>>,
        pending_command: Option<Result<bool, ServiceReadFailure>>,
        statuses: VecDeque<Result<OwnerServiceSnapshot, ()>>,
    }

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Read);
            self.pending_command = Some(
                self.commands
                    .pop_front()
                    .unwrap_or(Err(ServiceReadFailure::Unavailable)),
            );
            self.profiles
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }

        fn disable_start_mode(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::Disable);
            Ok(())
        }

        fn verify_bound_old_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Command);
            self.pending_command
                .take()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }
    }

    impl OwnerStopServicePort for FakeService {
        fn query_owner_status(&mut self) -> Result<OwnerServiceSnapshot, ()> {
            self.events.borrow_mut().push(Event::Status);
            self.statuses.pop_front().unwrap_or(Err(()))
        }

        fn stop_owner(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::Stop);
            Ok(())
        }
    }

    struct FakePeer(Rc<RefCell<Vec<Event>>>);

    impl OwnerStopPeerPort for FakePeer {
        fn matches_service_process(&mut self, _process_id: u32) -> Result<bool, ()> {
            self.0.borrow_mut().push(Event::PeerCheck);
            Ok(true)
        }

        fn wait_for_exit(&mut self, _timeout_ms: u32) -> PeerWait {
            self.0.borrow_mut().push(Event::Wait);
            PeerWait::Signaled
        }
    }

    fn profile(start_type: u32) -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type,
            error_control: 1,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    fn running() -> OwnerServiceSnapshot {
        OwnerServiceSnapshot {
            own_process: true,
            state: OwnerServiceState::Running,
            process_id: 77,
            normal_exit: false,
        }
    }

    fn stopped() -> OwnerServiceSnapshot {
        OwnerServiceSnapshot {
            own_process: true,
            state: OwnerServiceState::Stopped,
            process_id: 0,
            normal_exit: true,
        }
    }

    fn fixture() -> (FakeJournal, FakeService, Rc<RefCell<Vec<Event>>>, FakeClock) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let clock = FakeClock {
            base: Instant::now(),
            elapsed_ms: Cell::new(0),
        };
        let service = FakeService {
            events: events.clone(),
            profiles: [
                profile(SERVICE_AUTO_START),
                profile(SERVICE_AUTO_START),
                profile(SERVICE_AUTO_START),
                profile(SERVICE_DISABLED),
                profile(SERVICE_DISABLED),
                profile(SERVICE_DISABLED),
                profile(SERVICE_DISABLED),
            ]
            .into_iter()
            .map(Ok)
            .collect(),
            commands: [Ok(true); 7].into_iter().collect(),
            pending_command: None,
            statuses: [Ok(running()), Ok(running()), Ok(stopped())]
                .into_iter()
                .collect(),
        };
        (FakeJournal(events.clone()), service, events, clock)
    }

    #[test]
    fn composite_uses_one_ordered_disable_and_stop_with_same_journal() {
        let (journal, mut service, events, clock) = fixture();
        let peer_events = events.clone();
        let result = execute_staged_image_stop(
            &mut service,
            || Ok(journal),
            || {
                events.borrow_mut().push(Event::OpenPipe);
                Ok(FakePeer(peer_events))
            },
            || false,
            || clock.now(),
        );
        let (_journal, _peer) = match result {
            Ok(value) => value,
            Err(failure) => panic!(
                "composite fake transaction failed: {:?}; trace={:?}",
                failure.kind,
                events.borrow()
            ),
        };
        let events = events.borrow();
        let intents = events
            .iter()
            .filter_map(|event| match event {
                Event::Intent(operation) => Some(*operation),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            intents,
            [Operation::AcquireStartBarrier, Operation::StopOldOwner]
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| **event == Event::Disable)
                .count(),
            1
        );
        assert_eq!(
            events.iter().filter(|event| **event == Event::Stop).count(),
            1
        );
        let acquire = events
            .iter()
            .position(|event| *event == Event::Intent(Operation::AcquireStartBarrier))
            .unwrap();
        let disabled = events
            .iter()
            .position(|event| *event == Event::Disable)
            .unwrap();
        let open = events
            .iter()
            .position(|event| *event == Event::OpenPipe)
            .unwrap();
        let stop_intent = events
            .iter()
            .position(|event| *event == Event::Intent(Operation::StopOldOwner))
            .unwrap();
        let stop = events
            .iter()
            .position(|event| *event == Event::Stop)
            .unwrap();
        assert!(acquire < disabled && disabled < open && open < stop_intent && stop_intent < stop);
        assert_eq!(
            events
                .iter()
                .filter(|event| **event == Event::Result(OperationResult::Confirmed))
                .count(),
            2
        );
    }

    #[test]
    fn initial_command_mismatch_preserves_barrier_refusal_without_effects() {
        let (_, mut service, events, clock) = fixture();
        service.commands = [Ok(false)].into_iter().collect();
        let result = execute_staged_image_stop(
            &mut service,
            || -> Result<FakeJournal, _> { panic!("unexpected journal claim") },
            || -> Result<FakePeer, _> { panic!("unexpected pipe open") },
            || false,
            || clock.now(),
        );
        let Err(failure) = result else {
            panic!("initial command mismatch accepted");
        };
        assert_eq!(
            failure.kind,
            StagedImageStopFailureKind::Barrier(StartBarrierFailure::CommandMismatch)
        );
        assert!(failure.journal.is_none() && failure.peer.is_none());
        assert!(!events.borrow().contains(&Event::Stop));
    }

    #[test]
    fn slow_pipe_open_keeps_owners_and_never_records_stop_or_stops() {
        let (journal, mut service, events, clock) = fixture();
        let peer_events = events.clone();
        let result = execute_staged_image_stop(
            &mut service,
            || Ok(journal),
            || {
                events.borrow_mut().push(Event::OpenPipe);
                clock.advance(u64::from(OWNER_STOP_WAIT_MS) + 1);
                Ok(FakePeer(peer_events))
            },
            || false,
            || clock.now(),
        );
        let failure = match result {
            Err(failure) => failure,
            Ok(_) => panic!("slow pipe open must not stop the owner"),
        };
        assert_eq!(
            failure.kind,
            StagedImageStopFailureKind::Pipe(OwnerStopFailureKind::DeadlineBeforeIntent)
        );
        assert!(failure.journal.is_some() && failure.peer.is_some());
        let events = events.borrow();
        assert_eq!(
            events.iter().filter(|event| **event == Event::Stop).count(),
            0
        );
        assert!(!events.contains(&Event::Intent(Operation::StopOldOwner)));
    }

    #[test]
    fn command_drift_before_stop_keeps_owners_and_never_stops() {
        let (journal, mut service, events, clock) = fixture();
        service.commands = [
            Ok(true),
            Ok(true),
            Ok(true),
            Ok(true),
            Ok(true),
            Ok(false),
            Ok(true),
        ]
        .into_iter()
        .collect();
        let peer_events = events.clone();
        let result = execute_staged_image_stop(
            &mut service,
            || Ok(journal),
            || {
                events.borrow_mut().push(Event::OpenPipe);
                Ok(FakePeer(peer_events))
            },
            || false,
            || clock.now(),
        );
        let failure = match result {
            Err(failure) => failure,
            Ok(_) => panic!("command drift must refuse owner stop"),
        };
        assert_eq!(
            failure.kind,
            StagedImageStopFailureKind::Owner(OwnerStopOutcomeFailure {
                cause: OwnerStopFailureKind::CommandMismatch,
                journal_error: None,
            })
        );
        assert!(failure.journal.is_some() && failure.peer.is_some());
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|event| **event == Event::Stop)
                .count(),
            0
        );
        assert_eq!(
            events.borrow().last(),
            Some(&Event::Result(OperationResult::Failed))
        );
    }
}

#[cfg(all(test, feature = "i2-image-stop"))]
mod staged_image_switch_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Event {
        Read,
        OldCommand,
        VerifyCandidate,
        Intent,
        Change,
        NewCommand,
        Result(OperationResult),
    }

    struct FakeJournal {
        events: Rc<RefCell<Vec<Event>>>,
        fail_result: bool,
    }

    impl JournalPort for FakeJournal {
        type Receipt = ();
        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            assert_eq!(operation, Operation::SwitchImage);
            self.events.borrow_mut().push(Event::Intent);
            Ok(())
        }
        fn record_result(
            &mut self,
            _: (),
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Result(result));
            if self.fail_result {
                Err(JournalFailureKind::PendingUnknown)
            } else {
                Ok(())
            }
        }
        fn record_result_with_check(
            &mut self,
            receipt: (),
            result: OperationResult,
            should_abort: &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalFailureKind> {
            if should_abort() {
                return Err(JournalFailureKind::Cancelled);
            }
            self.record_result(receipt, result)
        }
    }

    struct FakeService {
        events: Rc<RefCell<Vec<Event>>>,
        profiles: VecDeque<Result<ProfileFields, ServiceReadFailure>>,
        old_commands: VecDeque<Result<bool, ServiceReadFailure>>,
        new_command: Result<bool, ServiceReadFailure>,
        change: Result<(), ()>,
        cancel_on_change: Option<Rc<Cell<bool>>>,
    }

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Read);
            self.profiles
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }
        fn disable_start_mode(&mut self) -> Result<(), ()> {
            Err(())
        }
        fn verify_bound_old_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::OldCommand);
            self.old_commands
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }
    }

    impl ImageSwitchServicePort for FakeService {
        fn change_binary_path(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::Change);
            if let Some(cancel) = &self.cancel_on_change {
                cancel.set(true);
            }
            self.change
        }
        fn verify_bound_new_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::NewCommand);
            self.new_command
        }
    }

    fn disabled() -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type: SERVICE_DISABLED,
            error_control: 1,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    fn fixture() -> (FakeJournal, FakeService, Rc<RefCell<Vec<Event>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let service = FakeService {
            events: events.clone(),
            profiles: [Ok(disabled()), Ok(disabled()), Ok(disabled())]
                .into_iter()
                .collect(),
            old_commands: [Ok(true), Ok(true)].into_iter().collect(),
            new_command: Ok(true),
            change: Ok(()),
            cancel_on_change: None,
        };
        (
            FakeJournal {
                events: events.clone(),
                fail_result: false,
            },
            service,
            events,
        )
    }

    fn run(
        journal: &mut FakeJournal,
        service: &mut FakeService,
        events: &Rc<RefCell<Vec<Event>>>,
        cancel: impl FnMut() -> bool,
        mut verify: impl FnMut() -> Result<(), ImageSwitchFailureKind>,
    ) -> Result<(), ImageSwitchFailure> {
        execute_staged_image_switch(
            journal,
            service,
            || {
                events.borrow_mut().push(Event::VerifyCandidate);
                verify()
            },
            cancel,
        )
    }

    #[test]
    fn successful_switch_orders_snapshot_intent_change_readback_and_confirmation() {
        let (mut journal, mut service, events) = fixture();
        run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap();
        let trace = events.borrow();
        let intent = trace.iter().position(|e| *e == Event::Intent).unwrap();
        let change = trace.iter().position(|e| *e == Event::Change).unwrap();
        let result = trace
            .iter()
            .position(|e| *e == Event::Result(OperationResult::Confirmed))
            .unwrap();
        assert!(intent < change && change < result);
        assert_eq!(trace.iter().filter(|e| **e == Event::Change).count(), 1);
        assert_eq!(
            trace.last(),
            Some(&Event::Result(OperationResult::Confirmed))
        );
    }

    #[test]
    fn preflight_or_post_intent_drift_never_changes_binary_path() {
        let (mut journal, mut service, events) = fixture();
        service.old_commands = [Ok(false)].into_iter().collect();
        let failure = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(failure.kind, ImageSwitchFailureKind::OldCommandMismatch);
        assert!(!events.borrow().contains(&Event::Intent));
        assert!(!events.borrow().contains(&Event::Change));

        let (mut journal, mut service, events) = fixture();
        service.old_commands = [Ok(true), Ok(false)].into_iter().collect();
        let failure = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(failure.kind, ImageSwitchFailureKind::OldCommandMismatch);
        assert!(events
            .borrow()
            .contains(&Event::Result(OperationResult::Failed)));
        assert!(!events.borrow().contains(&Event::Change));
    }

    #[test]
    fn cancellation_before_effect_records_failed_and_never_mutates() {
        let (mut journal, mut service, events) = fixture();
        let checks = Cell::new(0);
        let failure = run(
            &mut journal,
            &mut service,
            &events,
            || {
                let next = checks.get() + 1;
                checks.set(next);
                next == 3
            },
            || Ok(()),
        )
        .unwrap_err();
        assert_eq!(failure.kind, ImageSwitchFailureKind::Cancelled);
        assert!(events
            .borrow()
            .contains(&Event::Result(OperationResult::Failed)));
        assert!(!events.borrow().contains(&Event::Change));
    }

    #[test]
    fn change_error_still_reads_back_but_never_confirms_even_if_change_landed() {
        let (mut journal, mut service, events) = fixture();
        service.change = Err(());
        let failure = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(failure.kind, ImageSwitchFailureKind::ChangeOutcomeUnknown);
        assert!(events.borrow().contains(&Event::NewCommand));
        assert!(events
            .borrow()
            .contains(&Event::Result(OperationResult::Unknown)));
        assert!(!events
            .borrow()
            .contains(&Event::Result(OperationResult::Confirmed)));

        let (mut journal, mut service, events) = fixture();
        service.change = Err(());
        let cancelled = Rc::new(Cell::new(false));
        service.cancel_on_change = Some(cancelled.clone());
        let failure = run(
            &mut journal,
            &mut service,
            &events,
            || cancelled.get(),
            || Ok(()),
        )
        .unwrap_err();
        assert_eq!(failure.kind, ImageSwitchFailureKind::ChangeOutcomeUnknown);
        assert!(!events
            .borrow()
            .contains(&Event::Result(OperationResult::Confirmed)));
    }

    #[test]
    fn mismatched_readback_or_final_candidate_recheck_is_unknown() {
        let (mut journal, mut service, events) = fixture();
        service.new_command = Ok(false);
        let failure = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(failure.kind, ImageSwitchFailureKind::ReadbackMismatch);
        assert!(events
            .borrow()
            .contains(&Event::Result(OperationResult::Unknown)));

        let (mut journal, mut service, events) = fixture();
        let verifies = Cell::new(0);
        let failure = run(
            &mut journal,
            &mut service,
            &events,
            || false,
            || {
                let next = verifies.get() + 1;
                verifies.set(next);
                if next == 3 {
                    Err(ImageSwitchFailureKind::ReadbackMismatch)
                } else {
                    Ok(())
                }
            },
        )
        .unwrap_err();
        assert_eq!(failure.kind, ImageSwitchFailureKind::ReadbackMismatch);
        assert!(events
            .borrow()
            .contains(&Event::Result(OperationResult::Unknown)));
    }
}

#[cfg(all(test, feature = "i2-image-stop"))]
mod staged_start_mode_restore_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Event {
        Read(u32),
        CandidateCommand,
        VerifyCandidate,
        Intent(Operation),
        RestoreAuto,
        ResultAttempt(OperationResult),
        ResultPersisted(OperationResult),
    }

    struct FakeJournal {
        events: Rc<RefCell<Vec<Event>>>,
        fail_intent: Option<JournalFailureKind>,
        fail_result: Option<JournalFailureKind>,
        cancelled: Rc<Cell<bool>>,
        cancel_on_result: bool,
    }

    impl JournalPort for FakeJournal {
        type Receipt = ();

        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Intent(operation));
            if operation != Operation::RestoreStartMode {
                return Err(JournalFailureKind::ExistingStateRequiresReview);
            }
            self.fail_intent.map_or(Ok(()), Err)
        }

        fn record_result(
            &mut self,
            _: (),
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::ResultAttempt(result));
            if self.cancelled.get() {
                return Err(JournalFailureKind::Cancelled);
            }
            if let Some(error) = self.fail_result {
                return Err(error);
            }
            self.events
                .borrow_mut()
                .push(Event::ResultPersisted(result));
            Ok(())
        }

        fn record_result_with_check(
            &mut self,
            receipt: (),
            result: OperationResult,
            should_abort: &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalFailureKind> {
            if should_abort() {
                return Err(JournalFailureKind::Cancelled);
            }
            if self.cancel_on_result {
                self.cancelled.set(true);
            }
            self.record_result(receipt, result)
        }
    }

    struct FakeService {
        events: Rc<RefCell<Vec<Event>>>,
        profiles: VecDeque<Result<ProfileFields, ServiceReadFailure>>,
        commands: VecDeque<Result<bool, ServiceReadFailure>>,
        change: Result<(), ()>,
        cancel_after_read: Option<(usize, Rc<Cell<bool>>)>,
        cancel_on_change: Option<Rc<Cell<bool>>>,
        reads: usize,
    }

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            self.reads += 1;
            let result = self
                .profiles
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable));
            self.events.borrow_mut().push(Event::Read(
                result.map(|profile| profile.start_type).unwrap_or(u32::MAX),
            ));
            if self
                .cancel_after_read
                .as_ref()
                .is_some_and(|(at, _)| *at == self.reads)
            {
                self.cancel_after_read.as_ref().unwrap().1.set(true);
            }
            result
        }

        fn disable_start_mode(&mut self) -> Result<(), ()> {
            Err(())
        }
    }

    impl StartModeRestoreServicePort for FakeService {
        fn restore_auto_start(&mut self) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::RestoreAuto);
            if let Some(cancelled) = &self.cancel_on_change {
                cancelled.set(true);
            }
            self.change
        }

        fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::CandidateCommand);
            self.commands
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable))
        }
    }

    fn profile(start_type: u32) -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type,
            error_control: 1,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    fn fixture() -> (FakeJournal, FakeService, Rc<RefCell<Vec<Event>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let cancelled = Rc::new(Cell::new(false));
        let journal = FakeJournal {
            events: events.clone(),
            fail_intent: None,
            fail_result: None,
            cancelled,
            cancel_on_result: false,
        };
        let service = FakeService {
            events: events.clone(),
            profiles: [
                Ok(profile(SERVICE_DISABLED)),
                Ok(profile(SERVICE_DISABLED)),
                Ok(profile(SERVICE_AUTO_START)),
            ]
            .into_iter()
            .collect(),
            commands: [Ok(true), Ok(true), Ok(true)].into_iter().collect(),
            change: Ok(()),
            cancel_after_read: None,
            cancel_on_change: None,
            reads: 0,
        };
        (journal, service, events)
    }

    fn run(
        journal: &mut FakeJournal,
        service: &mut FakeService,
        events: &Rc<RefCell<Vec<Event>>>,
        cancel: impl FnMut() -> bool,
        mut verify: impl FnMut() -> Result<(), StartModeRestoreFailureKind>,
    ) -> Result<(), StartModeRestoreFailure> {
        execute_staged_start_mode_restore(
            journal,
            service,
            || {
                events.borrow_mut().push(Event::VerifyCandidate);
                verify()
            },
            cancel,
        )
    }

    #[test]
    fn successful_restore_is_ordered_and_confirms_only_after_full_readback() {
        let (mut journal, mut service, events) = fixture();
        run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap();
        let trace = events.borrow();
        let intent = trace
            .iter()
            .position(|event| *event == Event::Intent(Operation::RestoreStartMode))
            .unwrap();
        let change = trace
            .iter()
            .position(|event| *event == Event::RestoreAuto)
            .unwrap();
        let confirmation = trace
            .iter()
            .position(|event| *event == Event::ResultPersisted(OperationResult::Confirmed))
            .unwrap();
        assert!(intent < change && change < confirmation);
        assert_eq!(
            trace
                .iter()
                .filter(|event| **event == Event::RestoreAuto)
                .count(),
            1
        );
        assert_eq!(
            trace
                .iter()
                .filter(|event| **event == Event::Read(SERVICE_AUTO_START))
                .count(),
            1
        );
        assert_eq!(
            trace
                .iter()
                .filter(|event| **event == Event::VerifyCandidate)
                .count(),
            3
        );
    }

    #[test]
    fn preflight_mismatch_and_cancel_do_not_record_or_mutate() {
        let (mut journal, mut service, events) = fixture();
        service.profiles = [Ok(profile(SERVICE_AUTO_START))].into_iter().collect();
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ProfileMismatch);
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::RestoreAuto)));

        let (mut journal, mut service, events) = fixture();
        let journal_cancelled = journal.cancelled.clone();
        let cancel_after_initial_candidate = journal.cancelled.clone();
        let error = execute_staged_start_mode_restore(
            &mut journal,
            &mut service,
            || {
                events.borrow_mut().push(Event::VerifyCandidate);
                cancel_after_initial_candidate.set(true);
                Ok(())
            },
            || journal_cancelled.get(),
        )
        .unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::Cancelled);
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::RestoreAuto)));

        let (mut journal, mut service, events) = fixture();
        service.commands = [Ok(false)].into_iter().collect();
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::CommandMismatch);
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::RestoreAuto)));

        let (mut journal, mut service, events) = fixture();
        journal.fail_intent = Some(JournalFailureKind::PendingUnknown);
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(
            error.kind,
            StartModeRestoreFailureKind::Journal(JournalFailureKind::PendingUnknown)
        );
        assert!(!events.borrow().contains(&Event::RestoreAuto));

        let (mut journal, mut service, events) = fixture();
        service.cancel_after_read = Some((1, journal.cancelled.clone()));
        let journal_cancelled = journal.cancelled.clone();
        let error = run(
            &mut journal,
            &mut service,
            &events,
            || journal_cancelled.get(),
            || Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::Cancelled);
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::RestoreAuto)));
    }

    #[test]
    fn post_intent_drift_or_cancel_records_failed_without_mutation() {
        let (mut journal, mut service, events) = fixture();
        service.profiles = [Ok(profile(SERVICE_DISABLED)), Ok(profile(3))]
            .into_iter()
            .collect();
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ProfileMismatch);
        assert_eq!(
            events.borrow().last(),
            Some(&Event::ResultPersisted(OperationResult::Failed))
        );
        assert!(!events.borrow().contains(&Event::RestoreAuto));

        let (mut journal, mut service, events) = fixture();
        service.cancel_after_read = Some((2, journal.cancelled.clone()));
        let journal_cancelled = journal.cancelled.clone();
        let error = run(
            &mut journal,
            &mut service,
            &events,
            || journal_cancelled.get(),
            || Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::Cancelled);
        assert_eq!(error.journal_error, Some(JournalFailureKind::Cancelled));
        assert!(events
            .borrow()
            .contains(&Event::ResultAttempt(OperationResult::Failed)));
        assert!(!events
            .borrow()
            .contains(&Event::ResultPersisted(OperationResult::Failed)));
        assert!(!events.borrow().contains(&Event::RestoreAuto));
    }

    #[test]
    fn change_error_is_unknown_even_when_readback_matches_and_no_retry_occurs() {
        let (mut journal, mut service, events) = fixture();
        service.change = Err(());
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(
            error.kind,
            StartModeRestoreFailureKind::ChangeOutcomeUnknown
        );
        assert_eq!(
            events.borrow().last(),
            Some(&Event::ResultPersisted(OperationResult::Unknown))
        );
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|e| **e == Event::RestoreAuto)
                .count(),
            1
        );
    }

    #[test]
    fn cancel_during_synchronous_change_reads_back_but_never_confirms() {
        let (mut journal, mut service, events) = fixture();
        let cancellation = journal.cancelled.clone();
        service.cancel_on_change = Some(cancellation.clone());
        let error = run(
            &mut journal,
            &mut service,
            &events,
            || cancellation.get(),
            || Ok(()),
        )
        .unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ResultUnknown);
        assert_eq!(error.journal_error, Some(JournalFailureKind::Cancelled));
        assert!(events.borrow().contains(&Event::Read(SERVICE_AUTO_START)));
        assert!(!events
            .borrow()
            .contains(&Event::ResultPersisted(OperationResult::Confirmed)));
    }

    #[test]
    fn readback_candidate_and_result_failures_remain_unknown() {
        let (mut journal, mut service, events) = fixture();
        service.profiles = [
            Ok(profile(SERVICE_DISABLED)),
            Ok(profile(SERVICE_DISABLED)),
            Ok(profile(SERVICE_DISABLED)),
        ]
        .into_iter()
        .collect();
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ProfileMismatch);
        assert_eq!(
            events.borrow().last(),
            Some(&Event::ResultPersisted(OperationResult::Unknown))
        );

        let (mut journal, mut service, events) = fixture();
        service.profiles = [
            Ok(profile(SERVICE_DISABLED)),
            Ok(profile(SERVICE_DISABLED)),
            Err(ServiceReadFailure::Unavailable),
        ]
        .into_iter()
        .collect();
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ReadbackUnavailable);
        assert_eq!(
            events.borrow().last(),
            Some(&Event::ResultPersisted(OperationResult::Unknown))
        );

        let (mut journal, mut service, events) = fixture();
        let verifies = Cell::new(0);
        let error = run(
            &mut journal,
            &mut service,
            &events,
            || false,
            || {
                let next = verifies.get() + 1;
                verifies.set(next);
                if next == 3 {
                    Err(StartModeRestoreFailureKind::CandidateMismatch)
                } else {
                    Ok(())
                }
            },
        )
        .unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::CandidateMismatch);
        assert_eq!(
            events.borrow().last(),
            Some(&Event::ResultPersisted(OperationResult::Unknown))
        );

        let (mut journal, mut service, events) = fixture();
        journal.fail_result = Some(JournalFailureKind::PendingUnknown);
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ResultUnknown);
        assert_eq!(
            error.journal_error,
            Some(JournalFailureKind::PendingUnknown)
        );
        assert!(!events
            .borrow()
            .contains(&Event::ResultPersisted(OperationResult::Confirmed)));

        let (mut journal, mut service, events) = fixture();
        service.commands = [Ok(true), Ok(true), Ok(false)].into_iter().collect();
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ReadbackMismatch);
        assert_eq!(
            events.borrow().last(),
            Some(&Event::ResultPersisted(OperationResult::Unknown))
        );

        let (mut journal, mut service, events) = fixture();
        journal.cancel_on_result = true;
        let error = run(&mut journal, &mut service, &events, || false, || Ok(())).unwrap_err();
        assert_eq!(error.kind, StartModeRestoreFailureKind::ResultUnknown);
        assert_eq!(error.journal_error, Some(JournalFailureKind::Cancelled));
        assert!(events
            .borrow()
            .contains(&Event::ResultAttempt(OperationResult::Confirmed)));
        assert!(!events
            .borrow()
            .contains(&Event::ResultPersisted(OperationResult::Confirmed)));
    }
}

#[cfg(all(test, feature = "i2-image-stop"))]
mod staged_service_start_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Event {
        Profile(u32),
        Command(bool),
        State(ServiceStartState),
        StateError,
        Intent(Operation),
        Start(StartServiceCall),
        Result(OperationResult),
        Persisted(OperationResult),
    }

    struct FakeJournal {
        events: Rc<RefCell<Vec<Event>>>,
        intent_error: Option<JournalFailureKind>,
        result_error: Option<JournalFailureKind>,
        cancelled: Rc<Cell<bool>>,
    }

    impl JournalPort for FakeJournal {
        type Receipt = ();

        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Intent(operation));
            if operation != Operation::RequestServiceStart {
                return Err(JournalFailureKind::ExistingStateRequiresReview);
            }
            self.intent_error.map_or(Ok(()), Err)
        }

        fn record_result(
            &mut self,
            _: (),
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Result(result));
            if self.cancelled.get() {
                return Err(JournalFailureKind::Cancelled);
            }
            if let Some(error) = self.result_error {
                return Err(error);
            }
            self.events.borrow_mut().push(Event::Persisted(result));
            Ok(())
        }

        fn record_result_with_check(
            &mut self,
            receipt: (),
            result: OperationResult,
            should_abort: &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalFailureKind> {
            if should_abort() {
                return Err(JournalFailureKind::Cancelled);
            }
            self.record_result(receipt, result)
        }
    }

    struct FakeService {
        events: Rc<RefCell<Vec<Event>>>,
        profiles: VecDeque<Result<ProfileFields, ServiceReadFailure>>,
        commands: VecDeque<Result<bool, ServiceReadFailure>>,
        states: VecDeque<Result<ServiceStartState, ()>>,
        call: StartServiceCall,
        cancelled_on_call: Option<Rc<Cell<bool>>>,
        late_on_call: Option<Rc<Cell<bool>>>,
    }

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            let result = self
                .profiles
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable));
            self.events.borrow_mut().push(Event::Profile(
                result.map(|profile| profile.start_type).unwrap_or(u32::MAX),
            ));
            result
        }

        fn disable_start_mode(&mut self) -> Result<(), ()> {
            Err(())
        }
    }

    impl ServiceStartRequestPort for FakeService {
        fn query_start_state(&mut self) -> Result<ServiceStartState, ()> {
            let state = self.states.pop_front().unwrap_or(Err(()));
            match state {
                Ok(value) => self.events.borrow_mut().push(Event::State(value)),
                Err(()) => self.events.borrow_mut().push(Event::StateError),
            }
            state
        }

        fn request_service_start(&mut self) -> StartServiceCall {
            self.events.borrow_mut().push(Event::Start(self.call));
            if let Some(cancelled) = &self.cancelled_on_call {
                cancelled.set(true);
            }
            if let Some(late) = &self.late_on_call {
                late.set(true);
            }
            self.call
        }

        fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure> {
            let result = self
                .commands
                .pop_front()
                .unwrap_or(Err(ServiceReadFailure::Unavailable));
            if let Ok(matches) = result {
                self.events.borrow_mut().push(Event::Command(matches));
            }
            result
        }
    }

    fn profile(start_type: u32) -> ProfileFields {
        ProfileFields {
            service_type: 0x10,
            start_type,
            error_control: 1,
            account_matches: true,
            dependencies_match: true,
            delayed_auto_start: false,
        }
    }

    fn fixture(
        states: impl IntoIterator<Item = Result<ServiceStartState, ()>>,
        call: StartServiceCall,
    ) -> (FakeJournal, FakeService, Rc<RefCell<Vec<Event>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let cancelled = Rc::new(Cell::new(false));
        let journal = FakeJournal {
            events: events.clone(),
            intent_error: None,
            result_error: None,
            cancelled,
        };
        let service = FakeService {
            events: events.clone(),
            profiles: [
                Ok(profile(SERVICE_AUTO_START)),
                Ok(profile(SERVICE_AUTO_START)),
                Ok(profile(SERVICE_AUTO_START)),
            ]
            .into_iter()
            .collect(),
            commands: [Ok(true), Ok(true), Ok(true)].into_iter().collect(),
            states: states.into_iter().collect(),
            call,
            cancelled_on_call: None,
            late_on_call: None,
        };
        (journal, service, events)
    }

    fn run(
        journal: &mut FakeJournal,
        service: &mut FakeService,
        verify: impl FnMut() -> Result<(), ServiceStartRequestFailureKind>,
        cancelled: impl FnMut() -> bool,
        now: impl FnMut() -> std::time::Instant,
    ) -> Result<(ServiceStartDisposition, ServiceStartState), ServiceStartRequestFailure> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        execute_staged_service_start(journal, service, verify, cancelled, deadline, now)
    }

    fn fixed_now() -> impl FnMut() -> std::time::Instant {
        let instant = std::time::Instant::now();
        move || instant
    }

    fn verify_ok() -> impl FnMut() -> Result<(), ServiceStartRequestFailureKind> {
        || Ok(())
    }

    #[test]
    fn stopped_service_records_one_request_and_returns_only_scm_observation() {
        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::StartPending),
            ],
            StartServiceCall::Accepted,
        );
        let (disposition, observed) = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap();
        assert_eq!(disposition, ServiceStartDisposition::AcceptedByScm);
        assert_eq!(observed, ServiceStartState::StartPending);
        let trace = events.borrow();
        let intent = trace
            .iter()
            .position(|event| *event == Event::Intent(Operation::RequestServiceStart))
            .unwrap();
        let call = trace
            .iter()
            .position(|event| *event == Event::Start(StartServiceCall::Accepted))
            .unwrap();
        let confirm = trace
            .iter()
            .position(|event| *event == Event::Persisted(OperationResult::Confirmed))
            .unwrap();
        assert!(intent < call && call < confirm);
        assert_eq!(
            trace
                .iter()
                .filter(|event| matches!(event, Event::Start(_)))
                .count(),
            1
        );
    }

    #[test]
    fn preexisting_running_or_start_pending_is_observed_without_intent_or_request() {
        for state in [ServiceStartState::Running, ServiceStartState::StartPending] {
            let (mut journal, mut service, events) =
                fixture([Ok(state)], StartServiceCall::Accepted);
            let (disposition, observed) = run(
                &mut journal,
                &mut service,
                verify_ok(),
                || false,
                fixed_now(),
            )
            .unwrap();
            assert_eq!(disposition, ServiceStartDisposition::NotIssuedAlreadyActive);
            assert_eq!(observed, state);
            assert!(!events
                .borrow()
                .iter()
                .any(|event| matches!(event, Event::Intent(_) | Event::Start(_))));
        }
    }

    #[test]
    fn cancellation_during_active_state_observation_refuses_without_intent() {
        let (mut journal, mut service, events) = fixture(
            [Ok(ServiceStartState::StartPending)],
            StartServiceCall::Accepted,
        );
        let checks = Cell::new(0usize);
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || {
                let next = checks.get() + 1;
                checks.set(next);
                next == 2
            },
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceStartRequestFailureKind::Cancelled);
        assert_eq!(error.observed_state, Some(ServiceStartState::StartPending));
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::Start(_))));
    }

    #[test]
    fn unknown_other_or_late_active_state_never_requests_start() {
        let (mut journal, mut service, events) =
            fixture([Ok(ServiceStartState::Other)], StartServiceCall::Accepted);
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(
            error.kind,
            ServiceStartRequestFailureKind::ServiceStateUnknown
        );
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::Start(_))));

        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Running),
            ],
            StartServiceCall::Accepted,
        );
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(
            error.kind,
            ServiceStartRequestFailureKind::ServiceAlreadyRunning
        );
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Start(_))));
        assert!(events
            .borrow()
            .contains(&Event::Result(OperationResult::Unknown)));
    }

    #[test]
    fn api_already_running_and_other_errors_are_unknown_and_never_retry() {
        for outcome in [StartServiceCall::AlreadyRunning, StartServiceCall::Failed] {
            let (mut journal, mut service, events) = fixture(
                [
                    Ok(ServiceStartState::Stopped),
                    Ok(ServiceStartState::Stopped),
                    Ok(ServiceStartState::Running),
                ],
                outcome,
            );
            let error = run(
                &mut journal,
                &mut service,
                verify_ok(),
                || false,
                fixed_now(),
            )
            .unwrap_err();
            assert_eq!(
                error.kind,
                if outcome == StartServiceCall::AlreadyRunning {
                    ServiceStartRequestFailureKind::ServiceAlreadyRunning
                } else {
                    ServiceStartRequestFailureKind::RequestOutcomeUnknown
                }
            );
            assert_eq!(error.observed_state, Some(ServiceStartState::Running));
            assert_eq!(
                events
                    .borrow()
                    .iter()
                    .filter(|event| matches!(event, Event::Start(_)))
                    .count(),
                1
            );
            assert!(!events
                .borrow()
                .contains(&Event::Persisted(OperationResult::Confirmed)));
        }
    }

    #[test]
    fn failed_profile_or_post_start_readback_never_confirms() {
        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Running),
            ],
            StartServiceCall::Accepted,
        );
        service.profiles = [
            Ok(profile(SERVICE_AUTO_START)),
            Ok(profile(SERVICE_AUTO_START)),
            Err(ServiceReadFailure::Unavailable),
        ]
        .into_iter()
        .collect();
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceStartRequestFailureKind::ProfileMismatch);
        assert_eq!(error.observed_state, Some(ServiceStartState::Running));
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));

        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Other),
            ],
            StartServiceCall::Accepted,
        );
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceStartRequestFailureKind::ReadbackMismatch);
        assert_eq!(error.observed_state, Some(ServiceStartState::Other));
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));
    }

    #[test]
    fn journal_refusal_and_late_cancellation_never_retry_or_confirm() {
        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
            ],
            StartServiceCall::Accepted,
        );
        journal.intent_error = Some(JournalFailureKind::PendingUnknown);
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(
            error.kind,
            ServiceStartRequestFailureKind::Journal(JournalFailureKind::PendingUnknown)
        );
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Start(_))));

        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Running),
            ],
            StartServiceCall::Accepted,
        );
        service.cancelled_on_call = Some(journal.cancelled.clone());
        let cancelled = journal.cancelled.clone();
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || cancelled.get(),
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceStartRequestFailureKind::ResultUnknown);
        assert_eq!(error.journal_error, Some(JournalFailureKind::Cancelled));
        assert_eq!(error.observed_state, Some(ServiceStartState::Running));
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|event| matches!(event, Event::Start(_)))
                .count(),
            1
        );
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));
    }

    #[test]
    fn post_start_unknown_state_is_not_a_successful_owner() {
        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
                Err(()),
            ],
            StartServiceCall::Accepted,
        );
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(
            error.kind,
            ServiceStartRequestFailureKind::ReadbackUnavailable
        );
        assert_eq!(error.observed_state, None);
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));
    }

    #[test]
    fn drift_and_cancellation_before_call_do_not_invoke_service_start() {
        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
            ],
            StartServiceCall::Accepted,
        );
        service.commands = [Ok(true), Ok(false)].into_iter().collect();
        let error = run(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceStartRequestFailureKind::CommandMismatch);
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Start(_))));

        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
            ],
            StartServiceCall::Accepted,
        );
        let cancel = journal.cancelled.clone();
        let error = run(
            &mut journal,
            &mut service,
            || {
                cancel.set(true);
                Ok(())
            },
            || cancel.get(),
            fixed_now(),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceStartRequestFailureKind::Cancelled);
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Start(_))));
    }

    #[test]
    fn cancellation_or_expiry_after_confirmation_keeps_start_outcome_unknown() {
        for cancellation in [false, true] {
            let (mut journal, mut service, events) = fixture(
                [
                    Ok(ServiceStartState::Stopped),
                    Ok(ServiceStartState::Stopped),
                    Ok(ServiceStartState::Running),
                ],
                StartServiceCall::Accepted,
            );
            let base = std::time::Instant::now();
            let deadline = base + std::time::Duration::from_secs(3);
            let persisted = || {
                events
                    .borrow()
                    .contains(&Event::Persisted(OperationResult::Confirmed))
            };
            let error = execute_staged_service_start(
                &mut journal,
                &mut service,
                verify_ok(),
                || cancellation && persisted(),
                deadline,
                || {
                    if !cancellation && persisted() {
                        deadline
                    } else {
                        base
                    }
                },
            )
            .unwrap_err();
            assert!(persisted());
            assert_eq!(error.kind, ServiceStartRequestFailureKind::ResultUnknown);
            assert_eq!(error.observed_state, Some(ServiceStartState::Running));
            assert_eq!(
                events
                    .borrow()
                    .iter()
                    .filter(|e| matches!(e, Event::Start(_)))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn deadline_before_intent_or_late_start_return_never_confirms() {
        let (mut journal, mut service, events) =
            fixture([Ok(ServiceStartState::Stopped)], StartServiceCall::Accepted);
        let expired = std::time::Instant::now() + std::time::Duration::from_secs(4);
        let error = execute_staged_service_start(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            std::time::Instant::now() + std::time::Duration::from_secs(3),
            || expired,
        )
        .unwrap_err();
        assert_eq!(
            error.kind,
            ServiceStartRequestFailureKind::DeadlineBeforeIntent
        );
        assert!(!events
            .borrow()
            .iter()
            .any(|event| matches!(event, Event::Intent(_) | Event::Start(_))));

        let (mut journal, mut service, events) = fixture(
            [
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Stopped),
                Ok(ServiceStartState::Running),
            ],
            StartServiceCall::Accepted,
        );
        let late = Rc::new(Cell::new(false));
        service.late_on_call = Some(late.clone());
        let base = std::time::Instant::now();
        let deadline = base + std::time::Duration::from_secs(3);
        let error = execute_staged_service_start(
            &mut journal,
            &mut service,
            verify_ok(),
            || false,
            deadline,
            || if late.get() { deadline } else { base },
        )
        .unwrap_err();
        assert_eq!(
            error.kind,
            ServiceStartRequestFailureKind::RequestReturnedAfterDeadline
        );
        assert_eq!(error.observed_state, Some(ServiceStartState::Running));
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));
    }
}

#[cfg(all(test, feature = "i2-image-stop"))]
mod staged_service_health_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Event {
        Profile,
        Command,
        Candidate,
        Status(OwnerServiceState, u32),
        OldExited,
        Hello,
        Distinct,
        PeerScm,
        PeerImage,
        Poll,
        Intent(Operation),
        ResultAttempt(OperationResult),
        Result(OperationResult),
        Persisted(OperationResult),
    }

    struct FakeJournal {
        events: Rc<RefCell<Vec<Event>>>,
        cancelled: Rc<Cell<bool>>,
    }

    impl JournalPort for FakeJournal {
        type Receipt = ();

        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Intent(operation));
            (operation == Operation::CheckServiceHealth)
                .then_some(())
                .ok_or(JournalFailureKind::ExistingStateRequiresReview)
        }

        fn record_result(
            &mut self,
            _: (),
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Result(result));
            if self.cancelled.get() {
                return Err(JournalFailureKind::Cancelled);
            }
            self.events.borrow_mut().push(Event::Persisted(result));
            Ok(())
        }

        fn record_result_with_check(
            &mut self,
            receipt: (),
            result: OperationResult,
            should_abort: &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::ResultAttempt(result));
            if should_abort() {
                return Err(JournalFailureKind::Cancelled);
            }
            self.record_result(receipt, result)
        }
    }

    struct FakeService {
        events: Rc<RefCell<Vec<Event>>>,
        statuses: VecDeque<Result<OwnerServiceSnapshot, ()>>,
        old_exited: VecDeque<Result<bool, ()>>,
        peer_distinct: VecDeque<Result<bool, ()>>,
        peer_service: VecDeque<Result<bool, ()>>,
        peer_image: VecDeque<Result<bool, ()>>,
        elapsed: Rc<Cell<Duration>>,
        cancelled_on_hello: Option<Rc<Cell<bool>>>,
    }

    type Fixture = (
        FakeJournal,
        FakeService,
        Rc<RefCell<Vec<Event>>>,
        Rc<Cell<Duration>>,
        Rc<Cell<bool>>,
    );

    impl ServiceConfigPort for FakeService {
        fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Profile);
            Ok(ProfileFields {
                service_type: 0x10,
                start_type: SERVICE_AUTO_START,
                error_control: 1,
                account_matches: true,
                dependencies_match: true,
                delayed_auto_start: false,
            })
        }

        fn disable_start_mode(&mut self) -> Result<(), ()> {
            Err(())
        }
    }

    impl ServiceHealthPort for FakeService {
        fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure> {
            self.events.borrow_mut().push(Event::Command);
            Ok(true)
        }

        fn query_health_status(&mut self) -> Result<OwnerServiceSnapshot, ()> {
            let snapshot = self.statuses.pop_front().unwrap_or(Err(()));
            if let Ok(value) = snapshot {
                self.events
                    .borrow_mut()
                    .push(Event::Status(value.state, value.process_id));
            }
            snapshot
        }

        fn old_owner_is_signaled(&mut self) -> Result<bool, ()> {
            self.events.borrow_mut().push(Event::OldExited);
            self.old_exited.pop_front().unwrap_or(Err(()))
        }

        fn open_new_health_peer(&mut self, _: Instant) -> Result<(), ()> {
            self.events.borrow_mut().push(Event::Hello);
            if let Some(cancelled) = &self.cancelled_on_hello {
                cancelled.set(true);
            }
            Ok(())
        }

        fn new_peer_is_distinct_from_old(&mut self) -> Result<bool, ()> {
            self.events.borrow_mut().push(Event::Distinct);
            self.peer_distinct.pop_front().unwrap_or(Err(()))
        }

        fn new_peer_matches_service(&mut self, _: u32) -> Result<bool, ()> {
            self.events.borrow_mut().push(Event::PeerScm);
            self.peer_service.pop_front().unwrap_or(Err(()))
        }

        fn new_peer_matches_candidate(&mut self, _: u32) -> Result<bool, ()> {
            self.events.borrow_mut().push(Event::PeerImage);
            self.peer_image.pop_front().unwrap_or(Err(()))
        }

        fn wait_for_health_poll(&mut self, duration: Duration) {
            self.events.borrow_mut().push(Event::Poll);
            self.elapsed.set(self.elapsed.get() + duration);
        }
    }

    fn snapshot(state: OwnerServiceState, process_id: u32) -> OwnerServiceSnapshot {
        OwnerServiceSnapshot {
            own_process: true,
            state,
            process_id,
            normal_exit: true,
        }
    }

    fn fixture(statuses: impl IntoIterator<Item = Result<OwnerServiceSnapshot, ()>>) -> Fixture {
        let events = Rc::new(RefCell::new(Vec::new()));
        let elapsed = Rc::new(Cell::new(Duration::ZERO));
        let cancelled = Rc::new(Cell::new(false));
        let journal = FakeJournal {
            events: events.clone(),
            cancelled: cancelled.clone(),
        };
        let service = FakeService {
            events: events.clone(),
            statuses: statuses.into_iter().collect(),
            old_exited: [Ok(true), Ok(true), Ok(true)].into_iter().collect(),
            peer_distinct: [Ok(true)].into_iter().collect(),
            peer_service: [Ok(true), Ok(true)].into_iter().collect(),
            peer_image: [Ok(true), Ok(true)].into_iter().collect(),
            elapsed: elapsed.clone(),
            cancelled_on_hello: None,
        };
        (journal, service, events, elapsed, cancelled)
    }

    fn run(
        journal: &mut FakeJournal,
        service: &mut FakeService,
        elapsed: Rc<Cell<Duration>>,
        cancelled: Rc<Cell<bool>>,
        start_state: ServiceStartState,
        timeout: Duration,
    ) -> Result<(), ServiceHealthCheckFailure> {
        let base = Instant::now();
        let events = service.events.clone();
        execute_staged_service_health(
            journal,
            service,
            start_state,
            || {
                events.borrow_mut().push(Event::Candidate);
                Ok(())
            },
            move || cancelled.get(),
            base + timeout,
            move || base + elapsed.get(),
        )
    }

    #[test]
    fn pending_to_running_confirms_only_after_new_live_peer_and_candidate_match() {
        let (mut journal, mut service, events, elapsed, cancelled) = fixture([
            Ok(snapshot(OwnerServiceState::StartPending, 0)),
            Ok(snapshot(OwnerServiceState::Running, 52)),
            Ok(snapshot(OwnerServiceState::Running, 52)),
        ]);
        run(
            &mut journal,
            &mut service,
            elapsed,
            cancelled,
            ServiceStartState::StartPending,
            Duration::from_secs(2),
        )
        .unwrap();
        let trace = events.borrow();
        let hello = trace.iter().position(|e| *e == Event::Hello).unwrap();
        let confirm = trace
            .iter()
            .position(|e| *e == Event::Persisted(OperationResult::Confirmed))
            .unwrap();
        assert!(hello < confirm);
        assert_eq!(trace.iter().filter(|e| **e == Event::Hello).count(), 1);
        assert_eq!(trace.iter().filter(|e| **e == Event::PeerImage).count(), 2);
        assert!(trace.contains(&Event::Intent(Operation::CheckServiceHealth)));
    }

    #[test]
    fn previous_owner_or_wrong_new_peer_never_confirms_health() {
        let (mut journal, mut service, events, elapsed, cancelled) =
            fixture([Ok(snapshot(OwnerServiceState::Running, 52))]);
        service.old_exited = [Ok(false)].into_iter().collect();
        let error = run(
            &mut journal,
            &mut service,
            elapsed,
            cancelled,
            ServiceStartState::Running,
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceHealthFailureKind::OldOwnerNotExited);
        assert!(!events
            .borrow()
            .iter()
            .any(|e| matches!(e, Event::Intent(_))));

        let (mut journal, mut service, events, elapsed, cancelled) =
            fixture([Ok(snapshot(OwnerServiceState::Running, 52))]);
        service.peer_distinct = [Ok(false)].into_iter().collect();
        let error = run(
            &mut journal,
            &mut service,
            elapsed,
            cancelled,
            ServiceStartState::Running,
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceHealthFailureKind::PeerMismatch);
        assert!(events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Failed)));
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));
    }

    #[test]
    fn hello_from_an_unbound_image_or_replaced_instance_never_confirms() {
        for (image_matches, final_pid) in [(false, 52), (true, 53)] {
            let (mut journal, mut service, events, elapsed, cancelled) = fixture([
                Ok(snapshot(OwnerServiceState::Running, 52)),
                Ok(snapshot(OwnerServiceState::Running, final_pid)),
            ]);
            service.peer_image = [Ok(image_matches)].into_iter().collect();
            let result = run(
                &mut journal,
                &mut service,
                elapsed,
                cancelled,
                ServiceStartState::Running,
                Duration::from_secs(2),
            );
            assert!(result.is_err());
            let trace = events.borrow();
            assert!(trace.contains(&Event::Hello));
            assert!(!trace.contains(&Event::Persisted(OperationResult::Confirmed)));
        }
    }

    #[test]
    fn timeout_and_cancellation_after_intent_never_confirm() {
        let (mut journal, mut service, events, elapsed, cancelled) = fixture([
            Ok(snapshot(OwnerServiceState::StartPending, 0)),
            Ok(snapshot(OwnerServiceState::StartPending, 0)),
            Ok(snapshot(OwnerServiceState::StartPending, 0)),
        ]);
        let error = run(
            &mut journal,
            &mut service,
            elapsed,
            cancelled,
            ServiceStartState::StartPending,
            Duration::from_millis(150),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceHealthFailureKind::DeadlineExpired);
        assert!(events
            .borrow()
            .contains(&Event::ResultAttempt(OperationResult::Unknown)));
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Unknown)));

        let (mut journal, mut service, events, elapsed, cancelled) =
            fixture([Ok(snapshot(OwnerServiceState::Running, 52))]);
        service.cancelled_on_hello = Some(cancelled.clone());
        let error = run(
            &mut journal,
            &mut service,
            elapsed,
            cancelled,
            ServiceStartState::Running,
            Duration::from_secs(2),
        )
        .unwrap_err();
        assert_eq!(error.kind, ServiceHealthFailureKind::Cancelled);
        assert!(events
            .borrow()
            .contains(&Event::ResultAttempt(OperationResult::Unknown)));
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));
    }
}

#[cfg(all(test, feature = "i2-image-stop"))]
mod commit_image_tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum Event {
        Intent(Operation),
        ResultAttempt(OperationResult),
        Result(OperationResult),
        Persisted(OperationResult),
    }

    struct FakeJournal {
        events: Rc<RefCell<Vec<Event>>>,
        cancelled: Rc<Cell<bool>>,
        cancel_on_intent: bool,
        cancel_after_confirm: bool,
        intent_error: Option<JournalFailureKind>,
        result_error: Option<JournalFailureKind>,
    }

    type Fixture = (FakeJournal, Rc<RefCell<Vec<Event>>>, Rc<Cell<bool>>);

    impl JournalPort for FakeJournal {
        type Receipt = ();

        fn record_intent(&mut self, operation: Operation) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Intent(operation));
            if self.cancel_on_intent {
                self.cancelled.set(true);
            }
            match self.intent_error {
                Some(error) => Err(error),
                None if operation == Operation::CommitImage => Ok(()),
                None => Err(JournalFailureKind::ExistingStateRequiresReview),
            }
        }

        fn record_result(
            &mut self,
            _: (),
            result: OperationResult,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::Result(result));
            if let Some(error) = self.result_error {
                return Err(error);
            }
            self.events.borrow_mut().push(Event::Persisted(result));
            if result == OperationResult::Confirmed && self.cancel_after_confirm {
                self.cancelled.set(true);
            }
            Ok(())
        }

        fn record_result_with_check(
            &mut self,
            receipt: (),
            result: OperationResult,
            should_abort: &mut dyn FnMut() -> bool,
        ) -> Result<(), JournalFailureKind> {
            self.events.borrow_mut().push(Event::ResultAttempt(result));
            if should_abort() {
                return Err(JournalFailureKind::Cancelled);
            }
            self.record_result(receipt, result)
        }
    }

    fn fixture() -> Fixture {
        let events = Rc::new(RefCell::new(Vec::new()));
        let cancelled = Rc::new(Cell::new(false));
        let journal = FakeJournal {
            events: events.clone(),
            cancelled: cancelled.clone(),
            cancel_on_intent: false,
            cancel_after_confirm: false,
            intent_error: None,
            result_error: None,
        };
        (journal, events, cancelled)
    }

    #[test]
    fn cancellation_before_intent_performs_no_journal_operation() {
        let (mut journal, events, cancelled) = fixture();
        cancelled.set(true);
        let error = execute_staged_image_commit(&mut journal, || cancelled.get()).unwrap_err();
        assert_eq!(error.kind, CommitImageFailureKind::Cancelled);
        assert_eq!(error.journal_error, None);
        assert!(events.borrow().is_empty());
    }

    #[test]
    fn intent_refusal_does_not_attempt_a_result() {
        let (mut journal, events, cancelled) = fixture();
        journal.intent_error = Some(JournalFailureKind::PendingUnknown);
        let error = execute_staged_image_commit(&mut journal, || cancelled.get()).unwrap_err();
        assert_eq!(
            error.kind,
            CommitImageFailureKind::Journal(JournalFailureKind::PendingUnknown)
        );
        assert_eq!(
            error.journal_error,
            Some(JournalFailureKind::PendingUnknown)
        );
        assert_eq!(*events.borrow(), [Event::Intent(Operation::CommitImage)]);
    }

    #[test]
    fn successful_commit_records_only_intent_then_confirmation() {
        let (mut journal, events, cancelled) = fixture();
        execute_staged_image_commit(&mut journal, || cancelled.get()).unwrap();
        assert_eq!(
            *events.borrow(),
            [
                Event::Intent(Operation::CommitImage),
                Event::ResultAttempt(OperationResult::Confirmed),
                Event::Result(OperationResult::Confirmed),
                Event::Persisted(OperationResult::Confirmed),
            ]
        );
    }

    #[test]
    fn cancellation_after_intent_attempts_failure_and_never_confirms() {
        let (mut journal, events, cancelled) = fixture();
        journal.cancel_on_intent = true;
        let error = execute_staged_image_commit(&mut journal, || cancelled.get()).unwrap_err();
        assert_eq!(error.kind, CommitImageFailureKind::Cancelled);
        assert_eq!(error.journal_error, Some(JournalFailureKind::Cancelled));
        assert_eq!(
            *events.borrow(),
            [
                Event::Intent(Operation::CommitImage),
                Event::ResultAttempt(OperationResult::Failed),
            ]
        );
    }

    #[test]
    fn uncertain_result_and_late_cancellation_never_return_success() {
        let (mut journal, events, cancelled) = fixture();
        journal.result_error = Some(JournalFailureKind::PendingUnknown);
        let error = execute_staged_image_commit(&mut journal, || cancelled.get()).unwrap_err();
        assert_eq!(error.kind, CommitImageFailureKind::ResultUnknown);
        assert_eq!(
            error.journal_error,
            Some(JournalFailureKind::PendingUnknown)
        );
        assert!(!events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));

        let (mut journal, events, cancelled) = fixture();
        journal.cancel_after_confirm = true;
        let error = execute_staged_image_commit(&mut journal, || cancelled.get()).unwrap_err();
        assert_eq!(error.kind, CommitImageFailureKind::ResultUnknown);
        assert_eq!(error.journal_error, None);
        assert!(events
            .borrow()
            .contains(&Event::Persisted(OperationResult::Confirmed)));
    }

    #[test]
    fn transaction_owner_is_released_only_after_success() {
        struct DropProbe(Rc<Cell<u32>>);
        impl Drop for DropProbe {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        let drops = Rc::new(Cell::new(0));
        let retained = drop_owner_only_after_success(DropProbe(drops.clone()), Err("journal"));
        assert_eq!(drops.get(), 0);
        let (error, owner) = retained.unwrap_err();
        assert_eq!(error, "journal");
        drop(owner);
        assert_eq!(drops.get(), 1);

        let success = drop_owner_only_after_success(DropProbe(drops.clone()), Ok::<(), &str>(()));
        assert!(success.is_ok());
        assert_eq!(drops.get(), 2);
    }
}
