//! Cancellable WinSock resolution. No domain or provider error leaves this API.
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use nextfo_core::operation::{OperationContext, OperationFailure};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::Networking::WinSock::*;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::OVERLAPPED;

pub const DNS_BUDGET: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveFailure {
    Cancelled,
    Deadline,
    Failed,
}
impl std::fmt::Display for ResolveFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Cancelled => "DNS resolution cancelled",
            Self::Deadline => "DNS resolution deadline exceeded",
            Self::Failed => "DNS resolution failed",
        })
    }
}
impl From<OperationFailure> for ResolveFailure {
    fn from(value: OperationFailure) -> Self {
        match value {
            OperationFailure::Cancelled => Self::Cancelled,
            OperationFailure::Deadline => Self::Deadline,
        }
    }
}

pub fn resolve(host: &str) -> Result<Vec<IpAddr>, ResolveFailure> {
    resolve_with_context(host, &crate::windows_helper::current_context())
}

pub fn resolve_with_context(
    host: &str,
    context: &OperationContext,
) -> Result<Vec<IpAddr>, ResolveFailure> {
    context.remaining().map_err(ResolveFailure::from)?;
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }
    if host.is_empty() || host.contains('\0') || host.len() > 253 {
        return Err(ResolveFailure::Failed);
    }
    let deadline = context.deadline().min(Instant::now() + DNS_BUDGET);
    let mut lookup = NativeLookup::start(host, false)?;
    drive(&mut lookup.0, context, deadline)
}

trait Lookup {
    fn ready(&mut self) -> bool;
    fn result(&self) -> Result<Vec<IpAddr>, ResolveFailure>;
    fn cancel(&mut self);
    fn wait(&mut self, duration: Duration);
}

/// Shared normal/unwind lifecycle, exercised with injected completions too.
struct LookupOwner<L: Lookup>(L);
impl<L: Lookup> Drop for LookupOwner<L> {
    fn drop(&mut self) {
        self.0.cancel();
        while !self.0.ready() {
            self.0.wait(Duration::from_millis(10));
        }
        // Backend/result/event/WSA references may only be released after this.
    }
}

fn drive(
    lookup: &mut dyn Lookup,
    context: &OperationContext,
    deadline: Instant,
) -> Result<Vec<IpAddr>, ResolveFailure> {
    let mut cancelled = None;
    loop {
        // Cancellation wins over results observed after the operation expired.
        if cancelled.is_none() {
            cancelled = context.remaining().err().map(ResolveFailure::from);
            if cancelled.is_none() && Instant::now() >= deadline {
                cancelled = Some(ResolveFailure::Deadline);
            }
            if cancelled.is_some() {
                lookup.cancel();
            }
        }
        if lookup.ready() {
            return cancelled.map_or_else(|| lookup.result(), Err);
        }
        // Even after cancellation, wait for actual completion before release.
        let wait = if cancelled.is_some() {
            Duration::from_millis(10)
        } else {
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(10))
        };
        lookup.wait(wait);
    }
}

struct Winsock;
impl Winsock {
    fn start() -> Result<Self, ResolveFailure> {
        let mut data: WSADATA = unsafe { zeroed() };
        if unsafe { WSAStartup(0x0202, &mut data) } != 0 {
            return Err(ResolveFailure::Failed);
        }
        Ok(Self)
    }
}
impl Drop for Winsock {
    fn drop(&mut self) {
        unsafe {
            WSACleanup();
        }
    }
}
struct Event(HANDLE);
impl Drop for Event {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// This allocation is stable from issue through completion/cancel drain. All
/// pointers handed to WinSock refer to fields or buffers owned here.
struct Storage {
    host: Vec<u16>,
    hints: ADDRINFOEXW,
    result: *mut ADDRINFOEXW,
    overlapped: OVERLAPPED,
    cancel_handle: HANDLE,
}

/// After issue, WinSock may write ppResult/OVERLAPPED through its pointers.
/// Keep only a raw allocation owner, with no Box/&mut Storage or references
/// to OS-written fields during that interval. LookupOwner drains first;
/// NativeLookup then frees results and only afterwards reconstructs this Box.
struct RawStorage(*mut Storage);
impl Drop for RawStorage {
    fn drop(&mut self) {
        // SAFETY: only owned by NativeLookup, whose enclosing LookupOwner has
        // completed cancellation/drain before backend destruction.
        unsafe {
            drop(Box::from_raw(self.0));
        }
    }
}
struct NativeLookup {
    storage: RawStorage,
    event: Event,
    _winsock: Winsock,
    pending: bool,
    status: i32,
    cancel_requested: bool,
}

impl NativeLookup {
    fn start(host: &str, numeric_only: bool) -> Result<LookupOwner<Self>, ResolveFailure> {
        let winsock = Winsock::start()?;
        let raw = unsafe { CreateEventW(null(), 1, 0, null()) };
        if raw.is_null() {
            return Err(ResolveFailure::Failed);
        }
        let event = Event(raw);
        let mut hints: ADDRINFOEXW = unsafe { zeroed() };
        hints.ai_family = AF_UNSPEC as i32;
        hints.ai_socktype = SOCK_STREAM;
        hints.ai_flags = if numeric_only {
            AI_NUMERICHOST as i32
        } else {
            0
        };
        let mut storage = Box::new(Storage {
            host: host.encode_utf16().chain(Some(0)).collect(),
            hints,
            result: null_mut(),
            overlapped: unsafe { zeroed() },
            cancel_handle: null_mut(),
        });
        storage.overlapped.hEvent = event.0;
        let host_ptr = storage.host.as_ptr();
        let storage = RawStorage(Box::into_raw(storage));
        // Own the result pointer and every argument before issuing any async work.
        let mut owner = LookupOwner(Self {
            storage,
            event,
            _winsock: winsock,
            pending: false,
            status: 0,
            cancel_requested: false,
        });
        unsafe {
            let s = owner.0.storage.0;
            owner.0.status = GetAddrInfoExW(
                host_ptr,
                null(),
                NS_DNS,
                null(),
                std::ptr::addr_of!((*s).hints),
                std::ptr::addr_of_mut!((*s).result),
                null(),
                std::ptr::addr_of_mut!((*s).overlapped),
                None,
                std::ptr::addr_of_mut!((*s).cancel_handle),
            );
        }
        owner.0.pending = owner.0.status == WSA_IO_PENDING;
        Ok(owner)
    }

