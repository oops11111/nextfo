//! Windows adapter for the default-off journaled start barrier.

use std::marker::PhantomData;
use std::ptr::{null, null_mut};

#[cfg(feature = "i2-image-stop")]
use nextfo_payload_manifest_contract::journal::{JournalEntry, JournalHistory, RecoveryAction};
use nextfo_payload_manifest_contract::journal::{
    JournalError, JournalScope, Operation, OperationResult,
};
#[cfg(feature = "i2-image-stop")]
use nextfo_payload_manifest_contract::protected_storage::seal_staged_service_image_for_switch;
#[cfg(feature = "i2-image-stage")]
use nextfo_payload_manifest_contract::protected_storage::{
    bind_old_service_image, reverify_staged_service_image, BoundOldServiceImage,
    StagedImageTransitionJournal, StagedServiceImage,
};
use nextfo_payload_manifest_contract::protected_storage::{
    create_fresh_system_journal, CancellationToken, ProtectedJournal, ProtectedStorageError,
};
#[cfg(feature = "i2-image-stop")]
use nextfo_payload_manifest_contract::protected_storage::{
    open_existing_system_recovery_session, ProtectedRecoverySession,
};
use nextfo_payload_manifest_contract::Manifest;
use windows_service::service::{Service, ServiceAccess};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
#[cfg(feature = "i2-image-stop")]
use windows_sys::Win32::System::Services::StartServiceW;
use windows_sys::Win32::System::Services::{
    ChangeServiceConfigW, SERVICE_DISABLED, SERVICE_NO_CHANGE,
};

use crate::config_profile::ProfileFields;
#[cfg(feature = "i2-image-stop")]
use crate::config_profile::{matches_fixed_profile_with_start, SERVICE_AUTO_START};
#[cfg(feature = "i2-image-stop")]
use crate::maintenance::{
    drop_owner_only_after_success, execute_staged_image_commit, CommitImageFailureKind,
};
#[cfg(feature = "i2-owner-stop")]
use crate::maintenance::{
    execute_owner_stop, open_owner_pipe_if_active, OwnerServiceSnapshot, OwnerServiceState,
    OwnerStopFailureKind, OwnerStopOutcomeFailure, OwnerStopPeerPort, OwnerStopServicePort,
    PeerWait, OWNER_STOP_WAIT_MS,
};
#[cfg(feature = "i2-image-stop")]
use crate::maintenance::{execute_staged_image_stop, StagedImageStopFailureKind};
#[cfg(feature = "i2-image-stop")]
use crate::maintenance::{
    execute_staged_image_switch, ImageSwitchFailureKind, ImageSwitchServicePort,
};
#[cfg(feature = "i2-image-stop")]
use crate::maintenance::{
    execute_staged_service_health, ServiceHealthFailureKind, ServiceHealthPort,
};
#[cfg(feature = "i2-image-stop")]
use crate::maintenance::{
    execute_staged_service_start, execute_staged_start_mode_restore, ServiceStartDisposition,
    ServiceStartRequestFailureKind, ServiceStartRequestPort, ServiceStartState,
    StartModeRestoreFailureKind, StartModeRestoreServicePort, StartServiceCall,
};
use crate::maintenance::{
    execute_start_barrier, JournalFailureKind, JournalPort, ServiceConfigPort, ServiceReadFailure,
    StartBarrierFailure,
};
#[cfg(feature = "i2-image-stop")]
use crate::recovery::{
    plan_recovery_with_pending, RecoveryImage, RecoveryObservation, RecoveryPlan,
    RecoveryServiceState, RecoveryStartMode,
};
use crate::windows_preflight::read_profile_fields;
#[cfg(feature = "i2-image-stage")]
use crate::windows_preflight::read_service_config_snapshot;
#[cfg(feature = "i2-image-stop")]
use crate::OldImageCommandRefusal;
use crate::PreflightRefusal;

const SERVICE_NAME: &str = "NextfoGuard";

/// Opaque, live ownership returned only after a real protected journal records
/// the barrier and the retained service handle reads back `SERVICE_DISABLED`.
/// Dropping it does not restore the start mode or certify external cleanup.
pub struct StartBarrier {
    _manager: ServiceManager,
    _service: Service,
    _journal: ProtectedJournal,
    #[cfg(feature = "i2-owner-stop")]
    cancellation: CancellationToken,
}

/// Opaque retained ownership after the same pipe peer process signaled,
/// SCM reported a normal STOPPED exit, and the fixed service remained disabled.
#[cfg(feature = "i2-owner-stop")]
pub struct StoppedOwnerBarrier {
    _barrier: StartBarrier,
    _peer: nextfo_service::windows::pipe_client::OwnerStopPipe,
}

/// Fixed stage for a failed bound-image stop transaction. It never contains
/// service names, paths, command text, or operating-system error strings.
#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageStopFailureStage {
    OldImage(OldImageCommandRefusal),
    StartBarrier(StartBarrierFailure),
    Pipe(OwnerStopFailureKind),
    OwnerStop(OwnerStopFailureKind),
}

/// Error ownership for the composite transaction. Private retained fields
/// prevent retrying the same writer or extracting a partial success token.
#[cfg(feature = "i2-image-stop")]
pub struct ImageStopFailure<'journal> {
    stage: ImageStopFailureStage,
    journal_error: Option<JournalFailureKind>,
    _owners: Box<StagedImageOwners<'journal>>,
}

#[cfg(feature = "i2-image-stop")]
impl ImageStopFailure<'_> {
    pub fn stage(&self) -> ImageStopFailureStage {
        self.stage
    }

    pub fn journal_error(&self) -> Option<JournalFailureKind> {
        self.journal_error
    }
}

/// Successful same-writer, same-service-handle stop state. It retains the
/// candidate, old image, completed transition capability, and owner peer for
/// a later explicitly reviewed SwitchImage stage. It exposes no mutation API.
#[cfg(feature = "i2-image-stop")]
pub struct StoppedStagedImageOwner<'journal> {
    _candidate: StagedServiceImage<'journal>,
    _old_image: BoundOldServiceImage<'journal>,
    _manager: ServiceManager,
    _service: Service,
    _peer: nextfo_service::windows::pipe_client::OwnerStopPipe,
    _journal: StagedImageTransitionJournal<'journal>,
    start_capable: bool,
}

#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageSwitchFailureStage {
    Candidate(crate::StageImageFailureKind),
    Transaction(ImageSwitchFailureKind),
}

#[cfg(feature = "i2-image-stop")]
pub struct ImageSwitchFailure<'journal> {
    stage: ImageSwitchFailureStage,
    journal_error: Option<JournalFailureKind>,
    _owner: Box<StoppedStagedImageOwner<'journal>>,
}

#[cfg(feature = "i2-image-stop")]
impl ImageSwitchFailure<'_> {
    pub fn stage(&self) -> ImageSwitchFailureStage {
        self.stage
    }
    pub fn journal_error(&self) -> Option<JournalFailureKind> {
        self.journal_error
    }
}

#[cfg(feature = "i2-image-stop")]
pub struct SwitchedStagedImageOwner<'journal> {
    _candidate: StagedServiceImage<'journal>,
    _old_image: BoundOldServiceImage<'journal>,
    _manager: ServiceManager,
    _service: Service,
    _peer: nextfo_service::windows::pipe_client::OwnerStopPipe,
    _journal: StagedImageTransitionJournal<'journal>,
    start_capable: bool,
}

#[cfg(feature = "i2-image-stop")]
pub struct StartModeRestoreFailure<'journal> {
    journal_error: Option<JournalFailureKind>,
    _owner: Box<SwitchedStagedImageOwner<'journal>>,
    kind: StartModeRestoreFailureKind,
}

#[cfg(feature = "i2-image-stop")]
impl StartModeRestoreFailure<'_> {
    pub fn kind(&self) -> StartModeRestoreFailureKind {
        self.kind
    }
    pub fn journal_error(&self) -> Option<JournalFailureKind> {
        self.journal_error
    }
}

/// Opaque ownership after `RestoreStartMode` is durably confirmed. This says
/// only that the fixed automatic-start profile was read back; it does not
/// claim that the service remains stopped, starts, or is healthy.
#[cfg(feature = "i2-image-stop")]
pub struct RestoredStartModeImageOwner<'journal> {
    _switched: SwitchedStagedImageOwner<'journal>,
}

/// Start-request observation retained with the transaction owners. `Running`
/// or `StartPending` is only a same-handle SCM snapshot, not proof of the
/// process identity or health of the newly selected image.
#[cfg(feature = "i2-image-stop")]
pub struct ServiceStartObservedImageOwner<'journal> {
    _restored: RestoredStartModeImageOwner<'journal>,
    disposition: ServiceStartDisposition,
    state: ServiceStartState,
}

#[cfg(feature = "i2-image-stop")]
pub struct ServiceHealthConfirmedImageOwner<'journal> {
    _started: ServiceStartObservedImageOwner<'journal>,
    _peer: nextfo_service::windows::pipe_client::OwnerStopPipe,
}

#[cfg(feature = "i2-image-stop")]
pub struct ServiceHealthFailure<'journal> {
    kind: ServiceHealthFailureKind,
    journal_error: Option<JournalFailureKind>,
    _started: Box<ServiceStartObservedImageOwner<'journal>>,
    _peer: Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
}

#[cfg(feature = "i2-image-stop")]
pub struct CommitImageFailure<'journal> {
    kind: CommitImageFailureKind,
    journal_error: Option<JournalFailureKind>,
    _owner: Box<ServiceHealthConfirmedImageOwner<'journal>>,
}

