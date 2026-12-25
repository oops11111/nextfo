//! Windows TUN lifecycle. The job belongs only to this host. The child is
//! created in it, never attached later. Its process handle is still the
//! liveness signal; cleanup additionally requires an empty job.
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::{size_of, size_of_val};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use sha2::{Digest, Sha256};
use windows_sys::Win32::{
    Foundation::{DuplicateHandle, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    NetworkManagement::IpHelper::{GetExtendedUdpTable, MIB_UDPROW_OWNER_PID, UDP_TABLE_OWNER_PID},
    Networking::WinSock::AF_INET,
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    },
    System::{JobObjects::*, Threading::*},
};

use super::{ChildControl, ChildObservation, CONFIG_FILE};
use crate::windows_helper::{quote, sidecar_launch::ChildToken, Attributes};

pub(super) struct TunJob {
    process: OwnedHandle,
    job: OwnedHandle,
    _pins: Vec<File>,
    /// Child PID from process creation (G-29 listener-owner check).
    pid: u32,
    /// Reserved loopback DNS port the child must own, if any.
    dns_port: Option<u16>,
}

fn invalid() -> io::Error {
    io::Error::other("TUN launch validation failed")
}

fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(invalid());
    }
    let value: Vec<_> = text.encode_utf16().chain([0]).collect();
    if value.len() > 32767 {
        return Err(invalid());
    }
    Ok(value)
}

fn path_text(path: &Path) -> io::Result<&str> {
    let value = path.to_str().ok_or_else(invalid)?;
    if !path.is_absolute() || value.contains(['"', '\0']) {
        return Err(invalid());
    }
    Ok(value)
}

// Compare open files after pinning the parent. A path match by itself does
// not prove the launcher is about to run the image hashed by the probe.
fn identity(file: &File) -> io::Result<(u32, u32, u32)> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file owns a live handle and the output buffer is fully writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.nNumberOfLinks != 1 {
        return Err(invalid());
    }
    Ok((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

fn pin_regular(path: &Path) -> io::Result<File> {
    let pin = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = pin.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid());
    }
    Ok(pin)
}

/// G-28: pin the session directory share-read-only, like the image and
/// profile pins. Sharing write let another process open the directory
/// for write (add/delete entries) while the sidecar ran from it; the
/// child only needs to create files inside, which a share-read pin on
/// the directory itself does not block. Without FILE_SHARE_DELETE the
/// directory also cannot be renamed or deleted under the child.
fn pin_directory(dir: &Path) -> io::Result<File> {
    let pin = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(dir)?;
    let metadata = pin.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid());
    }
    Ok(pin)
}

fn pin_config(config: &Path, yaml: &[u8]) -> io::Result<File> {
    let pin = pin_regular(config)?;
    identity(&pin)?;
    if pin.metadata()?.len() != yaml.len() as u64
        || super::sha256_open_file(&pin).map_err(|_| invalid())?
            != format!("{:x}", Sha256::digest(yaml))
    {
        return Err(invalid());
    }
    Ok(pin)
}

impl TunJob {
    pub(super) fn spawn(
        exe: &Path,
        workdir: &Path,
        config: &Path,
        image: Option<File>,
        yaml: &[u8],
        dns_reservation: Option<std::net::UdpSocket>,
    ) -> io::Result<Self> {
        let image = image.ok_or_else(invalid)?;
        let dir = std::path::absolute(workdir)?;
        let config = std::path::absolute(config)?;
        if exe != dir.join("clash-rs.exe") || config != dir.join(CONFIG_FILE) {
            return Err(invalid());
        }
        let folder = pin_directory(&dir)?;
        if identity(&pin_regular(exe)?)? != identity(&image)? {
            return Err(invalid());
        }
        let profile = pin_config(&config, yaml)?;
        // G-29: remember the reserved port before the reservation is
        // dropped at process creation; readiness must prove the child
        // — not a racer who grabbed the freed port — owns the listener.
        let dns_port = match &dns_reservation {
            Some(socket) => Some(socket.local_addr().map_err(|_| invalid())?.port()),
            None => None,
        };
        let args = ["-d", path_text(&dir)?, "-c", path_text(&config)?];
        Self::launch(
            exe,
            &args,
            &dir,
            vec![folder, image, profile],
            dns_reservation,
            dns_port,
        )
    }

