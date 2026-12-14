//! Fixed, read-only service configuration preflight for a future installer action.
//!
//! A matching stored configuration is not proof of the running owner, process
//! image, caller token, or authorization to perform an upgrade.
//!
//! Host contract (I-16): one process per upgrade transaction. An unknown
//! protected-mutation outcome latches process-wide by design; after any
//! `PendingUnknown` refusal the host must exit and let a fresh process
//! reconcile from the journal, never start another transaction in the
//! same process. [`protected_mutation_unknown`] exposes the latch.

#[cfg(any(windows, test))]
mod config_profile;

#[cfg(windows)]
mod windows_preflight;

#[cfg(all(feature = "i2-start-barrier", any(windows, test)))]
mod maintenance;

#[cfg(all(feature = "i2-image-stop", any(windows, test)))]
mod recovery;

#[cfg(all(feature = "i2-image-stop", any(windows, test)))]
mod staged_upgrade;

#[cfg(all(windows, feature = "i2-start-barrier"))]
mod windows_maintenance;

#[cfg(all(windows, feature = "i2-start-barrier"))]
pub use maintenance::{BarrierCause, JournalFailureKind, StartBarrierFailure};

/// Transaction close-out (I-1): delete a terminal transaction's lease,
/// journal, and transactions leaf so a later upgrade can start fresh.
/// Refused while the journal is still recovery evidence.
#[cfg(all(windows, feature = "i2-start-barrier"))]
pub use nextfo_payload_manifest_contract::journal::TransactionCloseOut;
#[cfg(all(windows, feature = "i2-start-barrier"))]
pub use nextfo_payload_manifest_contract::protected_storage::close_out_system_transaction;
/// Process-sticky unknown-mutation latch query (I-16 host contract).
#[cfg(all(windows, feature = "i2-start-barrier"))]
pub use nextfo_payload_manifest_contract::protected_storage::protected_mutation_unknown;

#[cfg(all(feature = "i2-owner-stop", any(windows, test)))]
pub use maintenance::OwnerStopFailureKind;

#[cfg(all(feature = "i2-image-stop", any(windows, test)))]
pub use maintenance::{
    CommitImageFailureKind, ImageSwitchFailureKind, ServiceHealthFailureKind,
    ServiceStartDisposition, ServiceStartRequestFailureKind, ServiceStartState,
    StartModeRestoreFailureKind,
};

#[cfg(all(windows, feature = "i2-image-stop"))]
pub use windows_maintenance::{
    recover_interrupted_upgrade, RecoveryFailure, RecoveryFailureKind, RecoveryOutcome,
};

#[cfg(all(windows, feature = "i2-image-stage"))]
pub use windows_preflight::{observe_old_service_image_command, RetainedOldServiceImageCommand};

#[cfg(all(windows, feature = "i2-image-stage"))]
pub use nextfo_payload_manifest_contract::journal::ManifestAuthentication;
#[cfg(all(windows, feature = "i2-image-stage"))]
pub use nextfo_payload_manifest_contract::protected_storage::{
    create_fresh_system_journal, stage_nextfo_service_image, verify_staged_service_image,
    StageImageEffect, StageImageFailure, StageImageFailureKind, StageImageJournalStatus,
    StagedServiceImage,
};

#[cfg(all(windows, feature = "i2-image-stop"))]
pub use windows_maintenance::{
    check_staged_service_health, commit_staged_service_image, complete_staged_service_upgrade,
    disable_and_stop_staged_old_owner, disable_and_stop_staged_old_owner_for_service_start,
    request_staged_service_start, restore_staged_service_auto_start, switch_staged_service_image,
    CommitImageFailure, ImageStopFailure, ImageStopFailureStage, ImageSwitchFailure,
    ImageSwitchFailureStage, RestoredStartModeImageOwner, ServiceHealthConfirmedImageOwner,
    ServiceHealthFailure, ServiceStartObservedImageOwner, ServiceStartRequestFailure,
    StagedUpgradeFailure, StartModeRestoreFailure, StoppedStagedImageOwner,
    SwitchedStagedImageOwner,
};

use std::ffi::OsString;

/// Fixed refusal categories. Native error text and service data are not retained.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreflightRefusal {
    UnsupportedPlatform,
    Unavailable,
    MalformedConfiguration,
    ConfigurationMismatch,
}

/// Fixed refusal classes for the read-only old-image/SCM-command observation.
#[cfg(feature = "i2-image-stage")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OldImageCommandRefusal {
    Cancelled,
    Busy,
    ServiceUnavailable,
    MalformedConfiguration,
    ConfigurationMismatch,
    OldImageMismatch,
    CommandMismatch,
}

/// Fixed service profile matched by the read-only preflight.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StoredServiceConfigMatches {
    _sealed: (),
}

/// Read the fixed local `NextfoGuard` SCM configuration and compare its stored
/// profile. This does not authorize or prove an upgrade operation.
pub fn stored_config_matches() -> Result<StoredServiceConfigMatches, PreflightRefusal> {
    #[cfg(windows)]
    {
        windows_preflight::stored_config_matches()
    }
    #[cfg(not(windows))]
    {
        Err(PreflightRefusal::UnsupportedPlatform)
    }
}

/// Parse the fixed command and invoke the supplied preflight only for the one
/// accepted verb.
pub fn run_cli<I>(args: I) -> u8
where
    I: IntoIterator<Item = OsString>,
{
    run_cli_with(args, stored_config_matches)
}

/// Internal injection seam keeps tests away from SCM without exposing a way
/// for callers to substitute a successful preflight result.
fn run_cli_with<I, F>(args: I, preflight: F) -> u8
where
    I: IntoIterator<Item = OsString>,
    F: FnOnce() -> Result<StoredServiceConfigMatches, PreflightRefusal>,
{
    let mut args = args.into_iter();
    let accepted = args.next().as_deref() == Some(std::ffi::OsStr::new("preflight-upgrade"))
        && args.next().is_none();
    if !accepted {
        eprintln!("usage: nextfo-install-action preflight-upgrade");
        return 2;
    }

    match preflight() {
        Ok(_) => {
            println!("stored-service-config=matches");
            0
        }
        Err(_) => {
            println!("stored-service-config=refused");
            3
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_verb_uses_injected_preflight_only() {
        let invoked = std::cell::Cell::new(false);
        let code = run_cli_with([OsString::from("preflight-upgrade")], || {
            invoked.set(true);
            Ok(StoredServiceConfigMatches { _sealed: () })
        });
        assert_eq!(code, 0);
        assert!(invoked.get());
    }

    #[test]
    fn malformed_arguments_do_not_invoke_preflight() {
        for args in [
            Vec::<OsString>::new(),
            vec![OsString::from("status")],
            vec![OsString::from("preflight-upgrade"), OsString::from("extra")],
        ] {
            let invoked = std::cell::Cell::new(false);
            let code = run_cli_with(args, || {
                invoked.set(true);
                Ok(StoredServiceConfigMatches { _sealed: () })
            });
            assert_eq!(code, 2);
            assert!(!invoked.get());
        }
    }

    #[test]
    fn refused_preflight_has_fixed_exit_class() {
        let code = run_cli_with([OsString::from("preflight-upgrade")], || {
            Err(PreflightRefusal::Unavailable)
        });
        assert_eq!(code, 3);
    }

    #[cfg(not(windows))]
    #[test]
    fn non_windows_platform_is_explicitly_refused() {
        assert_eq!(
            stored_config_matches(),
            Err(PreflightRefusal::UnsupportedPlatform)
        );
    }
}