/// Result of reconciling an existing interrupted upgrade from validated
/// journal history and current protected service/image observations.
#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryOutcome {
    RecoveredNewImage,
    RecoveredOldImage,
    /// Pre-switch abort recovered: automatic start restored on the old
    /// image, service running and health-verified, image never switched.
    RecoveredPreSwitch,
    AlreadyCommitted,
    AlreadyRecoveredNewImage,
    AlreadyRecoveredOldImage,
}

/// Fixed recovery failure categories; no service text, path, PID, or OS error
/// is retained. The owner is returned so uncertain state remains held.
#[cfg(feature = "i2-image-stop")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryFailureKind {
    Cancelled,
    DeadlineExpired,
    Journal,
    ServiceUnavailable,
    ConfigurationMismatch,
    ImageMismatch,
    ServiceStateUnknown,
    ServiceNotHealthy,
    UnsupportedHistory,
    EffectUnknown,
}

#[cfg(feature = "i2-image-stop")]
pub struct RecoveryFailure {
    kind: RecoveryFailureKind,
    _session: Option<Box<ProtectedRecoverySession>>,
    _manager: Option<ServiceManager>,
    _service: Option<Service>,
    _peer: Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
}

#[cfg(feature = "i2-image-stop")]
impl RecoveryFailure {
    pub fn kind(&self) -> RecoveryFailureKind {
        self.kind
    }
}

#[cfg(feature = "i2-image-stop")]
impl CommitImageFailure<'_> {
    pub fn kind(&self) -> CommitImageFailureKind {
        self.kind
    }

    pub fn journal_error(&self) -> Option<JournalFailureKind> {
        self.journal_error
    }
}

#[cfg(feature = "i2-image-stop")]
impl ServiceHealthFailure<'_> {
    pub fn kind(&self) -> ServiceHealthFailureKind {
        self.kind
    }

    pub fn journal_error(&self) -> Option<JournalFailureKind> {
        self.journal_error
    }
}

#[cfg(feature = "i2-image-stop")]
impl ServiceStartObservedImageOwner<'_> {
    pub fn disposition(&self) -> ServiceStartDisposition {
        self.disposition
    }

    pub fn state(&self) -> ServiceStartState {
        self.state
    }
}

#[cfg(feature = "i2-image-stop")]
pub struct ServiceStartRequestFailure<'journal> {
    kind: ServiceStartRequestFailureKind,
    journal_error: Option<JournalFailureKind>,
    observed_state: Option<ServiceStartState>,
    _owner: Box<RestoredStartModeImageOwner<'journal>>,
}

#[cfg(feature = "i2-image-stop")]
impl ServiceStartRequestFailure<'_> {
    pub fn kind(&self) -> ServiceStartRequestFailureKind {
        self.kind
    }

    pub fn journal_error(&self) -> Option<JournalFailureKind> {
        self.journal_error
    }

    pub fn observed_state(&self) -> Option<ServiceStartState> {
        self.observed_state
    }
}

#[cfg(feature = "i2-image-stop")]
struct StagedImageOwners<'journal> {
    candidate: StagedServiceImage<'journal>,
    old_image: Option<BoundOldServiceImage<'journal>>,
    manager: Option<ServiceManager>,
    service: Option<Service>,
    peer: Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
    journal: Option<StagedImageTransitionJournal<'journal>>,
    start_capable: bool,
}

#[cfg(feature = "i2-image-stop")]
impl<'journal> StagedImageOwners<'journal> {
    fn failure(
        self,
        stage: ImageStopFailureStage,
        journal_error: Option<JournalFailureKind>,
    ) -> ImageStopFailure<'journal> {
        ImageStopFailure {
            stage,
            journal_error,
            _owners: Box::new(self),
        }
    }
}

/// Validate the staged candidate and old image, then disable and stop the old
/// fixed service through one retained SCM service handle and the candidate's
/// existing journal writer. The candidate is consumed, making this entry
/// single-use; errors retain all owners privately and cannot be retried.
#[cfg(feature = "i2-image-stop")]
pub fn disable_and_stop_staged_old_owner<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    candidate: StagedServiceImage<'journal>,
) -> Result<StoppedStagedImageOwner<'journal>, ImageStopFailure<'journal>> {
    disable_and_stop_staged_old_owner_with_start_rights(manifest, scope, candidate, false)
}

/// Full-upgrade variant which obtains SERVICE_START together with the existing
/// stop/configuration rights before any transaction mutation. The ordinary
/// stop-only entry retains its narrower access mask.
#[cfg(feature = "i2-image-stop")]
pub fn disable_and_stop_staged_old_owner_for_service_start<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    candidate: StagedServiceImage<'journal>,
) -> Result<StoppedStagedImageOwner<'journal>, ImageStopFailure<'journal>> {
    disable_and_stop_staged_old_owner_with_start_rights(manifest, scope, candidate, true)
}

#[cfg(feature = "i2-image-stop")]
fn disable_and_stop_staged_old_owner_with_start_rights<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    candidate: StagedServiceImage<'journal>,
    start_capable: bool,
) -> Result<StoppedStagedImageOwner<'journal>, ImageStopFailure<'journal>> {
    let mut owners = StagedImageOwners {
        candidate,
        old_image: None,
        manager: None,
        service: None,
        peer: None,
        journal: None,
        start_capable,
    };
    if owners.candidate.cancellation_requested() {
        return Err(owners.failure(
            ImageStopFailureStage::OldImage(OldImageCommandRefusal::Cancelled),
            None,
        ));
    }
    owners.old_image = match bind_old_service_image(manifest, scope, &owners.candidate) {
        Ok(image) => Some(image),
        Err(error) => {
            let refusal = match error.kind {
                crate::StageImageFailureKind::Cancelled => OldImageCommandRefusal::Cancelled,
                crate::StageImageFailureKind::Busy => OldImageCommandRefusal::Busy,
                _ => OldImageCommandRefusal::OldImageMismatch,
            };
            return Err(owners.failure(ImageStopFailureStage::OldImage(refusal), None));
        }
    };
    owners.manager =
        match ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT) {
            Ok(manager) => Some(manager),
            Err(_) => {
                return Err(owners.failure(
                    ImageStopFailureStage::OldImage(OldImageCommandRefusal::ServiceUnavailable),
                    None,
                ));
            }
        };
    owners.service = match owners
        .manager
        .as_ref()
        .expect("manager assigned above")
        .open_service(SERVICE_NAME, staged_service_access(start_capable))
    {
        Ok(service) => Some(service),
        Err(_) => {
            return Err(owners.failure(
                ImageStopFailureStage::OldImage(OldImageCommandRefusal::ServiceUnavailable),
                None,
            ));
        }
    };

    let transaction = {
        let service = owners.service.as_ref().expect("service assigned above");
        let old_image = owners.old_image.as_ref().expect("old image bound above");
        let mut native = NativeService {
            service,
            bound_old_image: Some(old_image),
            pending_binary_path: None,
            _image_marker: PhantomData,
        };
        let candidate = &owners.candidate;
        execute_staged_image_stop(
            &mut native,
            || {
                candidate
                    .claim_transition_journal()
                    .map_err(map_storage_failure)
            },
            || nextfo_service::windows::pipe_client::connect_owner_stop_pipe().map_err(|_| ()),
            || candidate.cancellation_requested(),
            std::time::Instant::now,
        )
    };
    match transaction {
        Ok((journal, peer)) => {
            owners.journal = Some(journal);
            owners.peer = Some(peer);
        }
        Err(failure) => {
            owners.journal = failure.journal;
            owners.peer = failure.peer;
            let (stage, journal_error) = match failure.kind {
                StagedImageStopFailureKind::Barrier(error) => {
                    (ImageStopFailureStage::StartBarrier(error), None)
                }
                StagedImageStopFailureKind::Pipe(error) => {
                    (ImageStopFailureStage::Pipe(error), None)
                }
                StagedImageStopFailureKind::Owner(error) => (
                    ImageStopFailureStage::OwnerStop(error.cause),
                    error.journal_error,
                ),
            };
            return Err(owners.failure(stage, journal_error));
        }
    }

    let StagedImageOwners {
        candidate,
        old_image: Some(old_image),
        manager: Some(manager),
        service: Some(service),
        peer: Some(peer),
        journal: Some(journal),
        start_capable,
    } = owners
    else {
        unreachable!("all image-stop owners are present after success")
    };
    Ok(StoppedStagedImageOwner {
        _candidate: candidate,
        _old_image: old_image,
        _manager: manager,
        _service: service,
        _peer: peer,
        _journal: journal,
        start_capable,
    })
}

/// Consume a confirmed stop owner, establish a strict retained reader for the
/// candidate, and update only the fixed service's stored ImagePath through the
/// same SCM handle. This does not start the service or authorize release.
#[cfg(feature = "i2-image-stop")]
pub fn switch_staged_service_image<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    mut owner: StoppedStagedImageOwner<'journal>,
) -> Result<SwitchedStagedImageOwner<'journal>, ImageSwitchFailure<'journal>> {
    if let Err(error) = seal_staged_service_image_for_switch(
        manifest,
        clone_scope_for_switch(&scope),
        &mut owner._candidate,
    ) {
        return Err(ImageSwitchFailure {
            stage: ImageSwitchFailureStage::Candidate(error.kind),
            journal_error: None,
            _owner: Box::new(owner),
        });
    }
    let transaction = {
        let mut service = NativeImageSwitchService {
            service: &owner._service,
            old_image: &owner._old_image,
            candidate: &owner._candidate,
            pending_binary_path: None,
        };
        let candidate = &owner._candidate;
        execute_staged_image_switch(
            &mut owner._journal,
            &mut service,
            || {
                reverify_staged_service_image(manifest, clone_scope_for_switch(&scope), candidate)
                    .map_err(|error| match error.kind {
                        crate::StageImageFailureKind::Cancelled => {
                            ImageSwitchFailureKind::Cancelled
                        }
                        crate::StageImageFailureKind::Busy => {
                            ImageSwitchFailureKind::Journal(JournalFailureKind::Busy)
                        }
                        _ => ImageSwitchFailureKind::ReadbackMismatch,
                    })
            },
            || candidate.cancellation_requested(),
        )
    };
    if let Err(error) = transaction {
        return Err(ImageSwitchFailure {
            stage: ImageSwitchFailureStage::Transaction(error.kind),
            journal_error: error.journal_error,
            _owner: Box::new(owner),
        });
    }
    let StoppedStagedImageOwner {
        _candidate,
        _old_image,
        _manager,
        _service,
        _peer,
        _journal,
        start_capable,
    } = owner;
    Ok(SwitchedStagedImageOwner {
        _candidate,
        _old_image,
        _manager,
        _service,
        _peer,
        _journal,
        start_capable,
    })
}

