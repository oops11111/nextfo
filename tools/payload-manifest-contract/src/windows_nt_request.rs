//! Shared stable ownership and admission for synchronous relative NT requests.

use std::fs::File;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard, TryLockError};

use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Win32::Foundation::{
    HANDLE, INVALID_HANDLE_VALUE, OBJ_CASE_INSENSITIVE, UNICODE_STRING,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AdmissionError {
    Busy,
    PendingUnknown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateState {
    Ready,
    InFlight,
    PendingUnknown,
}

pub(crate) struct AdmissionGate {
    state: Mutex<GateState>,
}

impl AdmissionGate {
    pub(crate) const fn new() -> Self {
        Self {
            state: Mutex::new(GateState::Ready),
        }
    }

    pub(crate) fn try_enter(&self) -> Result<Admission<'_>, AdmissionError> {
        let mut state = match self.state.try_lock() {
            Ok(state) => state,
            Err(TryLockError::WouldBlock | TryLockError::Poisoned(_)) => {
                return Err(AdmissionError::Busy);
            }
        };
        if *state != GateState::Ready {
            return Err(match *state {
                GateState::PendingUnknown => AdmissionError::PendingUnknown,
                GateState::Ready | GateState::InFlight => AdmissionError::Busy,
            });
        }
        *state = GateState::InFlight;
        Ok(Admission { state })
    }

    #[cfg(test)]
    pub(crate) fn safe_for_fixture_cleanup(&self) -> bool {
        match self.state.try_lock() {
            Ok(state) => *state == GateState::Ready,
            Err(TryLockError::WouldBlock | TryLockError::Poisoned(_)) => false,
        }
    }
}

pub(crate) struct Admission<'gate> {
    state: MutexGuard<'gate, GateState>,
}

impl Admission<'_> {
    pub(crate) fn mark_pending(&mut self) {
        *self.state = GateState::PendingUnknown;
    }
}

impl Drop for Admission<'_> {
    fn drop(&mut self) {
        if *self.state == GateState::InFlight {
            *self.state = GateState::Ready;
        }
    }
}

pub(crate) static NATIVE_ADMISSION: AdmissionGate = AdmissionGate::new();

#[cfg(test)]
pub(crate) static NATIVE_TEST_LOCK: Mutex<()> = Mutex::new(());

/// Stable, uniquely-owned inputs and outputs for one relative `NtCreateFile`.
///
/// `root_guard` is the parent directory handle. `retained_handles` keeps the
/// rest of a protected ancestry and lease alive if the request is pending.
pub(crate) struct NtCreateRequest {
    root_guard: File,
    _retained_handles: Vec<File>,
    name: Vec<u16>,
    security_descriptor: Option<Box<[u64]>>,
    unicode_name: UNICODE_STRING,
    object_attributes: OBJECT_ATTRIBUTES,
    io_status: IO_STATUS_BLOCK,
    output_handle: HANDLE,
    object_attribute_flags: u32,
}

impl NtCreateRequest {
    pub(crate) fn new(
        root_guard: File,
        retained_handles: Vec<File>,
        name: Vec<u16>,
        security_descriptor: Option<&[u8]>,
        object_attribute_flags: u32,
    ) -> Self {
        let security_descriptor = security_descriptor.map(|bytes| {
            let word_count = bytes.len().div_ceil(size_of::<u64>());
            let mut words = vec![0_u64; word_count].into_boxed_slice();
            for (index, chunk) in bytes.chunks(size_of::<u64>()).enumerate() {
                let mut word = [0_u8; size_of::<u64>()];
                word[..chunk.len()].copy_from_slice(chunk);
                words[index] = u64::from_ne_bytes(word);
            }
            words
        });
        Self {
            root_guard,
            _retained_handles: retained_handles,
            name,
            security_descriptor,
            unicode_name: UNICODE_STRING::default(),
            object_attributes: OBJECT_ATTRIBUTES {
                Length: 0,
                RootDirectory: null_mut(),
                ObjectName: null(),
                Attributes: 0,
                SecurityDescriptor: null(),
                SecurityQualityOfService: null(),
            },
            io_status: IO_STATUS_BLOCK::default(),
            output_handle: INVALID_HANDLE_VALUE,
            object_attribute_flags,
        }
    }

    pub(crate) fn initialize_pointers(&mut self) -> Result<(), ()> {
        let byte_length = self
            .name
            .len()
            .checked_mul(size_of::<u16>())
            .and_then(|length| u16::try_from(length).ok())
            .ok_or(())?;
        self.unicode_name.Length = byte_length;
        self.unicode_name.MaximumLength = byte_length;
        self.unicode_name.Buffer = self.name.as_mut_ptr();
        let security_descriptor = self
            .security_descriptor
            .as_mut()
            .map_or(null_mut(), |words| words.as_mut_ptr().cast());
        self.object_attributes = OBJECT_ATTRIBUTES {
            Length: size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: self.root_guard.as_raw_handle() as HANDLE,
            ObjectName: &self.unicode_name,
            Attributes: OBJ_CASE_INSENSITIVE | self.object_attribute_flags,
            SecurityDescriptor: security_descriptor,
            SecurityQualityOfService: null(),
        };
        Ok(())
    }

