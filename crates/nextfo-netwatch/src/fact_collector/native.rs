//! Native definitions are compiled, never invoked by tests or product callers.
use super::*;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::rc::Rc;
use std::ptr::{self, NonNull};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2Ex, GetIpForwardTable2, MibIfTableNormal, MIB_IF_ROW2, MIB_IF_TABLE2,
    MIB_IPFORWARD_ROW2, MIB_IPFORWARD_TABLE2,
};
use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC};

fn status(rc: u32) -> Result<(), Unknown> {
    match rc {
        0 => Ok(()),
        5 => Err(Unknown::AccessDenied),
        50 => Err(Unknown::Unsupported),
        1168 => Err(Unknown::NoRows),
        _ => Err(Unknown::ApiFailed),
    }
}

fn success_pointer<T>(
    rc: u32,
    ptr: *mut T,
    prior: Option<NonNull<c_void>>,
    release: unsafe fn(*const c_void),
) -> Result<NonNull<T>, Unknown> {
    // S-27: a non-null table pointer written by the API is an owned
    // allocation even when the call reports failure; release it
    // instead of leaking. The one exception is an alias of `prior`:
    // that allocation is already owned elsewhere and must not be
    // freed twice.
    if let Err(error) = status(rc) {
        if let Some(ptr) = NonNull::new(ptr) {
            if prior != Some(ptr.cast()) {
                // SAFETY: API-written non-null table pointer, distinct
                // from the prior owned allocation.
                unsafe { release(ptr.as_ptr().cast()) };
            }
        }
        return Err(error);
    }
    let ptr = NonNull::new(ptr).ok_or(Unknown::Malformed)?;
    if prior == Some(ptr.cast()) {
        return Err(Unknown::Malformed);
    }
    Ok(ptr)
}

fn valid_span<R>(count: usize, offset: usize) -> Result<(), Unknown> {
    count
        .checked_mul(std::mem::size_of::<R>())
        .and_then(|n| n.checked_add(offset))
        .filter(|n| *n <= isize::MAX as usize)
        .map(|_| ())
        .ok_or(Unknown::Malformed)
}

unsafe fn free_mib(ptr: *const c_void) {
    // SAFETY: only successful API-owned tables are passed to this releaser.
    unsafe { FreeMibTable(ptr) };
}

struct Owned<T> {
    ptr: NonNull<T>,
    release: unsafe fn(*const c_void),
    // S-28: !Send/!Sync for real. PhantomData<*mut ()> would not do
    // it (raw pointers are Send+Sync); Rc<()> is neither, so
    // allocation and release stay on the owning caller thread.
    _local: PhantomData<Rc<()>>,
}

impl<T> Owned<T> {
    /// Caller proves pointer/allocator/layout provenance, not a public input API.
    unsafe fn new(ptr: NonNull<T>, release: unsafe fn(*const c_void)) -> Self {
        Self {
            ptr,
            release,
            _local: PhantomData,
        }
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: unique owner, paired allocator, no clone/ownership transfer.
        unsafe { (self.release)(self.ptr.as_ptr().cast()) };
    }
}

struct Interfaces(Owned<MIB_IF_TABLE2>);
struct Routes(Owned<MIB_IPFORWARD_TABLE2>);

impl Rows<InterfaceFact> for Interfaces {
    fn len(&self) -> usize {
        // SAFETY: successful OS allocation (or exact in-memory test fixture).
        unsafe { ptr::addr_of!((*self.0.ptr.as_ptr()).NumEntries).read() as usize }
    }
    fn row(&self, index: usize) -> Result<InterfaceFact, Unknown> {
        if index >= self.len() || self.len() > MAX_INTERFACES {
            return Err(Unknown::OverCap);
        }
        valid_span::<MIB_IF_ROW2>(self.len(), std::mem::offset_of!(MIB_IF_TABLE2, Table))?;
        // SAFETY: API-owned variable table, row count already bounded; addr_of
        // avoids creating a Rust reference to the nominal one-element array.
        let row = unsafe {
            &*ptr::addr_of!((*self.0.ptr.as_ptr()).Table)
                .cast::<MIB_IF_ROW2>()
                .add(index)
        };
        Ok(InterfaceFact {
            identity: Identity {
                luid: unsafe { row.InterfaceLuid.Value },
                index: row.InterfaceIndex,
            },
            if_type: row.Type,
            tunnel_type: row.TunnelType,
            up: row.OperStatus == IfOperStatusUp,
            os_reported_flags: OsReportedFlags::from_bits(
                row.InterfaceAndOperStatusFlags._bitfield,
            ),
        })
    }
}