    fn addresses(&self) -> Result<Vec<IpAddr>, ResolveFailure> {
        if self.status != 0 {
            return Err(ResolveFailure::Failed);
        }
        let mut values = Vec::new();
        let mut entry = unsafe { (*self.storage.0).result };
        // SAFETY: only called after WinSock completion. The list stays owned
        // until Drop and each sockaddr length is checked before casting.
        unsafe {
            while let Some(info) = entry.as_ref() {
                if !info.ai_addr.is_null() {
                    if info.ai_family == AF_INET as i32
                        && info.ai_addrlen >= size_of::<SOCKADDR_IN>()
                    {
                        let address = &*info.ai_addr.cast::<SOCKADDR_IN>();
                        values.push(IpAddr::V4(Ipv4Addr::from(
                            address.sin_addr.S_un.S_addr.to_ne_bytes(),
                        )));
                    } else if info.ai_family == AF_INET6 as i32
                        && info.ai_addrlen >= size_of::<SOCKADDR_IN6>()
                    {
                        let address = &*info.ai_addr.cast::<SOCKADDR_IN6>();
                        values.push(IpAddr::V6(Ipv6Addr::from(address.sin6_addr.u.Byte)));
                    }
                }
                entry = info.ai_next;
            }
        }
        values.sort();
        values.dedup();
        if values.is_empty() {
            Err(ResolveFailure::Failed)
        } else {
            Ok(values)
        }
    }
}

impl Lookup for NativeLookup {
    fn ready(&mut self) -> bool {
        if self.pending {
            if unsafe { WaitForSingleObject(self.event.0, 0) } != WAIT_OBJECT_0 {
                return false;
            }
            // WinSock completion API, deliberately not file GetOverlappedResult.
            let status = unsafe {
                GetAddrInfoExOverlappedResult(std::ptr::addr_of!((*self.storage.0).overlapped))
            };
            if status == WSA_IO_INCOMPLETE {
                return false;
            }
            self.status = status;
            self.pending = false;
        }
        true
    }
    fn result(&self) -> Result<Vec<IpAddr>, ResolveFailure> {
        self.addresses()
    }
    fn cancel(&mut self) {
        if self.pending && !self.cancel_requested {
            self.cancel_requested = true;
            // Opaque lookup cancellation token is NOT a kernel handle. Never
            // CloseHandle it, even when cancellation races with completion.
            if !unsafe { (*self.storage.0).cancel_handle }.is_null() {
                unsafe {
                    GetAddrInfoExCancel(std::ptr::addr_of!((*self.storage.0).cancel_handle));
                }
            }
        }
    }
    fn wait(&mut self, duration: Duration) {
        unsafe {
            WaitForSingleObject(self.event.0, duration.as_millis().clamp(1, 10) as u32);
        }
    }
}

impl Drop for NativeLookup {
    fn drop(&mut self) {
        debug_assert!(
            !self.pending,
            "LookupOwner must drain before releasing its backend"
        );
        unsafe {
            if !(*self.storage.0).result.is_null() {
                FreeAddrInfoExW((*self.storage.0).result);
                (*self.storage.0).result = null_mut();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    struct FakeLookup {
        pending_waits: usize,
        complete: bool,
        cancelled: bool,
        log: Rc<RefCell<Vec<&'static str>>>,
    }
    impl Lookup for FakeLookup {
        fn ready(&mut self) -> bool {
            if self.pending_waits == 0 && !self.complete {
                self.complete = true;
                self.log.borrow_mut().push("complete");
            }
            self.complete
        }
        fn result(&self) -> Result<Vec<IpAddr>, ResolveFailure> {
            assert!(self.complete);
            Ok(vec!["192.0.2.1".parse().unwrap()])
        }
        fn cancel(&mut self) {
            if !self.complete && !self.cancelled {
                self.cancelled = true;
                self.log.borrow_mut().push("cancel");
            }
        }
        fn wait(&mut self, _: Duration) {
            self.log.borrow_mut().push("wait");
            self.pending_waits = self.pending_waits.saturating_sub(1);
        }
    }
    impl Drop for FakeLookup {
        fn drop(&mut self) {
            assert!(self.complete, "buffers must survive through completion");
            self.log.borrow_mut().push("free");
        }
    }
    fn fake(log: Rc<RefCell<Vec<&'static str>>>) -> LookupOwner<FakeLookup> {
        LookupOwner(FakeLookup {
            pending_waits: 2,
            complete: false,
            cancelled: false,
            log,
        })
    }
    fn context() -> OperationContext {
        OperationContext::with_budget(Duration::from_secs(1), Arc::new(|| false))
    }

    #[test]
    fn literals_are_local_and_still_require_a_live_budget() {
        let live = context();
        for host in ["192.0.2.1", "2001:db8::1"] {
            assert_eq!(
                resolve_with_context(host, &live),
                Ok(vec![host.parse().unwrap()])
            );
            let cancelled =
                OperationContext::with_budget(Duration::from_secs(1), Arc::new(|| true));
            assert_eq!(
                resolve_with_context(host, &cancelled),
                Err(ResolveFailure::Cancelled)
            );
            let expired = OperationContext::with_budget(Duration::ZERO, Arc::new(|| false));
            assert_eq!(
                resolve_with_context(host, &expired),
                Err(ResolveFailure::Deadline)
            );
        }
        for host in ["", "nul\0fixture"] {
            assert_eq!(
                resolve_with_context(host, &live),
                Err(ResolveFailure::Failed)
            );
        }
    }

    #[test]
    fn injected_success_completes_before_freeing() {
        let log = Rc::new(RefCell::new(Vec::new()));
        {
            let mut owner = fake(log.clone());
            let context = context();
            assert_eq!(
                drive(&mut owner.0, &context, context.deadline()),
                Ok(vec!["192.0.2.1".parse().unwrap()])
            );
            assert!(!log.borrow().contains(&"free"));
        }
        assert_eq!(*log.borrow(), ["wait", "wait", "complete", "free"]);
    }

    #[test]
    fn injected_cancel_and_deadline_drain_even_when_cancel_is_not_immediate() {
        for cancelled in [false, true] {
            let log = Rc::new(RefCell::new(Vec::new()));
            {
                let mut owner = fake(log.clone());
                let context =
                    OperationContext::with_budget(Duration::ZERO, Arc::new(move || cancelled));
                assert_eq!(
                    drive(&mut owner.0, &context, context.deadline()),
                    Err(if cancelled {
                        ResolveFailure::Cancelled
                    } else {
                        ResolveFailure::Deadline
                    })
                );
            }
            assert_eq!(
                *log.borrow(),
                ["cancel", "wait", "wait", "complete", "free"]
            );
        }
    }

    #[test]
    fn cancellation_wins_a_completion_race_and_stage_deadline_does_not_reset() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut owner = fake(log.clone());
        owner.0.pending_waits = 0;
        let context = context();
        assert_eq!(
            drive(&mut owner.0, &context, Instant::now()),
            Err(ResolveFailure::Deadline)
        );
        assert_eq!(*log.borrow(), ["cancel", "complete"]);
    }

    #[test]
    fn callback_panic_uses_the_same_owner_drain_before_backend_release() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut owner = fake(log.clone());
            let context = OperationContext::with_budget(
                Duration::from_secs(1),
                Arc::new(|| panic!("synthetic cancellation panic")),
            );
            let _ = drive(&mut owner.0, &context, context.deadline());
        }));
        assert!(result.is_err());
        assert_eq!(
            *log.borrow(),
            ["cancel", "wait", "wait", "complete", "free"]
        );
    }

    #[test]
    #[ignore = "explicit local WinSock AI_NUMERICHOST only; no domain DNS query"]
    fn native_numeric_only_balances_winsock_and_decodes_both_families() {
        for _ in 0..10 {
            for host in ["192.0.2.1", "2001:db8::1"] {
                let mut owner = NativeLookup::start(host, true).unwrap();
                let context = context();
                assert_eq!(
                    drive(&mut owner.0, &context, context.deadline()).unwrap(),
                    vec![host.parse::<IpAddr>().unwrap()]
                );
                assert!(!owner.0.pending);
            }
        }
    }
}
