//! Read-only, feature-gated observation of the fixed NextfoGuard service owner.
//!
//! This is an observation only. SCM snapshots may lag, PID and creation-time
//! observations are not transaction receipts, and a signaled retained process
//! handle says nothing about a replacement service instance or mapped image
//! bytes. No stop, delete, path lookup, or authority conversion is provided.
//!
//! ```compile_fail
//! use nextfo_payload_manifest_contract::windows_service_owner_observation::ServiceOwnerObservation;
//! let forged = ServiceOwnerObservation {};
//! ```

use std::marker::PhantomData;

/// Fixed refusal categories. No path, PID, handle, or OS error is retained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObservationRefusal {
    /// A required SCM/process query or handle acquisition failed.
    Unavailable,
    /// A snapshot showed a non-running, shared-process, or invalid-PID state.
    UnsupportedServiceState,
    /// The service snapshot or retained-process identity did not match.
    ServiceChanged,
    /// The retained process was already signaled before observation completed.
    ProcessAlreadyExited,
    /// The process wait returned an unknown result.
    Unknown,
}

/// Result of a zero-time poll on the same retained process handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerPoll {
    /// The retained process handle is not signaled at this observation.
    RunningObserved,
    /// The exact retained process handle is signaled.
    ExitedObserved,
    /// The poll failed or returned an unexpected value; this is sticky.
    Unknown,
}

/// Opaque owners for one fixed-service observation.
///
/// This type has no public constructor, raw-handle accessor, `Clone`, or
/// formatting implementation. It does not prove image identity or authorize
/// stopping/replacing a service.
pub struct ServiceOwnerObservation {
    inner: OwnerObservation<NativeServiceHandle, NativeProcessHandle>,
    _not_send_sync: PhantomData<*mut ()>,
}

impl ServiceOwnerObservation {
    /// Poll the same retained process handle without closing or reopening it.
    /// Once a poll is unknown or signaled, later polls return the same result
    /// without another native call.
    pub fn poll_process(&mut self) -> OwnerPoll {
        poll_with(&mut NativeBackend, &mut self.inner)
    }
}

