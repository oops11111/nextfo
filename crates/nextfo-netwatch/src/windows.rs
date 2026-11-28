//! Windows glue: adapter enumeration and change-notification registration.
//!
//! Neither function is called by the default test suite. Enumeration is
//! read-only; registration only installs a callback (no system change) and
//! is used by the service at run time.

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

/// Callback invoked (from a system thread pool thread) on any interface or
/// unicast address change. Must be cheap and must not block.
pub type ChangeCallback = Box<dyn Fn() + Send + Sync + 'static>;

/// Registered `NotifyIpInterfaceChange` + `NotifyUnicastIpAddressChange`
/// notifications. Dropping it cancels both (`CancelMibChangeNotify2`, which
/// waits for in-flight callbacks) before the callback is freed.
pub struct ChangeNotifier {
    handles: Vec<HANDLE>,
    ctx: *mut ChangeCallback,
}

// SAFETY: the handles are only used in Drop; the context is Send + Sync.
unsafe impl Send for ChangeNotifier {}

unsafe extern "system" fn on_interface(
    ctx: *const core::ffi::c_void,
    _row: *const MIB_IPINTERFACE_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: `ctx` is the boxed callback, alive until all registrations
    // are cancelled.
    if let Some(cb) = unsafe { ctx.cast::<ChangeCallback>().as_ref() } {
        cb();
    }
}

unsafe extern "system" fn on_address(
    ctx: *const core::ffi::c_void,
    _row: *const MIB_UNICASTIPADDRESS_ROW,
    _kind: MIB_NOTIFICATION_TYPE,
) {
    // SAFETY: as in `on_interface`.
    if let Some(cb) = unsafe { ctx.cast::<ChangeCallback>().as_ref() } {
        cb();
    }
}

impl ChangeNotifier {
    /// Registers both notifications for IPv4 and IPv6. Read-only: no
    /// system state changes. Not used by the default tests.
    pub fn register(callback: ChangeCallback) -> io::Result<Self> {
        let ctx = Box::into_raw(Box::new(callback));
        let mut me = ChangeNotifier {
            handles: Vec::new(),
            ctx,
        };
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
        if rc != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        me.handles.push(h);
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
        if rc != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        me.handles.push(h2);
        Ok(me)
    }
}

impl Drop for ChangeNotifier {
    fn drop(&mut self) {
        for h in self.handles.drain(..) {
            // SAFETY: handle returned by a successful registration.
            unsafe {
                CancelMibChangeNotify2(h);
            }
        }
        // SAFETY: all registrations are cancelled; no callback can run.
        drop(unsafe { Box::from_raw(self.ctx) });
    }
}