/// Restore only the stored automatic-start configuration after a confirmed
/// image switch. The call consumes the switched owner, uses its same journal
/// and retained service handle, and does not start the service. A successful
/// return confirms only the configuration readback, not service health.
#[cfg(feature = "i2-image-stop")]
pub fn restore_staged_service_auto_start<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    mut owner: SwitchedStagedImageOwner<'journal>,
) -> Result<RestoredStartModeImageOwner<'journal>, StartModeRestoreFailure<'journal>> {
    let transaction = {
        let mut service = NativeStartModeRestoreService {
            service: &owner._service,
            candidate: &owner._candidate,
            pending_binary_path: None,
        };
        let candidate = &owner._candidate;
        execute_staged_start_mode_restore(
            &mut owner._journal,
            &mut service,
            || {
                reverify_staged_service_image(manifest, clone_scope_for_switch(&scope), candidate)
                    .map_err(|error| match error.kind {
                        crate::StageImageFailureKind::Cancelled => {
                            StartModeRestoreFailureKind::Cancelled
                        }
                        crate::StageImageFailureKind::Busy => {
                            StartModeRestoreFailureKind::Journal(JournalFailureKind::Busy)
                        }
                        _ => StartModeRestoreFailureKind::CandidateMismatch,
                    })
            },
            || candidate.cancellation_requested(),
        )
    };
    if let Err(error) = transaction {
        return Err(StartModeRestoreFailure {
            kind: error.kind,
            journal_error: error.journal_error,
            _owner: Box::new(owner),
        });
    }
    Ok(RestoredStartModeImageOwner { _switched: owner })
}

/// Issue at most one RequestServiceStart after confirmed start-mode
/// restoration. This requires the upgrade entry that opened SERVICE_START
/// before earlier effects; the stop-only owner is rejected without mutation.
/// Already active/transitional services are returned as observations without
/// recording this invocation as a confirmed start request.
#[cfg(feature = "i2-image-stop")]
pub fn request_staged_service_start<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    mut owner: RestoredStartModeImageOwner<'journal>,
) -> Result<ServiceStartObservedImageOwner<'journal>, ServiceStartRequestFailure<'journal>> {
    if !owner._switched.start_capable {
        return Err(ServiceStartRequestFailure {
            kind: ServiceStartRequestFailureKind::StartAccessUnavailable,
            journal_error: None,
            observed_state: None,
            _owner: Box::new(owner),
        });
    }
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_millis(crate::maintenance::SERVICE_START_REQUEST_WAIT_MS);
    let result = {
        let mut service = NativeServiceStartRequest {
            service: &owner._switched._service,
            candidate: &owner._switched._candidate,
            pending_binary_path: None,
        };
        let candidate = &owner._switched._candidate;
        execute_staged_service_start(
            &mut owner._switched._journal,
            &mut service,
            || {
                reverify_staged_service_image(manifest, clone_scope_for_switch(&scope), candidate)
                    .map_err(|error| match error.kind {
                        crate::StageImageFailureKind::Cancelled => {
                            ServiceStartRequestFailureKind::Cancelled
                        }
                        crate::StageImageFailureKind::Busy => {
                            ServiceStartRequestFailureKind::Journal(JournalFailureKind::Busy)
                        }
                        _ => ServiceStartRequestFailureKind::CandidateMismatch,
                    })
            },
            || candidate.cancellation_requested(),
            deadline,
            std::time::Instant::now,
        )
    };
    match result {
        Ok((disposition, state)) => Ok(ServiceStartObservedImageOwner {
            _restored: owner,
            disposition,
            state,
        }),
        Err(error) => Err(ServiceStartRequestFailure {
            kind: error.kind,
            journal_error: error.journal_error,
            observed_state: error.observed_state,
            _owner: Box::new(owner),
        }),
    }
}

/// Verify the newly started fixed service through its retained SCM handle and
/// a fresh read-only owner pipe Hello, then append `CheckServiceHealth` to the
/// same protected transaction. This is an operational instance/path binding
/// under the retained protected-namespace assumptions; it does not claim to
/// inspect mapped image-section bytes.
#[cfg(feature = "i2-image-stop")]
pub fn check_staged_service_health<'journal>(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    mut owner: ServiceStartObservedImageOwner<'journal>,
) -> Result<ServiceHealthConfirmedImageOwner<'journal>, ServiceHealthFailure<'journal>> {
    let deadline = std::time::Instant::now()
        + std::time::Duration::from_millis(crate::maintenance::SERVICE_HEALTH_WAIT_MS);
    let (result, peer) = {
        let mut service = NativeServiceHealth {
            service: &owner._restored._switched._service,
            candidate: &owner._restored._switched._candidate,
            old_peer: &mut owner._restored._switched._peer,
            peer: None,
            pending_binary_path: None,
        };
        let candidate = &owner._restored._switched._candidate;
        let result = execute_staged_service_health(
            &mut owner._restored._switched._journal,
            &mut service,
            owner.state,
            || {
                reverify_staged_service_image(manifest, clone_scope_for_switch(&scope), candidate)
                    .map_err(|error| match error.kind {
                        crate::StageImageFailureKind::Cancelled => {
                            ServiceHealthFailureKind::Cancelled
                        }
                        crate::StageImageFailureKind::Busy => {
                            ServiceHealthFailureKind::Journal(JournalFailureKind::Busy)
                        }
                        _ => ServiceHealthFailureKind::CandidateMismatch,
                    })
            },
            || candidate.cancellation_requested(),
            deadline,
            std::time::Instant::now,
        );
        (result, service.peer.take())
    };
    match result {
        Ok(()) => match peer {
            Some(peer) => Ok(ServiceHealthConfirmedImageOwner {
                _started: owner,
                _peer: peer,
            }),
            None => Err(ServiceHealthFailure {
                kind: ServiceHealthFailureKind::ResultUnknown,
                journal_error: None,
                _started: Box::new(owner),
                _peer: None,
            }),
        },
        Err(error) => Err(ServiceHealthFailure {
            kind: error.kind,
            journal_error: error.journal_error,
            _started: Box::new(owner),
            _peer: peer,
        }),
    }
}

/// Consume a health-confirmed transaction owner by recording the final
/// `CommitImage` intent and confirmation in its existing journal. This stage
/// performs only journal I/O. Success releases the
/// retained transaction resources; any refusal or uncertain journal result
/// returns the owner so it cannot be mistaken for a committed transaction.
#[cfg(feature = "i2-image-stop")]
pub fn commit_staged_service_image<'journal>(
    mut owner: ServiceHealthConfirmedImageOwner<'journal>,
) -> Result<(), CommitImageFailure<'journal>> {
    let transaction =
        execute_staged_image_commit(&mut owner._started._restored._switched._journal, || {
            owner
                ._started
                ._restored
                ._switched
                ._candidate
                .cancellation_requested()
        });
    match drop_owner_only_after_success(owner, transaction) {
        Ok(()) => Ok(()),
        Err((error, owner)) => Err(CommitImageFailure {
            kind: error.kind,
            journal_error: error.journal_error,
            _owner: Box::new(owner),
        }),
    }
}

#[cfg(feature = "i2-image-stop")]
const RECOVERY_WAIT_MS: u64 = 30_000;

