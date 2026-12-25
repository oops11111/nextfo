//! Windows glue: adapter enumeration and change-notification registration.
//!
//! Enumeration is read-only; registration only installs callbacks, whose
//! ownership is explicit through successful cancellation and shutdown.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS, HANDLE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, GetAdaptersAddresses, NotifyIpInterfaceChange,
    NotifyUnicastIpAddressChange, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
    GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH, MIB_IPINTERFACE_ROW, MIB_NOTIFICATION_TYPE,
    MIB_UNICASTIPADDRESS_ROW,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKET_ADDRESS};

use crate::change_context::CallbackContext;
pub use crate::change_context::ChangeCallback;
use crate::lan::AdapterInfo;

/// Lists all adapters (read-only `GetAdaptersAddresses`).
pub fn enumerate_adapters() -> io::Result<Vec<AdapterInfo>> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    for _ in 0..4 {
        // u64 storage keeps the buffer 8-byte aligned for the structs.
        let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
        let head = buf.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `head` points to `size` writable bytes.
        let rc = unsafe {
            GetAdaptersAddresses(u32::from(AF_UNSPEC), flags, ptr::null(), head, &mut size)
        };
        if rc == ERROR_BUFFER_OVERFLOW {
            continue;
        }
        if rc != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        let mut out = Vec::new();
        let mut cur = head as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            // SAFETY: linked list written by GetAdaptersAddresses inside `buf`.
            let a = unsafe { &*cur };
            out.push(AdapterInfo {
                // SAFETY: the union's struct arm is always valid here.
                if_index: unsafe { a.Anonymous1.Anonymous.IfIndex },
                friendly_name: wide(a.FriendlyName),
                description: wide(a.Description),
                if_type: a.IfType,
                oper_up: a.OperStatus == IfOperStatusUp,
                tunnel_type: a.TunnelType,
                addresses: unicast(a),
            });
            cur = a.Next;
        }
        return Ok(out);
    }
    Err(io::Error::from_raw_os_error(ERROR_BUFFER_OVERFLOW as i32))
}

fn wide(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    // SAFETY: NUL-terminated wide string owned by the adapter buffer.
    unsafe {
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
    }
}

fn unicast(a: &IP_ADAPTER_ADDRESSES_LH) -> Vec<(IpAddr, u8)> {
    let mut out = Vec::new();
    let mut u = a.FirstUnicastAddress;
    while !u.is_null() {
        // SAFETY: linked list inside the adapter buffer.
        let row = unsafe { &*u };
        if let Some(ip) = sockaddr_ip(&row.Address) {
            out.push((ip, row.OnLinkPrefixLength));
        }
        u = row.Next;
    }
    out
}

fn sockaddr_ip(s: &SOCKET_ADDRESS) -> Option<IpAddr> {
    if s.lpSockaddr.is_null() {
        return None;
    }
    let len = usize::try_from(s.iSockaddrLength).ok()?;
    // SAFETY: `lpSockaddr` points to `len` bytes of a SOCKADDR_*.
    let bytes = unsafe { std::slice::from_raw_parts(s.lpSockaddr.cast::<u8>(), len) };
    if bytes.len() < 2 {
        return None;
    }
    let family = u16::from_ne_bytes([bytes[0], bytes[1]]);
    if family == AF_INET && bytes.len() >= 8 {
        Some(IpAddr::V4(Ipv4Addr::new(
            bytes[4], bytes[5], bytes[6], bytes[7],
        )))
    } else if family == AF_INET6 && bytes.len() >= 24 {
        let mut o = [0u8; 16];
        o.copy_from_slice(&bytes[8..24]);
        Some(IpAddr::V6(Ipv6Addr::from(o)))
    } else {
        None
    }
}