impl Rows<RouteFact> for Routes {
    fn len(&self) -> usize {
        // SAFETY: same table ownership contract as Interfaces.
        unsafe { ptr::addr_of!((*self.0.ptr.as_ptr()).NumEntries).read() as usize }
    }
    fn row(&self, index: usize) -> Result<RouteFact, Unknown> {
        if index >= self.len() || self.len() > MAX_ROUTES {
            return Err(Unknown::OverCap);
        }
        valid_span::<MIB_IPFORWARD_ROW2>(
            self.len(),
            std::mem::offset_of!(MIB_IPFORWARD_TABLE2, Table),
        )?;
        // SAFETY: success table/count/stride from the generated repr(C) layout.
        let row = unsafe {
            &*ptr::addr_of!((*self.0.ptr.as_ptr()).Table)
                .cast::<MIB_IPFORWARD_ROW2>()
                .add(index)
        };
        // SAFETY: read the discriminator first, then only its matching arm.
        let family = unsafe { row.DestinationPrefix.Prefix.si_family };
        let (family, prefix) = match family {
            AF_INET => {
                let bytes =
                    unsafe { row.DestinationPrefix.Prefix.Ipv4.sin_addr.S_un.S_addr }.to_ne_bytes();
                (
                    Family::V4,
                    project_prefix(&bytes, row.DestinationPrefix.PrefixLength)?,
                )
            }
            AF_INET6 => {
                let bytes = unsafe { row.DestinationPrefix.Prefix.Ipv6.sin6_addr.u.Byte };
                (
                    Family::V6,
                    project_prefix(&bytes, row.DestinationPrefix.PrefixLength)?,
                )
            }
            _ => return Err(Unknown::Malformed),
        };
        // Names, GUID/MAC, NextHop, DNS and raw prefix bytes never enter facts.
        Ok(RouteFact {
            identity: Identity {
                luid: unsafe { row.InterfaceLuid.Value },
                index: row.InterfaceIndex,
            },
            family,
            prefix,
            route_metric: row.Metric,
        })
    }
}

#[derive(Default)]
struct NativeApi {
    interface_allocation: Option<NonNull<c_void>>,
}

impl Api for NativeApi {
    type Interfaces = Interfaces;
    type Routes = Routes;
    fn interfaces(&mut self) -> Result<Interfaces, Unknown> {
        let mut ptr = ptr::null_mut();
        // SAFETY: fixed read-only query, valid output pointer, no borrowed table.
        let rc = unsafe { GetIfTable2Ex(MibIfTableNormal, &mut ptr) };
        // Process captured rc before any other API/logging or ownership transfer.
        let ptr = success_pointer(rc, ptr, None, free_mib)?;
        self.interface_allocation = Some(ptr.cast());
        // SAFETY: successful nonnull result transfers one API-owned allocation.
        Ok(Interfaces(unsafe { Owned::new(ptr, free_mib) }))
    }
    fn routes(&mut self) -> Result<Routes, Unknown> {
        let mut ptr = ptr::null_mut();
        // SAFETY: fixed AF_UNSPEC read-only query, valid output pointer.
        let rc = unsafe { GetIpForwardTable2(AF_UNSPEC, &mut ptr) };
        // An aliased allocation is malformed, never create two owners for it.
        let ptr = success_pointer(rc, ptr, self.interface_allocation, free_mib)?;
        // SAFETY: distinct successful nonnull API allocation.
        Ok(Routes(unsafe { Owned::new(ptr, free_mib) }))
    }
}

/// Deliberately no consumer/reexport; no deadline, generation or path claim.
fn collect_native() -> Result<Facts, Unknown> {
    collect(&mut NativeApi::default())
}

#[cfg(test)]
mod tests;