/// Reconcile one interrupted upgrade from the fixed protected journal, its
/// manifest-bound old/new files, and the current fixed SCM service. This does
/// not run from the CLI and does not touch user data. Any failure returns the
/// live journal, file namespace, SCM handles, and any observed peer.
#[cfg(feature = "i2-image-stop")]
pub fn recover_interrupted_upgrade(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
) -> Result<RecoveryOutcome, RecoveryFailure> {
    let session = match open_existing_system_recovery_session(manifest, scope, cancellation) {
        Ok(session) => session,
        Err(error) => {
            return Err(recovery_failure(
                recovery_storage_failure(error),
                None,
                None,
                None,
                None,
            ));
        }
    };
    let manager = match ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
    {
        Ok(manager) => manager,
        Err(_) => {
            return Err(recovery_failure(
                RecoveryFailureKind::ServiceUnavailable,
                Some(session),
                None,
                None,
                None,
            ));
        }
    };
    let service = match manager.open_service(
        SERVICE_NAME,
        ServiceAccess::QUERY_CONFIG
            | ServiceAccess::CHANGE_CONFIG
            | ServiceAccess::QUERY_STATUS
            | ServiceAccess::START
            // I-3: health-failed rollback stops the new service under the
            // journaled RestoreOld intent before restoring the old image.
            | ServiceAccess::STOP,
    ) {
        Ok(service) => service,
        Err(_) => {
            return Err(recovery_failure(
                RecoveryFailureKind::ServiceUnavailable,
                Some(session),
                Some(manager),
                None,
                None,
            ));
        }
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(RECOVERY_WAIT_MS);
    let mut peer = None;
    match reconcile_interrupted_upgrade(&session, &service, &mut peer, deadline) {
        Ok(outcome) => Ok(outcome),
        Err(kind) => Err(recovery_failure(
            kind,
            Some(session),
            Some(manager),
            Some(service),
            peer,
        )),
    }
}

#[cfg(feature = "i2-image-stop")]
fn recovery_failure(
    kind: RecoveryFailureKind,
    session: Option<ProtectedRecoverySession>,
    manager: Option<ServiceManager>,
    service: Option<Service>,
    peer: Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
) -> RecoveryFailure {
    RecoveryFailure {
        kind,
        _session: session.map(Box::new),
        _manager: manager,
        _service: service,
        _peer: peer,
    }
}

#[cfg(feature = "i2-image-stop")]
fn recovery_storage_failure(error: ProtectedStorageError) -> RecoveryFailureKind {
    match error {
        ProtectedStorageError::Cancelled => RecoveryFailureKind::Cancelled,
        ProtectedStorageError::Journal(_) | ProtectedStorageError::PendingUnknown => {
            RecoveryFailureKind::Journal
        }
        ProtectedStorageError::ActorUnavailable
        | ProtectedStorageError::ActorRejected
        | ProtectedStorageError::UnsupportedAnchor
        | ProtectedStorageError::UnsupportedObservation
        | ProtectedStorageError::UnsafeNamespace
        | ProtectedStorageError::ExistingStateRequiresReview
        | ProtectedStorageError::CreationMayRemain(_)
        | ProtectedStorageError::Busy => RecoveryFailureKind::ImageMismatch,
    }
}

#[cfg(feature = "i2-image-stop")]
fn recovery_record(history: &JournalHistory) -> (Option<RecoveryAction>, Option<OperationResult>) {
    let mut action = None;
    let mut result = None;
    for entry in &history.entries {
        match *entry {
            JournalEntry::RecoveryIntent { action: next, .. } => {
                action = Some(next);
                result = None;
            }
            JournalEntry::RecoveryResult {
                action: recorded,
                result: recorded_result,
                ..
            } if action == Some(recorded) => result = Some(recorded_result),
            _ => {}
        }
    }
    (action, result)
}

#[cfg(feature = "i2-image-stop")]
fn reconcile_interrupted_upgrade(
    session: &ProtectedRecoverySession,
    service: &Service,
    peer: &mut Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
    deadline: std::time::Instant,
) -> Result<RecoveryOutcome, RecoveryFailureKind> {
    if session.cancellation_requested() {
        return Err(RecoveryFailureKind::Cancelled);
    }
    let history = session
        .history()
        .map_err(|_| RecoveryFailureKind::Journal)?;
    if history.validated_recovery_checkpoint().is_none() {
        return Err(RecoveryFailureKind::UnsupportedHistory);
    }
    let (recovery_action, recovery_result) = recovery_record(&history);
    // Failed/Unknown recovery results are not terminal (I-3): the planner
    // decides from live observation whether a retry or superseding action
    // is safe. Unknown still requires this fresh observation first.

    match (recovery_action, recovery_result) {
        (Some(RecoveryAction::ConfirmNewImage), Some(OperationResult::Confirmed)) => {
            verify_recovery_service_health(session, service, false, peer, deadline)?;
            return Ok(RecoveryOutcome::AlreadyRecoveredNewImage);
        }
        (Some(RecoveryAction::RestoreOldImagePreservingData), Some(OperationResult::Confirmed)) => {
            // This confirms the old command and automatic-start profile only.
            // Startup has its own durable recovery intent and is not replayed
            // from this state without a fresh service observation.
        }
        (Some(RecoveryAction::FinalizeRestoredOldImageStart), Some(OperationResult::Confirmed)) => {
            verify_recovery_service_health(session, service, true, peer, deadline)?;
            return Ok(RecoveryOutcome::AlreadyRecoveredOldImage);
        }
        (Some(RecoveryAction::RestorePreSwitchStartMode), Some(OperationResult::Confirmed)) => {
            verify_recovery_service_health(session, service, true, peer, deadline)?;
            return Ok(RecoveryOutcome::RecoveredPreSwitch);
        }
        _ => {}
    }

    let observation = inspect_recovery_service(session, service)?;
    let pending_recovery_action = recovery_action.filter(|_| recovery_result.is_none());
    match plan_recovery_with_pending(&history, observation, pending_recovery_action) {
        RecoveryPlan::VerifyNewCommitted => {
            verify_recovery_service_health(session, service, false, peer, deadline)?;
            Ok(RecoveryOutcome::AlreadyCommitted)
        }
        RecoveryPlan::VerifyNewThenConfirm => {
            verify_recovery_service_health(session, service, false, peer, deadline)?;
            begin_recovery_if_needed(
                session,
                RecoveryAction::ConfirmNewImage,
                recovery_action,
                recovery_result,
            )?;
            if session.cancellation_requested() || std::time::Instant::now() >= deadline {
                return Err(RecoveryFailureKind::EffectUnknown);
            }
            session
                .finish(RecoveryAction::ConfirmNewImage, OperationResult::Confirmed)
                .map_err(|_| RecoveryFailureKind::EffectUnknown)?;
            Ok(RecoveryOutcome::RecoveredNewImage)
        }
        RecoveryPlan::RestoreOld
        | RecoveryPlan::VerifyOldThenComplete
        | RecoveryPlan::StopNewThenRestoreOld => {
            if recovery_action == Some(RecoveryAction::RestoreOldImagePreservingData)
                && recovery_result == Some(OperationResult::Confirmed)
            {
                // The old command/start mode are already durably restored.
                // Record and verify only the separate start boundary. If the
                // service is active, this verifies it without another start;
                // a stopped service is handled by StartOldThenVerify.
                finalize_old_image_start(session, service, peer, deadline, false, false)?;
                return Ok(RecoveryOutcome::RecoveredOldImage);
            }
            if recovery_action == Some(RecoveryAction::FinalizeRestoredOldImageStart) {
                // Pending or failed/unknown finalize with the old service
                // active: (re-)record the finalize intent if needed, then
                // verify and complete it.
                begin_recovery_if_needed(
                    session,
                    RecoveryAction::FinalizeRestoredOldImageStart,
                    recovery_action,
                    recovery_result,
                )?;
                verify_recovery_service_health(session, service, true, peer, deadline)?;
                finish_recovery_result(session, RecoveryAction::FinalizeRestoredOldImageStart)?;
                return Ok(RecoveryOutcome::RecoveredOldImage);
            }
            if recovery_action == Some(RecoveryAction::ConfirmNewImage) && recovery_result.is_none()
            {
                // Supersede a confirmation that can no longer succeed with a
                // determinate failure record before restoring the old image.
                session
                    .finish(RecoveryAction::ConfirmNewImage, OperationResult::Failed)
                    .map_err(|_| RecoveryFailureKind::Journal)?;
            }
            begin_recovery_if_needed(
                session,
                RecoveryAction::RestoreOldImagePreservingData,
                recovery_action,
                recovery_result,
            )?;
            if observation.image == RecoveryImage::Old
                && matches!(
                    observation.service_state,
                    RecoveryServiceState::Running | RecoveryServiceState::StartPending
                )
            {
                verify_recovery_service_health(session, service, true, peer, deadline)?;
            } else {
                if observation.image == RecoveryImage::New
                    && matches!(
                        observation.service_state,
                        RecoveryServiceState::Running | RecoveryServiceState::StartPending
                    )
                {
                    // Only planned when the health check durably failed.
                    stop_new_service_and_wait(session, service, deadline)?;
                }
                restore_old_image_configuration(session, service, deadline)?;
            }
            finish_recovery_result(session, RecoveryAction::RestoreOldImagePreservingData)?;
            finalize_old_image_start(session, service, peer, deadline, false, true)?;
            Ok(RecoveryOutcome::RecoveredOldImage)
        }
        RecoveryPlan::StartOldThenVerify => {
            let intent_pending = recovery_action
                == Some(RecoveryAction::FinalizeRestoredOldImageStart)
                && recovery_result.is_none();
            finalize_old_image_start(session, service, peer, deadline, intent_pending, true)?;
            Ok(RecoveryOutcome::RecoveredOldImage)
        }
        RecoveryPlan::RestorePreSwitch => {
            begin_recovery_if_needed(
                session,
                RecoveryAction::RestorePreSwitchStartMode,
                recovery_action,
                recovery_result,
            )?;
            restore_pre_switch_service(session, service, peer, deadline)?;
            finish_recovery_result(session, RecoveryAction::RestorePreSwitchStartMode)?;
            Ok(RecoveryOutcome::RecoveredPreSwitch)
        }
        RecoveryPlan::Hold => Err(if recovery_result == Some(OperationResult::Unknown) {
            // Manual adjudication entry (I-3): live state does not match
            // any safe retry, so the unknown effect stays held for a
            // human instead of being guessed at.
            RecoveryFailureKind::EffectUnknown
        } else {
            RecoveryFailureKind::UnsupportedHistory
        }),
    }
}

/// Begin `action` unless its intent is already pending. A failed/unknown
/// previous result is retried with a fresh intent (I-3); the journal rules
/// reject anything else.
#[cfg(feature = "i2-image-stop")]
fn begin_recovery_if_needed(
    session: &ProtectedRecoverySession,
    action: RecoveryAction,
    recovery_action: Option<RecoveryAction>,
    recovery_result: Option<OperationResult>,
) -> Result<(), RecoveryFailureKind> {
    if recovery_action == Some(action) && recovery_result.is_none() {
        return Ok(());
    }
    session
        .begin(action)
        .map_err(|_| RecoveryFailureKind::Journal)
}

/// Stop the health-failed new service and wait for a determinate stopped
/// state. Runs only under a journaled RestoreOld intent (I-3).
#[cfg(feature = "i2-image-stop")]
fn stop_new_service_and_wait(
    session: &ProtectedRecoverySession,
    service: &Service,
    deadline: std::time::Instant,
) -> Result<(), RecoveryFailureKind> {
    if session.cancellation_requested() || std::time::Instant::now() >= deadline {
        return Err(RecoveryFailureKind::Cancelled);
    }
    stop_service_owner(service).map_err(|_| RecoveryFailureKind::EffectUnknown)?;
    loop {
        let status =
            query_owner_status(service).map_err(|_| RecoveryFailureKind::ServiceStateUnknown)?;
        match status.state {
            OwnerServiceState::Stopped => return Ok(()),
            OwnerServiceState::Running | OwnerServiceState::StartPending => {
                if session.cancellation_requested() {
                    return Err(RecoveryFailureKind::Cancelled);
                }
                let now = std::time::Instant::now();
                if now >= deadline {
                    return Err(RecoveryFailureKind::EffectUnknown);
                }
                std::thread::sleep(
                    deadline
                        .saturating_duration_since(now)
                        .min(std::time::Duration::from_millis(100)),
                );
            }
            OwnerServiceState::Other => {
                // Stop-pending and friends: keep waiting within the deadline.
                if session.cancellation_requested() {
                    return Err(RecoveryFailureKind::Cancelled);
                }
                let now = std::time::Instant::now();
                if now >= deadline {
                    return Err(RecoveryFailureKind::EffectUnknown);
                }
                std::thread::sleep(
                    deadline
                        .saturating_duration_since(now)
                        .min(std::time::Duration::from_millis(100)),
                );
            }
        }
    }
}

#[cfg(feature = "i2-image-stop")]
fn finish_recovery_result(
    session: &ProtectedRecoverySession,
    action: RecoveryAction,
) -> Result<(), RecoveryFailureKind> {
    if session.cancellation_requested() {
        return Err(RecoveryFailureKind::EffectUnknown);
    }
    session
        .finish(action, OperationResult::Confirmed)
        .map_err(|_| RecoveryFailureKind::EffectUnknown)
}

#[cfg(feature = "i2-image-stop")]
fn inspect_recovery_service(
    session: &ProtectedRecoverySession,
    service: &Service,
) -> Result<RecoveryObservation, RecoveryFailureKind> {
    session
        .images()
        .reverify()
        .map_err(|_| RecoveryFailureKind::ImageMismatch)?;
    let snapshot = read_service_config_snapshot(service)
        .map_err(|_| RecoveryFailureKind::ServiceUnavailable)?;
    let (old, new) = (
        session
            .images()
            .matches_old_service_command(&snapshot.binary_path),
        session
            .images()
            .matches_new_service_command(&snapshot.binary_path),
    );
    if old == new {
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    if !matches!(
        snapshot.profile.start_type,
        SERVICE_DISABLED | SERVICE_AUTO_START
    ) || matches_fixed_profile_with_start(snapshot.profile, snapshot.profile.start_type).is_err()
    {
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    let state =
        query_owner_status(service).map_err(|_| RecoveryFailureKind::ServiceStateUnknown)?;
    let image = if old {
        RecoveryImage::Old
    } else if new {
        RecoveryImage::New
    } else {
        RecoveryImage::Other
    };
    let start_mode = match snapshot.profile.start_type {
        SERVICE_AUTO_START => RecoveryStartMode::Auto,
        SERVICE_DISABLED => RecoveryStartMode::Disabled,
        _ => RecoveryStartMode::Other,
    };
    let service_state = match state.state {
        OwnerServiceState::Stopped => RecoveryServiceState::Stopped,
        OwnerServiceState::Running => RecoveryServiceState::Running,
        OwnerServiceState::StartPending => RecoveryServiceState::StartPending,
        OwnerServiceState::Other => RecoveryServiceState::Other,
    };
    Ok(RecoveryObservation {
        image,
        start_mode,
        service_state,
    })
}

#[cfg(feature = "i2-image-stop")]
fn restore_old_image_configuration(
    session: &ProtectedRecoverySession,
    service: &Service,
    deadline: std::time::Instant,
) -> Result<(), RecoveryFailureKind> {
    if session.cancellation_requested() || std::time::Instant::now() >= deadline {
        return Err(RecoveryFailureKind::Cancelled);
    }
    let observation = inspect_recovery_service(session, service)?;
    if observation.service_state == RecoveryServiceState::Other
        || (observation.image == RecoveryImage::New
            && observation.service_state != RecoveryServiceState::Stopped)
    {
        return Err(RecoveryFailureKind::ServiceStateUnknown);
    }
    if observation.image == RecoveryImage::New {
        let mut command = session
            .images()
            .old_registered_service_command()
            .ok_or(RecoveryFailureKind::ImageMismatch)?;
        // SAFETY: service was opened with CHANGE_CONFIG; this call changes only
        // the bound binary command on the same retained handle.
        let changed = unsafe {
            ChangeServiceConfigW(
                service.raw_handle(),
                SERVICE_NO_CHANGE,
                SERVICE_NO_CHANGE,
                SERVICE_NO_CHANGE,
                command.as_mut_ptr(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
                null(),
            )
        };
        if changed == 0 {
            return Err(RecoveryFailureKind::EffectUnknown);
        }
    }
    if session.cancellation_requested() || std::time::Instant::now() >= deadline {
        return Err(RecoveryFailureKind::EffectUnknown);
    }
    let snapshot =
        read_service_config_snapshot(service).map_err(|_| RecoveryFailureKind::EffectUnknown)?;
    if !session
        .images()
        .matches_old_service_command(&snapshot.binary_path)
    {
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    if observation.start_mode == RecoveryStartMode::Disabled {
        // SAFETY: only the fixed start mode changes on the same retained SCM
        // service handle; no unrelated configuration field is supplied.
        let changed = unsafe {
            ChangeServiceConfigW(
                service.raw_handle(),
                SERVICE_NO_CHANGE,
                SERVICE_AUTO_START,
                SERVICE_NO_CHANGE,
                null(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
                null(),
            )
        };
        if changed == 0 {
            return Err(RecoveryFailureKind::EffectUnknown);
        }
    }
    if session.cancellation_requested() || std::time::Instant::now() >= deadline {
        return Err(RecoveryFailureKind::EffectUnknown);
    }
    let snapshot =
        read_service_config_snapshot(service).map_err(|_| RecoveryFailureKind::EffectUnknown)?;
    if !session
        .images()
        .matches_old_service_command(&snapshot.binary_path)
        || matches_fixed_profile_with_start(snapshot.profile, SERVICE_AUTO_START).is_err()
    {
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    Ok(())
}

/// Pre-switch recovery execution (I-2): the registered command must still
/// be the old image; restore automatic start, start the service if it is
/// stopped, and verify old-image health. The image is never switched here.
#[cfg(feature = "i2-image-stop")]
fn restore_pre_switch_service(
    session: &ProtectedRecoverySession,
    service: &Service,
    peer: &mut Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
    deadline: std::time::Instant,
) -> Result<(), RecoveryFailureKind> {
    restore_old_image_configuration(session, service, deadline)?;
    let observation = inspect_recovery_service(session, service)?;
    if observation.image != RecoveryImage::Old || observation.start_mode != RecoveryStartMode::Auto
    {
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    if observation.service_state == RecoveryServiceState::Stopped {
        if session.cancellation_requested() || std::time::Instant::now() >= deadline {
            return Err(RecoveryFailureKind::Cancelled);
        }
        session
            .images()
            .reverify()
            .map_err(|_| RecoveryFailureKind::ImageMismatch)?;
        // SAFETY: this retained fixed service handle was opened with
        // SERVICE_START; the start-mode barrier has already been undone
        // and read back above.
        let _start_accepted = unsafe { StartServiceW(service.raw_handle(), 0, null()) } != 0;
        if session.cancellation_requested() || std::time::Instant::now() >= deadline {
            return Err(RecoveryFailureKind::EffectUnknown);
        }
        let status =
            query_owner_status(service).map_err(|_| RecoveryFailureKind::ServiceStateUnknown)?;
        if !matches!(
            status.state,
            OwnerServiceState::Running | OwnerServiceState::StartPending
        ) {
            return Err(RecoveryFailureKind::EffectUnknown);
        }
    } else if !matches!(
        observation.service_state,
        RecoveryServiceState::Running | RecoveryServiceState::StartPending
    ) {
        return Err(RecoveryFailureKind::ServiceStateUnknown);
    }
    verify_recovery_service_health(session, service, true, peer, deadline)
}

#[cfg(feature = "i2-image-stop")]
fn finalize_old_image_start(
    session: &ProtectedRecoverySession,
    service: &Service,
    peer: &mut Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
    deadline: std::time::Instant,
    intent_pending: bool,
    may_issue_start: bool,
) -> Result<(), RecoveryFailureKind> {
    if !intent_pending {
        session
            .begin(RecoveryAction::FinalizeRestoredOldImageStart)
            .map_err(|_| RecoveryFailureKind::Journal)?;
    }
    let observation = inspect_recovery_service(session, service)?;
    if observation.image != RecoveryImage::Old || observation.start_mode != RecoveryStartMode::Auto
    {
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    if observation.service_state == RecoveryServiceState::Stopped {
        if !may_issue_start {
            return Err(RecoveryFailureKind::ServiceStateUnknown);
        }
        // A stopped observation proves any earlier start under this intent
        // did not take effect, so re-issuing StartService is the defined
        // finalize retry (I-3), not a blind replay.
        if session.cancellation_requested() || std::time::Instant::now() >= deadline {
            return Err(RecoveryFailureKind::Cancelled);
        }
        session
            .images()
            .reverify()
            .map_err(|_| RecoveryFailureKind::ImageMismatch)?;
        // SAFETY: this retained fixed service handle was opened with SERVICE_START.
        let _start_accepted = unsafe { StartServiceW(service.raw_handle(), 0, null()) } != 0;
        // If this call is late, leave the intent pending; a later stopped
        // observation may re-issue the start under the same intent.
        if session.cancellation_requested() || std::time::Instant::now() >= deadline {
            return Err(RecoveryFailureKind::EffectUnknown);
        }
        let status =
            query_owner_status(service).map_err(|_| RecoveryFailureKind::ServiceStateUnknown)?;
        if !matches!(
            status.state,
            OwnerServiceState::Running | OwnerServiceState::StartPending
        ) {
            let _ = session.finish(
                RecoveryAction::FinalizeRestoredOldImageStart,
                OperationResult::Unknown,
            );
            return Err(RecoveryFailureKind::EffectUnknown);
        }
    } else if !matches!(
        observation.service_state,
        RecoveryServiceState::Running | RecoveryServiceState::StartPending
    ) {
        return Err(RecoveryFailureKind::ServiceStateUnknown);
    }
    verify_recovery_service_health(session, service, true, peer, deadline)?;
    finish_recovery_result(session, RecoveryAction::FinalizeRestoredOldImageStart)
}

#[cfg(feature = "i2-image-stop")]
fn verify_recovery_service_health(
    session: &ProtectedRecoverySession,
    service: &Service,
    old_image: bool,
    peer: &mut Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
    deadline: std::time::Instant,
) -> Result<(), RecoveryFailureKind> {
    use nextfo_service::windows::pipe_client::connect_owner_stop_pipe_until;
    use std::time::Duration;

    let image_matches = |command: &[u16]| {
        if old_image {
            session.images().matches_old_service_command(command)
        } else {
            session.images().matches_new_service_command(command)
        }
    };
    let process_matches = |name: &[u16]| {
        if old_image {
            session.images().matches_old_process_native_image_name(name)
        } else {
            session.images().matches_new_process_native_image_name(name)
        }
    };
    let mut snapshot = read_service_config_snapshot(service)
        .map_err(|_| RecoveryFailureKind::ServiceUnavailable)?;
    if matches_fixed_profile_with_start(snapshot.profile, SERVICE_AUTO_START).is_err()
        || !image_matches(&snapshot.binary_path)
    {
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    session
        .images()
        .reverify()
        .map_err(|_| RecoveryFailureKind::ImageMismatch)?;
    let mut status =
        query_owner_status(service).map_err(|_| RecoveryFailureKind::ServiceStateUnknown)?;
    while status.state == OwnerServiceState::StartPending {
        if session.cancellation_requested() {
            return Err(RecoveryFailureKind::Cancelled);
        }
        let now = std::time::Instant::now();
        if now >= deadline {
            return Err(RecoveryFailureKind::DeadlineExpired);
        }
        std::thread::sleep(
            deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(100)),
        );
        status =
            query_owner_status(service).map_err(|_| RecoveryFailureKind::ServiceStateUnknown)?;
    }
    if status.state != OwnerServiceState::Running || !status.own_process || status.process_id == 0 {
        return Err(RecoveryFailureKind::ServiceNotHealthy);
    }
    if session.cancellation_requested() || std::time::Instant::now() >= deadline {
        return Err(RecoveryFailureKind::DeadlineExpired);
    }
    let mut health_peer = connect_owner_stop_pipe_until(deadline)
        .map_err(|_| RecoveryFailureKind::ServiceNotHealthy)?;
    if !health_peer.matches_service_process_native_image_name(status.process_id, process_matches) {
        *peer = Some(health_peer);
        return Err(RecoveryFailureKind::ServiceNotHealthy);
    }
    let after =
        query_owner_status(service).map_err(|_| RecoveryFailureKind::ServiceStateUnknown)?;
    if after.state != OwnerServiceState::Running
        || !after.own_process
        || after.process_id != status.process_id
    {
        *peer = Some(health_peer);
        return Err(RecoveryFailureKind::ServiceStateUnknown);
    }
    snapshot = read_service_config_snapshot(service)
        .map_err(|_| RecoveryFailureKind::ServiceUnavailable)?;
    if matches_fixed_profile_with_start(snapshot.profile, SERVICE_AUTO_START).is_err()
        || !image_matches(&snapshot.binary_path)
    {
        *peer = Some(health_peer);
        return Err(RecoveryFailureKind::ConfigurationMismatch);
    }
    session
        .images()
        .reverify()
        .map_err(|_| RecoveryFailureKind::ImageMismatch)?;
    *peer = Some(health_peer);
    Ok(())
}

#[cfg(feature = "i2-image-stop")]
struct NativeServiceHealth<'a, 'journal> {
    service: &'a Service,
    candidate: &'a StagedServiceImage<'journal>,
    old_peer: &'a mut nextfo_service::windows::pipe_client::OwnerStopPipe,
    peer: Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
    pending_binary_path: Option<Vec<u16>>,
}

#[cfg(feature = "i2-image-stop")]
impl ServiceConfigPort for NativeServiceHealth<'_, '_> {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
        self.pending_binary_path = None;
        let snapshot = read_service_config_snapshot(self.service).map_err(map_service_read)?;
        self.pending_binary_path = Some(snapshot.binary_path);
        Ok(snapshot.profile)
    }

    fn disable_start_mode(&mut self) -> Result<(), ()> {
        Err(())
    }
}

#[cfg(feature = "i2-image-stop")]
impl ServiceHealthPort for NativeServiceHealth<'_, '_> {
    fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure> {
        let command = self
            .pending_binary_path
            .take()
            .ok_or(ServiceReadFailure::Malformed)?;
        Ok(self.candidate.matches_registered_service_command(&command))
    }

    fn query_health_status(&mut self) -> Result<OwnerServiceSnapshot, ()> {
        query_owner_status(self.service)
    }

    fn old_owner_is_signaled(&mut self) -> Result<bool, ()> {
        Ok(self.old_peer.wait_for_exit(0)
            == nextfo_service::windows::pipe_client::OwnerProcessWait::Signaled)
    }

    fn open_new_health_peer(&mut self, deadline: std::time::Instant) -> Result<(), ()> {
        self.peer = Some(
            nextfo_service::windows::pipe_client::connect_owner_stop_pipe_until(deadline)
                .map_err(|_| ())?,
        );
        Ok(())
    }

    fn new_peer_is_distinct_from_old(&mut self) -> Result<bool, ()> {
        let peer = self.peer.as_ref().ok_or(())?;
        Ok(peer.is_distinct_process_instance_from(self.old_peer))
    }

    fn new_peer_matches_service(&mut self, service_pid: u32) -> Result<bool, ()> {
        Ok(self
            .peer
            .as_mut()
            .ok_or(())?
            .matches_service_process(service_pid))
    }

    fn new_peer_matches_candidate(&mut self, service_pid: u32) -> Result<bool, ()> {
        let candidate = self.candidate;
        Ok(self
            .peer
            .as_mut()
            .ok_or(())?
            .matches_service_process_native_image_name(service_pid, |observed| {
                candidate.matches_process_native_image_name(observed)
            }))
    }

    fn wait_for_health_poll(&mut self, duration: std::time::Duration) {
        std::thread::sleep(duration);
    }
}

#[cfg(feature = "i2-image-stop")]
fn clone_scope_for_switch<'a>(scope: &JournalScope<'a>) -> JournalScope<'a> {
    JournalScope {
        old_package: scope.old_package,
        new_package: scope.new_package,
        old_installed: scope.old_installed,
        new_installed: scope.new_installed,
        attempt: scope.attempt,
    }
}

#[cfg(feature = "i2-image-stop")]
struct NativeImageSwitchService<'a, 'journal> {
    service: &'a Service,
    old_image: &'a BoundOldServiceImage<'journal>,
    candidate: &'a StagedServiceImage<'journal>,
    pending_binary_path: Option<Vec<u16>>,
}

#[cfg(feature = "i2-image-stop")]
impl ServiceConfigPort for NativeImageSwitchService<'_, '_> {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
        self.pending_binary_path = None;
        let snapshot = read_service_config_snapshot(self.service).map_err(map_service_read)?;
        self.pending_binary_path = Some(snapshot.binary_path);
        Ok(snapshot.profile)
    }

    fn disable_start_mode(&mut self) -> Result<(), ()> {
        Err(())
    }

    fn verify_bound_old_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
        let command = self
            .pending_binary_path
            .take()
            .ok_or(ServiceReadFailure::Malformed)?;
        Ok(self.old_image.matches_registered_service_command(&command))
    }
}

#[cfg(feature = "i2-image-stop")]
impl ImageSwitchServicePort for NativeImageSwitchService<'_, '_> {
    fn change_binary_path(&mut self) -> Result<(), ()> {
        let mut command = self.candidate.registered_service_command().ok_or(())?;
        if command.last() != Some(&0) {
            return Err(());
        }
        // SAFETY: this is the same retained handle opened with CHANGE_CONFIG;
        // only lpBinaryPathName is non-null and all unrelated fields are NO_CHANGE.
        let ok = unsafe {
            ChangeServiceConfigW(
                self.service.raw_handle(),
                SERVICE_NO_CHANGE,
                SERVICE_NO_CHANGE,
                SERVICE_NO_CHANGE,
                command.as_mut_ptr(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
                null(),
            )
        };
        (ok != 0).then_some(()).ok_or(())
    }

    fn verify_bound_new_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
        let command = self
            .pending_binary_path
            .take()
            .ok_or(ServiceReadFailure::Malformed)?;
        Ok(self.candidate.matches_registered_service_command(&command))
    }
}

#[cfg(feature = "i2-image-stop")]
struct NativeStartModeRestoreService<'a, 'journal> {
    service: &'a Service,
    candidate: &'a StagedServiceImage<'journal>,
    pending_binary_path: Option<Vec<u16>>,
}

#[cfg(feature = "i2-image-stop")]
impl ServiceConfigPort for NativeStartModeRestoreService<'_, '_> {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
        self.pending_binary_path = None;
        let snapshot = read_service_config_snapshot(self.service).map_err(map_service_read)?;
        self.pending_binary_path = Some(snapshot.binary_path);
        Ok(snapshot.profile)
    }

    fn disable_start_mode(&mut self) -> Result<(), ()> {
        Err(())
    }
}

#[cfg(feature = "i2-image-stop")]
impl StartModeRestoreServicePort for NativeStartModeRestoreService<'_, '_> {
    fn restore_auto_start(&mut self) -> Result<(), ()> {
        // SAFETY: this is the same retained handle opened with CHANGE_CONFIG;
        // only dwStartType changes. Every other setting remains unchanged.
        let ok = unsafe {
            ChangeServiceConfigW(
                self.service.raw_handle(),
                SERVICE_NO_CHANGE,
                SERVICE_AUTO_START,
                SERVICE_NO_CHANGE,
                null(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
                null(),
            )
        };
        (ok != 0).then_some(()).ok_or(())
    }

    fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure> {
        let command = self
            .pending_binary_path
            .take()
            .ok_or(ServiceReadFailure::Malformed)?;
        Ok(self.candidate.matches_registered_service_command(&command))
    }
}

#[cfg(feature = "i2-image-stop")]
struct NativeServiceStartRequest<'a, 'journal> {
    service: &'a Service,
    candidate: &'a StagedServiceImage<'journal>,
    pending_binary_path: Option<Vec<u16>>,
}

#[cfg(feature = "i2-image-stop")]
impl ServiceConfigPort for NativeServiceStartRequest<'_, '_> {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
        self.pending_binary_path = None;
        let snapshot = read_service_config_snapshot(self.service).map_err(map_service_read)?;
        self.pending_binary_path = Some(snapshot.binary_path);
        Ok(snapshot.profile)
    }

    fn disable_start_mode(&mut self) -> Result<(), ()> {
        Err(())
    }
}

#[cfg(feature = "i2-image-stop")]
impl ServiceStartRequestPort for NativeServiceStartRequest<'_, '_> {
    fn query_start_state(&mut self) -> Result<ServiceStartState, ()> {
        use windows_sys::Win32::System::Services::{
            QueryServiceStatusEx, SC_STATUS_PROCESS_INFO, SERVICE_RUNNING, SERVICE_START_PENDING,
            SERVICE_STATUS_PROCESS, SERVICE_STOPPED,
        };
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        // SAFETY: the retained service handle was opened with QUERY_STATUS;
        // output points to a complete writable SDK structure for this call.
        let ok = unsafe {
            QueryServiceStatusEx(
                self.service.raw_handle(),
                SC_STATUS_PROCESS_INFO,
                (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        };
        if ok == 0 {
            return Err(());
        }
        Ok(match status.dwCurrentState {
            SERVICE_STOPPED => ServiceStartState::Stopped,
            SERVICE_START_PENDING => ServiceStartState::StartPending,
            SERVICE_RUNNING => ServiceStartState::Running,
            _ => ServiceStartState::Other,
        })
    }

    fn request_service_start(&mut self) -> StartServiceCall {
        match self.service.start::<&str>(&[]) {
            Ok(()) => StartServiceCall::Accepted,
            Err(windows_service::Error::Winapi(error))
                if error.raw_os_error()
                    == Some(
                        windows_sys::Win32::Foundation::ERROR_SERVICE_ALREADY_RUNNING as i32,
                    ) =>
            {
                StartServiceCall::AlreadyRunning
            }
            Err(_) => StartServiceCall::Failed,
        }
    }

    fn verify_bound_candidate_command(&mut self) -> Result<bool, ServiceReadFailure> {
        let command = self
            .pending_binary_path
            .take()
            .ok_or(ServiceReadFailure::Malformed)?;
        Ok(self.candidate.matches_registered_service_command(&command))
    }
}

/// Stop-capable barrier minted only by the acquisition path that requested
/// SCM STOP rights. The ordinary I2B `StartBarrier` has no stop method.
#[cfg(feature = "i2-owner-stop")]
pub struct OwnerStopBarrier {
    barrier: StartBarrier,
}

/// A failed stop attempt retains its barrier and any acquired peer process.
/// It has no retry or start-mode restoration API.
#[cfg(feature = "i2-owner-stop")]
pub struct OwnerStopFailure {
    kind: OwnerStopFailureKind,
    journal_error: Option<JournalFailureKind>,
    _barrier: StartBarrier,
    _peer: Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
}

#[cfg(feature = "i2-owner-stop")]
impl OwnerStopFailure {
    pub fn kind(&self) -> OwnerStopFailureKind {
        self.kind
    }

    pub fn journal_error(&self) -> Option<JournalFailureKind> {
        self.journal_error
    }
}

/// Persist the barrier intent and disable only the fixed service start mode.
///
/// The caller must be a trusted, non-impersonating LocalSystem installer host
/// executing the documented maintenance phase. This function is not exposed
/// as a CLI command, proves no MSI origin, and does not establish owner exit,
/// image selection, candidate health, or permission to switch files.
pub fn acquire_start_barrier(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
) -> Result<StartBarrier, StartBarrierFailure> {
    acquire_start_barrier_with_access(
        manifest,
        scope,
        cancellation,
        ServiceAccess::QUERY_CONFIG | ServiceAccess::CHANGE_CONFIG,
    )
}

/// I2C's stop-capable barrier is separate from I2B's access mask. It opens
/// the same fixed service once with the additional status/stop rights needed
/// by the consuming owner-stop action.
#[cfg(feature = "i2-owner-stop")]
pub fn acquire_owner_stop_barrier(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
) -> Result<OwnerStopBarrier, StartBarrierFailure> {
    acquire_start_barrier_with_access(
        manifest,
        scope,
        cancellation,
        ServiceAccess::QUERY_CONFIG
            | ServiceAccess::CHANGE_CONFIG
            | ServiceAccess::QUERY_STATUS
            | ServiceAccess::STOP,
    )
    .map(|barrier| OwnerStopBarrier { barrier })
}

fn acquire_start_barrier_with_access(
    manifest: &Manifest,
    scope: JournalScope<'_>,
    cancellation: CancellationToken,
    access: ServiceAccess,
) -> Result<StartBarrier, StartBarrierFailure> {
    if cancellation.is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }

    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|_| StartBarrierFailure::ServiceUnavailable)?;
    let service = manager
        .open_service(SERVICE_NAME, access)
        .map_err(|_| StartBarrierFailure::ServiceUnavailable)?;
    let mut native_service = NativeService {
        service: &service,
        #[cfg(feature = "i2-image-stage")]
        bound_old_image: None,
        #[cfg(feature = "i2-image-stage")]
        pending_binary_path: None,
        _image_marker: PhantomData,
    };

    let writer_cancellation = cancellation.clone();
    let journal_factory = move || {
        create_fresh_system_journal(manifest, scope, writer_cancellation)
            .map_err(map_storage_failure)
    };
    let journal = execute_start_barrier(&mut native_service, journal_factory, || {
        cancellation.is_cancelled()
    })?;

    Ok(StartBarrier {
        _manager: manager,
        _service: service,
        _journal: journal,
        #[cfg(feature = "i2-owner-stop")]
        cancellation,
    })
}

#[cfg(feature = "i2-owner-stop")]
impl OwnerStopBarrier {
    pub fn stop_old_owner(self) -> Result<StoppedOwnerBarrier, OwnerStopFailure> {
        self.barrier.stop_old_owner_inner()
    }
}

#[cfg(feature = "i2-owner-stop")]
impl StartBarrier {
    /// Connects to the fixed service pipe, performs only its read-only Hello,
    /// journals one StopOldOwner intent, then issues one SCM STOP and waits on
    /// the same verified process. Every failure returns the retained owners;
    /// there is no retry, restart, or image-switch method.
    fn stop_old_owner_inner(mut self) -> Result<StoppedOwnerBarrier, OwnerStopFailure> {
        let deadline = std::time::Instant::now()
            + std::time::Duration::from_millis(u64::from(OWNER_STOP_WAIT_MS));
        let mut peer = match open_owner_pipe_if_active(self.cancellation.is_cancelled(), || {
            nextfo_service::windows::pipe_client::connect_owner_stop_pipe().map_err(|_| ())
        }) {
            Ok(peer) => peer,
            Err(kind) => {
                return Err(OwnerStopFailure {
                    kind,
                    journal_error: None,
                    _barrier: self,
                    _peer: None,
                });
            }
        };
        let mut service = StopService {
            service: &self._service,
        };
        let result = execute_owner_stop(
            &mut self._journal,
            &mut service,
            &mut peer,
            || self.cancellation.is_cancelled(),
            deadline,
            std::time::Instant::now,
        );
        match result {
            Ok(()) => Ok(StoppedOwnerBarrier {
                _barrier: self,
                _peer: peer,
            }),
            Err(OwnerStopOutcomeFailure {
                cause,
                journal_error,
            }) => Err(OwnerStopFailure {
                kind: cause,
                journal_error,
                _barrier: self,
                _peer: Some(peer),
            }),
        }
    }
}

struct NativeService<'service, 'image, 'journal> {
    service: &'service Service,
    #[cfg(feature = "i2-image-stage")]
    bound_old_image: Option<&'image BoundOldServiceImage<'journal>>,
    #[cfg(feature = "i2-image-stage")]
    pending_binary_path: Option<Vec<u16>>,
    _image_marker: PhantomData<(&'image (), &'journal ())>,
}

impl ServiceConfigPort for NativeService<'_, '_, '_> {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
        #[cfg(feature = "i2-image-stage")]
        {
            self.pending_binary_path = None;
        }
        #[cfg(feature = "i2-image-stage")]
        if self.bound_old_image.is_some() {
            let snapshot = read_service_config_snapshot(self.service).map_err(map_service_read)?;
            self.pending_binary_path = Some(snapshot.binary_path);
            return Ok(snapshot.profile);
        }
        read_profile_fields(self.service).map_err(map_service_read)
    }

    fn disable_start_mode(&mut self) -> Result<(), ()> {
        // SAFETY: `service` is the retained, valid SCM handle opened above with
        // CHANGE_CONFIG access. Null pointer fields and SERVICE_NO_CHANGE
        // preserve every field except `dwStartType`.
        let succeeded = unsafe {
            ChangeServiceConfigW(
                self.service.raw_handle(),
                SERVICE_NO_CHANGE,
                SERVICE_DISABLED,
                SERVICE_NO_CHANGE,
                null(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
                null(),
            )
        };
        (succeeded != 0).then_some(()).ok_or(())
    }

    #[cfg(feature = "i2-image-stage")]
    fn verify_bound_old_image_command(&mut self) -> Result<bool, ServiceReadFailure> {
        let Some(old_image) = self.bound_old_image else {
            return Ok(true);
        };
        let command = self
            .pending_binary_path
            .take()
            .ok_or(ServiceReadFailure::Malformed)?;
        Ok(old_image.matches_registered_service_command(&command))
    }
}

fn map_service_read(error: PreflightRefusal) -> ServiceReadFailure {
    match error {
        PreflightRefusal::MalformedConfiguration => ServiceReadFailure::Malformed,
        PreflightRefusal::UnsupportedPlatform
        | PreflightRefusal::Unavailable
        | PreflightRefusal::ConfigurationMismatch => ServiceReadFailure::Unavailable,
    }
}

#[cfg(feature = "i2-owner-stop")]
fn query_owner_status(service: &Service) -> Result<OwnerServiceSnapshot, ()> {
    use windows_sys::Win32::System::Services::{
        QueryServiceStatusEx, SC_STATUS_PROCESS_INFO, SERVICE_RUNNING, SERVICE_START_PENDING,
        SERVICE_STATUS_PROCESS, SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS,
    };
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0u32;
    // SAFETY: the retained service handle has QUERY_STATUS, and the complete
    // fixed SDK structure is writable for this synchronous call.
    let ok = unsafe {
        QueryServiceStatusEx(
            service.raw_handle(),
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        )
    };
    if ok == 0 {
        return Err(());
    }
    let state = match status.dwCurrentState {
        SERVICE_RUNNING => OwnerServiceState::Running,
        SERVICE_START_PENDING => OwnerServiceState::StartPending,
        SERVICE_STOPPED => OwnerServiceState::Stopped,
        _ => OwnerServiceState::Other,
    };
    Ok(OwnerServiceSnapshot {
        own_process: status.dwServiceType == SERVICE_WIN32_OWN_PROCESS,
        state,
        process_id: status.dwProcessId,
        normal_exit: status.dwWin32ExitCode == windows_sys::Win32::Foundation::NO_ERROR,
    })
}

#[cfg(feature = "i2-owner-stop")]
fn stop_service_owner(service: &Service) -> Result<(), ()> {
    use windows_sys::Win32::System::Services::{
        ControlService, SERVICE_CONTROL_STOP, SERVICE_STATUS,
    };
    let mut status = SERVICE_STATUS::default();
    // SAFETY: the retained service handle has SERVICE_STOP and output is a
    // valid SDK status structure. This sends STOP once and is synchronous.
    let ok = unsafe { ControlService(service.raw_handle(), SERVICE_CONTROL_STOP, &mut status) };
    (ok != 0).then_some(()).ok_or(())
}

#[cfg(feature = "i2-owner-stop")]
impl OwnerStopServicePort for NativeService<'_, '_, '_> {
    fn query_owner_status(&mut self) -> Result<OwnerServiceSnapshot, ()> {
        query_owner_status(self.service)
    }

    fn stop_owner(&mut self) -> Result<(), ()> {
        stop_service_owner(self.service)
    }
}

