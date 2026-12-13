//! Shared capability decisions and module-reference lifetime state.
//!
//! The generic lifecycle below is exercised by fakes and used by the optional
//! native adapter. Its results cover one exact export only; they are not ABI
//! readiness, Packet Monitor initialization, or path evidence.

use std::ffi::CStr;

/// The only export accepted by the new Packet Monitor provider contract.
pub(crate) const INITIALIZE_EXPORT: &CStr = c"PacketMonitorInitialize";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PktmonCapability {
    PktmonNewApiUnavailable,
    ExportObservedOnly,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LookupResult {
    Present,
    Missing,
    ModuleUnavailable,
    /// S-26: the OS refused access; not evidence the API is absent.
    AccessDenied,
    Unknown,
}

pub(crate) fn classify_initialize_lookup(result: LookupResult) -> PktmonCapability {
    match result {
        LookupResult::Present => PktmonCapability::ExportObservedOnly,
        LookupResult::Missing | LookupResult::ModuleUnavailable => {
            PktmonCapability::PktmonNewApiUnavailable
        }
        // S-26: access denied / unclassified failures must not be
        // reported as "API unavailable"; they are Unknown.
        LookupResult::AccessDenied | LookupResult::Unknown => PktmonCapability::Unknown,
    }
}

pub(crate) trait ModuleOperations {
    fn lookup_initialize(&self) -> LookupResult;
    fn release_reference(&mut self) -> bool;
}

#[must_use = "an owned module reference needs explicit release or process-lifetime retention"]
pub(crate) struct OwnedModule<B: ModuleOperations> {
    backend: B,
    release_attempted: bool,
}

pub(crate) struct BorrowedModule<'owner, B: ModuleOperations> {
    owner: &'owner OwnedModule<B>,
}

#[must_use = "a failed release remains pending and must not be reported clean"]
pub(crate) struct PendingOwnedModule<B: ModuleOperations> {
    _owner: OwnedModule<B>,
}

impl<B: ModuleOperations> OwnedModule<B> {
    pub(crate) fn new(backend: B) -> Self {
        Self {
            backend,
            release_attempted: false,
        }
    }

    pub(crate) fn borrow(&self) -> BorrowedModule<'_, B> {
        BorrowedModule { owner: self }
    }

    pub(crate) fn try_release(mut self) -> Result<(), PendingOwnedModule<B>> {
        self.release_attempted = true;
        if self.backend.release_reference() {
            Ok(())
        } else {
            Err(PendingOwnedModule { _owner: self })
        }
    }
}

impl<B: ModuleOperations> Drop for OwnedModule<B> {
    fn drop(&mut self) {
        if !self.release_attempted {
            self.release_attempted = true;
            // Best effort only. Drop cannot return a cleanup observation.
            let _ = self.backend.release_reference();
        }
    }
}

impl<B: ModuleOperations> BorrowedModule<'_, B> {
    pub(crate) fn observe_initialize(&self) -> PktmonCapability {
        classify_initialize_lookup(self.owner.backend.lookup_initialize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_name_and_capability_decision_are_fixed() {
        assert_eq!(INITIALIZE_EXPORT.to_bytes(), b"PacketMonitorInitialize");
        assert_eq!(
            classify_initialize_lookup(LookupResult::Present),
            PktmonCapability::ExportObservedOnly
        );
        assert_eq!(
            classify_initialize_lookup(LookupResult::Missing),
            PktmonCapability::PktmonNewApiUnavailable
        );
        assert_eq!(
            classify_initialize_lookup(LookupResult::ModuleUnavailable),
            PktmonCapability::PktmonNewApiUnavailable
        );
        assert_eq!(
            classify_initialize_lookup(LookupResult::Unknown),
            PktmonCapability::Unknown
        );
        assert_eq!(
            classify_initialize_lookup(LookupResult::AccessDenied),
            PktmonCapability::Unknown
        );
    }
}
