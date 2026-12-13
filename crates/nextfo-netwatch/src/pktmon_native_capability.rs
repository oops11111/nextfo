//! Optional source adapter for observing one Packet Monitor export.
//!
//! This module is compiled only for Windows with `pktmon-native-diagnostic`.
//! It does not initialize Packet Monitor or provide path evidence. A real call
//! to [`PktmonModuleOwner::load_system`] loads a DLL and may run loader
//! initialization; repository checks compile this module but do not call it.
//!
//! The requested fully qualified System32 path and dependency search flag do
//! not authenticate the loaded image or prove its on-disk identity. The
//! adapter assumes an ordinary trusted Windows installation and a controlled
//! process. DLL redirection and process loader state remain outside this
//! observation.
//!
//! A compile-fail doctest demonstrates that a borrow prevents consuming the
//! owner. Rustdoc compiles this example but does not execute it:
//!
//! ```compile_fail
//! use nextfo_netwatch::pktmon_native_capability::PktmonModuleOwner;
//!
//! use nextfo_netwatch::pktmon_native_capability::PktmonDiagnosticOptIn;
//! let owner = PktmonModuleOwner::load_system(PktmonDiagnosticOptIn::explicit_user_consent())
//!     .expect("compile-only example");
//! let borrowed = owner.borrow();
//! let _release = owner.try_release();
//! let _observation = borrowed.observe_initialize();
//! ```

use std::ffi::{OsStr, OsString};
use std::marker::PhantomData;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null_mut, NonNull};
use std::rc::Rc;

use windows_sys::Win32::Foundation::{FreeLibrary, GetLastError, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

pub use super::pktmon_capability::PktmonCapability;
use super::pktmon_capability::{
    BorrowedModule, LookupResult, ModuleOperations, OwnedModule, PendingOwnedModule,
    INITIALIZE_EXPORT,
};

/// S-25: runtime opt-in gate for the native diagnostic adapter.
///
/// The compile-time feature alone must not be enough to load a DLL:
/// every load requires this token, whose only constructor names the
/// consent it represents. Callers must construct it only from an
/// explicit local user/operator decision in their own process —
/// never from IPC input, a remote request, or a default. There is
/// deliberately no `Default` and no deserialization path.
pub struct PktmonDiagnosticOptIn {
    _private: (),
}

impl PktmonDiagnosticOptIn {
    /// Record that the local user/operator explicitly consented to a
    /// Packet Monitor diagnostic load in this process.
    pub fn explicit_user_consent() -> Self {
        Self { _private: () }
    }
}

// Win32 error codes distinguished by S-26 (values from winerror.h).
const ERROR_ACCESS_DENIED: u32 = 5;
const ERROR_MOD_NOT_FOUND: u32 = 126;
const ERROR_PROC_NOT_FOUND: u32 = 127;

const SYSTEM_DIRECTORY_CAPACITY: usize = 32_768;
const PKTMON_DLL_NAME: &str = "Pktmonapi.dll";

/// Opaque reference to the requested system module.
///
/// The raw module handle is private. Callers should use
/// [`try_release`](Self::try_release) and preserve a pending result. If the
/// owner is dropped without an explicit attempt, the shared owner makes one
/// best-effort `FreeLibrary` call, but Drop cannot report success or failure.
#[must_use = "release explicitly; Drop does not report module cleanup"]
pub struct PktmonModuleOwner {
    owner: OwnedModule<NativeModuleReference>,
    _not_send_sync: PhantomData<Rc<()>>,
}

/// Opaque borrow of a module owner. Its lifetime prevents releasing the owner
/// while an observation could still use it.
pub struct PktmonModuleBorrow<'owner> {
    owner: BorrowedModule<'owner, NativeModuleReference>,
}

/// Owner retained after a failed explicit `FreeLibrary` attempt.
///
/// Dropping this value does not retry release or produce a cleanup receipt.
/// Keep it alive until process teardown while release remains pending.
#[must_use = "retain pending module ownership until process teardown"]
pub struct ReleasePending {
    _pending: PendingOwnedModule<NativeModuleReference>,
}

/// Successful release of this owner's reference, not proof that the module is
/// fully unmapped or that other references do not exist.
#[must_use]
pub struct ReleasedModuleReference {
    _private: (),
}

struct NativeModuleReference {
    module: NonNull<std::ffi::c_void>,
}

impl ModuleOperations for NativeModuleReference {
    fn lookup_initialize(&self) -> LookupResult {
        // SAFETY: the shared owner keeps this module reference alive for the
        // exact-name lookup. The returned address is inspected only for null.
        let found = unsafe {
            GetProcAddress(
                self.module.as_ptr() as HMODULE,
                INITIALIZE_EXPORT.as_ptr().cast(),
            )
            .is_some()
        };
        if found {
            return LookupResult::Present;
        }
        // S-26: only ERROR_PROC_NOT_FOUND proves the export is absent;
        // access denied and anything else stay Unknown.
        match unsafe { GetLastError() } {
            ERROR_PROC_NOT_FOUND => LookupResult::Missing,
            ERROR_ACCESS_DENIED => LookupResult::AccessDenied,
            _ => LookupResult::Unknown,
        }
    }