#[cfg(feature = "i2-owner-stop")]
struct StopService<'a> {
    service: &'a Service,
}

#[cfg(feature = "i2-owner-stop")]
impl ServiceConfigPort for StopService<'_> {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
        read_profile_fields(self.service).map_err(|error| match error {
            PreflightRefusal::MalformedConfiguration => ServiceReadFailure::Malformed,
            PreflightRefusal::UnsupportedPlatform
            | PreflightRefusal::Unavailable
            | PreflightRefusal::ConfigurationMismatch => ServiceReadFailure::Unavailable,
        })
    }

    fn disable_start_mode(&mut self) -> Result<(), ()> {
        Err(())
    }
}

#[cfg(feature = "i2-owner-stop")]
impl OwnerStopServicePort for StopService<'_> {
    fn query_owner_status(&mut self) -> Result<OwnerServiceSnapshot, ()> {
        query_owner_status(self.service)
    }

    fn stop_owner(&mut self) -> Result<(), ()> {
        stop_service_owner(self.service)
    }
}

#[cfg(feature = "i2-owner-stop")]
impl OwnerStopPeerPort for nextfo_service::windows::pipe_client::OwnerStopPipe {
    fn matches_service_process(&mut self, process_id: u32) -> Result<bool, ()> {
        Ok(
            nextfo_service::windows::pipe_client::OwnerStopPipe::matches_service_process(
                self, process_id,
            ),
        )
    }

