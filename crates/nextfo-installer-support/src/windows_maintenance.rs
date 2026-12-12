//! Windows adapter for the default-off journaled start barrier.

use std::marker::PhantomData;
use std::ptr::{null, null_mut};

use nextfo_payload_manifest_contract::journal::{
    JournalError, JournalScope, Operation, OperationResult,
};
#[cfg(feature = "i2-image-stage")]
use nextfo_payload_manifest_contract::protected_storage::{
    bind_old_service_image, BoundOldServiceImage, StagedImageTransitionJournal, StagedServiceImage,
};
use nextfo_payload_manifest_contract::protected_storage::{
    create_fresh_system_journal, CancellationToken, ProtectedJournal, ProtectedStorageError,
};
use nextfo_payload_manifest_contract::Manifest;
use windows_service::service::{Service, ServiceAccess};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_sys::Win32::System::Services::{
    ChangeServiceConfigW, SERVICE_DISABLED, SERVICE_NO_CHANGE,
};

use crate::config_profile::ProfileFields;
#[cfg(feature = "i2-owner-stop")]
use crate::maintenance::{
    execute_owner_stop, open_owner_pipe_if_active, OwnerServiceSnapshot, OwnerServiceState,
    OwnerStopFailureKind, OwnerStopOutcomeFailure, OwnerStopPeerPort, OwnerStopServicePort,
    PeerWait, OWNER_STOP_WAIT_MS,
};
#[cfg(feature = "i2-image-stop")]
use crate::maintenance::{execute_staged_image_stop, StagedImageStopFailureKind};
use crate::maintenance::{
    execute_start_barrier, JournalFailureKind, JournalPort, ServiceConfigPort, ServiceReadFailure,
    StartBarrierFailure,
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
}

#[cfg(feature = "i2-image-stop")]
struct StagedImageOwners<'journal> {
    candidate: StagedServiceImage<'journal>,
    old_image: Option<BoundOldServiceImage<'journal>>,
    manager: Option<ServiceManager>,
    service: Option<Service>,
    peer: Option<nextfo_service::windows::pipe_client::OwnerStopPipe>,
    journal: Option<StagedImageTransitionJournal<'journal>>,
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
    let mut owners = StagedImageOwners {
        candidate,
        old_image: None,
        manager: None,
        service: None,
        peer: None,
        journal: None,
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
    let access = ServiceAccess::QUERY_CONFIG
        | ServiceAccess::CHANGE_CONFIG
        | ServiceAccess::QUERY_STATUS
        | ServiceAccess::STOP;
    owners.service = match owners
        .manager
        .as_ref()
        .expect("manager assigned above")
        .open_service(SERVICE_NAME, access)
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
    })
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
        QueryServiceStatusEx, SC_STATUS_PROCESS_INFO, SERVICE_RUNNING, SERVICE_STATUS_PROCESS,
        SERVICE_STOPPED, SERVICE_WIN32_OWN_PROCESS,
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
