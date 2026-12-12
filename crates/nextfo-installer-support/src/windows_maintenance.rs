//! Windows adapter for the default-off journaled start barrier.

use std::ptr::{null, null_mut};

use nextfo_payload_manifest_contract::journal::{
    JournalError, JournalScope, Operation, OperationResult,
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
use crate::maintenance::{
    execute_start_barrier, JournalFailureKind, JournalPort, ServiceConfigPort, ServiceReadFailure,
    StartBarrierFailure,
};
use crate::windows_preflight::read_profile_fields;
use crate::PreflightRefusal;

const SERVICE_NAME: &str = "NextfoGuard";

/// Opaque, live ownership returned only after a real protected journal records
/// the barrier and the retained service handle reads back `SERVICE_DISABLED`.
/// Dropping it does not restore the start mode or certify external cleanup.
pub struct StartBarrier {
    _manager: ServiceManager,
    _service: Service,
    _journal: ProtectedJournal,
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
    if cancellation.is_cancelled() {
        return Err(StartBarrierFailure::Cancelled);
    }

    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|_| StartBarrierFailure::ServiceUnavailable)?;
    let service = manager
        .open_service(
            SERVICE_NAME,
            ServiceAccess::QUERY_CONFIG | ServiceAccess::CHANGE_CONFIG,
        )
        .map_err(|_| StartBarrierFailure::ServiceUnavailable)?;
    let mut native_service = NativeService { service };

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
        _service: native_service.service,
        _journal: journal,
    })
}

struct NativeService {
    service: Service,
}

impl ServiceConfigPort for NativeService {
    fn read_profile(&mut self) -> Result<ProfileFields, ServiceReadFailure> {
        read_profile_fields(&self.service).map_err(|error| match error {
            PreflightRefusal::MalformedConfiguration => ServiceReadFailure::Malformed,
            PreflightRefusal::UnsupportedPlatform
            | PreflightRefusal::Unavailable
            | PreflightRefusal::ConfigurationMismatch => ServiceReadFailure::Unavailable,
        })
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