    fn wait_for_exit(&mut self, timeout_ms: u32) -> PeerWait {
        match nextfo_service::windows::pipe_client::OwnerStopPipe::wait_for_exit(self, timeout_ms) {
            nextfo_service::windows::pipe_client::OwnerProcessWait::Signaled => PeerWait::Signaled,
            nextfo_service::windows::pipe_client::OwnerProcessWait::Timeout => PeerWait::Timeout,
            nextfo_service::windows::pipe_client::OwnerProcessWait::Unknown => PeerWait::Unknown,
        }
    }
}

impl JournalPort for ProtectedJournal {
    type Receipt = nextfo_payload_manifest_contract::journal::IntentReceipt;

    fn record_intent(&mut self, operation: Operation) -> Result<Self::Receipt, JournalFailureKind> {
        ProtectedJournal::record_intent(self, operation).map_err(map_storage_failure)
    }

    fn record_result(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
    ) -> Result<(), JournalFailureKind> {
        ProtectedJournal::record_result(self, receipt, result).map_err(map_storage_failure)
    }

    #[cfg(feature = "i2-owner-stop")]
    fn record_result_with_check(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
        should_abort: &mut dyn FnMut() -> bool,
    ) -> Result<(), JournalFailureKind> {
        ProtectedJournal::record_result_with_check(self, receipt, result, should_abort)
            .map_err(map_storage_failure)
    }
}