    fn release_reference(&mut self) -> bool {
        // SAFETY: this reference came from LoadLibraryExW and is owned by the
        // shared module lifecycle. The raw handle is never exposed.
        unsafe { FreeLibrary(self.module.as_ptr() as HMODULE) != 0 }
    }
}

impl PktmonModuleOwner {
    /// Load only the fixed `Pktmonapi.dll` beneath the system directory.
    ///
    /// Requires the runtime opt-in token (S-25); the compile-time
    /// feature alone never authorizes a load.
    ///
    /// This method performs native loader work when called. The current stage
    /// compiles it and tests only fake resolution behavior; it does not call
    /// this method. Any load failure returns a fixed unavailable result with
    /// no path or OS error details.
    pub fn load_system(_opt_in: PktmonDiagnosticOptIn) -> Result<Self, PktmonCapability> {
        let path =
            system_dll_path().map_err(super::pktmon_capability::classify_initialize_lookup)?;

        // SAFETY: `path` is NUL-terminated UTF-16 and fully qualified, from
        // GetSystemDirectoryW plus a fixed basename. hFile is reserved and
        // null. The flag limits dependency searching to System32. This does
        // not authenticate the resulting image's identity.
        let module =
            unsafe { LoadLibraryExW(path.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        let Some(module) = NonNull::new(module) else {
            // S-26: only ERROR_MOD_NOT_FOUND proves absence; access
            // denied and other loader failures are Unknown, not
            // "API unavailable".
            let result = match unsafe { GetLastError() } {
                ERROR_MOD_NOT_FOUND => LookupResult::ModuleUnavailable,
                ERROR_ACCESS_DENIED => LookupResult::AccessDenied,
                _ => LookupResult::Unknown,
            };
            return Err(super::pktmon_capability::classify_initialize_lookup(result));
        };

        Ok(Self {
            owner: OwnedModule::new(NativeModuleReference { module }),
            _not_send_sync: PhantomData,
        })
    }

    /// Borrow this owner for one exact-name export observation.
    pub fn borrow(&self) -> PktmonModuleBorrow<'_> {
        PktmonModuleBorrow {
            owner: self.owner.borrow(),
        }
    }

    /// Explicitly release this module reference once.
    ///
    /// A failure returns [`ReleasePending`] holding the owner; its Drop does
    /// not retry. Success means only that this owner's reference was released,
    /// not that the module was fully unloaded.
    pub fn try_release(self) -> Result<ReleasedModuleReference, ReleasePending> {
        match self.owner.try_release() {
            Ok(()) => Ok(ReleasedModuleReference { _private: () }),
            Err(pending) => Err(ReleasePending { _pending: pending }),
        }
    }
}

impl PktmonModuleBorrow<'_> {
    /// Observe only whether the exact new initialization export is present.
    /// No function pointer escapes and no Packet Monitor API is called.
    pub fn observe_initialize(&self) -> PktmonCapability {
        self.owner.observe_initialize()
    }
}

fn system_dll_path() -> Result<Vec<u16>, LookupResult> {
    let mut directory = vec![0u16; SYSTEM_DIRECTORY_CAPACITY];
    // SAFETY: `directory` is writable for the supplied number of UTF-16 units.
    let length =
        unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) } as usize;
    if length == 0 || length >= directory.len() {
        return Err(LookupResult::ModuleUnavailable);
    }
    directory.truncate(length);
    build_system_dll_path(&OsString::from_wide(&directory))
}

fn build_system_dll_path(directory: &OsStr) -> Result<Vec<u16>, LookupResult> {
    if !Path::new(directory).is_absolute() {
        return Err(LookupResult::Unknown);
    }
    let mut path = PathBuf::from(directory);
    path.push(PKTMON_DLL_NAME);
    if !path.is_absolute() || path.file_name() != Some(OsStr::new(PKTMON_DLL_NAME)) {
        return Err(LookupResult::Unknown);
    }
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) || wide.len() + 1 > SYSTEM_DIRECTORY_CAPACITY {
        return Err(LookupResult::Unknown);
    }
    wide.push(0);
    Ok(wide)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_module_path_is_absolute_and_uses_fixed_basename() {
        let path = build_system_dll_path(OsStr::new(r"C:\Windows\System32"))
            .expect("synthetic absolute directory");
        assert_eq!(path.last(), Some(&0));
        let decoded = OsString::from_wide(&path[..path.len() - 1]);
        assert_eq!(
            PathBuf::from(decoded),
            PathBuf::from(r"C:\Windows\System32\Pktmonapi.dll")
        );
    }

    #[test]
    fn invalid_synthetic_system_paths_are_rejected() {
        assert_eq!(
            build_system_dll_path(OsStr::new("System32")),
            Err(LookupResult::Unknown)
        );
        assert_eq!(
            build_system_dll_path(OsStr::new("C:\\Windows\\System32\\bad\0path")),
            Err(LookupResult::Unknown)
        );
        let too_long = format!(r"C:\{}", "x".repeat(SYSTEM_DIRECTORY_CAPACITY));
        assert_eq!(
            build_system_dll_path(OsStr::new(&too_long)),
            Err(LookupResult::Unknown)
        );
    }
}