    fn launch(
        exe: &Path,
        args: &[&str],
        directory: &Path,
        pins: Vec<File>,
        dns_reservation: Option<std::net::UdpSocket>,
        dns_port: Option<u16>,
    ) -> io::Result<Self> {
        let program = path_text(exe)?;
        let app = wide(program)?;
        let cwd = wide(path_text(directory)?)?;
        let mut command = wide(
            &std::iter::once(program)
                .chain(args.iter().copied())
                .map(quote)
                .collect::<Vec<_>>()
                .join(" "),
        )?;
        let device = wide("NUL")?;
        // SAFETY: all buffers, attribute values and handles stay live through
        // process creation. Only NUL is inheritable. The job handle is private.
        unsafe {
            let raw = CreateJobObjectW(null(), null());
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = OwnedHandle::from_raw_handle(raw);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let sa = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: null_mut(),
                bInheritHandle: 1,
            };
            let raw = CreateFileW(
                device.as_ptr(),
                FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                &sa,
                OPEN_EXISTING,
                0,
                null_mut(),
            );
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let nul = OwnedHandle::from_raw_handle(raw);
            let attributes = Attributes::for_tun(nul.as_raw_handle(), job.as_raw_handle())?;
            let mut startup = STARTUPINFOEXW::default();
            startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            startup.StartupInfo.hStdInput = nul.as_raw_handle();
            startup.StartupInfo.hStdOutput = nul.as_raw_handle();
            startup.StartupInfo.hStdError = nul.as_raw_handle();
            startup.lpAttributeList = attributes.list;
            let mut info = PROCESS_INFORMATION::default();
            let identity = ChildToken::sidecar()?;
            if let Some(context) = crate::windows_helper::scoped_context() {
                context
                    .remaining()
                    .map_err(|_| io::Error::other("TUN launch cancelled or expired"))?;
            }
            // The child may bind DNS before the process creation call returns.
            drop(dns_reservation);
            identity.create(
                &app,
                &mut command,
                Some(&cwd),
                EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP,
                &startup,
                &mut info,
            )?;
            // No fallible handoff after creation. Both handles are ours.
            let process = OwnedHandle::from_raw_handle(info.hProcess);
            drop(OwnedHandle::from_raw_handle(info.hThread));
            Ok(Self {
                process,
                job,
                _pins: pins,
                pid: info.dwProcessId,
                dns_port,
            })
        }
    }

    pub(super) fn root_handle(&self) -> io::Result<OwnedHandle> {
        let mut waiter = null_mut();
        // SAFETY: both process pseudo-handles denote this host. The source
        // handle remains owned here. Observers may only wait on the duplicate.
        unsafe {
            let host = GetCurrentProcess();
            if DuplicateHandle(
                host,
                self.process.as_raw_handle(),
                host,
                &mut waiter,
                PROCESS_SYNCHRONIZE,
                0,
                0,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(OwnedHandle::from_raw_handle(waiter))
        }
    }

    pub(super) fn root(&self) -> ChildObservation {
        // SAFETY: the owned process handle outlives this zero-time wait.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => ChildObservation::Exited,
            WAIT_TIMEOUT => ChildObservation::Running,
            _ => ChildObservation::Unknown,
        }
    }

    /// G-29: the reservation socket is dropped at process creation so
    /// the child can bind the loopback DNS port; a local racer could
    /// grab the freed port first and answer hijacked DNS. Readiness is
    /// therefore not enough: the UDP table must show this child as the
    /// sole owner of 127.0.0.1:dns_port. Polls briefly because the
    /// listener may lag SOCKS/TUN readiness. No reservation (tests)
    /// needs no check; a missing or foreign-owned listener fails.
    pub(super) fn wait_dns_listener_owned(&self) -> bool {
        let Some(port) = self.dns_port else {
            return true;
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if dns_listener_owned_by(port, self.pid) {
                return true;
            }
            if self.root() != ChildObservation::Running || std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    fn active(&self) -> Result<u32, ()> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: the output is writable and sized for this information class.
        let ok = unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            )
        };
        (ok != 0).then_some(info.ActiveProcesses).ok_or(())
    }
}

/// Raw UDP-table row match (G-29): address and port are stored in
/// network byte order. The child must be the only owner of the exact
/// loopback endpoint; a foreign row for the same port rejects even if
/// a child row also exists.
fn dns_rows_owned_by(rows: &[(u32, u32, u32)], port: u16, pid: u32) -> bool {
    let addr = u32::from_ne_bytes([127, 0, 0, 1]);
    let raw_port = u32::from(port.swap_bytes());
    let mut owned = false;
    for &(row_addr, row_port, row_pid) in rows {
        if row_addr == addr && row_port == raw_port {
            if row_pid != pid {
                return false;
            }
            owned = true;
        }
    }
    owned
}

fn dns_listener_owned_by(port: u16, pid: u32) -> bool {
    // ERROR_INSUFFICIENT_BUFFER: the table grew between sizing calls.
    const INSUFFICIENT: u32 = 122;
    let mut size: u32 = 0;
    for _ in 0..4 {
        // SAFETY: null table with a size pointer only asks for the
        // required size; the buffer below is sized from that answer.
        let rc = unsafe {
            GetExtendedUdpTable(
                null_mut(),
                &mut size,
                0,
                u32::from(AF_INET),
                UDP_TABLE_OWNER_PID,
                0,
            )
        };
        if rc != INSUFFICIENT || size == 0 {
            return false;
        }
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        let mut written = size;
        // SAFETY: buf holds `size` writable bytes, 4-byte aligned for
        // the u32 count and rows the API writes.
        let rc = unsafe {
            GetExtendedUdpTable(
                buf.as_mut_ptr().cast(),
                &mut written,
                0,
                u32::from(AF_INET),
                UDP_TABLE_OWNER_PID,
                0,
            )
        };
        if rc == INSUFFICIENT {
            size = written;
            continue;
        }
        if rc != 0 || written < 4 {
            return false;
        }
        let count = buf[0] as usize;
        let row_words = size_of::<MIB_UDPROW_OWNER_PID>() / 4;
        if 1 + count.saturating_mul(row_words) > (written as usize) / 4 {
            return false;
        }
        let rows: Vec<(u32, u32, u32)> = (0..count)
            .map(|i| {
                let base = 1 + i * row_words;
                (buf[base], buf[base + 1], buf[base + 2])
            })
            .collect();
        return dns_rows_owned_by(&rows, port, pid);
    }
    false
}

impl ChildControl for TunJob {
    fn exited(&mut self) -> Result<bool, ()> {
        match self.root() {
            ChildObservation::Running => Ok(false),
            ChildObservation::Exited => self.active().map(|n| n == 0),
            _ => Err(()),
        }
    }

    fn kill(&mut self) -> Result<(), ()> {
        // SAFETY: terminate only this private job, including its descendants.
        (unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) } != 0)
            .then_some(())
            .ok_or(())
    }
}

#[cfg(test)]
mod tests;