#[cfg(feature = "i2-image-stop")]
impl JournalPort for StagedImageTransitionJournal<'_> {
    type Receipt = nextfo_payload_manifest_contract::journal::IntentReceipt;

    fn record_intent(&mut self, operation: Operation) -> Result<Self::Receipt, JournalFailureKind> {
        StagedImageTransitionJournal::record_intent(self, operation).map_err(map_storage_failure)
    }

    fn record_result(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
    ) -> Result<(), JournalFailureKind> {
        StagedImageTransitionJournal::record_result(self, receipt, result)
            .map_err(map_storage_failure)
    }

    fn record_result_with_check(
        &mut self,
        receipt: Self::Receipt,
        result: OperationResult,
        should_abort: &mut dyn FnMut() -> bool,
    ) -> Result<(), JournalFailureKind> {
        StagedImageTransitionJournal::record_result_with_check(self, receipt, result, should_abort)
            .map_err(map_storage_failure)
    }
}

fn map_storage_failure(error: ProtectedStorageError) -> JournalFailureKind {
    match error {
        ProtectedStorageError::ActorUnavailable => JournalFailureKind::ActorUnavailable,
        ProtectedStorageError::ActorRejected => JournalFailureKind::ActorRejected,
        ProtectedStorageError::Busy => JournalFailureKind::Busy,
        ProtectedStorageError::Cancelled => JournalFailureKind::Cancelled,
        ProtectedStorageError::ExistingStateRequiresReview => {
            JournalFailureKind::ExistingStateRequiresReview
        }
        ProtectedStorageError::CreationMayRemain(_) => JournalFailureKind::CreationMayRemain,
        ProtectedStorageError::PendingUnknown => JournalFailureKind::PendingUnknown,
        ProtectedStorageError::Journal(
            JournalError::InvalidManifest | JournalError::InvalidScope,
        ) => JournalFailureKind::InvalidManifestOrScope,
        ProtectedStorageError::UnsupportedAnchor
        | ProtectedStorageError::UnsupportedObservation
        | ProtectedStorageError::UnsafeNamespace
        | ProtectedStorageError::Journal(_) => JournalFailureKind::Other,
    }
}

#[cfg(feature = "i2-image-stop")]
fn staged_service_access(start_capable: bool) -> ServiceAccess {
    let stop_access = ServiceAccess::QUERY_CONFIG
        | ServiceAccess::CHANGE_CONFIG
        | ServiceAccess::QUERY_STATUS
        | ServiceAccess::STOP;
    if start_capable {
        stop_access | ServiceAccess::START
    } else {
        stop_access
    }
}

#[cfg(all(test, feature = "i2-image-stop"))]
#[test]
fn only_the_full_upgrade_requests_start_access() {
    let old_mask = ServiceAccess::QUERY_CONFIG
        | ServiceAccess::CHANGE_CONFIG
        | ServiceAccess::QUERY_STATUS
        | ServiceAccess::STOP;
    assert_eq!(staged_service_access(false), old_mask);
    assert_eq!(staged_service_access(true), old_mask | ServiceAccess::START);
}