/// Registered `NotifyIpInterfaceChange` + `NotifyUnicastIpAddressChange`
/// notifications. The callback is freed only after every registration has
/// been explicitly cancelled successfully.
pub struct ChangeNotifier {
    owner: NotificationOwner<HANDLE, Box<CallbackContext>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CancelState {
    Active,
    Cancelled,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Registration<H> {
    handle: H,
    state: CancelState,
}

/// In-memory registration owner. It has no Drop implementation so the
/// cancellation policy can be tested with fake handles and status codes.
struct NotificationOwner<H, T> {
    registrations: Vec<Registration<H>>,
    context: Option<T>,
}

impl<H: Copy, T> NotificationOwner<H, T> {
    fn new(context: T) -> Self {
        Self {
            registrations: Vec::new(),
            context: Some(context),
        }
    }

    fn record_registration(
        &mut self,
        handle: H,
        handle_returned: bool,
        result: u32,
    ) -> Result<(), u32> {
        // S-29: only an actually-returned handle is recorded. Success
        // with no handle is an error with nothing to cancel; recording
        // the null handle would wedge shutdown on cancelling it.
        if handle_returned {
            self.registrations.push(Registration {
                handle,
                state: CancelState::Active,
            });
        }
        if result != ERROR_SUCCESS {
            return Err(result);
        }
        if !handle_returned {
            return Err(windows_sys::Win32::Foundation::ERROR_INVALID_HANDLE);
        }
        Ok(())
    }

    fn shutdown_once(&mut self, mut cancel: impl FnMut(H) -> u32) -> bool {
        for registration in &mut self.registrations {
            if registration.state != CancelState::Active {
                continue;
            }
            registration.state = CancelState::Failed;
            if cancel(registration.handle) == ERROR_SUCCESS {
                registration.state = CancelState::Cancelled;
            }
        }
        let quiescent = self
            .registrations
            .iter()
            .all(|registration| registration.state == CancelState::Cancelled);
        if quiescent {
            self.context.take();
        }
        quiescent
    }
}

/// Registration can fail after one or more handles have already been
/// returned. In that case `owner` must remain alive until normal shutdown.
/// G-32: a partial owner is enabled, so the surviving registration
/// still delivers events (degraded coverage, not silent loss).
///
/// S-29 recovery contract: cancellation is attempted once per
/// registration and never retried (a failed `CancelMibChangeNotify2`
/// leaves callback lifetime unproven, so freeing the context would
/// risk use-after-free). If cancellation fails, the owner parks in
/// Drop and the only recovery is process teardown — callers must
/// keep the owner, surface the failure, and restart the process
/// rather than dropping it and continuing.
#[must_use = "a failed registration may still own live notifications; keep the owner"]
pub struct RegisterFailure {
    pub error: io::Error,
    pub owner: Option<ChangeNotifier>,
}

fn registration_failure(owner: ChangeNotifier, code: u32) -> RegisterFailure {
    let owner = if owner.owner.registrations.is_empty() {
        drop(owner);
        None
    } else {
        // G-32: partial registration must not lose events forever.
        // The context was never enabled, so the surviving
        // registration's events latched in `pending` and were never
        // delivered for the life of the process. Enable it: the
        // surviving source now delivers (and replays the latched
        // event once). Coverage is degraded — the failed source is
        // still missing and callers still see the failure — but it
        // is no longer silently deaf.
        if let Some(context) = owner.owner.context.as_deref() {
            context.enable();
        }
        Some(owner)
    };
    RegisterFailure {
        error: io::Error::from_raw_os_error(code as i32),
        owner,
    }
}

// SAFETY: notification handles may move between threads; the callback object
// is Send + Sync and remains owned until each registration is cancelled.
unsafe impl Send for ChangeNotifier {}

unsafe extern "system" fn on_interface(
    ctx: *const core::ffi::c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: `ctx` is the boxed callback context, alive until all registrations
    // are cancelled.
    if let Some(context) = unsafe { ctx.cast::<CallbackContext>().as_ref() } {
        context.dispatch();
    }
}

unsafe extern "system" fn on_address(
    ctx: *const core::ffi::c_void,
    _row: *const MIB_UNICASTIPADDRESS_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: as in `on_interface`.
    if let Some(context) = unsafe { ctx.cast::<CallbackContext>().as_ref() } {
        context.dispatch();
    }
}

impl ChangeNotifier {
    /// Registers both notifications for IPv4 and IPv6. Read-only: no
    /// system state changes. Not used by the default tests. Events that
    /// fire between the two registrations are latched and replayed as one
    /// coalesced callback once registration completes (S-20).
    pub fn register(callback: ChangeCallback) -> Result<Self, RegisterFailure> {
        let mut me = ChangeNotifier {
            owner: NotificationOwner::new(Box::new(CallbackContext::new(callback))),
        };
        let ctx = me
            .owner
            .context
            .as_deref()
            .expect("callback context is present") as *const _
            as *const core::ffi::c_void;
        let mut h: HANDLE = ptr::null_mut();
        // SAFETY: valid callback and context; `h` receives the handle.
        let rc = unsafe {
            NotifyIpInterfaceChange(
                AF_UNSPEC,
                Some(on_interface),
                ctx as *const _,
                false,
                &mut h,
            )
        };
        if let Err(code) = me.owner.record_registration(h, !h.is_null(), rc) {
            return Err(registration_failure(me, code));
        }
        let mut h2: HANDLE = ptr::null_mut();
        // SAFETY: as above.
        let rc = unsafe {
            NotifyUnicastIpAddressChange(
                AF_UNSPEC,
                Some(on_address),
                ctx as *const _,
                false,
                &mut h2,
            )
        };
        if let Err(code) = me.owner.record_registration(h2, !h2.is_null(), rc) {
            return Err(registration_failure(me, code));
        }
        me.owner
            .context
            .as_deref()
            .expect("callback context is present")
            .enable();
        Ok(me)
    }

    /// Make one cancellation attempt for each registration not previously
    /// attempted. On failure the owner remains alive and non-quiescent;
    /// see the recovery contract on [`RegisterFailure`] (S-29): do not
    /// drop a non-quiescent owner and continue — restart the process.
    pub fn shutdown_once(&mut self) -> bool {
        if let Some(context) = self.owner.context.as_deref() {
            context.disable();
        }
        self.owner
            .shutdown_once(|handle| unsafe { CancelMibChangeNotify2(handle) })
    }
}

impl Drop for ChangeNotifier {
    fn drop(&mut self) {
        if self.shutdown_once() {
            return;
        }
        // Cancellation failed or was previously unresolved. Park while this
        // owner and its callback context remain live. `park` may wake
        // spuriously, so loop without retrying any native cancellation.
        loop {
            std::thread::park();
        }
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[test]
    fn partial_registration_returns_owner_and_releases_context_after_success() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        struct DropMarker(Arc<AtomicUsize>);
        impl Drop for DropMarker {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let drops = Arc::new(AtomicUsize::new(0));
        let delivered = Arc::new(AtomicUsize::new(0));
        let marker = DropMarker(Arc::clone(&drops));
        let delivered_in_callback = Arc::clone(&delivered);
        let context: ChangeCallback = Box::new(move || {
            let _ = &marker;
            delivered_in_callback.fetch_add(1, Ordering::SeqCst);
        });
        let mut me = ChangeNotifier {
            owner: NotificationOwner::new(Box::new(CallbackContext::new(context))),
        };
        assert!(me
            .owner
            .record_registration(1usize as HANDLE, true, ERROR_SUCCESS)
            .is_ok());
        let failure = me.owner.record_registration(
            ptr::null_mut(),
            false,
            windows_sys::Win32::Foundation::ERROR_INVALID_PARAMETER,
        );
        assert!(failure.is_err());
        me.owner
            .context
            .as_deref()
            .expect("partial owner retains callback context")
            .dispatch();
        assert_eq!(delivered.load(Ordering::SeqCst), 0);
        let failure = registration_failure(me, 87);
        let mut owner = failure.owner.expect("partial registration retains owner");
        // G-32: the latched event replays once when the partial owner
        // is enabled, and the surviving source keeps delivering.
        assert_eq!(delivered.load(Ordering::SeqCst), 1);
        owner
            .owner
            .context
            .as_deref()
            .expect("partial owner retains callback context")
            .dispatch();
        assert_eq!(delivered.load(Ordering::SeqCst), 2);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        let mut calls = Vec::new();
        let complete = owner.owner.shutdown_once(|handle| {
            calls.push(handle as usize);
            ERROR_SUCCESS
        });
        assert!(complete);
        assert_eq!(calls, [1]);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
        drop(owner);
        assert_eq!(
            drops.load(Ordering::SeqCst),
            1,
            "context drops exactly once"
        );
    }

    #[test]
    fn callback_dispatch_is_enabled_only_after_complete_registration() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let delivered = Arc::new(AtomicUsize::new(0));
        let delivered_in_callback = Arc::clone(&delivered);
        let callback: ChangeCallback = Box::new(move || {
            delivered_in_callback.fetch_add(1, Ordering::SeqCst);
        });
        let mut owner = NotificationOwner::new(Box::new(CallbackContext::new(callback)));
        assert!(owner
            .record_registration(1usize as HANDLE, true, ERROR_SUCCESS)
            .is_ok());
        assert!(owner
            .record_registration(2usize as HANDLE, true, ERROR_SUCCESS)
            .is_ok());
        owner
            .context
            .as_deref()
            .expect("complete owner retains callback context")
            .enable();
        owner
            .context
            .as_deref()
            .expect("complete owner retains callback context")
            .dispatch();
        assert_eq!(delivered.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn s29_success_without_handle_records_nothing_to_cancel() {
        let mut core: NotificationOwner<HANDLE, _> =
            NotificationOwner::new(Box::new(CallbackContext::new(Box::new(|| {}))));
        assert!(core
            .record_registration(ptr::null_mut(), false, ERROR_SUCCESS)
            .is_err());
        assert!(core.registrations.is_empty());
        // Nothing recorded: shutdown is trivially quiescent.
        assert!(core.shutdown_once(|_| panic!("no handle may be cancelled")));
    }

    #[test]
    fn failed_cancellation_retains_context_and_does_not_retry() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        struct DropMarker(Arc<AtomicUsize>);
        impl Drop for DropMarker {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let drops = Arc::new(AtomicUsize::new(0));
        let marker = DropMarker(Arc::clone(&drops));
        let context: ChangeCallback = Box::new(move || {
            let _ = &marker;
        });
        let mut core = NotificationOwner::new(Box::new(CallbackContext::new_enabled(context)));
        assert!(core
            .record_registration(1usize, true, ERROR_SUCCESS)
            .is_ok());
        let mut calls = 0;
        assert!(!core.shutdown_once(|_| {
            calls += 1;
            5
        }));
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert!(!core.shutdown_once(|_| {
            calls += 1;
            ERROR_SUCCESS
        }));
        assert_eq!(calls, 1);
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert!(core.context.is_some());
    }
}
