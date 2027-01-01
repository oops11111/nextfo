//! Display-only snapshots. The authenticated status pipe issues a random
//! per-process object name. No command or secret is accepted through this page.
use super::pipe::SecurityDescriptor;
use crate::diagnostics::{DiagnosticReport, InstanceId};
use crate::protocol::{Response, StatusReport};
use std::{
    io,
    mem::size_of,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null_mut,
    sync::atomic::{AtomicU32, Ordering::SeqCst},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        GetLastError, LocalFree, SetLastError, ERROR_ALREADY_EXISTS, HANDLE, INVALID_HANDLE_VALUE,
    },
    Security::{
        Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT},
        IsWellKnownSid, WinLocalSystemSid, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES,
    },
    System::{
        Memory::*,
        SystemInformation::GetTickCount64,
        Threading::{CreateEventW, OpenEventW, SetEvent, WaitForSingleObject},
    },
};
const MAP_ACL: &str = "O:SYD:P(A;;GA;;;SY)(A;;0x00020004;;;IU)(A;;0x00020004;;;BA)";
const EVENT_ACL: &str = "O:SYD:P(A;;GA;;;SY)(A;;0x00120000;;;IU)(A;;0x00120000;;;BA)";
const VERSION: u32 = 1;
const MAX: usize = 2048;
const TTL: u64 = 2200;
fn now() -> u64 {
    unsafe { GetTickCount64() }
}
fn owned(h: HANDLE) -> io::Result<OwnedHandle> {
    if h.is_null() {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: successful create/open transfers exactly one handle.
        Ok(unsafe { OwnedHandle::from_raw_handle(h) })
    }
}
fn unique(h: HANDLE) -> io::Result<OwnedHandle> {
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let h = owned(h)?;
    if exists {
        Err(io::ErrorKind::AlreadyExists.into())
    } else {
        Ok(h)
    }
}
fn check_system(h: &OwnedHandle) -> io::Result<()> {
    let mut owner = null_mut();
    let mut sd = null_mut();
    // SAFETY: owner borrows the returned descriptor until LocalFree.
    unsafe {
        let err = GetSecurityInfo(
            h.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut sd,
        );
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        let ok = !owner.is_null() && IsWellKnownSid(owner, WinLocalSystemSid) != 0;
        LocalFree(sd);
        if !ok {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}
fn names(id: &InstanceId, namespace: &str) -> (Vec<u16>, Vec<u16>) {
    let base = format!(
        "{namespace}\\NextfoGuard.Status.v1.{}",
        String::from(id.clone())
    );
    let wide = |kind: &str| format!("{base}.{kind}\0").encode_utf16().collect();
    (wide("page"), wide("event"))
}
// All words are atomic, including payload, so a racing copy is well-defined.
// Only Writer::publish (&mut self, serialized by Publication) can store.
#[repr(C)]
struct Page {
    seq: AtomicU32,
    version: AtomicU32,
    low: AtomicU32,
    high: AtomicU32,
    len: AtomicU32,
    data: [AtomicU32; MAX / 4],
}
struct View {
    ptr: *const Page,
    event: OwnedHandle,
    _section: OwnedHandle,
}
// SAFETY: pinned shared mapping, atomic-only accesses, handles live until Drop.
unsafe impl Send for View {}
unsafe impl Sync for View {}
impl Drop for View {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.ptr.cast_mut().cast(),
            });
        }
    }
}
impl View {
    fn new(section: OwnedHandle, event: OwnedHandle, access: u32) -> io::Result<Self> {
        let ptr =
            unsafe { MapViewOfFile(section.as_raw_handle(), access, 0, 0, size_of::<Page>()) }
                .Value
                .cast::<Page>();
        if ptr.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            ptr,
            event,
            _section: section,
        })
    }
    fn page(&self) -> &Page {
        // SAFETY: mapped full page is aligned, zero valid and only atomically accessed.
        unsafe { &*self.ptr }
    }
}
pub(crate) struct Writer {
    view: View,
    id: InstanceId,
    lease: Instant,
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.publish(None);
    }
}
impl Writer {
    pub(crate) fn create() -> io::Result<Self> {
        Self::new(
            super::instance::generate().ok_or(io::ErrorKind::Unsupported)?,
            "Global",
            MAP_ACL,
            EVENT_ACL,
        )
    }
    fn new(id: InstanceId, ns: &str, map_acl: &str, event_acl: &str) -> io::Result<Self> {
        let (map, event) = names(&id, ns);
        let desc = SecurityDescriptor::from_sddl(map_acl)?;
        let signal = SecurityDescriptor::from_sddl(event_acl)?;
        let attrs = |d: &SecurityDescriptor| SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: d.as_ptr(),
            bInheritHandle: 0,
        };
        // SAFETY: NUL-terminated names and descriptors remain live. Never adopt
        // objects that existed before creation, even on a random-name collision.
        let (section, event) = unsafe {
            SetLastError(0);
            let section = unique(CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                &attrs(&desc),
                PAGE_READWRITE,
                0,
                size_of::<Page>() as u32,
                map.as_ptr(),
            ))?;
            SetLastError(0);
            let event = unique(CreateEventW(&attrs(&signal), 0, 0, event.as_ptr()))?;
            (section, event)
        };
        Ok(Self {
            view: View::new(section, event, FILE_MAP_WRITE)?,
            id,
            lease: Instant::now(),
        })
    }
    pub(crate) fn subscribe(&mut self) -> InstanceId {
        self.lease = Instant::now();
        self.id.clone()
    }
    pub(crate) fn subscribed(&self) -> bool {
        self.lease.elapsed() < Duration::from_secs(60)
    }
    pub(crate) fn publish(&mut self, data: Option<&Response>) {
        let bytes = match data {
            Some(Response::Snapshot { diagnostic, status }) => {
                let mut safe = status.clone();
                safe.guard_error = safe.guard_error.map(|_| "unavailable".into());
                serde_json::to_vec(&(diagnostic, safe))
                    .ok()
                    .filter(|v| v.len() <= MAX)
                    .unwrap_or_default()
            }
            _ => vec![],
        };
        let p = self.view.page();
        let seq = p.seq.load(SeqCst);
        let time = now();
        p.seq.store(seq.wrapping_add(1), SeqCst);
        p.version.store(VERSION, SeqCst);
        p.low.store(time as u32, SeqCst);
        p.high.store((time >> 32) as u32, SeqCst);
        p.len.store(bytes.len() as u32, SeqCst);
        for (dst, src) in p.data.iter().zip(bytes.chunks(4)) {
            let mut word = [0; 4];
            word[..src.len()].copy_from_slice(src);
            dst.store(u32::from_le_bytes(word), SeqCst);
        }
        p.seq.store(seq.wrapping_add(2), SeqCst);
        unsafe {
            SetEvent(self.view.event.as_raw_handle());
        }
    }
}
pub struct Reader(View);
impl Reader {
    pub fn open(id: &InstanceId) -> io::Result<Self> {
        let r = Self::map(id, "Global")?;
        check_system(&r.0._section)?;
        check_system(&r.0.event)?;
        Ok(r)
    }
    fn map(id: &InstanceId, ns: &str) -> io::Result<Self> {
        let (map, event) = names(id, ns);
        let section = owned(unsafe { OpenFileMappingW(FILE_MAP_READ | 0x20000, 0, map.as_ptr()) })?;
        let signal = owned(unsafe { OpenEventW(0x00120000, 0, event.as_ptr()) })?;
        View::new(section, signal, FILE_MAP_READ).map(Self)
    }
    /// Auto-reset event is a hint only. Other readers may consume it.
    pub fn wait(&self) {
        unsafe {
            WaitForSingleObject(self.0.event.as_raw_handle(), 200);
        }
    }
    pub fn read(&self) -> Option<(DiagnosticReport, StatusReport)> {
        self.read_at(now)
    }
    fn read_at(&self, clock: impl Fn() -> u64) -> Option<(DiagnosticReport, StatusReport)> {
        let p = self.0.page();
        for _ in 0..4 {
            let seq = p.seq.load(SeqCst);
            if seq & 1 != 0 {
                continue;
            }
            if p.version.load(SeqCst) != VERSION {
                return None;
            }
            let tick = p.low.load(SeqCst) as u64 | ((p.high.load(SeqCst) as u64) << 32);
            let len = p.len.load(SeqCst) as usize;
            if len == 0 || len > MAX {
                return None;
            }
            let mut buf = [0; MAX];
            for (word, src) in buf
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .take(len.div_ceil(4))
                .zip(&p.data)
            {
                word.copy_from_slice(&src.load(SeqCst).to_le_bytes());
            }
            if seq != p.seq.load(SeqCst) {
                continue;
            }
            if clock().checked_sub(tick)? > TTL {
                return None;
            }
            let pair = serde_json::from_slice(&buf[..len]).ok()?;
            if seq == p.seq.load(SeqCst) {
                return Some(pair);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{
        fakes::{FakeGuard, FakeSession},
        ServiceCore,
    };
    #[test]
    fn shared_status_isolated() {
        let id = super::super::instance::generate().unwrap();
        let new = || Writer::new(id.clone(), "Local", "D:P(A;;GA;;;OW)", "D:P(A;;GA;;;OW)");
        let mut writer = new().unwrap();
        assert!(new().is_err());
        let reader = Reader::map(&id, "Local").unwrap();
        // Even under a full-access test DACL the client only requested read handles.
        assert_eq!(unsafe { SetEvent(reader.0.event.as_raw_handle()) }, 0);
        assert!(unsafe {
            MapViewOfFile(
                reader.0._section.as_raw_handle(),
                FILE_MAP_WRITE,
                0,
                0,
                size_of::<Page>(),
            )
        }
        .Value
        .is_null());
        assert!(reader.read().is_none());
        let core = std::sync::Mutex::new(ServiceCore::new(
            FakeGuard::default(),
            FakeSession::default(),
        ));
        let mut held = core.lock().unwrap();
        let mut sample = held.passive_snapshot();
        let Response::Snapshot { status, .. } = &mut sample else {
            panic!()
        };
        status.guard_error = Some("private".into());
        writer.publish(Some(&sample));
        assert_eq!(
            unsafe { WaitForSingleObject(reader.0.event.as_raw_handle(), 0) },
            0
        );
        assert_eq!(
            reader.read().unwrap().1.guard_error.as_deref(),
            Some("unavailable")
        );
        let mut times = Vec::new();
        for _ in 0..10000 {
            let start = Instant::now();
            assert!(reader.read().is_some());
            times.push(start.elapsed());
        }
        times.sort();
        println!(
            "10000 shared reads while core held, p50={:?}, p99={:?}, max={:?}",
            times[4999], times[9899], times[9999]
        );
        assert!(times[9899] <= Duration::from_millis(10));
        drop(held);
        let page = writer.view.page();
        page.version.store(2, SeqCst);
        assert!(reader.read().is_none());
        page.version.store(VERSION, SeqCst);
        page.high.store(u32::MAX, SeqCst);
        assert!(reader.read().is_none());
        page.high.store(0, SeqCst);
        page.low.store(100, SeqCst);
        assert!(reader.read_at(|| 100 + TTL).is_some());
        assert!(reader.read_at(|| 101 + TTL).is_none());
        page.seq.store(3, SeqCst);
        assert!(reader.read_at(|| 100).is_none());
        page.seq.store(4, SeqCst);
        writer.publish(None);
        assert!(reader.read().is_none());
        writer.publish(Some(&sample));
        assert!(reader.read().is_some());
        drop(writer);
        assert!(reader.read().is_none());
        assert!(new().is_err()); // Live old reader pins its retired namespace.
        let next = super::super::instance::generate().unwrap();
        assert!(Reader::map(&next, "Local").is_err());
        let mut restarted =
            Writer::new(next.clone(), "Local", "D:P(A;;GA;;;OW)", "D:P(A;;GA;;;OW)").unwrap();
        restarted.publish(Some(&sample));
        assert!(Reader::map(&next, "Local").unwrap().read().is_some());
        assert!(reader.read().is_none());
        SecurityDescriptor::from_sddl(MAP_ACL).unwrap();
        SecurityDescriptor::from_sddl(EVENT_ACL).unwrap();
    }
}