/// Observe the fixed `NextfoGuard` SCM entry without requesting stop rights.
///
/// The returned object retains the service and process handles. The process
/// handle is opened with limited-query and synchronize rights only. This
/// function does not inspect a configured or running image path.
pub fn observe_nextfo_guard() -> Result<ServiceOwnerObservation, ObservationRefusal> {
    let inner = observe_with(&mut NativeBackend)?;
    Ok(ServiceOwnerObservation {
        inner,
        _not_send_sync: PhantomData,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServiceState {
    Running,
    Stopped,
    StartPending,
    StopPending,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ServiceSnapshot {
    own_process: bool,
    state: ServiceState,
    process_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProcessIdentity {
    process_id: u32,
    _creation_time: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WaitObservation {
    Signaled,
    Timeout,
    Unknown,
}

trait Backend {
    type Manager;
    type Service;
    type Process;

    fn open_manager(&mut self) -> Result<Self::Manager, ObservationRefusal>;
    fn open_service(
        &mut self,
        manager: &mut Self::Manager,
    ) -> Result<Self::Service, ObservationRefusal>;
    fn query_service(
        &mut self,
        service: &mut Self::Service,
    ) -> Result<ServiceSnapshot, ObservationRefusal>;
    fn open_process(&mut self, process_id: u32) -> Result<Self::Process, ObservationRefusal>;
    fn process_identity(
        &mut self,
        process: &mut Self::Process,
    ) -> Result<ProcessIdentity, ObservationRefusal>;
    fn poll_process(&mut self, process: &mut Self::Process) -> WaitObservation;
}

struct OwnerObservation<S, P> {
    _service: S,
    process: P,
    // Internal correlation only; neither value is exposed or formatted.
    _identity: ProcessIdentity,
    poll_state: PollState,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PollState {
    Live,
    Exited,
    Unknown,
}

fn observe_with<B: Backend>(
    backend: &mut B,
) -> Result<OwnerObservation<B::Service, B::Process>, ObservationRefusal> {
    let mut manager = backend.open_manager()?;
    let mut service = backend.open_service(&mut manager)?;
    // An SCM service handle is independent of its manager handle.
    drop(manager);

    let before = backend.query_service(&mut service)?;
    require_running_own_process(before)?;

    let mut process = backend.open_process(before.process_id)?;
    let identity = backend.process_identity(&mut process)?;
    if !process_identity_matches(before.process_id, identity) {
        return Err(ObservationRefusal::ServiceChanged);
    }

    let after = backend.query_service(&mut service)?;
    require_running_own_process(after)?;
    if before.process_id != after.process_id || before.own_process != after.own_process {
        return Err(ObservationRefusal::ServiceChanged);
    }

    match backend.poll_process(&mut process) {
        WaitObservation::Timeout => {}
        WaitObservation::Signaled => return Err(ObservationRefusal::ProcessAlreadyExited),
        WaitObservation::Unknown => return Err(ObservationRefusal::Unknown),
    }

    Ok(OwnerObservation {
        _service: service,
        process,
        _identity: identity,
        poll_state: PollState::Live,
    })
}

fn process_identity_matches(expected_process_id: u32, identity: ProcessIdentity) -> bool {
    expected_process_id != 0
        && identity.process_id != 0
        && identity.process_id == expected_process_id
}

fn valid_handle_value(handle: *mut core::ffi::c_void) -> bool {
    !handle.is_null() && handle as isize != -1
}

fn classify_wait_status(status: u32) -> WaitObservation {
    use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    match status {
        WAIT_OBJECT_0 => WaitObservation::Signaled,
        WAIT_TIMEOUT => WaitObservation::Timeout,
        _ => WaitObservation::Unknown,
    }
}

fn require_running_own_process(snapshot: ServiceSnapshot) -> Result<(), ObservationRefusal> {
    if !snapshot.own_process || snapshot.state != ServiceState::Running || snapshot.process_id == 0
    {
        return Err(ObservationRefusal::UnsupportedServiceState);
    }
    Ok(())
}

fn poll_with<B: Backend>(
    backend: &mut B,
    observation: &mut OwnerObservation<B::Service, B::Process>,
) -> OwnerPoll {
    match observation.poll_state {
        PollState::Exited => return OwnerPoll::ExitedObserved,
        PollState::Unknown => return OwnerPoll::Unknown,
        PollState::Live => {}
    }
    match backend.poll_process(&mut observation.process) {
        WaitObservation::Timeout => OwnerPoll::RunningObserved,
        WaitObservation::Signaled => {
            observation.poll_state = PollState::Exited;
            OwnerPoll::ExitedObserved
        }
        WaitObservation::Unknown => {
            observation.poll_state = PollState::Unknown;
            OwnerPoll::Unknown
        }
    }
}

struct NativeBackend;

struct NativeManagerHandle(windows_sys::Win32::System::Services::SC_HANDLE);
struct NativeServiceHandle(windows_sys::Win32::System::Services::SC_HANDLE);
struct NativeProcessHandle(windows_sys::Win32::Foundation::HANDLE);

impl Drop for NativeManagerHandle {
    fn drop(&mut self) {
        // SAFETY: this wrapper is constructed only from a non-null successful
        // OpenSCManagerW result and owns that handle exactly once.
        unsafe {
            windows_sys::Win32::System::Services::CloseServiceHandle(self.0);
        }
    }
}

impl Drop for NativeServiceHandle {
    fn drop(&mut self) {
        // SAFETY: this wrapper is constructed only from a non-null successful
        // OpenServiceW result and owns that handle exactly once.
        unsafe {
            windows_sys::Win32::System::Services::CloseServiceHandle(self.0);
        }
    }
}

impl Drop for NativeProcessHandle {
    fn drop(&mut self) {
        // SAFETY: this wrapper is constructed only from a non-null successful
        // OpenProcess result and owns that handle exactly once.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

impl Backend for NativeBackend {
    type Manager = NativeManagerHandle;
    type Service = NativeServiceHandle;
    type Process = NativeProcessHandle;

    fn open_manager(&mut self) -> Result<Self::Manager, ObservationRefusal> {
        use windows_sys::Win32::System::Services::{OpenSCManagerW, SC_MANAGER_CONNECT};
        // SAFETY: null selects the local computer and active database; only
        // SC_MANAGER_CONNECT is requested.
        let handle =
            unsafe { OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT) };
        if !valid_handle_value(handle) {
            Err(ObservationRefusal::Unavailable)
        } else {
            Ok(NativeManagerHandle(handle))
        }
    }

    fn open_service(
        &mut self,
        manager: &mut Self::Manager,
    ) -> Result<Self::Service, ObservationRefusal> {
        use windows_sys::Win32::System::Services::{OpenServiceW, SERVICE_QUERY_STATUS};
        const SERVICE_NAME: [u16; 12] = [
            b'N' as u16,
            b'e' as u16,
            b'x' as u16,
            b't' as u16,
            b'f' as u16,
            b'o' as u16,
            b'G' as u16,
            b'u' as u16,
            b'a' as u16,
            b'r' as u16,
            b'd' as u16,
            0,
        ];
        // SAFETY: manager is a live owned SCM handle, SERVICE_NAME is a fixed
        // NUL-terminated UTF-16 constant, and only query access is requested.
        let handle =
            unsafe { OpenServiceW(manager.0, SERVICE_NAME.as_ptr(), SERVICE_QUERY_STATUS) };
        if !valid_handle_value(handle) {
            Err(ObservationRefusal::Unavailable)
        } else {
            Ok(NativeServiceHandle(handle))
        }
    }

    fn query_service(
        &mut self,
        service: &mut Self::Service,
    ) -> Result<ServiceSnapshot, ObservationRefusal> {
        use windows_sys::Win32::System::Services::{
            QueryServiceStatusEx, SC_STATUS_PROCESS_INFO, SERVICE_STATUS_PROCESS,
            SERVICE_WIN32_OWN_PROCESS,
        };
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut bytes_needed = 0u32;
        // SAFETY: the SDK-defined fixed structure is writable for its exact
        // size; QueryServiceStatusEx fills it on success. bytes_needed is an
        // output only and is intentionally not used as success validation.
        let ok = unsafe {
            QueryServiceStatusEx(
                service.0,
                SC_STATUS_PROCESS_INFO,
                (&mut status as *mut SERVICE_STATUS_PROCESS).cast::<u8>(),
                std::mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut bytes_needed,
            )
        };
        if ok == 0 {
            return Err(ObservationRefusal::Unavailable);
        }
        let state = match status.dwCurrentState {
            windows_sys::Win32::System::Services::SERVICE_RUNNING => ServiceState::Running,
            windows_sys::Win32::System::Services::SERVICE_STOPPED => ServiceState::Stopped,
            windows_sys::Win32::System::Services::SERVICE_START_PENDING => {
                ServiceState::StartPending
            }
            windows_sys::Win32::System::Services::SERVICE_STOP_PENDING => ServiceState::StopPending,
            _ => ServiceState::Other,
        };
        Ok(ServiceSnapshot {
            own_process: status.dwServiceType == SERVICE_WIN32_OWN_PROCESS,
            state,
            process_id: status.dwProcessId,
        })
    }

    fn open_process(&mut self, process_id: u32) -> Result<Self::Process, ObservationRefusal> {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        };
        // SAFETY: only query-limited and synchronize rights are requested;
        // inheritance is disabled. No privilege adjustment is attempted.
        let handle = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                process_id,
            )
        };
        if !valid_handle_value(handle) {
            Err(ObservationRefusal::Unavailable)
        } else {
            Ok(NativeProcessHandle(handle))
        }
    }

    fn process_identity(
        &mut self,
        process: &mut Self::Process,
    ) -> Result<ProcessIdentity, ObservationRefusal> {
        use windows_sys::Win32::{
            Foundation::FILETIME,
            System::Threading::{GetProcessId, GetProcessTimes},
        };
        // SAFETY: process is a live handle returned from OpenProcess; this
        // reads only the PID associated with that same retained process object.
        let process_id = unsafe { GetProcessId(process.0) };
        if process_id == 0 {
            return Err(ObservationRefusal::Unavailable);
        }
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: all outputs point to initialized writable FILETIME values and
        // process is a live retained handle. Only creation time is consumed.
        let ok =
            unsafe { GetProcessTimes(process.0, &mut creation, &mut exit, &mut kernel, &mut user) };
        if ok == 0 {
            return Err(ObservationRefusal::Unavailable);
        }
        Ok(ProcessIdentity {
            process_id,
            _creation_time: (u64::from(creation.dwHighDateTime) << 32)
                | u64::from(creation.dwLowDateTime),
        })
    }

    fn poll_process(&mut self, process: &mut Self::Process) -> WaitObservation {
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: process is a retained handle opened with SYNCHRONIZE. The
        // zero timeout does not block or close the handle.
        classify_wait_status(unsafe { WaitForSingleObject(process.0, 0) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Event {
        OpenManager,
        OpenService,
        QueryService,
        OpenProcess(u32),
        ProcessIdentity,
        Poll,
        DropManager,
        DropService,
        DropProcess,
    }

    #[derive(Default)]
    struct Counts {
        managers: usize,
        services: usize,
        processes: usize,
    }

    struct FakeOwner {
        kind: OwnerKind,
        events: Rc<RefCell<Vec<Event>>>,
        counts: Rc<RefCell<Counts>>,
    }

    #[derive(Clone, Copy)]
    enum OwnerKind {
        Manager,
        Service,
        Process,
    }

    impl Drop for FakeOwner {
        fn drop(&mut self) {
            let mut counts = self.counts.borrow_mut();
            let event = match self.kind {
                OwnerKind::Manager => {
                    counts.managers += 1;
                    Event::DropManager
                }
                OwnerKind::Service => {
                    counts.services += 1;
                    Event::DropService
                }
                OwnerKind::Process => {
                    counts.processes += 1;
                    Event::DropProcess
                }
            };
            self.events.borrow_mut().push(event);
        }
    }

    struct FakeBackend {
        events: Rc<RefCell<Vec<Event>>>,
        counts: Rc<RefCell<Counts>>,
        snapshots: VecDeque<Result<ServiceSnapshot, ObservationRefusal>>,
        open_manager: Result<(), ObservationRefusal>,
        open_service: Result<(), ObservationRefusal>,
        open_process: Result<(), ObservationRefusal>,
        identity: Result<ProcessIdentity, ObservationRefusal>,
        polls: VecDeque<WaitObservation>,
    }

    impl FakeBackend {
        fn new(snapshots: impl IntoIterator<Item = ServiceSnapshot>) -> Self {
            Self {
                events: Rc::new(RefCell::new(Vec::new())),
                counts: Rc::new(RefCell::new(Counts::default())),
                snapshots: snapshots.into_iter().map(Ok).collect(),
                open_manager: Ok(()),
                open_service: Ok(()),
                open_process: Ok(()),
                identity: Ok(ProcessIdentity {
                    process_id: 41,
                    _creation_time: 0x1234_5678,
                }),
                polls: [WaitObservation::Timeout].into_iter().collect(),
            }
        }

        fn owner(&self, kind: OwnerKind) -> FakeOwner {
            FakeOwner {
                kind,
                events: Rc::clone(&self.events),
                counts: Rc::clone(&self.counts),
            }
        }

        fn events(&self) -> Vec<Event> {
            self.events.borrow().clone()
        }
    }

    impl Backend for FakeBackend {
        type Manager = FakeOwner;
        type Service = FakeOwner;
        type Process = FakeOwner;

        fn open_manager(&mut self) -> Result<Self::Manager, ObservationRefusal> {
            self.events.borrow_mut().push(Event::OpenManager);
            self.open_manager?;
            Ok(self.owner(OwnerKind::Manager))
        }

        fn open_service(
            &mut self,
            _manager: &mut Self::Manager,
        ) -> Result<Self::Service, ObservationRefusal> {
            self.events.borrow_mut().push(Event::OpenService);
            self.open_service?;
            Ok(self.owner(OwnerKind::Service))
        }

        fn query_service(
            &mut self,
            _service: &mut Self::Service,
        ) -> Result<ServiceSnapshot, ObservationRefusal> {
            self.events.borrow_mut().push(Event::QueryService);
            self.snapshots
                .pop_front()
                .unwrap_or(Err(ObservationRefusal::Unavailable))
        }

        fn open_process(&mut self, process_id: u32) -> Result<Self::Process, ObservationRefusal> {
            self.events
                .borrow_mut()
                .push(Event::OpenProcess(process_id));
            self.open_process?;
            Ok(self.owner(OwnerKind::Process))
        }

        fn process_identity(
            &mut self,
            _process: &mut Self::Process,
        ) -> Result<ProcessIdentity, ObservationRefusal> {
            self.events.borrow_mut().push(Event::ProcessIdentity);
            self.identity
        }

        fn poll_process(&mut self, _process: &mut Self::Process) -> WaitObservation {
            self.events.borrow_mut().push(Event::Poll);
            self.polls.pop_front().unwrap_or(WaitObservation::Unknown)
        }
    }

    fn running(pid: u32) -> ServiceSnapshot {
        ServiceSnapshot {
            own_process: true,
            state: ServiceState::Running,
            process_id: pid,
        }
    }

    #[test]
    fn stable_owner_is_retained_and_query_order_is_fixed() {
        let mut backend = FakeBackend::new([running(41), running(41)]);
        let observation = observe_with(&mut backend).unwrap();
        assert_eq!(observation._identity.process_id, 41);
        assert_eq!(observation._identity._creation_time, 0x1234_5678);
        assert_eq!(backend.counts.borrow().managers, 1);
        assert_eq!(backend.counts.borrow().services, 0);
        assert_eq!(backend.counts.borrow().processes, 0);
        assert_eq!(
            backend.events(),
            vec![
                Event::OpenManager,
                Event::OpenService,
                Event::DropManager,
                Event::QueryService,
                Event::OpenProcess(41),
                Event::ProcessIdentity,
                Event::QueryService,
                Event::Poll,
            ]
        );
        drop(observation);
        assert_eq!(backend.counts.borrow().services, 1);
        assert_eq!(backend.counts.borrow().processes, 1);
    }

    #[test]
    fn unsupported_initial_states_never_open_a_process() {
        for snapshot in [
            ServiceSnapshot {
                state: ServiceState::Stopped,
                ..running(41)
            },
            ServiceSnapshot {
                state: ServiceState::StartPending,
                ..running(41)
            },
            ServiceSnapshot {
                state: ServiceState::StopPending,
                ..running(41)
            },
            ServiceSnapshot {
                own_process: false,
                ..running(41)
            },
            running(0),
        ] {
            let mut backend = FakeBackend::new([snapshot]);
            assert_eq!(
                observe_with(&mut backend).err(),
                Some(ObservationRefusal::UnsupportedServiceState)
            );
            assert!(!backend
                .events()
                .iter()
                .any(|event| matches!(event, Event::OpenProcess(_))));
            assert_eq!(backend.counts.borrow().managers, 1);
            assert_eq!(backend.counts.borrow().services, 1);
            assert_eq!(backend.counts.borrow().processes, 0);
        }
    }

    #[test]
    fn changed_second_snapshot_closes_acquired_process_and_refuses() {
        let mut backend = FakeBackend::new([running(41), running(42)]);
        assert_eq!(
            observe_with(&mut backend).err(),
            Some(ObservationRefusal::ServiceChanged)
        );
        assert_eq!(backend.counts.borrow().managers, 1);
        assert_eq!(backend.counts.borrow().services, 1);
        assert_eq!(backend.counts.borrow().processes, 1);
        assert_eq!(backend.events().last(), Some(&Event::DropService));
    }

    #[test]
    fn second_snapshot_rejects_nonrunning_or_unsupported_service_states() {
        for snapshot in [
            ServiceSnapshot {
                state: ServiceState::Stopped,
                ..running(41)
            },
            ServiceSnapshot {
                state: ServiceState::StartPending,
                ..running(41)
            },
            ServiceSnapshot {
                state: ServiceState::StopPending,
                ..running(41)
            },
            ServiceSnapshot {
                own_process: false,
                ..running(41)
            },
            running(0),
        ] {
            let mut backend = FakeBackend::new([running(41)]);
            backend.snapshots.push_back(Ok(snapshot));
            assert_eq!(
                observe_with(&mut backend).err(),
                Some(ObservationRefusal::UnsupportedServiceState)
            );
            assert!(!backend.events().contains(&Event::Poll));
            assert_eq!(backend.counts.borrow().services, 1);
            assert_eq!(backend.counts.borrow().processes, 1);
        }
    }

    #[test]
    fn process_identity_must_match_the_scm_snapshot() {
        for identity in [
            ProcessIdentity {
                process_id: 42,
                _creation_time: 0x1234_5678,
            },
            ProcessIdentity {
                process_id: 0,
                _creation_time: 0x1234_5678,
            },
        ] {
            let mut backend = FakeBackend::new([running(41), running(41)]);
            backend.identity = Ok(identity);
            assert_eq!(
                observe_with(&mut backend).err(),
                Some(ObservationRefusal::ServiceChanged)
            );
            assert!(!backend.events().contains(&Event::Poll));
            assert_eq!(backend.counts.borrow().processes, 1);
        }
    }

    #[test]
    fn acquisition_and_query_failures_close_only_acquired_owners() {
        let mut manager_failure = FakeBackend::new([]);
        manager_failure.open_manager = Err(ObservationRefusal::Unavailable);
        assert_eq!(
            observe_with(&mut manager_failure).err(),
            Some(ObservationRefusal::Unavailable)
        );
        assert_eq!(manager_failure.counts.borrow().managers, 0);

        let mut initial_query_failure = FakeBackend::new([]);
        initial_query_failure
            .snapshots
            .push_back(Err(ObservationRefusal::Unavailable));
        assert_eq!(
            observe_with(&mut initial_query_failure).err(),
            Some(ObservationRefusal::Unavailable)
        );
        assert!(!initial_query_failure
            .events()
            .iter()
            .any(|event| matches!(event, Event::OpenProcess(_))));
        assert_eq!(initial_query_failure.counts.borrow().services, 1);

        let mut service_failure = FakeBackend::new([]);
        service_failure.open_service = Err(ObservationRefusal::Unavailable);
        assert_eq!(
            observe_with(&mut service_failure).err(),
            Some(ObservationRefusal::Unavailable)
        );
        assert_eq!(service_failure.counts.borrow().managers, 1);
        assert_eq!(service_failure.counts.borrow().services, 0);

        let mut process_failure = FakeBackend::new([running(41)]);
        process_failure.open_process = Err(ObservationRefusal::Unavailable);
        assert_eq!(
            observe_with(&mut process_failure).err(),
            Some(ObservationRefusal::Unavailable)
        );
        assert_eq!(process_failure.counts.borrow().services, 1);
        assert_eq!(process_failure.counts.borrow().processes, 0);

        let mut identity_failure = FakeBackend::new([running(41)]);
        identity_failure.identity = Err(ObservationRefusal::Unavailable);
        assert_eq!(
            observe_with(&mut identity_failure).err(),
            Some(ObservationRefusal::Unavailable)
        );
        assert_eq!(identity_failure.counts.borrow().processes, 1);
        assert!(!identity_failure.events().contains(&Event::Poll));

        let mut second_query_failure = FakeBackend::new([running(41)]);
        assert_eq!(
            observe_with(&mut second_query_failure).err(),
            Some(ObservationRefusal::Unavailable)
        );
        assert_eq!(second_query_failure.counts.borrow().services, 1);
        assert_eq!(second_query_failure.counts.borrow().processes, 1);
    }

    #[test]
    fn wait_and_handle_values_are_classified_without_native_ownership() {
        use windows_sys::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};

        assert_eq!(
            classify_wait_status(WAIT_OBJECT_0),
            WaitObservation::Signaled
        );
        assert_eq!(classify_wait_status(WAIT_TIMEOUT), WaitObservation::Timeout);
        assert_eq!(classify_wait_status(WAIT_FAILED), WaitObservation::Unknown);
        assert_eq!(classify_wait_status(0x7fff_ffff), WaitObservation::Unknown);

        let mut byte = 0u8;
        assert!(!valid_handle_value(std::ptr::null_mut()));
        assert!(!valid_handle_value((-1isize) as *mut core::ffi::c_void));
        assert!(valid_handle_value((&mut byte as *mut u8).cast()));
    }

    #[test]
    fn already_signaled_or_unknown_process_never_becomes_an_observation() {
        for (poll, expected) in [
            (
                WaitObservation::Signaled,
                ObservationRefusal::ProcessAlreadyExited,
            ),
            (WaitObservation::Unknown, ObservationRefusal::Unknown),
        ] {
            let mut backend = FakeBackend::new([running(41), running(41)]);
            backend.polls = [poll].into_iter().collect();
            assert_eq!(observe_with(&mut backend).err(), Some(expected));
            assert_eq!(backend.counts.borrow().processes, 1);
        }
    }

    #[test]
    fn poll_unknown_and_exit_are_sticky_without_later_native_calls() {
        let mut backend = FakeBackend::new([running(41), running(41)]);
        backend.polls = [WaitObservation::Timeout, WaitObservation::Unknown]
            .into_iter()
            .collect();
        let mut observation = observe_with(&mut backend).unwrap();
        assert_eq!(
            poll_with(&mut backend, &mut observation),
            OwnerPoll::Unknown
        );
        let count = backend.events().len();
        assert_eq!(
            poll_with(&mut backend, &mut observation),
            OwnerPoll::Unknown
        );
        assert_eq!(backend.events().len(), count);

        let mut exited_backend = FakeBackend::new([running(41), running(41)]);
        exited_backend.polls = [WaitObservation::Timeout, WaitObservation::Signaled]
            .into_iter()
            .collect();
        let mut exited = observe_with(&mut exited_backend).unwrap();
        assert_eq!(
            poll_with(&mut exited_backend, &mut exited),
            OwnerPoll::ExitedObserved
        );
        let count = exited_backend.events().len();
        assert_eq!(
            poll_with(&mut exited_backend, &mut exited),
            OwnerPoll::ExitedObserved
        );
        assert_eq!(exited_backend.events().len(), count);
    }
}