    pub(crate) fn take_output_handle(&mut self) -> HANDLE {
        std::mem::replace(&mut self.output_handle, INVALID_HANDLE_VALUE)
    }

    pub(crate) fn io_information(&self) -> usize {
        self.io_status.Information
    }
}

pub(crate) struct NtCreateParameters {
    pub(crate) desired_access: u32,
    pub(crate) file_attributes: u32,
    pub(crate) share_access: u32,
    pub(crate) disposition: u32,
    pub(crate) create_options: u32,
}

pub(crate) fn issue_nt_create_file<R, E>(
    mut request: Box<NtCreateRequest>,
    admission: &mut Admission<'_>,
    parameters: NtCreateParameters,
    preflight_error: E,
    pending_error: E,
    terminal: impl FnOnce(Box<NtCreateRequest>, i32) -> Result<R, E>,
) -> Result<R, E> {
    if request.initialize_pointers().is_err() {
        return Err(preflight_error);
    }
    // SAFETY: `request` is boxed before initialization, so every pointer in
    // OBJECT_ATTRIBUTES refers to a stable field/buffer owned by this request.
    // Its root and retained handles remain live through the synchronous call;
    // if the status is pending, the whole Box is retained by `complete`.
    let request_ptr = &mut *request as *mut NtCreateRequest;
    let status = unsafe {
        windows_sys::Wdk::Storage::FileSystem::NtCreateFile(
            &mut (*request_ptr).output_handle,
            parameters.desired_access,
            &(*request_ptr).object_attributes,
            &mut (*request_ptr).io_status,
            null(),
            parameters.file_attributes,
            parameters.share_access,
            parameters.disposition,
            parameters.create_options,
            null(),
            0,
        )
    };
    complete(status, request, admission, pending_error, terminal)
}

pub(crate) fn complete<T: 'static, R, E>(
    status: i32,
    request: Box<T>,
    admission: &mut Admission<'_>,
    pending_error: E,
    terminal: impl FnOnce(Box<T>, i32) -> Result<R, E>,
) -> Result<R, E> {
    if status == windows_sys::Win32::Foundation::STATUS_PENDING {
        let _retained_request = Box::into_raw(request);
        admission.mark_pending();
        return Err(pending_error);
    }
    terminal(request, status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct DropProbe(Arc<AtomicUsize>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn pending_completion_retains_request_and_sticks_shared_gate() {
        let gate = AdmissionGate::new();
        let ancestry_drops = Arc::new(AtomicUsize::new(0));
        let lease_drops = Arc::new(AtomicUsize::new(0));
        let request_drops = Arc::new(AtomicUsize::new(0));
        let mut admission = gate.try_enter().unwrap();
        let terminal_calls = AtomicUsize::new(0);
        let result = complete(
            windows_sys::Win32::Foundation::STATUS_PENDING,
            Box::new((
                DropProbe(Arc::clone(&ancestry_drops)),
                DropProbe(Arc::clone(&lease_drops)),
                DropProbe(Arc::clone(&request_drops)),
            )),
            &mut admission,
            AdmissionError::PendingUnknown,
            |_, _| {
                terminal_calls.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
        );
        assert_eq!(result, Err(AdmissionError::PendingUnknown));
        assert_eq!(ancestry_drops.load(Ordering::SeqCst), 0);
        assert_eq!(lease_drops.load(Ordering::SeqCst), 0);
        assert_eq!(request_drops.load(Ordering::SeqCst), 0);
        assert_eq!(terminal_calls.load(Ordering::SeqCst), 0);
        drop(admission);
        assert_eq!(gate.try_enter().err(), Some(AdmissionError::PendingUnknown));
    }

    #[test]
    fn terminal_completion_releases_shared_gate_after_observation() {
        let gate = AdmissionGate::new();
        let mut admission = gate.try_enter().unwrap();
        let result = complete(0, Box::new(()), &mut admission, (), |_, _| {
            assert_eq!(gate.try_enter().err(), Some(AdmissionError::Busy));
            Ok(())
        });
        assert_eq!(result, Ok(()));
        drop(admission);
        assert!(gate.try_enter().is_ok());
    }

    #[test]
    fn fixture_cleanup_is_refused_while_native_work_is_active_or_unknown() {
        let gate = AdmissionGate::new();
        assert!(gate.safe_for_fixture_cleanup());
        let mut admission = gate.try_enter().unwrap();
        assert!(!gate.safe_for_fixture_cleanup());
        complete(
            windows_sys::Win32::Foundation::STATUS_PENDING,
            Box::new(()),
            &mut admission,
            AdmissionError::PendingUnknown,
            |_, _| Ok(()),
        )
        .unwrap_err();
        drop(admission);
        assert!(!gate.safe_for_fixture_cleanup());
        assert_eq!(gate.try_enter().err(), Some(AdmissionError::PendingUnknown));
    }
}
