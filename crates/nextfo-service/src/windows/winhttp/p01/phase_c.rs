//! Source-preparation fixture only. The sole native entry is ignored, dual
//! opt-in, and needs fresh Root-authored approval/review/release records.
//!
//! S-32: records are not accepted from the workspace run root, which any
//! same-user process can write during the approval wait. Manifest, review
//! and release must arrive in a pre-provisioned approval directory
//! (`NEXTFO_P01_PHASE_C_APPROVAL_DIR`, one per run, outside the workspace)
//! whose ACL denies this process create/write/delete access, verified with
//! `AccessCheck` before the wait and again after the records are read.
//! One-shot consumption markers live in a separate pre-provisioned
//! directory (`NEXTFO_P01_PHASE_C_CONSUMED_DIR`, outside the workspace)
//! that denies this process delete-child, and each marker is verified
//! non-deletable by this process after creation, so deleting the run root
//! or copying the workspace cannot replay a preparation or release.
//! Preparation, review and release records carry `expires_at_unix` and are
//! refused when expired or dated beyond the maximum record lifetime.
//! There is still no signature or author identity: separation depends on
//! Root provisioning those directories for a different principal and
//! authoring records as that principal. If provisioning does not exclude
//! this process, the checks refuse and the run does not start.
use super::*;
use nextfo_p01_owner_launcher::SIDECAR_SHA;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex,
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GetHandleInformation, LocalFree, HANDLE_FLAG_INHERIT},
    Security::{
        AccessCheck,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        DuplicateTokenEx, SecurityImpersonation, TokenImpersonation, DACL_SECURITY_INFORMATION,
        GENERIC_MAPPING, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET, PSECURITY_DESCRIPTOR,
        TOKEN_DUPLICATE, TOKEN_QUERY,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_APPEND_DATA, FILE_DELETE_CHILD,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_DATA, OPEN_EXISTING,
    },
    System::{
        JobObjects::{
            IsProcessInJob, JobObjectExtendedLimitInformation, QueryInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        },
        Threading::{GetCurrentProcess, OpenProcessToken, CREATE_NO_WINDOW},
    },
};

const OPT_IN: &str = "source-reviewed-phase-c-only";
const FIXTURE_OPT_IN: &str = "fresh-synthetic-fixture-only";
const CASE: &str = "p01-production-engine-v1";
const IO_BUDGET: Duration = Duration::from_secs(4);
const RUN_BUDGET: Duration = Duration::from_secs(10);
const APPROVAL_WAIT: Duration = Duration::from_secs(60);
/// S-32: preparation/review/release records must expire within this window.
// S-32 residual tightening without a signing identity: shorten the
// forgeable window from one hour to fifteen minutes. Records are
// produced immediately before the run, so this does not change the
// workflow; author identity still requires signing (undecided).
const MAX_RECORD_LIFETIME_SECS: u64 = 900;
const APPROVAL_DIR_ENV: &str = "NEXTFO_P01_PHASE_C_APPROVAL_DIR";
const CONSUMED_DIR_ENV: &str = "NEXTFO_P01_PHASE_C_CONSUMED_DIR";
// Standard access rights (same literals as fs_trust).
const ACCESS_DELETE: u32 = 0x0001_0000;
const ACCESS_READ_CONTROL: u32 = 0x0002_0000;
const ACCESS_WRITE_DAC: u32 = 0x0004_0000;
const ACCESS_WRITE_OWNER: u32 = 0x0008_0000;
/// This process must not be able to author or alter approval records.
const APPROVAL_DIR_FORBIDDEN: u32 = FILE_ADD_FILE
    | FILE_ADD_SUBDIRECTORY
    | FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_DELETE_CHILD
    | ACCESS_DELETE
    | ACCESS_WRITE_DAC
    | ACCESS_WRITE_OWNER;
/// This process may create consumption markers but must not remove them
/// or the directory entries that hold them.
const CONSUMED_DIR_FORBIDDEN: u32 =
    FILE_DELETE_CHILD | ACCESS_DELETE | ACCESS_WRITE_DAC | ACCESS_WRITE_OWNER;
const CONSUMED_MARKER_FORBIDDEN: u32 = ACCESS_DELETE | ACCESS_WRITE_DAC | ACCESS_WRITE_OWNER;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    source: String,
    executable: String,
    sidecar: String,
    prepared: String,
    owner_source: String,
    owner_executable: String,
    workspace_manifest: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Preparation {
    case: String,
    run_id: String,
    source: String,
    executable: String,
    sidecar: String,
    allowed_preparations: u8,
    expires_at_unix: u64,
    owner_source: String,
    owner_executable: String,
    workspace_manifest: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    case: String,
    run_id: String,
    pins: Pins,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    case: String,
    run_id: String,
    manifest_sha256: String,
    pins: Pins,
    approved: bool,
    expires_at_unix: u64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Release {
    case: String,
    run_id: String,
    manifest_sha256: String,
    review_sha256: String,
    pins: Pins,
    allowed_invocations: u8,
    expires_at_unix: u64,
}
fn hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && s.bytes().any(|b| b != b'0')
}
fn run_id(s: &str) -> bool {
    s.len() == 32
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn opt_in(a: Option<&str>, b: Option<&str>) -> bool {
    a == Some(OPT_IN) && b == Some(FIXTURE_OPT_IN)
}
fn now_unix() -> Result<u64, ()> {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .map_err(|_| ())
}
/// S-32: a record is fresh only inside a bounded future expiry window.
/// Expired records and records dated far into the future both refuse, so a
/// captured record cannot be replayed later or stockpiled in advance.
fn fresh_record(expires_at_unix: u64, now_unix: u64) -> bool {
    expires_at_unix > now_unix && expires_at_unix - now_unix <= MAX_RECORD_LIFETIME_SECS
}
fn preparation_ok(p: &Preparation, observed: &Pins, now_unix: u64) -> bool {
    p.case == CASE
        && run_id(&p.run_id)
        && p.allowed_preparations == 1
        && fresh_record(p.expires_at_unix, now_unix)
        && p.owner_source == observed.owner_source
        && p.owner_executable == observed.owner_executable
        && p.workspace_manifest == observed.workspace_manifest
        && p.source == observed.source
        && p.executable == observed.executable
        && p.sidecar == observed.sidecar
        && p.sidecar == SIDECAR_SHA
        && [
            &p.source,
            &p.executable,
            &p.sidecar,
            &p.owner_source,
            &p.owner_executable,
            &p.workspace_manifest,
        ]
        .into_iter()
        .all(|p| digest(p))
}
fn binding_ok(
    m: &Manifest,
    r: &Review,
    grant: &Release,
    manifest_bytes: &[u8],
    review_bytes: &[u8],
    expected: &Manifest,
    now_unix: u64,
) -> bool {
    expected.case == CASE
        && run_id(&expected.run_id)
        && expected.pins.sidecar == SIDECAR_SHA
        && m.case == CASE
        && r.case == CASE
        && grant.case == CASE
        && m.run_id == expected.run_id
        && r.run_id == m.run_id
        && grant.run_id == m.run_id
        && m.pins == expected.pins
        && r.pins == m.pins
        && grant.pins == m.pins
        && r.approved
        && grant.allowed_invocations == 1
        && fresh_record(r.expires_at_unix, now_unix)
        && fresh_record(grant.expires_at_unix, now_unix)
        && [
            &m.pins.source,
            &m.pins.executable,
            &m.pins.sidecar,
            &m.pins.prepared,
            &m.pins.owner_source,
            &m.pins.owner_executable,
            &m.pins.workspace_manifest,
        ]
        .into_iter()
        .all(|p| digest(p))
        && r.manifest_sha256 == hex(manifest_bytes)
        && grant.manifest_sha256 == r.manifest_sha256
        && grant.review_sha256 == hex(review_bytes)
}
fn fixed_read(path: &Path) -> Result<Vec<u8>, ()> {
    let meta = fs::symlink_metadata(path).map_err(|_| ())?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 65536 {
        return Err(());
    }
    let mut b = Vec::new();
    fs::File::open(path)
        .map_err(|_| ())?
        .take(65537)
        .read_to_end(&mut b)
        .map_err(|_| ())?;
    if b.len() > 65536 {
        return Err(());
    }
    Ok(b)
}
fn file_hash(path: &Path) -> Result<String, ()> {
    if !fs::symlink_metadata(path).map_err(|_| ())?.is_file() {
        return Err(());
    }
    let mut f = fs::File::open(path).map_err(|_| ())?;
    let mut h = Sha256::new();
    let mut b = [0; 8192];
    loop {
        let n = f.read(&mut b).map_err(|_| ())?;
        if n == 0 {
            break;
        }
        h.update(&b[..n]);
    }
    Ok(format!("{:x}", h.finalize()))
}
fn create(path: &Path, bytes: &[u8]) -> Result<(), ()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| ())?;
    f.write_all(bytes).map_err(|_| ())?;
    f.sync_all().map_err(|_| ())
}

/// Owned Win32 handle closed on drop (S-32 ACL checks).
struct OwnedHandle(windows_sys::Win32::Foundation::HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it exactly once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// S-32: true only when `AccessCheck` proves this process's token is
/// granted none of `forbidden` on `path`. Any failure to open, read the
/// security descriptor, duplicate the token, or run the check refuses.
/// The path is opened without following a reparse point.
fn current_token_lacks(path: &Path, forbidden: u32) -> Result<bool, ()> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // FILE_FLAG_OPEN_REPARSE_POINT: inspect the link itself, never follow it.
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    // SAFETY: NUL-terminated path; no security attributes or template.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            ACCESS_READ_CONTROL | FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return Err(());
    }
    let handle = OwnedHandle(handle);
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: valid handle; owner/DACL pointers stay inside `sd`, which is
    // freed with LocalFree below on every path after this call.
    let rc = unsafe {
        GetSecurityInfo(
            handle.0,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if rc != 0 || sd.is_null() {
        if !sd.is_null() {
            // SAFETY: allocated by GetSecurityInfo.
            unsafe {
                LocalFree(sd);
            }
        }
        return Err(());
    }
    let result = access_check_lacks(sd, forbidden);
    // SAFETY: allocated by GetSecurityInfo; no pointers into it survive.
    unsafe {
        LocalFree(sd);
    }
    result
}

fn access_check_lacks(sd: PSECURITY_DESCRIPTOR, forbidden: u32) -> Result<bool, ()> {
    let mut primary = std::ptr::null_mut();
    // SAFETY: current-process pseudo-handle; `primary` receives the token.
    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_DUPLICATE,
            &mut primary,
        )
    } == 0
    {
        return Err(());
    }
    let primary = OwnedHandle(primary);
    let mut impersonation = std::ptr::null_mut();
    // SAFETY: AccessCheck requires an impersonation token; the duplicate
    // carries this process's identity and group memberships.
    if unsafe {
        DuplicateTokenEx(
            primary.0,
            TOKEN_QUERY,
            std::ptr::null(),
            SecurityImpersonation,
            TokenImpersonation,
            &mut impersonation,
        )
    } == 0
    {
        return Err(());
    }
    let impersonation = OwnedHandle(impersonation);
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_GENERIC_READ | FILE_GENERIC_WRITE | FILE_GENERIC_EXECUTE,
    };
    // Generous privilege-set buffer; AccessCheck reports the needed size
    // through `privilege_len` and fails rather than overflowing.
    let mut privileges = [0u32; 1024];
    let mut privilege_len = (privileges.len() * 4) as u32;
    let mut granted: u32 = 0;
    let mut status: i32 = 0;
    // SAFETY: `sd` is a valid security descriptor, the token is an
    // impersonation token, and every out-pointer is writable storage.
    let ok = unsafe {
        AccessCheck(
            sd,
            impersonation.0,
            forbidden,
            &mapping,
            privileges.as_mut_ptr().cast::<PRIVILEGE_SET>(),
            &mut privilege_len,
            &mut granted,
            &mut status,
        )
    };
    if ok == 0 {
        return Err(());
    }
    // `status` is true only when every desired right was granted; the
    // granted mask is authoritative either way.
    Ok(granted & forbidden == 0)
}

/// S-32: resolve a pre-provisioned directory from the environment. It must
/// already exist, be a real directory (not a link), sit outside the
/// workspace, and deny this process every right in `forbidden`. The test
/// never creates it: provisioning is Root's side of the separation.
fn provisioned_dir(env_name: &str, workspace: &Path, forbidden: u32) -> Result<PathBuf, ()> {
    use std::os::windows::fs::MetadataExt;
    let raw = std::env::var_os(env_name).ok_or(())?;
    if raw.is_empty() {
        return Err(());
    }
    let path = PathBuf::from(raw);
    let meta = fs::symlink_metadata(&path).map_err(|_| ())?;
    if !meta.is_dir() || meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0 {
        return Err(());
    }
    let canonical = path.canonicalize().map_err(|_| ())?;
    if canonical.starts_with(workspace) {
        return Err(());
    }
    if !current_token_lacks(&canonical, forbidden)? {
        return Err(());
    }
    Ok(canonical)
}
fn source_hash() -> String {
    let mut h = Sha256::new();
    for b in [
        include_bytes!("../../winhttp.rs").as_slice(),
        include_bytes!("../../winhttp_async.rs").as_slice(),
        include_bytes!("../p01.rs").as_slice(),
        include_bytes!("phase_c.rs").as_slice(),
        include_bytes!("../../../../Cargo.toml").as_slice(),
        include_bytes!("../../../http.rs").as_slice(),
        include_bytes!("../../../../../../Cargo.lock").as_slice(),
        include_bytes!("../../../../../../Cargo.toml").as_slice(),
        include_bytes!("../../../../../../crates/nextfo-core/src/operation.rs").as_slice(),
    ] {
        h.update((b.len() as u64).to_be_bytes());
        h.update(b);
    }
    h.update(nextfo_p01_owner_launcher::source_hash().as_bytes());
    format!("{:x}", h.finalize())
}
fn deadline_ok(stop: &AtomicBool, end: Instant) -> Result<(), ()> {
    if stop.load(Ordering::SeqCst) || Instant::now() >= end {
        Err(())
    } else {
        Ok(())
    }
}
fn read_exact(
    s: &mut std::net::TcpStream,
    b: &mut [u8],
    stop: &AtomicBool,
    end: Instant,
) -> Result<(), ()> {
    let mut off = 0;
    while off < b.len() {
        deadline_ok(stop, end)?;
        match s.read(&mut b[off..]) {
            Ok(0) => return Err(()),
            Ok(n) => off += n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(()),
        }
    }
    Ok(())
}
fn accept(l: &TcpListener, stop: &AtomicBool, end: Instant) -> Result<std::net::TcpStream, ()> {
    loop {
        deadline_ok(stop, end)?;
        match l.accept() {
            Ok((s, peer)) => {
                // S-38: listeners are loopback-bound and each worker
                // validates its exact handshake/target/request, so a
                // racing local connection fails the worker closed
                // rather than passing. Verify the peer is loopback
                // explicitly as defense in depth.
                if !peer.ip().is_loopback() {
                    return Err(());
                }
                s.set_nonblocking(false).map_err(|_| ())?;
                s.set_read_timeout(Some(Duration::from_millis(20)))
                    .map_err(|_| ())?;
                s.set_write_timeout(Some(IO_BUDGET)).map_err(|_| ())?;
                return Ok(s);
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2))
            }
            Err(_) => return Err(()),
        }
    }
}
fn track(s: &std::net::TcpStream, sockets: &Mutex<Vec<std::net::TcpStream>>) -> Result<(), ()> {
    sockets
        .lock()
        .map_err(|_| ())?
        .push(s.try_clone().map_err(|_| ())?);
    Ok(())
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum SocksAddressType {
    Ipv4,
    Domain,
}
fn socks_address_type(value: u8) -> Option<SocksAddressType> {
    match value {
        1 => Some(SocksAddressType::Ipv4),
        3 => Some(SocksAddressType::Domain),
        _ => None,
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
enum SocksHost {
    Ipv4([u8; 4]),
    Domain(Vec<u8>),
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct SocksTarget {
    host: SocksHost,
    port: u16,
}
fn socks_target_matches(actual: &SocksTarget, expected: &SocksTarget) -> bool {
    actual == expected
}
fn front_expected_target(port: u16) -> SocksTarget {
    SocksTarget {
        host: SocksHost::Domain(b"127.0.0.1".to_vec()),
        port,
    }
}
fn landing_expected_target(port: u16) -> SocksTarget {
    SocksTarget {
        host: SocksHost::Domain(HOST.as_bytes().to_vec()),
        port,
    }
}
struct Pipe {
    buf: [u8; 16384],
    used: usize,
    sent: usize,
    eof: bool,
    total: usize,
}
impl Pipe {
    fn new() -> Self {
        Self {
            buf: [0; 16384],
            used: 0,
            sent: 0,
            eof: false,
            total: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkerStage {
    #[default]
    NotStarted,
    SocksAccept,
    SocksGreeting,
    SocksGreetingCheck,
    SocksMethodReply,
    SocksConnectHeader,
    SocksConnectAddress,
    SocksConnectCheck,
    SocksTargetConnect,
    SocksConnectReply,
    SocksRelay,
    OriginAccept,
    OriginTlsSetup,
    OriginTlsHandshake,
    OriginRequestRead,
    OriginRequestCheck,
    OriginResponseHeaders,
    OriginResponseBody,
    OriginCloseNotifyFlush,
    OriginTcpWriteShutdown,
    OriginPeerClose,
    Complete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct WorkerProgressSnapshot {
    last_stage: WorkerStage,
    first_error_stage: Option<WorkerStage>,
}

#[derive(Clone)]
struct WorkerProgress(Arc<Mutex<WorkerProgressSnapshot>>);

impl WorkerProgress {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(WorkerProgressSnapshot {
            last_stage: WorkerStage::NotStarted,
            first_error_stage: None,
        })))
    }

    fn stage(&self, stage: WorkerStage) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).last_stage = stage;
    }

    fn complete(&self) {
        self.stage(WorkerStage::Complete);
    }

    fn fail(&self) {
        let mut progress = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if progress.first_error_stage.is_none() {
            progress.first_error_stage = Some(progress.last_stage);
        }
    }

    fn snapshot(&self) -> WorkerProgressSnapshot {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run<T>(&self, operation: impl FnOnce() -> Result<T, ()>) -> Result<T, ()> {
        let result = operation();
        if result.is_err() {
            self.fail();
        }
        result
    }
}

#[derive(Clone)]
struct WorkerObservation {
    count: Arc<AtomicUsize>,
    progress: WorkerProgress,
}

impl WorkerObservation {
    fn run<T>(&self, operation: impl FnOnce() -> Result<T, ()>) -> Result<T, ()> {
        self.progress.run(operation)
    }
}

fn pump(
    from: &mut std::net::TcpStream,
    to: &mut std::net::TcpStream,
    p: &mut Pipe,
) -> Result<(), ()> {
    if p.sent < p.used {
        match to.write(&p.buf[p.sent..p.used]) {
            Ok(0) => return Err(()),
            Ok(n) => p.sent += n,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => return Err(()),
        }
        return Ok(());
    }
    if p.eof {
        return Ok(());
    }
    match from.read(&mut p.buf) {
        Ok(0) => {
            p.eof = true;
            to.shutdown(std::net::Shutdown::Write).map_err(|_| ())?;
        }
        Ok(n) => {
            p.used = n;
            p.sent = 0;
            p.total += n;
            if p.total > 128 * 1024 {
                return Err(());
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
        Err(_) => return Err(()),
    }
    Ok(())
}
fn relay(
    mut a: std::net::TcpStream,
    mut b: std::net::TcpStream,
    stop: &AtomicBool,
    end: Instant,
) -> Result<(), ()> {
    a.set_nonblocking(true).map_err(|_| ())?;
    b.set_nonblocking(true).map_err(|_| ())?;
    let mut ab = Pipe::new();
    let mut ba = Pipe::new();
    while !(ab.eof && ba.eof && ab.sent == ab.used && ba.sent == ba.used) {
        deadline_ok(stop, end)?;
        pump(&mut a, &mut b, &mut ab)?;
        pump(&mut b, &mut a, &mut ba)?;
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}
fn socks(
    l: Arc<TcpListener>,
    expected_target: SocksTarget,
    target: SocketAddrV4,
    stop: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<std::net::TcpStream>>>,
    observation: WorkerObservation,
    end: Instant,
) -> Result<(), ()> {
    observation.progress.stage(WorkerStage::SocksAccept);
    let mut s = accept(&l, &stop, end)?;
    observation.progress.stage(WorkerStage::SocksGreeting);
    track(&s, &sockets)?;
    let mut greeting = [0; 3];
    read_exact(&mut s, &mut greeting, &stop, end)?;
    observation.progress.stage(WorkerStage::SocksGreetingCheck);
    if greeting != [5, 1, 0] {
        return Err(());
    }
    observation.progress.stage(WorkerStage::SocksMethodReply);
    s.write_all(&[5, 0]).map_err(|_| ())?;
    observation.progress.stage(WorkerStage::SocksConnectHeader);
    let mut header = [0; 4];
    read_exact(&mut s, &mut header, &stop, end)?;
    if header[..3] != [5, 1, 0] {
        return Err(());
    }
    observation.progress.stage(WorkerStage::SocksConnectAddress);
    let host = match socks_address_type(header[3]) {
        Some(SocksAddressType::Ipv4) => {
            let mut ip = [0; 4];
            read_exact(&mut s, &mut ip, &stop, end)?;
            SocksHost::Ipv4(ip)
        }
        Some(SocksAddressType::Domain) => {
            let mut n = [0];
            read_exact(&mut s, &mut n, &stop, end)?;
            if n[0] == 0 || n[0] > 253 {
                return Err(());
            }
            let mut h = vec![0; n[0] as usize];
            read_exact(&mut s, &mut h, &stop, end)?;
            SocksHost::Domain(h)
        }
        None => return Err(()),
    };
    let mut port = [0; 2];
    read_exact(&mut s, &mut port, &stop, end)?;
    observation.progress.stage(WorkerStage::SocksConnectCheck);
    let actual_target = SocksTarget {
        host,
        port: u16::from_be_bytes(port),
    };
    if !socks_target_matches(&actual_target, &expected_target) {
        return Err(());
    }
    observation.progress.stage(WorkerStage::SocksTargetConnect);
    deadline_ok(&stop, end)?;
    let next = std::net::TcpStream::connect_timeout(
        &target.into(),
        IO_BUDGET.min(end.saturating_duration_since(Instant::now())),
    )
    .map_err(|_| ())?;
    track(&next, &sockets)?;
    observation.progress.stage(WorkerStage::SocksConnectReply);
    s.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
        .map_err(|_| ())?;
    observation.progress.stage(WorkerStage::SocksRelay);
    relay(s, next, &stop, end)?;
    observation.count.fetch_add(1, Ordering::SeqCst);
    observation.progress.complete();
    Ok(())
}
fn origin(
    l: Arc<TcpListener>,
    config: Arc<rustls::ServerConfig>,
    stop: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<std::net::TcpStream>>>,
    observation: WorkerObservation,
    end: Instant,
) -> Result<(), ()> {
    observation.progress.stage(WorkerStage::OriginAccept);
    let s = accept(&l, &stop, end)?;
    track(&s, &sockets)?;
    observation.progress.stage(WorkerStage::OriginTlsSetup);
    let connection = rustls::ServerConnection::new(config).map_err(|_| ())?;
    let mut tls = rustls::StreamOwned::new(connection, s);
    let mut request = Vec::new();
    while !request.ends_with(b"\r\n\r\n") {
        observation.progress.stage(if tls.conn.is_handshaking() {
            WorkerStage::OriginTlsHandshake
        } else {
            WorkerStage::OriginRequestRead
        });
        deadline_ok(&stop, end)?;
        let mut b = [0];
        match tls.read(&mut b) {
            Ok(0) => return Err(()),
            Ok(_) => request.push(b[0]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(()),
        }
        if request.len() > BODY_CAP {
            return Err(());
        }
    }
    observation.progress.stage(WorkerStage::OriginRequestCheck);
    if !request.starts_with(format!("GET {PATH} HTTP/1.1\r\n").as_bytes()) {
        return Err(());
    }
    observation
        .progress
        .stage(WorkerStage::OriginResponseHeaders);
    tls.write_all(
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            RESPONSE.len()
        )
        .as_bytes(),
    )
    .map_err(|_| ())?;
    observation.progress.stage(WorkerStage::OriginResponseBody);
    tls.write_all(RESPONSE).map_err(|_| ())?;
    observation
        .progress
        .stage(WorkerStage::OriginCloseNotifyFlush);
    tls.conn.send_close_notify();
    tls.flush().map_err(|_| ())?;
    observation
        .progress
        .stage(WorkerStage::OriginTcpWriteShutdown);
    tls.sock
        .shutdown(std::net::Shutdown::Write)
        .map_err(|_| ())?;
    observation.progress.stage(WorkerStage::OriginPeerClose);
    loop {
        deadline_ok(&stop, end)?;
        let mut b = [0];
        match tls.read(&mut b) {
            Ok(0) => break,
            Ok(_) => return Err(()),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(()),
        }
    }
    observation.count.fetch_add(1, Ordering::SeqCst);
    observation.progress.complete();
    Ok(())
}
#[derive(Clone, Serialize)]
struct Cleanup {
    child_terminal: bool,
    workers_joined: bool,
    workers_success: bool,
    sockets_shutdown: bool,
    socket_shutdown_attempts: usize,
    socket_shutdown_succeeded: usize,
    socket_shutdown_not_connected: usize,
    socket_shutdown_failed: usize,
    sockets_terminal: bool,
    socket_handles_released: bool,
    config_absent: bool,
    ports_rebound: Vec<bool>,
}
impl Cleanup {
    fn confirmed(&self) -> bool {
        self.child_terminal
            && self.workers_joined
            && self.workers_success
            && self.sockets_terminal
            && self.socket_handles_released
            && self.socket_shutdown_attempts
                == self.socket_shutdown_succeeded
                    + self.socket_shutdown_not_connected
                    + self.socket_shutdown_failed
            && self.socket_shutdown_failed == 0
            && (if self.sockets_shutdown {
                self.socket_shutdown_succeeded == self.socket_shutdown_attempts
                    && self.socket_shutdown_not_connected == 0
            } else {
                self.socket_shutdown_not_connected > 0
                    && self.socket_shutdown_succeeded + self.socket_shutdown_not_connected
                        == self.socket_shutdown_attempts
            })
            && self.config_absent
            && self.ports_rebound.len() == 4
            && self.ports_rebound.iter().all(|v| *v)
    }
}

const WSAENOTCONN: i32 = windows_sys::Win32::Networking::WinSock::WSAENOTCONN;

#[derive(Default)]
struct SocketShutdownSummary {
    attempted: usize,
    succeeded: usize,
    not_connected: usize,
    failed: usize,
}

impl SocketShutdownSummary {
    fn record(&mut self, result: std::io::Result<()>) -> bool {
        self.attempted += 1;
        match result {
            Ok(()) => {
                self.succeeded += 1;
                true
            }
            Err(error) if error.raw_os_error() == Some(WSAENOTCONN) => {
                self.not_connected += 1;
                false
            }
            Err(_) => {
                self.failed += 1;
                false
            }
        }
    }

    fn all_terminal(&self, expected_attempts: usize) -> bool {
        self.attempted == expected_attempts
            && self.failed == 0
            && self.attempted == self.succeeded + self.not_connected
    }

    fn all_succeeded(&self, expected_attempts: usize) -> bool {
        self.attempted == expected_attempts && self.succeeded == expected_attempts
    }

    fn merge(&mut self, other: Self) {
        self.attempted += other.attempted;
        self.succeeded += other.succeeded;
        self.not_connected += other.not_connected;
        self.failed += other.failed;
    }
}

fn shutdown_all<T>(
    items: &[T],
    mut shutdown: impl FnMut(&T) -> std::io::Result<()>,
) -> SocketShutdownSummary {
    let mut summary = SocketShutdownSummary::default();
    for item in items {
        let _strict_success = summary.record(shutdown(item));
    }
    summary
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum FailureStage {
    ConfigWrite,
    WorkerStartFront,
    WorkerStartLanding,
    WorkerStartOrigin,
    SidecarStart,
    SidecarReady,
    SidecarExitedEarly,
    SidecarUnready,
    OwnerCheck,
    ListenerCheck,
    OriginSetup,
    WinHttpCase,
    WinHttpGet,
    WorkerCounts,
    Cleanup,
    Complete,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum FailureCategory {
    Fixture,
    InvalidUrl,
    NotHttps,
    Network,
    HttpStatus,
    TooLarge,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SidecarObservationPhase {
    Readiness,
    ListenerOwnershipCheck,
    CleanupBeforeKill,
    CleanupAfterKillAttempt,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SidecarSpawnState {
    #[default]
    NotAttempted,
    SpawnFailedUnknown,
    Spawned,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SidecarReadinessState {
    #[default]
    NotStarted,
    LastPollNoExitObserved,
    WindowEndedWithoutPoll,
    WindowEndedAfterLastPollNoExit,
    TerminationObserved,
    PollError,
    ReadyObserved,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SidecarPollOutcome {
    #[default]
    NotObserved,
    NoExitObserved,
    PollError,
    TerminationObserved,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidecarPollResult {
    NoExit,
    Error,
    Terminated(Option<i32>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum SidecarExitCodeClass {
    Zero,
    Nonzero,
    Unavailable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct SidecarExitObservation {
    observed_at: SidecarObservationPhase,
    exit_code: Option<i32>,
    exit_code_class: SidecarExitCodeClass,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct SidecarLastPoll {
    phase: Option<SidecarObservationPhase>,
    outcome: SidecarPollOutcome,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct SidecarProcessEvidence {
    spawn: SidecarSpawnState,
    readiness: SidecarReadinessState,
    last_poll: SidecarLastPoll,
    first_recorded_termination: Option<SidecarExitObservation>,
    kill_attempted: bool,
}
impl SidecarProcessEvidence {
    fn mark_spawned(&mut self) {
        self.spawn = SidecarSpawnState::Spawned;
    }

    fn mark_spawn_failed_unknown(&mut self) {
        self.spawn = SidecarSpawnState::SpawnFailedUnknown;
    }

    fn observe_poll(&mut self, phase: SidecarObservationPhase, result: SidecarPollResult) {
        let outcome = match result {
            SidecarPollResult::NoExit => SidecarPollOutcome::NoExitObserved,
            SidecarPollResult::Error => SidecarPollOutcome::PollError,
            SidecarPollResult::Terminated(_) => SidecarPollOutcome::TerminationObserved,
        };
        self.last_poll = SidecarLastPoll {
            phase: Some(phase),
            outcome,
        };
        if phase == SidecarObservationPhase::Readiness {
            self.readiness = match result {
                SidecarPollResult::NoExit => SidecarReadinessState::LastPollNoExitObserved,
                SidecarPollResult::Error => SidecarReadinessState::PollError,
                SidecarPollResult::Terminated(_) => SidecarReadinessState::TerminationObserved,
            };
        }
        if let SidecarPollResult::Terminated(exit_code) = result {
            if self.first_recorded_termination.is_none() {
                self.first_recorded_termination = Some(SidecarExitObservation {
                    observed_at: phase,
                    exit_code,
                    exit_code_class: match exit_code {
                        Some(0) => SidecarExitCodeClass::Zero,
                        Some(_) => SidecarExitCodeClass::Nonzero,
                        None => SidecarExitCodeClass::Unavailable,
                    },
                });
            }
        }
    }

    fn mark_readiness_window_ended(&mut self) {
        self.readiness = match self.readiness {
            SidecarReadinessState::NotStarted => SidecarReadinessState::WindowEndedWithoutPoll,
            SidecarReadinessState::LastPollNoExitObserved => {
                SidecarReadinessState::WindowEndedAfterLastPollNoExit
            }
            state => state,
        };
    }

    fn mark_ready(&mut self) {
        self.readiness = SidecarReadinessState::ReadyObserved;
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkerSlot {
    Front,
    Landing,
    Origin,
}
fn worker_slot_index(slot: WorkerSlot) -> usize {
    match slot {
        WorkerSlot::Front => 0,
        WorkerSlot::Landing => 1,
        WorkerSlot::Origin => 2,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkerOutcome {
    NotStarted,
    Ok,
    Failed,
    Panicked,
    Unknown,
}
#[derive(Clone, Copy, Serialize)]
struct WorkerEvidence {
    slot: WorkerSlot,
    outcome: WorkerOutcome,
    request_count: usize,
    progress_before_cleanup: WorkerProgressSnapshot,
    progress_after_cleanup: WorkerProgressSnapshot,
}
struct WorkerThread {
    slot: WorkerSlot,
    handle: JoinHandle<Result<(), ()>>,
}
#[derive(Serialize)]
struct FailureEvidence {
    schema: &'static str,
    outcome: &'static str,
    primary_stage: FailureStage,
    primary_category: Option<FailureCategory>,
    workers: [WorkerEvidence; 3],
    winhttp_trace: Option<super::machine::TraceSnapshot>,
    sidecar_process: SidecarProcessEvidence,
    cleanup: Cleanup,
    cleanup_evidence_written: bool,
}
fn fetch_failure_category(error: FetchError) -> FailureCategory {
    match error {
        FetchError::InvalidUrl => FailureCategory::InvalidUrl,
        FetchError::NotHttps => FailureCategory::NotHttps,
        FetchError::Network => FailureCategory::Network,
        FetchError::HttpStatus(_) => FailureCategory::HttpStatus,
        FetchError::TooLarge => FailureCategory::TooLarge,
    }
}
fn worker_evidence_mut(
    workers: &mut [WorkerEvidence; 3],
    slot: WorkerSlot,
) -> Option<&mut WorkerEvidence> {
    workers.iter_mut().find(|worker| {
        matches!(
            (worker.slot, slot),
            (WorkerSlot::Front, WorkerSlot::Front)
                | (WorkerSlot::Landing, WorkerSlot::Landing)
                | (WorkerSlot::Origin, WorkerSlot::Origin)
        )
    })
}
fn mark_unjoined_workers_unknown(workers: &mut [WorkerEvidence; 3], unjoined: &[WorkerSlot]) {
    for slot in unjoined {
        if let Some(evidence) = worker_evidence_mut(workers, *slot) {
            evidence.outcome = WorkerOutcome::Unknown;
        }
    }
}
fn worker_outcome(result: Result<Result<(), ()>, Box<dyn std::any::Any + Send>>) -> WorkerOutcome {
    match result {
        Ok(Ok(())) => WorkerOutcome::Ok,
        Ok(Err(())) => WorkerOutcome::Failed,
        Err(_) => WorkerOutcome::Panicked,
    }
}
fn create_failure_evidence(path: &Path, evidence: &FailureEvidence) -> Result<(), ()> {
    create(path, &serde_json::to_vec(evidence).map_err(|_| ())?)
}
fn finalize_failure_evidence(
    run_succeeded: bool,
    primary_stage: FailureStage,
    primary_category: Option<FailureCategory>,
    cleanup: Cleanup,
    cleanup_written: bool,
    workers: [WorkerEvidence; 3],
) -> (FailureEvidence, bool) {
    finalize_failure_evidence_with_trace(
        run_succeeded,
        primary_stage,
        primary_category,
        cleanup,
        cleanup_written,
        workers,
        None,
    )
}
fn finalize_failure_evidence_with_trace(
    run_succeeded: bool,
    mut primary_stage: FailureStage,
    mut primary_category: Option<FailureCategory>,
    cleanup: Cleanup,
    cleanup_written: bool,
    workers: [WorkerEvidence; 3],
    winhttp_trace: Option<super::machine::TraceSnapshot>,
) -> (FailureEvidence, bool) {
    let successful = run_succeeded && cleanup.confirmed() && cleanup_written;
    if successful {
        primary_stage = FailureStage::Complete;
        primary_category = None;
    } else if run_succeeded {
        primary_stage = FailureStage::Cleanup;
        primary_category = Some(FailureCategory::Fixture);
    } else if primary_category.is_none() {
        primary_category = Some(FailureCategory::Fixture);
    }
    (
        FailureEvidence {
            schema: "nextfo-p01-phase-c-failure-evidence-v7",
            outcome: if successful { "succeeded" } else { "failed" },
            primary_stage,
            primary_category,
            workers,
            winhttp_trace,
            sidecar_process: SidecarProcessEvidence::default(),
            cleanup,
            cleanup_evidence_written: cleanup_written,
        },
        successful,
    )
}
fn finalize_and_persist_failure_evidence(
    path: &Path,
    run_succeeded: bool,
    primary_stage: FailureStage,
    primary_category: Option<FailureCategory>,
    cleanup: Cleanup,
    cleanup_written: bool,
    workers: [WorkerEvidence; 3],
) -> Result<FailureEvidence, ()> {
    let (evidence, successful) = finalize_failure_evidence(
        run_succeeded,
        primary_stage,
        primary_category,
        cleanup,
        cleanup_written,
        workers,
    );
    persist_failure_evidence(path, evidence, successful)
}
fn persist_failure_evidence(
    path: &Path,
    evidence: FailureEvidence,
    successful: bool,
) -> Result<FailureEvidence, ()> {
    let evidence_written = create_failure_evidence(path, &evidence).is_ok();
    if successful && evidence_written {
        Ok(evidence)
    } else {
        Err(())
    }
}
struct Fixture {
    cleanup_result: Option<Cleanup>,
    config_owned: bool,
    child: Option<Child>,
    spawn_unknown: bool,
    kill_attempted: bool,
    sidecar_process: SidecarProcessEvidence,
    workers: Vec<WorkerThread>,
    worker_evidence: [WorkerEvidence; 3],
    counts: [Arc<AtomicUsize>; 3],
    worker_progress: [WorkerProgress; 3],
    stop: Arc<AtomicBool>,
    sockets: Arc<Mutex<Vec<std::net::TcpStream>>>,
    listeners: Vec<Arc<TcpListener>>,
    addresses: Vec<SocketAddrV4>,
    config: PathBuf,
}
impl Fixture {
    fn cleanup(&mut self) -> Cleanup {
        if let Some(result) = &self.cleanup_result {
            return result.clone();
        }
        let mut terminal = !self.spawn_unknown;
        if let Some(c) = self.child.as_mut() {
            terminal = match c.try_wait() {
                Ok(Some(status)) => {
                    self.sidecar_process.observe_poll(
                        SidecarObservationPhase::CleanupBeforeKill,
                        SidecarPollResult::Terminated(status.code()),
                    );
                    true
                }
                Ok(None) => {
                    self.sidecar_process.observe_poll(
                        SidecarObservationPhase::CleanupBeforeKill,
                        SidecarPollResult::NoExit,
                    );
                    false
                }
                Err(_) => {
                    self.sidecar_process.observe_poll(
                        SidecarObservationPhase::CleanupBeforeKill,
                        SidecarPollResult::Error,
                    );
                    false
                }
            };
            if !terminal && !self.kill_attempted {
                self.kill_attempted = true;
                self.sidecar_process.kill_attempted = true;
                // Direct child only here; the inherited owner Job is
                // kill-on-close with breakaway forbidden (verified in
                // run()), which covers any descendant tree when the
                // owner closes. Config deletion failure is reported
                // via Cleanup.config_absent, never hidden.
                let _ = c.kill();
            }
            let end = Instant::now() + IO_BUDGET;
            while !terminal && Instant::now() < end {
                terminal = match c.try_wait() {
                    Ok(Some(status)) => {
                        self.sidecar_process.observe_poll(
                            SidecarObservationPhase::CleanupAfterKillAttempt,
                            SidecarPollResult::Terminated(status.code()),
                        );
                        true
                    }
                    Ok(None) => {
                        self.sidecar_process.observe_poll(
                            SidecarObservationPhase::CleanupAfterKillAttempt,
                            SidecarPollResult::NoExit,
                        );
                        false
                    }
                    Err(_) => {
                        self.sidecar_process.observe_poll(
                            SidecarObservationPhase::CleanupAfterKillAttempt,
                            SidecarPollResult::Error,
                        );
                        false
                    }
                };
                if !terminal {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
        self.stop.store(true, Ordering::SeqCst);
        let mut shutdown_summary = SocketShutdownSummary::default();
        let mut expected_shutdown_attempts = 0;
        let mut registry_known = true;
        match self.sockets.lock() {
            Ok(sockets) => {
                expected_shutdown_attempts += sockets.len();
                shutdown_summary.merge(shutdown_all(&sockets, |socket| {
                    socket.shutdown(std::net::Shutdown::Both)
                }));
            }
            Err(_) => registry_known = false,
        }
        self.listeners.clear();
        let end = Instant::now() + IO_BUDGET;
        while self.workers.iter().any(|w| !w.handle.is_finished()) && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
        let joined = self.workers.iter().all(|w| w.handle.is_finished());
        let mut worker_success = joined;
        if joined {
            for w in self.workers.drain(..) {
                let outcome = worker_outcome(w.handle.join());
                worker_success &= matches!(outcome, WorkerOutcome::Ok);
                if let Some(evidence) = worker_evidence_mut(&mut self.worker_evidence, w.slot) {
                    evidence.outcome = outcome;
                }
            }
        } else {
            let unjoined: Vec<_> = self.workers.iter().map(|worker| worker.slot).collect();
            mark_unjoined_workers_unknown(&mut self.worker_evidence, &unjoined);
        }
        let mut final_registry_terminal = false;
        let mut registry_released = false;
        if joined {
            match self.sockets.lock() {
                Ok(mut sockets) => {
                    let expected_attempts = sockets.len();
                    expected_shutdown_attempts += expected_attempts;
                    let final_pass =
                        shutdown_all(&sockets, |socket| socket.shutdown(std::net::Shutdown::Both));
                    final_registry_terminal = final_pass.all_terminal(expected_attempts);
                    shutdown_summary.merge(final_pass);
                    sockets.clear();
                    registry_released = sockets.is_empty();
                }
                Err(_) => registry_known = false,
            }
        }
        let absent = if terminal && self.config_owned {
            match fs::remove_file(&self.config) {
                Ok(()) => true,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
                Err(_) => false,
            }
        } else {
            matches!(fs::symlink_metadata(&self.config), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        };
        let mut rebound = Vec::new();
        for a in &self.addresses {
            rebound.push(if terminal && joined {
                match TcpListener::bind(a) {
                    Ok(l) => {
                        drop(l);
                        true
                    }
                    Err(_) => false,
                }
            } else {
                false
            });
        }
        let result = Cleanup {
            child_terminal: terminal,
            workers_joined: joined,
            workers_success: worker_success,
            sockets_shutdown: registry_known
                && shutdown_summary.all_succeeded(expected_shutdown_attempts),
            socket_shutdown_attempts: shutdown_summary.attempted,
            socket_shutdown_succeeded: shutdown_summary.succeeded,
            socket_shutdown_not_connected: shutdown_summary.not_connected,
            socket_shutdown_failed: shutdown_summary.failed,
            sockets_terminal: joined
                && registry_known
                && final_registry_terminal
                && registry_released
                && shutdown_summary.all_terminal(expected_shutdown_attempts),
            socket_handles_released: joined && registry_released,
            config_absent: absent,
            ports_rebound: rebound,
        };
        self.cleanup_result = Some(result.clone());
        result
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.cleanup();
    }
}
fn bound() -> Result<(Arc<TcpListener>, SocketAddrV4), ()> {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| ())?;
    l.set_nonblocking(true).map_err(|_| ())?;
    let a = loopback(l.local_addr().map_err(|_| ())?).map_err(|_| ())?;
    Ok((Arc::new(l), a))
}
fn config(proxy: SocketAddrV4, front: SocketAddrV4, landing: SocketAddrV4) -> String {
    format!("port: {}\nsocks-port: 0\nallow-lan: false\nbind-address: 127.0.0.1\nmode: rule\nipv6: false\nlog-level: silent\nproxies:\n  - name: front\n    type: socks5\n    server: 127.0.0.1\n    port: {}\n  - name: landing\n    type: socks5\n    server: 127.0.0.1\n    port: {}\n    connect-via: front\nrules:\n  - MATCH,landing\n",proxy.port(),front.port(),landing.port())
}
fn owner_evidence(inherited: bool, exact_member: bool, flags: u32) -> bool {
    inherited
        && exact_member
        && flags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE != 0
        && flags & (JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK) == 0
}
fn verify_inherited_owner(value: usize) -> Result<(), ()> {
    if value == 0 || value == usize::MAX {
        return Err(());
    }
    let handle = value as *mut std::ffi::c_void;
    let mut handle_flags = 0;
    let mut member = 0;
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    let mut length = 0;
    if unsafe { GetHandleInformation(handle, &mut handle_flags) } == 0
        || unsafe { IsProcessInJob(GetCurrentProcess(), handle, &mut member) } == 0
        || unsafe {
            QueryInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&info) as u32,
                &mut length,
            )
        } == 0
        || length as usize != size_of_val(&info)
        || !owner_evidence(
            handle_flags & HANDLE_FLAG_INHERIT != 0,
            member != 0,
            info.BasicLimitInformation.LimitFlags,
        )
    {
        return Err(());
    }
    if unsafe { CloseHandle(handle) } == 0 {
        return Err(());
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct ListenerFact {
    address: Ipv4Addr,
    port: u16,
    pid: u32,
    listening: bool,
}
fn matching_listener(
    pid: u32,
    port: u16,
    rows: impl IntoIterator<Item = ListenerFact>,
) -> Result<SocketAddrV4, ()> {
    if pid == 0 {
        return Err(());
    }
    let matching: Vec<_> = rows
        .into_iter()
        .filter(|r| {
            r.listening
                && r.port == port
                && (r.address == Ipv4Addr::LOCALHOST || r.address == Ipv4Addr::UNSPECIFIED)
        })
        .collect();
    match matching.as_slice() {
        [r] if r.pid == pid && r.address == Ipv4Addr::LOCALHOST => {
            Ok(SocketAddrV4::new(r.address, r.port))
        }
        _ => Err(()),
    }
}
fn owned_listener(
    child: &mut Child,
    expected: SocketAddrV4,
    sidecar_process: &mut SidecarProcessEvidence,
) -> Result<SocketAddrV4, ()> {
    use windows_sys::Win32::{
        Foundation::ERROR_INSUFFICIENT_BUFFER,
        NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
            MIB_TCP_STATE_LISTEN, TCP_TABLE_OWNER_PID_LISTENER,
        },
        Networking::WinSock::AF_INET,
    };
    match child.try_wait() {
        Ok(Some(status)) => {
            sidecar_process.observe_poll(
                SidecarObservationPhase::ListenerOwnershipCheck,
                SidecarPollResult::Terminated(status.code()),
            );
            return Err(());
        }
        Ok(None) => sidecar_process.observe_poll(
            SidecarObservationPhase::ListenerOwnershipCheck,
            SidecarPollResult::NoExit,
        ),
        Err(_) => {
            sidecar_process.observe_poll(
                SidecarObservationPhase::ListenerOwnershipCheck,
                SidecarPollResult::Error,
            );
            return Err(());
        }
    }
    let mut length = 0;
    let first = unsafe {
        GetExtendedTcpTable(
            null_mut(),
            &mut length,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if first != ERROR_INSUFFICIENT_BUFFER || !(4..=1024 * 1024).contains(&length) {
        return Err(());
    }
    let mut table = vec![0u32; (length as usize).div_ceil(size_of::<u32>())];
    let capacity = table.len() * size_of::<u32>();
    length = capacity as u32;
    if unsafe {
        GetExtendedTcpTable(
            table.as_mut_ptr().cast(),
            &mut length,
            0,
            AF_INET as u32,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    } != 0
    {
        return Err(());
    }
    let offset = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
    let count = table[0] as usize;
    if length as usize > capacity
        || count
            .checked_mul(size_of::<MIB_TCPROW_OWNER_PID>())
            .and_then(|n| n.checked_add(offset))
            .is_none_or(|n| n > length as usize)
    {
        return Err(());
    }
    let mut relevant = Vec::new();
    for i in 0..count {
        let r = unsafe {
            std::ptr::read_unaligned(
                table
                    .as_ptr()
                    .cast::<u8>()
                    .add(offset + i * size_of::<MIB_TCPROW_OWNER_PID>())
                    .cast::<MIB_TCPROW_OWNER_PID>(),
            )
        };
        let raw = r.dwLocalPort.to_ne_bytes();
        let port = u16::from_be_bytes([raw[0], raw[1]]);
        if port == expected.port() {
            relevant.push(ListenerFact {
                address: Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()),
                port,
                pid: r.dwOwningPid,
                listening: r.dwState == MIB_TCP_STATE_LISTEN as u32,
            });
        }
    }
    match child.try_wait() {
        Ok(Some(status)) => {
            sidecar_process.observe_poll(
                SidecarObservationPhase::ListenerOwnershipCheck,
                SidecarPollResult::Terminated(status.code()),
            );
            return Err(());
        }
        Ok(None) => sidecar_process.observe_poll(
            SidecarObservationPhase::ListenerOwnershipCheck,
            SidecarPollResult::NoExit,
        ),
        Err(_) => {
            sidecar_process.observe_poll(
                SidecarObservationPhase::ListenerOwnershipCheck,
                SidecarPollResult::Error,
            );
            return Err(());
        }
    }
    matching_listener(child.id(), expected.port(), relevant)
}
fn run(approval_path: &Path, sidecar: &Path) -> Result<(), ()> {
    let approval_bytes = fixed_read(approval_path)?;
    let approval: Preparation = serde_json::from_slice(&approval_bytes).map_err(|_| ())?;
    use std::os::windows::fs::OpenOptionsExt;
    let sidecar_guard = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(sidecar)
        .map_err(|_| ())?;
    let actual_parent =
        nextfo_p01_owner_launcher::observe_parent(&approval.owner_executable).map_err(|_| ())?;
    let observed = Pins {
        owner_source: nextfo_p01_owner_launcher::source_hash(),
        owner_executable: actual_parent.image_sha().to_owned(),
        workspace_manifest: nextfo_p01_owner_launcher::workspace_manifest_sha(),
        source: source_hash(),
        executable: file_hash(&std::env::current_exe().map_err(|_| ())?)?,
        sidecar: file_hash(sidecar)?,
        prepared: String::new(),
    };
    if std::env::var("NEXTFO_P01_OWNER_SOURCE").map_err(|_| ())? != observed.owner_source
        || std::env::var("NEXTFO_P01_OWNER_EXECUTABLE_SHA256").map_err(|_| ())?
            != observed.owner_executable
        || std::env::var("NEXTFO_P01_WORKSPACE_MANIFEST").map_err(|_| ())?
            != observed.workspace_manifest
        || observed.sidecar != SIDECAR_SHA
        || !preparation_ok(&approval, &observed, now_unix()?)
    {
        return Err(());
    }
    // Require the exact inherited Job, not membership in an arbitrary Job.
    // Close this process's duplicate before any fixture resource is created so
    // it cannot defeat the external owner's last-handle kill-on-close policy.
    let owner_handle: usize = std::env::var("NEXTFO_P01_PHASE_C_OWNER_JOB")
        .map_err(|_| ())?
        .parse()
        .map_err(|_| ())?;
    if !actual_parent.still_running() {
        return Err(());
    }
    verify_inherited_owner(owner_handle)?;
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|_| ())?;
    let parent = workspace.join("target");
    if !parent.exists() {
        fs::create_dir(&parent).map_err(|_| ())?;
    }
    use std::os::windows::fs::MetadataExt;
    if fs::symlink_metadata(&parent)
        .map_err(|_| ())?
        .file_attributes()
        & 0x400
        != 0
        || !parent
            .canonicalize()
            .map_err(|_| ())?
            .starts_with(&workspace)
    {
        return Err(());
    }
    // S-32: approval records and consumption markers live outside the
    // workspace in Root-provisioned directories this process cannot
    // author in or delete from. Both are verified before anything is
    // created; missing or writable provisioning refuses the run.
    let approval_dir = provisioned_dir(APPROVAL_DIR_ENV, &workspace, APPROVAL_DIR_FORBIDDEN)?;
    let consumed_dir = provisioned_dir(CONSUMED_DIR_ENV, &workspace, CONSUMED_DIR_FORBIDDEN)?;
    // Burn the preparation in the consumed store first: replaying it from
    // a deleted run root or a copied workspace hits this marker.
    let preparation_marker = consumed_dir.join(format!("{}-preparation.consumed", approval.run_id));
    create(
        &preparation_marker,
        &serde_json::to_vec(&serde_json::json!({
            "case": CASE,
            "run_id": approval.run_id,
            "preparation_sha256": hex(&approval_bytes),
            "expires_at_unix": approval.expires_at_unix,
            "consumed_before_fixture": true,
        }))
        .map_err(|_| ())?,
    )?;
    if !current_token_lacks(&preparation_marker, CONSUMED_MARKER_FORBIDDEN)? {
        return Err(());
    }
    let root = parent.join(format!("p01-phase-c-{}", approval.run_id));
    fs::create_dir(&root).map_err(|_| ())?;
    // S-38: failures after the run root exists must leave evidence.
    // The guard writes an early-failure marker on drop unless the
    // full failure-evidence.json was persisted (disarmed below).
    struct EarlyFailureMarker {
        root: PathBuf,
        armed: bool,
    }
    impl Drop for EarlyFailureMarker {
        fn drop(&mut self) {
            if self.armed
                && !self.root.join("failure-evidence.json").exists()
                && !self.root.join("early-failure.json").exists()
            {
                let _ = create(
                    &self.root.join("early-failure.json"),
                    b"{\"schema\":\"nextfo-p01-phase-c-early-failure-v1\",\"stage\":\"before-fixture-evidence\"}\n",
                );
            }
        }
    }
    let mut early_failure = EarlyFailureMarker {
        root: root.clone(),
        armed: true,
    };
    create(
        &root.join("preparation-consumed"),
        b"one fresh preparation\n",
    )?;
    let (front, fp) = bound()?;
    let (landing, lp) = bound()?;
    let (origin_listener, op) = bound()?;
    let (reservation, proxy) = bound()?;
    let key = rcgen::generate_simple_self_signed(vec![HOST.to_owned()]).map_err(|_| ())?;
    let leaf = key.cert.der().to_vec();
    let server = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![key.cert.der().clone()],
            rustls::pki_types::PrivatePkcs8KeyDer::from(key.signing_key.serialize_der()).into(),
        )
        .map_err(|_| ())?;
    let cfg = config(proxy, fp, lp);
    let mut input = Sha256::new();
    for b in [
        cfg.as_bytes(),
        HOST.as_bytes(),
        PATH.as_bytes(),
        RESPONSE,
        &leaf,
        proxy.to_string().as_bytes(),
        op.to_string().as_bytes(),
    ] {
        input.update((b.len() as u64).to_be_bytes());
        input.update(b);
    }
    input.update(owner_handle.to_le_bytes());
    let expected = Manifest {
        case: CASE.into(),
        run_id: approval.run_id,
        pins: Pins {
            prepared: format!("{:x}", input.finalize()),
            ..observed
        },
    };
    create(
        &root.join("prepared.json"),
        &serde_json::to_vec(&expected).map_err(|_| ())?,
    )?;
    // Root authors manifest/review first and release last, as the
    // principal that owns the approval directory; this process can only
    // read them. The ACL is re-verified after the read so a directory
    // made writable during the wait cannot smuggle records in.
    let end = Instant::now() + APPROVAL_WAIT;
    while !approval_dir.join("release.json").is_file() {
        if Instant::now() >= end {
            return Err(());
        }
        thread::sleep(Duration::from_millis(10));
    }
    let mb = fixed_read(&approval_dir.join("manifest.json"))?;
    let rb = fixed_read(&approval_dir.join("review.json"))?;
    let m: Manifest = serde_json::from_slice(&mb).map_err(|_| ())?;
    let review: Review = serde_json::from_slice(&rb).map_err(|_| ())?;
    let release_bytes = fixed_read(&approval_dir.join("release.json"))?;
    let release: Release = serde_json::from_slice(&release_bytes).map_err(|_| ())?;
    if !current_token_lacks(&approval_dir, APPROVAL_DIR_FORBIDDEN)?
        || !binding_ok(&m, &review, &release, &mb, &rb, &expected, now_unix()?)
    {
        return Err(());
    }
    let consumed = serde_json::json!({"case":CASE,"run_id":expected.run_id,"pins":expected.pins,
        "manifest_sha256":hex(&mb),"review_sha256":hex(&rb),"release_sha256":hex(&release_bytes),
        "allowed_invocations":1,"consumed_before_child_launch":true});
    create(
        &root.join("release-consumed"),
        &serde_json::to_vec(&consumed).map_err(|_| ())?,
    )?;
    // S-32: the binding one-shot marker is the consumed-store copy, which
    // this process cannot delete; the run-root copy is evidence only.
    let release_marker = consumed_dir.join(format!("{}-release.consumed", expected.run_id));
    create(
        &release_marker,
        &serde_json::to_vec(&consumed).map_err(|_| ())?,
    )?;
    if !current_token_lacks(&release_marker, CONSUMED_MARKER_FORBIDDEN)? {
        return Err(());
    }
    let mut fixture = Fixture {
        cleanup_result: None,
        config_owned: false,
        child: None,
        spawn_unknown: false,
        kill_attempted: false,
        sidecar_process: SidecarProcessEvidence::default(),
        workers: Vec::new(),
        worker_evidence: [
            WorkerEvidence {
                slot: WorkerSlot::Front,
                outcome: WorkerOutcome::NotStarted,
                request_count: 0,
                progress_before_cleanup: WorkerProgressSnapshot::default(),
                progress_after_cleanup: WorkerProgressSnapshot::default(),
            },
            WorkerEvidence {
                slot: WorkerSlot::Landing,
                outcome: WorkerOutcome::NotStarted,
                request_count: 0,
                progress_before_cleanup: WorkerProgressSnapshot::default(),
                progress_after_cleanup: WorkerProgressSnapshot::default(),
            },
            WorkerEvidence {
                slot: WorkerSlot::Origin,
                outcome: WorkerOutcome::NotStarted,
                request_count: 0,
                progress_before_cleanup: WorkerProgressSnapshot::default(),
                progress_after_cleanup: WorkerProgressSnapshot::default(),
            },
        ],
        counts: std::array::from_fn(|_| Arc::new(AtomicUsize::new(0))),
        worker_progress: std::array::from_fn(|_| WorkerProgress::new()),
        stop: Arc::new(AtomicBool::new(false)),
        sockets: Arc::new(Mutex::new(Vec::new())),
        listeners: vec![front.clone(), landing.clone(), origin_listener.clone()],
        addresses: vec![fp, lp, op, proxy],
        config: root.join("synthetic.yaml"),
    };
    let mut stage = FailureStage::ConfigWrite;
    let mut category = None;
    let mut winhttp_trace = None;
    let result = (|| {
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&fixture.config)
            .map_err(|_| ())?;
        fixture.config_owned = true;
        output.write_all(cfg.as_bytes()).map_err(|_| ())?;
        output.sync_all().map_err(|_| ())?;
        drop(output);
        let end = Instant::now() + RUN_BUDGET;
        for (slot, l, expected_target, target, count) in [
            (
                WorkerSlot::Front,
                front.clone(),
                front_expected_target(lp.port()),
                lp,
                fixture.counts[0].clone(),
            ),
            (
                WorkerSlot::Landing,
                landing.clone(),
                landing_expected_target(op.port()),
                op,
                fixture.counts[1].clone(),
            ),
        ] {
            stage = match slot {
                WorkerSlot::Front => FailureStage::WorkerStartFront,
                WorkerSlot::Landing => FailureStage::WorkerStartLanding,
                WorkerSlot::Origin => unreachable!(),
            };
            let stop = fixture.stop.clone();
            let sockets = fixture.sockets.clone();
            let progress = fixture.worker_progress[worker_slot_index(slot)].clone();
            let observation = WorkerObservation { count, progress };
            let thread_observation = observation.clone();
            match thread::Builder::new().spawn(move || {
                observation.run(|| {
                    socks(
                        l,
                        expected_target,
                        target,
                        stop,
                        sockets,
                        thread_observation,
                        end,
                    )
                })
            }) {
                Ok(handle) => {
                    if let Some(evidence) = worker_evidence_mut(&mut fixture.worker_evidence, slot)
                    {
                        evidence.outcome = WorkerOutcome::Unknown;
                    }
                    fixture.workers.push(WorkerThread { slot, handle });
                }
                Err(_) => {
                    if let Some(evidence) = worker_evidence_mut(&mut fixture.worker_evidence, slot)
                    {
                        evidence.outcome = WorkerOutcome::Failed;
                    }
                    return Err(());
                }
            }
        }
        stage = FailureStage::WorkerStartOrigin;
        let stop = fixture.stop.clone();
        let sockets = fixture.sockets.clone();
        let count = fixture.counts[2].clone();
        let progress = fixture.worker_progress[worker_slot_index(WorkerSlot::Origin)].clone();
        let observation = WorkerObservation { count, progress };
        let thread_observation = observation.clone();
        let listener = origin_listener.clone();
        match thread::Builder::new().spawn(move || {
            observation.run(|| {
                origin(
                    listener,
                    Arc::new(server),
                    stop,
                    sockets,
                    thread_observation,
                    end,
                )
            })
        }) {
            Ok(handle) => {
                if let Some(evidence) =
                    worker_evidence_mut(&mut fixture.worker_evidence, WorkerSlot::Origin)
                {
                    evidence.outcome = WorkerOutcome::Unknown;
                }
                fixture.workers.push(WorkerThread {
                    slot: WorkerSlot::Origin,
                    handle,
                });
            }
            Err(_) => {
                if let Some(evidence) =
                    worker_evidence_mut(&mut fixture.worker_evidence, WorkerSlot::Origin)
                {
                    evidence.outcome = WorkerOutcome::Failed;
                }
                return Err(());
            }
        }
        drop(reservation);
        stage = FailureStage::SidecarStart;
        use std::os::windows::process::CommandExt;
        let system_root = std::env::var_os("SystemRoot").ok_or(())?;
        fixture.child = match Command::new(sidecar)
            .env_clear()
            .env("SystemRoot", system_root)
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-d"])
            .arg(&root)
            .arg("-f")
            .arg(&fixture.config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => Some(c),
            Err(_) => {
                fixture.spawn_unknown = true;
                fixture.sidecar_process.mark_spawn_failed_unknown();
                return Err(());
            }
        };
        fixture.sidecar_process.mark_spawned();
        stage = FailureStage::SidecarReady;
        let ready_end = Instant::now() + Duration::from_secs(3);
        let mut ready = false;
        while Instant::now() < ready_end {
            match fixture.child.as_mut().ok_or(())?.try_wait() {
                Ok(Some(status)) => {
                    fixture.sidecar_process.observe_poll(
                        SidecarObservationPhase::Readiness,
                        SidecarPollResult::Terminated(status.code()),
                    );
                    // This is an observation point, not a cause or a claim
                    // about who terminated the child.
                    stage = FailureStage::SidecarExitedEarly;
                    return Err(());
                }
                Ok(None) => fixture.sidecar_process.observe_poll(
                    SidecarObservationPhase::Readiness,
                    SidecarPollResult::NoExit,
                ),
                Err(_) => {
                    fixture
                        .sidecar_process
                        .observe_poll(SidecarObservationPhase::Readiness, SidecarPollResult::Error);
                    return Err(());
                }
            }
            if let Ok(s) =
                std::net::TcpStream::connect_timeout(&proxy.into(), Duration::from_millis(20))
            {
                // This transient readiness stream is settled synchronously;
                // retaining a clone would require a second shutdown at cleanup.
                s.shutdown(std::net::Shutdown::Both).map_err(|_| ())?;
                drop(s);
                ready = true;
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if !ready {
            // The window ended after a prior poll observed no termination;
            // this does not establish the child's state at the deadline.
            fixture.sidecar_process.mark_readiness_window_ended();
            stage = FailureStage::SidecarUnready;
            return Err(());
        }
        fixture.sidecar_process.mark_ready();
        stage = FailureStage::OwnerCheck;
        if !actual_parent.still_running() {
            return Err(());
        }
        stage = FailureStage::ListenerCheck;
        let observed = owned_listener(
            fixture.child.as_mut().ok_or(())?,
            proxy,
            &mut fixture.sidecar_process,
        )?;
        let checked = CheckedProxyPort::from_config_and_readiness(proxy.into(), observed.into())
            .map_err(|_| ())?;
        stage = FailureStage::OriginSetup;
        let origin = OriginFixture::from_memory(&origin_listener, &leaf).map_err(|_| ())?;
        let context = OperationContext::with_budget(
            end.saturating_duration_since(Instant::now()),
            Arc::new(|| false),
        );
        stage = FailureStage::WinHttpCase;
        let mut case = super::Case::new(
            fixture.child.as_mut().ok_or(())?,
            checked,
            &origin,
            &context,
        )
        .map_err(|error| {
            category = Some(fetch_failure_category(error));
        })?;
        stage = FailureStage::WinHttpGet;
        let get_result = super::get(&mut case, &context);
        winhttp_trace = Some(case.diagnostic_snapshot());
        get_result.map_err(|error| {
            category = Some(fetch_failure_category(error));
        })?;
        while fixture.workers.iter().any(|w| !w.handle.is_finished()) && Instant::now() < end {
            thread::sleep(Duration::from_millis(2));
        }
        stage = FailureStage::WorkerCounts;
        if fixture.counts.iter().any(|n| n.load(Ordering::SeqCst) != 1) {
            return Err(());
        }
        Ok(())
    })();
    for index in 0..fixture.worker_evidence.len() {
        fixture.worker_evidence[index].progress_before_cleanup =
            fixture.worker_progress[index].snapshot();
    }
    drop(front);
    drop(landing);
    drop(origin_listener);
    let _sidecar_guard = &sidecar_guard;
    let cleanup = fixture.cleanup();
    for (worker, count) in fixture.worker_evidence.iter_mut().zip(&fixture.counts) {
        worker.request_count = count.load(Ordering::SeqCst);
    }
    for index in 0..fixture.worker_evidence.len() {
        fixture.worker_evidence[index].progress_after_cleanup =
            fixture.worker_progress[index].snapshot();
    }
    let cleanup_written = serde_json::to_vec(&cleanup)
        .map_err(|_| ())
        .and_then(|bytes| create(&root.join("cleanup.json"), &bytes))
        .is_ok();
    let (mut failure_evidence, successful) = finalize_failure_evidence_with_trace(
        result.is_ok(),
        stage,
        category,
        cleanup,
        cleanup_written,
        fixture.worker_evidence,
        winhttp_trace,
    );
    let mut sidecar_process = fixture.sidecar_process;
    sidecar_process.kill_attempted = fixture.kill_attempted;
    failure_evidence.sidecar_process = sidecar_process;
    if persist_failure_evidence(
        &root.join("failure-evidence.json"),
        failure_evidence,
        successful,
    )
    .is_err()
    {
        return Err(());
    }
    early_failure.armed = false;
    Ok(())
}
#[test]
#[ignore = "Phase C: explicit Root-reviewed fresh preparation/release; real loopback/WinHTTP/sidecar; never CI"]
fn production_engine_phase_c_fresh_run() {
    let a = std::env::var("NEXTFO_P01_PHASE_C_OPT_IN").ok();
    let b = std::env::var("NEXTFO_P01_PHASE_C_FIXTURE_OPT_IN").ok();
    assert!(opt_in(a.as_deref(), b.as_deref()), "Phase C not opted in");
    let approval = std::env::var_os("NEXTFO_P01_PHASE_C_PREPARATION")
        .expect("private preparation approval required");
    let sidecar = std::env::var_os("NEXTFO_P01_PHASE_C_SIDECAR").expect("pinned sidecar required");
    assert!(
        run(Path::new(&approval), Path::new(&sidecar)).is_ok(),
        "Phase C incomplete; retain private evidence; no retry"
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn cleanup_shutdown_attempts_every_registered_socket() {
        let mut attempted = Vec::new();
        let summary = shutdown_all(&[0, 1, 2], |item| {
            attempted.push(*item);
            if *item == 0 || *item == 2 {
                Err(std::io::Error::other("synthetic shutdown failure"))
            } else {
                Ok(())
            }
        });

        assert_eq!(attempted, [0, 1, 2]);
        assert_eq!(summary.attempted, 3);
        assert_eq!(summary.succeeded, 1);
        assert_eq!(summary.failed, 2);
    }

    #[test]
    fn shutdown_summary_classifies_only_exact_not_connected_as_terminal() {
        let mut summary = SocketShutdownSummary::default();
        assert!(summary.record(Ok(())));
        assert!(!summary.record(Err(std::io::Error::from_raw_os_error(WSAENOTCONN,))));
        assert!(!summary.record(Err(std::io::Error::new(
            std::io::ErrorKind::NotConnected,
            "synthetic rawless error",
        ))));
        assert!(!summary.record(Err(std::io::Error::from_raw_os_error(10054))));

        assert_eq!(summary.attempted, 4);
        assert_eq!(summary.succeeded, 1);
        assert_eq!(summary.not_connected, 1);
        assert_eq!(summary.failed, 2);
        assert!(!summary.all_terminal(4));
        assert!(!summary.all_terminal(5));
        assert!(!summary.all_succeeded(4));

        let mut known_terminal = SocketShutdownSummary::default();
        assert!(!known_terminal.record(Err(std::io::Error::from_raw_os_error(WSAENOTCONN,))));
        assert!(known_terminal.all_terminal(1));
        assert!(!known_terminal.all_terminal(2));
        assert!(!known_terminal.all_succeeded(1));

        let first_pass = shutdown_all(&[0], |_| {
            Err(std::io::Error::other("synthetic first-pass failure"))
        });
        let later_pass = shutdown_all(&[1], |_| Ok(()));
        let mut merged = first_pass;
        merged.merge(later_pass);
        assert_eq!(merged.attempted, 2);
        assert_eq!(merged.succeeded, 1);
        assert_eq!(merged.failed, 1);
        assert!(!merged.all_terminal(2));
    }

    #[test]
    fn disconnected_terminal_requires_released_joined_registry_and_old_gates() {
        let sample = sample_failure_evidence();
        let mut cleanup = sample.cleanup;
        cleanup.workers_success = true;
        cleanup.sockets_shutdown = false;
        cleanup.socket_shutdown_attempts = 1;
        cleanup.socket_shutdown_succeeded = 0;
        cleanup.socket_shutdown_not_connected = 1;
        cleanup.socket_shutdown_failed = 0;
        cleanup.sockets_terminal = true;
        cleanup.socket_handles_released = true;
        let mut workers = sample.workers;
        for worker in &mut workers {
            worker.outcome = WorkerOutcome::Ok;
            worker.request_count = 1;
        }

        let (_, accepted) = finalize_failure_evidence(
            true,
            FailureStage::WorkerCounts,
            None,
            cleanup.clone(),
            true,
            workers,
        );
        assert!(accepted);

        let mut missing_release = cleanup.clone();
        missing_release.socket_handles_released = false;
        assert!(
            !finalize_failure_evidence(
                true,
                FailureStage::WorkerCounts,
                None,
                missing_release,
                true,
                workers,
            )
            .1
        );

        let mut unknown_shutdown = cleanup;
        unknown_shutdown.socket_shutdown_attempts = 2;
        unknown_shutdown.socket_shutdown_failed = 1;
        unknown_shutdown.sockets_terminal = false;
        assert!(
            !finalize_failure_evidence(
                true,
                FailureStage::WorkerCounts,
                None,
                unknown_shutdown,
                true,
                workers,
            )
            .1
        );

        workers[0].request_count = 0;
        let mut count_failure = sample_failure_evidence().cleanup;
        count_failure.workers_success = true;
        count_failure.sockets_shutdown = false;
        count_failure.socket_shutdown_attempts = 1;
        count_failure.socket_shutdown_succeeded = 0;
        count_failure.socket_shutdown_not_connected = 1;
        count_failure.sockets_terminal = true;
        count_failure.socket_handles_released = true;
        // The unchanged run gate rejects this zero-count worker before cleanup;
        // this vector verifies that cleanup evidence cannot replace that cause.
        let (count_failed_evidence, accepted) = finalize_failure_evidence(
            false,
            FailureStage::WorkerCounts,
            Some(FailureCategory::Fixture),
            count_failure,
            true,
            workers,
        );
        assert!(!accepted);
        assert_eq!(
            count_failed_evidence.primary_stage,
            FailureStage::WorkerCounts
        );
        assert_eq!(count_failed_evidence.workers[0].request_count, 0);
    }

    #[test]
    fn front_target_matches_pinned_proxy_connector_domain_form() {
        let port = 23_001;
        let connector_target = SocksTarget {
            host: SocksHost::Domain(b"127.0.0.1".to_vec()),
            port,
        };
        assert!(socks_target_matches(
            &connector_target,
            &front_expected_target(port)
        ));
    }

    #[test]
    fn socks_target_check_rejects_wrong_host_port_and_address_type() {
        let port = 23_001;
        let expected_front = front_expected_target(port);
        assert!(!socks_target_matches(
            &SocksTarget {
                host: SocksHost::Domain(b"127.0.0.2".to_vec()),
                port,
            },
            &expected_front
        ));
        assert!(!socks_target_matches(
            &SocksTarget {
                host: SocksHost::Domain(b"127.0.0.1".to_vec()),
                port: port + 1,
            },
            &expected_front
        ));
        assert!(!socks_target_matches(
            &SocksTarget {
                host: SocksHost::Ipv4(Ipv4Addr::LOCALHOST.octets()),
                port,
            },
            &expected_front
        ));
        assert!(!socks_target_matches(
            &SocksTarget {
                host: SocksHost::Domain(Ipv4Addr::LOCALHOST.octets().to_vec()),
                port,
            },
            &SocksTarget {
                host: SocksHost::Ipv4(Ipv4Addr::LOCALHOST.octets()),
                port,
            }
        ));
        assert_eq!(socks_address_type(1), Some(SocksAddressType::Ipv4));
        assert_eq!(socks_address_type(3), Some(SocksAddressType::Domain));
        assert_eq!(socks_address_type(4), None);
    }

    #[test]
    fn landing_target_remains_exact_synthetic_domain_and_port() {
        let port = 23_003;
        let expected = SocksTarget {
            host: SocksHost::Domain(b"p01-origin.invalid".to_vec()),
            port,
        };
        assert!(socks_target_matches(
            &landing_expected_target(port),
            &expected
        ));
        assert!(!socks_target_matches(
            &SocksTarget {
                host: SocksHost::Domain(b"other.synthetic".to_vec()),
                port: expected.port,
            },
            &expected
        ));
        assert!(!socks_target_matches(
            &SocksTarget {
                host: expected.host.clone(),
                port: expected.port + 1,
            },
            &expected
        ));
    }

    fn sample_failure_evidence() -> FailureEvidence {
        FailureEvidence {
            schema: "nextfo-p01-phase-c-failure-evidence-v7",
            outcome: "failed",
            primary_stage: FailureStage::WinHttpGet,
            primary_category: Some(FailureCategory::Network),
            workers: [
                WorkerEvidence {
                    slot: WorkerSlot::Front,
                    outcome: WorkerOutcome::Failed,
                    request_count: 0,
                    progress_before_cleanup: WorkerProgressSnapshot {
                        last_stage: WorkerStage::SocksGreeting,
                        first_error_stage: Some(WorkerStage::SocksGreeting),
                    },
                    progress_after_cleanup: WorkerProgressSnapshot {
                        last_stage: WorkerStage::SocksGreeting,
                        first_error_stage: Some(WorkerStage::SocksGreeting),
                    },
                },
                WorkerEvidence {
                    slot: WorkerSlot::Landing,
                    outcome: WorkerOutcome::Ok,
                    request_count: 1,
                    progress_before_cleanup: WorkerProgressSnapshot {
                        last_stage: WorkerStage::Complete,
                        first_error_stage: None,
                    },
                    progress_after_cleanup: WorkerProgressSnapshot {
                        last_stage: WorkerStage::Complete,
                        first_error_stage: None,
                    },
                },
                WorkerEvidence {
                    slot: WorkerSlot::Origin,
                    outcome: WorkerOutcome::Ok,
                    request_count: 1,
                    progress_before_cleanup: WorkerProgressSnapshot {
                        last_stage: WorkerStage::Complete,
                        first_error_stage: None,
                    },
                    progress_after_cleanup: WorkerProgressSnapshot {
                        last_stage: WorkerStage::Complete,
                        first_error_stage: None,
                    },
                },
            ],
            winhttp_trace: None,
            sidecar_process: SidecarProcessEvidence::default(),
            cleanup: Cleanup {
                child_terminal: true,
                workers_joined: true,
                workers_success: false,
                sockets_shutdown: true,
                socket_shutdown_attempts: 2,
                socket_shutdown_succeeded: 2,
                socket_shutdown_not_connected: 0,
                socket_shutdown_failed: 0,
                sockets_terminal: true,
                socket_handles_released: true,
                config_absent: true,
                ports_rebound: vec![true; 4],
            },
            cleanup_evidence_written: true,
        }
    }

    #[test]
    fn worker_progress_run_preserves_error_and_freezes_first_error_stage() {
        let progress = WorkerProgress::new();
        progress.stage(WorkerStage::SocksGreeting);
        let before_cleanup = progress.snapshot();
        assert_eq!(before_cleanup.first_error_stage, None);
        assert_eq!(
            progress.run(|| Err::<(), ()>(())),
            Err(()),
            "recorder must return the worker's original error"
        );
        let failed = progress.snapshot();
        assert_eq!(failed.last_stage, WorkerStage::SocksGreeting);
        assert_eq!(failed.first_error_stage, Some(WorkerStage::SocksGreeting));

        progress.stage(WorkerStage::SocksTargetConnect);
        progress.fail();
        let after_cleanup = progress.snapshot();
        assert_eq!(after_cleanup.last_stage, WorkerStage::SocksTargetConnect);
        assert_eq!(
            after_cleanup.first_error_stage,
            Some(WorkerStage::SocksGreeting)
        );
        assert_eq!(before_cleanup.first_error_stage, None);
        assert_ne!(before_cleanup, after_cleanup);
    }

    #[test]
    fn worker_progress_complete_follows_the_original_completion_counter() {
        let count = Arc::new(AtomicUsize::new(0));
        let progress = WorkerProgress::new();
        let observation = WorkerObservation {
            count: count.clone(),
            progress: progress.clone(),
        };
        let worker_observation = observation.clone();
        assert_eq!(
            observation.run(|| {
                worker_observation
                    .progress
                    .stage(WorkerStage::OriginPeerClose);
                worker_observation.count.fetch_add(1, Ordering::SeqCst);
                worker_observation.progress.complete();
                Ok(())
            }),
            Ok(())
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert_eq!(
            progress.snapshot(),
            WorkerProgressSnapshot {
                last_stage: WorkerStage::Complete,
                first_error_stage: None,
            }
        );
    }

    #[test]
    fn worker_progress_stage_serializes_only_fixed_enum_values() {
        for (stage, expected) in [
            (WorkerStage::NotStarted, "not_started"),
            (WorkerStage::SocksAccept, "socks_accept"),
            (WorkerStage::SocksGreeting, "socks_greeting"),
            (WorkerStage::SocksGreetingCheck, "socks_greeting_check"),
            (WorkerStage::SocksMethodReply, "socks_method_reply"),
            (WorkerStage::SocksConnectHeader, "socks_connect_header"),
            (WorkerStage::SocksConnectAddress, "socks_connect_address"),
            (WorkerStage::SocksConnectCheck, "socks_connect_check"),
            (WorkerStage::SocksTargetConnect, "socks_target_connect"),
            (WorkerStage::SocksConnectReply, "socks_connect_reply"),
            (WorkerStage::SocksRelay, "socks_relay"),
            (WorkerStage::OriginAccept, "origin_accept"),
            (WorkerStage::OriginTlsSetup, "origin_tls_setup"),
            (WorkerStage::OriginTlsHandshake, "origin_tls_handshake"),
            (WorkerStage::OriginRequestRead, "origin_request_read"),
            (WorkerStage::OriginRequestCheck, "origin_request_check"),
            (
                WorkerStage::OriginResponseHeaders,
                "origin_response_headers",
            ),
            (WorkerStage::OriginResponseBody, "origin_response_body"),
            (
                WorkerStage::OriginCloseNotifyFlush,
                "origin_close_notify_flush",
            ),
            (
                WorkerStage::OriginTcpWriteShutdown,
                "origin_tcp_write_shutdown",
            ),
            (WorkerStage::OriginPeerClose, "origin_peer_close"),
            (WorkerStage::Complete, "complete"),
        ] {
            assert_eq!(
                serde_json::to_string(&stage).unwrap(),
                format!("\"{expected}\"")
            );
        }
    }

    #[test]
    fn worker_progress_recorder_covers_each_operation_stage_without_incrementing_count() {
        for stage in [
            WorkerStage::SocksAccept,
            WorkerStage::SocksGreeting,
            WorkerStage::SocksGreetingCheck,
            WorkerStage::SocksMethodReply,
            WorkerStage::SocksConnectHeader,
            WorkerStage::SocksConnectAddress,
            WorkerStage::SocksConnectCheck,
            WorkerStage::SocksTargetConnect,
            WorkerStage::SocksConnectReply,
            WorkerStage::SocksRelay,
            WorkerStage::OriginAccept,
            WorkerStage::OriginTlsSetup,
            WorkerStage::OriginTlsHandshake,
            WorkerStage::OriginRequestRead,
            WorkerStage::OriginRequestCheck,
            WorkerStage::OriginResponseHeaders,
            WorkerStage::OriginResponseBody,
            WorkerStage::OriginCloseNotifyFlush,
            WorkerStage::OriginTcpWriteShutdown,
            WorkerStage::OriginPeerClose,
        ] {
            let count = Arc::new(AtomicUsize::new(0));
            let progress = WorkerProgress::new();
            let observation = WorkerObservation {
                count: count.clone(),
                progress: progress.clone(),
            };
            let worker_observation = observation.clone();
            assert_eq!(
                observation.run(|| {
                    worker_observation.progress.stage(stage);
                    Err::<(), ()>(())
                }),
                Err(())
            );
            assert_eq!(count.load(Ordering::SeqCst), 0);
            assert_eq!(
                progress.snapshot(),
                WorkerProgressSnapshot {
                    last_stage: stage,
                    first_error_stage: Some(stage),
                }
            );
        }
    }

    #[test]
    fn worker_progress_panic_keeps_marker_without_synthesizing_first_error() {
        let progress = WorkerProgress::new();
        let observation = WorkerObservation {
            count: Arc::new(AtomicUsize::new(0)),
            progress: progress.clone(),
        };
        let worker_observation = observation.clone();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            observation.run::<()>(|| {
                worker_observation
                    .progress
                    .stage(WorkerStage::OriginTlsHandshake);
                panic!("synthetic worker panic")
            })
        }));
        assert!(result.is_err());
        assert_eq!(
            progress.snapshot(),
            WorkerProgressSnapshot {
                last_stage: WorkerStage::OriginTlsHandshake,
                first_error_stage: None,
            }
        );
    }

    #[test]
    fn failure_evidence_maps_fetch_errors_to_fixed_categories() {
        for (error, expected) in [
            (FetchError::InvalidUrl, "\"invalid_url\""),
            (FetchError::NotHttps, "\"not_https\""),
            (FetchError::Network, "\"network\""),
            (FetchError::HttpStatus(418), "\"http_status\""),
            (FetchError::TooLarge, "\"too_large\""),
        ] {
            assert_eq!(
                serde_json::to_string(&fetch_failure_category(error)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn failure_evidence_distinguishes_worker_failure_and_panic() {
        let panic: Box<dyn std::any::Any + Send> = Box::new("synthetic panic payload");
        assert_eq!(worker_outcome(Ok(Ok(()))), WorkerOutcome::Ok);
        assert_eq!(worker_outcome(Ok(Err(()))), WorkerOutcome::Failed);
        assert_eq!(worker_outcome(Err(panic)), WorkerOutcome::Panicked);
        assert_eq!(sample_failure_evidence().workers[0].slot, WorkerSlot::Front);
        assert_eq!(
            sample_failure_evidence().workers[0].outcome,
            WorkerOutcome::Failed
        );
    }

    #[test]
    fn partial_worker_start_preserves_spawn_failure_and_unjoined_state() {
        let mut workers = sample_failure_evidence().workers;
        workers[0].outcome = WorkerOutcome::Failed;
        workers[1].outcome = WorkerOutcome::Unknown;
        workers[2].outcome = WorkerOutcome::NotStarted;
        mark_unjoined_workers_unknown(&mut workers, &[WorkerSlot::Landing]);
        assert_eq!(workers[0].outcome, WorkerOutcome::Failed);
        assert_eq!(workers[1].outcome, WorkerOutcome::Unknown);
        assert_eq!(workers[2].outcome, WorkerOutcome::NotStarted);
        assert_eq!(
            workers[1].progress_before_cleanup.last_stage,
            WorkerStage::Complete
        );
        assert_eq!(
            workers[1].progress_after_cleanup.last_stage,
            WorkerStage::Complete
        );
    }

    #[test]
    fn failure_evidence_keeps_primary_and_cleanup_failures_separate() {
        let sample = sample_failure_evidence();
        let (evidence, successful) = finalize_failure_evidence(
            false,
            FailureStage::WinHttpGet,
            Some(FailureCategory::Network),
            sample.cleanup,
            true,
            sample.workers,
        );
        assert!(!successful);
        assert_eq!(evidence.primary_stage, FailureStage::WinHttpGet);
        assert_eq!(evidence.primary_category, Some(FailureCategory::Network));
        assert_eq!(evidence.outcome, "failed");
        let value = serde_json::to_value(&evidence).unwrap();
        assert_eq!(value["primary_stage"], "win_http_get");
        assert_eq!(value["primary_category"], "network");
        assert!(!value["cleanup"]["workers_success"].as_bool().unwrap());
        assert_eq!(value["workers"][0]["outcome"], "failed");
        assert_eq!(value["workers"][1]["request_count"], 1);
    }

    #[test]
    fn failure_evidence_schema_contains_only_fixed_fields_and_counts() {
        fn exact_keys(value: &serde_json::Value, expected: &[&str]) -> bool {
            let Some(object) = value.as_object() else {
                return false;
            };
            object.len() == expected.len() && expected.iter().all(|key| object.contains_key(*key))
        }
        let value = serde_json::to_value(sample_failure_evidence()).unwrap();
        assert_eq!(value["schema"], "nextfo-p01-phase-c-failure-evidence-v7");
        assert!(exact_keys(
            &value,
            &[
                "schema",
                "outcome",
                "primary_stage",
                "primary_category",
                "workers",
                "winhttp_trace",
                "sidecar_process",
                "cleanup",
                "cleanup_evidence_written"
            ]
        ));
        assert!(value["schema"].is_string());
        assert!(value["outcome"].is_string());
        assert!(value["primary_stage"].is_string());
        assert!(value["primary_category"].is_string());
        assert!(value["workers"].is_array());
        assert!(exact_keys(
            &value["sidecar_process"],
            &[
                "spawn",
                "readiness",
                "last_poll",
                "first_recorded_termination",
                "kill_attempted"
            ]
        ));
        assert!(exact_keys(
            &value["sidecar_process"]["last_poll"],
            &["phase", "outcome"]
        ));
        assert!(value["sidecar_process"]["first_recorded_termination"].is_null());
        assert_eq!(value["sidecar_process"]["spawn"], "not_attempted");
        assert_eq!(value["sidecar_process"]["readiness"], "not_started");
        assert!(value["sidecar_process"]["kill_attempted"].is_boolean());
        assert!(value["cleanup"].is_object());
        assert!(exact_keys(
            &value["cleanup"],
            &[
                "child_terminal",
                "workers_joined",
                "workers_success",
                "sockets_shutdown",
                "socket_shutdown_attempts",
                "socket_shutdown_succeeded",
                "socket_shutdown_not_connected",
                "socket_shutdown_failed",
                "sockets_terminal",
                "socket_handles_released",
                "config_absent",
                "ports_rebound"
            ]
        ));
        assert!(value["cleanup_evidence_written"].is_boolean());
        for field in [
            "socket_shutdown_attempts",
            "socket_shutdown_succeeded",
            "socket_shutdown_not_connected",
            "socket_shutdown_failed",
        ] {
            assert!(value["cleanup"][field].is_u64());
        }
        for field in [
            "sockets_shutdown",
            "sockets_terminal",
            "socket_handles_released",
        ] {
            assert!(value["cleanup"][field].is_boolean());
        }
        assert!(value["workers"].as_array().unwrap().iter().all(|worker| {
            exact_keys(
                worker,
                &[
                    "slot",
                    "outcome",
                    "request_count",
                    "progress_before_cleanup",
                    "progress_after_cleanup",
                ],
            ) && worker["slot"].is_string()
                && worker["outcome"].is_string()
                && worker["request_count"].is_u64()
                && exact_keys(
                    &worker["progress_before_cleanup"],
                    &["last_stage", "first_error_stage"],
                )
                && exact_keys(
                    &worker["progress_after_cleanup"],
                    &["last_stage", "first_error_stage"],
                )
                && worker["progress_before_cleanup"]["last_stage"].is_string()
                && worker["progress_after_cleanup"]["last_stage"].is_string()
                && (worker["progress_before_cleanup"]["first_error_stage"].is_null()
                    || worker["progress_before_cleanup"]["first_error_stage"].is_string())
                && (worker["progress_after_cleanup"]["first_error_stage"].is_null()
                    || worker["progress_after_cleanup"]["first_error_stage"].is_string())
        }));
        let serialized = serde_json::to_string(&value).unwrap();
        assert!(!serialized.contains("127.0.0.1"));
        assert!(!serialized.contains("GET "));
        assert!(!serialized.contains("read_length"));
        assert!(value["cleanup"]["ports_rebound"]
            .as_array()
            .unwrap()
            .iter()
            .all(serde_json::Value::is_boolean));
    }

    #[test]
    fn sidecar_exit_observation_keeps_phase_code_and_first_recorded_exit() {
        let phases = [
            (SidecarObservationPhase::Readiness, "readiness"),
            (
                SidecarObservationPhase::ListenerOwnershipCheck,
                "listener_ownership_check",
            ),
            (
                SidecarObservationPhase::CleanupBeforeKill,
                "cleanup_before_kill",
            ),
            (
                SidecarObservationPhase::CleanupAfterKillAttempt,
                "cleanup_after_kill_attempt",
            ),
        ];
        for (phase, serialized_phase) in phases {
            for (code, class) in [
                (Some(0), SidecarExitCodeClass::Zero),
                (Some(17), SidecarExitCodeClass::Nonzero),
                (Some(i32::MIN), SidecarExitCodeClass::Nonzero),
                (Some(i32::MAX), SidecarExitCodeClass::Nonzero),
                (None, SidecarExitCodeClass::Unavailable),
            ] {
                let mut facts = SidecarProcessEvidence::default();
                facts.mark_spawned();
                facts.observe_poll(phase, SidecarPollResult::Terminated(code));
                assert_eq!(
                    facts.first_recorded_termination,
                    Some(SidecarExitObservation {
                        observed_at: phase,
                        exit_code: code,
                        exit_code_class: class,
                    })
                );
                assert_eq!(
                    serde_json::to_value(facts).unwrap()["first_recorded_termination"]
                        ["observed_at"],
                    serialized_phase
                );
                let termination =
                    serde_json::to_value(facts).unwrap()["first_recorded_termination"].clone();
                assert_eq!(
                    termination
                        .as_object()
                        .unwrap()
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>(),
                    ["exit_code", "exit_code_class", "observed_at"]
                );
                assert!(termination["exit_code"].is_null() || termination["exit_code"].is_i64());
                assert!(termination["exit_code_class"].is_string());
                assert!(termination["observed_at"].is_string());
            }
        }

        let mut no_poll = SidecarProcessEvidence::default();
        no_poll.mark_readiness_window_ended();
        assert_eq!(
            no_poll.readiness,
            SidecarReadinessState::WindowEndedWithoutPoll
        );
        assert_eq!(no_poll.last_poll.outcome, SidecarPollOutcome::NotObserved);
        assert_eq!(no_poll.first_recorded_termination, None);

        let mut facts = SidecarProcessEvidence::default();
        facts.observe_poll(
            SidecarObservationPhase::Readiness,
            SidecarPollResult::NoExit,
        );
        assert_eq!(
            facts.readiness,
            SidecarReadinessState::LastPollNoExitObserved
        );
        facts.mark_readiness_window_ended();
        assert_eq!(
            facts.readiness,
            SidecarReadinessState::WindowEndedAfterLastPollNoExit
        );
        assert_eq!(facts.first_recorded_termination, None);

        facts.observe_poll(
            SidecarObservationPhase::ListenerOwnershipCheck,
            SidecarPollResult::Terminated(Some(17)),
        );
        facts.observe_poll(
            SidecarObservationPhase::CleanupAfterKillAttempt,
            SidecarPollResult::Terminated(Some(0)),
        );
        facts.kill_attempted = true;
        assert_eq!(
            facts.first_recorded_termination,
            Some(SidecarExitObservation {
                observed_at: SidecarObservationPhase::ListenerOwnershipCheck,
                exit_code: Some(17),
                exit_code_class: SidecarExitCodeClass::Nonzero,
            })
        );
        assert_eq!(
            facts.last_poll,
            SidecarLastPoll {
                phase: Some(SidecarObservationPhase::CleanupAfterKillAttempt),
                outcome: SidecarPollOutcome::TerminationObserved,
            }
        );
        assert!(facts.kill_attempted);
        let serialized = serde_json::to_value(facts).unwrap();
        let termination = &serialized["first_recorded_termination"];
        assert_eq!(
            termination
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            ["exit_code", "exit_code_class", "observed_at"]
        );
        assert_eq!(termination["exit_code"], 17);
        assert_eq!(termination["exit_code_class"], "nonzero");
        assert_eq!(termination["observed_at"], "listener_ownership_check");
        assert!(serialized["kill_attempted"].as_bool().unwrap());
    }

    #[test]
    fn sidecar_spawn_and_poll_errors_remain_distinct_from_exit() {
        let mut facts = SidecarProcessEvidence::default();
        assert_eq!(facts.spawn, SidecarSpawnState::NotAttempted);
        facts.mark_spawn_failed_unknown();
        assert_eq!(facts.spawn, SidecarSpawnState::SpawnFailedUnknown);
        assert_eq!(facts.first_recorded_termination, None);

        facts.observe_poll(SidecarObservationPhase::Readiness, SidecarPollResult::Error);
        assert_eq!(facts.readiness, SidecarReadinessState::PollError);
        assert_eq!(facts.last_poll.outcome, SidecarPollOutcome::PollError);
        assert_eq!(facts.first_recorded_termination, None);
    }

    #[test]
    fn sidecar_ready_substages_serialize_to_distinct_fixed_names() {
        // The two sub-stages must stay distinguishable from each other and from
        // the bare SidecarReady marker, or a future failure is again unlocalized.
        assert_eq!(
            serde_json::to_value(FailureStage::SidecarReady).unwrap(),
            serde_json::Value::String("sidecar_ready".into())
        );
        assert_eq!(
            serde_json::to_value(FailureStage::SidecarExitedEarly).unwrap(),
            serde_json::Value::String("sidecar_exited_early".into())
        );
        assert_eq!(
            serde_json::to_value(FailureStage::SidecarUnready).unwrap(),
            serde_json::Value::String("sidecar_unready".into())
        );
        assert_ne!(
            FailureStage::SidecarExitedEarly,
            FailureStage::SidecarUnready
        );
    }

    #[test]
    fn failed_run_preserves_sidecar_substage_as_primary_stage() {
        // Guards the single implementation risk: finalize must not overwrite the
        // stage recorded at the Err site when the run itself failed.
        for stage in [
            FailureStage::SidecarExitedEarly,
            FailureStage::SidecarUnready,
        ] {
            let (evidence, successful) = finalize_failure_evidence_with_trace(
                false,
                stage,
                None,
                Cleanup {
                    child_terminal: true,
                    workers_joined: true,
                    workers_success: false,
                    sockets_shutdown: true,
                    socket_shutdown_attempts: 0,
                    socket_shutdown_succeeded: 0,
                    socket_shutdown_not_connected: 0,
                    socket_shutdown_failed: 0,
                    sockets_terminal: true,
                    socket_handles_released: true,
                    config_absent: true,
                    ports_rebound: vec![true; 4],
                },
                true,
                sample_failure_evidence().workers,
                None,
            );
            assert!(!successful);
            assert_eq!(
                serde_json::to_value(evidence.primary_stage).unwrap(),
                serde_json::to_value(stage).unwrap()
            );
            assert_eq!(
                serde_json::to_value(evidence.primary_category).unwrap(),
                serde_json::Value::String("fixture".into())
            );
        }
    }

    #[test]
    fn failure_evidence_trace_contains_only_fixed_enum_and_boolean_fields() {
        let trace = super::super::machine::TraceSnapshot {
            latest_stage: super::super::machine::TraceStage::SecureCallback,
            first_failure: Some(super::super::machine::TraceFailure {
                stage: super::super::machine::TraceStage::SecureCallback,
                error: super::super::machine::TraceError::Secure,
            }),
            phase_at_first_failure: Some(super::super::machine::TraceStage::ReceiveCallback),
            close_error: Some(super::super::machine::TraceError::Timeout),
            close_drained: Some(false),
            post_close_context_expired: Some(false),
            secure_failure: Some(super::super::machine::SecureFailureFacts {
                revocation_check_failed: true,
                invalid_certificate: true,
                certificate_revoked: true,
                invalid_authority: true,
                name_invalid: true,
                date_invalid: true,
                wrong_usage: true,
                secure_channel_error: true,
                unknown_flag_present: false,
            }),
            deadline_progress: Some(super::super::machine::DeadlineProgress {
                operation: Some(super::super::machine::TraceOperation::Read),
                returned: true,
                in_api: false,
                queued_completion: Some(super::super::machine::TraceCompletion::Read),
                failed: false,
                closing: false,
                closed: false,
            }),
        };
        let sample = sample_failure_evidence();
        let (evidence, successful) = finalize_failure_evidence_with_trace(
            false,
            FailureStage::WinHttpGet,
            Some(FailureCategory::Network),
            sample.cleanup,
            true,
            sample.workers,
            Some(trace),
        );
        assert!(!successful);
        let value = serde_json::to_value(evidence).unwrap();
        let trace = &value["winhttp_trace"];
        assert_eq!(
            trace
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            [
                "close_drained",
                "close_error",
                "deadline_progress",
                "first_failure",
                "latest_stage",
                "phase_at_first_failure",
                "post_close_context_expired",
                "secure_failure"
            ]
        );
        assert_eq!(trace["latest_stage"], "secure_callback");
        assert_eq!(trace["first_failure"]["stage"], "secure_callback");
        assert_eq!(trace["first_failure"]["error"], "secure");
        assert_eq!(trace["phase_at_first_failure"], "receive_callback");
        assert_eq!(trace["close_error"], "timeout");
        assert!(!trace["close_drained"].as_bool().unwrap());
        assert!(!trace["post_close_context_expired"].as_bool().unwrap());
        let deadline = &trace["deadline_progress"];
        assert_eq!(
            deadline
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            [
                "closed",
                "closing",
                "failed",
                "in_api",
                "operation",
                "queued_completion",
                "returned"
            ]
        );
        assert_eq!(deadline["operation"], "read");
        assert_eq!(deadline["queued_completion"], "read");
        assert!(deadline["returned"].as_bool().unwrap());
        assert!(!deadline.as_object().unwrap().contains_key("read_length"));
        let secure = &trace["secure_failure"];
        assert_eq!(
            secure
                .as_object()
                .unwrap()
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            [
                "certificate_revoked",
                "date_invalid",
                "invalid_authority",
                "invalid_certificate",
                "name_invalid",
                "revocation_check_failed",
                "secure_channel_error",
                "unknown_flag_present",
                "wrong_usage"
            ]
        );
        assert!(secure
            .as_object()
            .unwrap()
            .values()
            .all(serde_json::Value::is_boolean));
        let rendered = serde_json::to_string(&value).unwrap();
        assert!(!rendered.contains("12002"));
        assert!(!rendered.contains("12175"));
        assert!(!rendered.contains("synthetic"));
    }

    #[test]
    fn failure_evidence_create_new_refusal_fails_persisted_success() {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "nextfo-p01-diagnostics-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::SeqCst)
        ));
        fs::create_dir(&root).unwrap();
        let path = root.join("failure-evidence.json");
        let sample = sample_failure_evidence();
        let mut cleanup = sample.cleanup;
        cleanup.workers_success = true;
        let mut workers = sample.workers;
        for worker in &mut workers {
            worker.outcome = WorkerOutcome::Ok;
            worker.request_count = 1;
        }
        let first = finalize_and_persist_failure_evidence(
            &path,
            true,
            FailureStage::WorkerCounts,
            None,
            cleanup.clone(),
            true,
            workers,
        )
        .unwrap();
        assert_eq!(first.outcome, "succeeded");
        let before = fs::read(&path).unwrap();
        assert!(finalize_and_persist_failure_evidence(
            &path,
            true,
            FailureStage::Complete,
            None,
            cleanup,
            true,
            sample.workers,
        )
        .is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_file(&path).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn failure_evidence_finalizer_requires_confirmed_cleanup_for_success() {
        let sample = sample_failure_evidence();
        let (failed, successful) = finalize_failure_evidence(
            true,
            FailureStage::WorkerCounts,
            None,
            sample.cleanup,
            true,
            sample.workers,
        );
        assert!(!successful);
        assert_eq!(failed.outcome, "failed");
        assert_eq!(failed.primary_stage, FailureStage::Cleanup);
        assert_eq!(failed.primary_category, Some(FailureCategory::Fixture));

        let mut cleanup = failed.cleanup;
        cleanup.workers_success = true;
        let mut workers = failed.workers;
        for worker in &mut workers {
            worker.outcome = WorkerOutcome::Ok;
            worker.request_count = 1;
        }
        let (evidence, successful) = finalize_failure_evidence(
            true,
            FailureStage::WorkerCounts,
            None,
            cleanup,
            true,
            workers,
        );
        assert!(successful);
        assert_eq!(evidence.primary_stage, FailureStage::Complete);
        assert_eq!(evidence.primary_category, None);
        let value = serde_json::to_value(evidence).unwrap();
        assert_eq!(value["outcome"], "succeeded");
        assert_eq!(value["primary_category"], serde_json::Value::Null);
        assert!(value["cleanup"]["workers_success"].as_bool().unwrap());
    }

    const TEST_NOW: u64 = 1_700_000_000;

    fn fixture_with_sidecar(sidecar: &str) -> (Manifest, Review, Release, Vec<u8>, Vec<u8>) {
        let m = Manifest {
            case: CASE.into(),
            run_id: "1".repeat(32),
            pins: Pins {
                source: "2".repeat(64),
                executable: "3".repeat(64),
                sidecar: sidecar.into(),
                prepared: "5".repeat(64),
                owner_source: "6".repeat(64),
                owner_executable: "7".repeat(64),
                workspace_manifest: "8".repeat(64),
            },
        };
        let mb = serde_json::to_vec(&m).unwrap();
        let r = Review {
            case: CASE.into(),
            run_id: m.run_id.clone(),
            manifest_sha256: hex(&mb),
            pins: m.pins.clone(),
            approved: true,
            expires_at_unix: TEST_NOW + 600,
        };
        let rb=serde_json::to_vec(&serde_json::json!({"case":r.case,"run_id":r.run_id,"manifest_sha256":r.manifest_sha256,"pins":r.pins,"approved":true,"expires_at_unix":r.expires_at_unix})).unwrap();
        let grant = Release {
            case: CASE.into(),
            run_id: m.run_id.clone(),
            manifest_sha256: hex(&mb),
            review_sha256: hex(&rb),
            pins: m.pins.clone(),
            allowed_invocations: 1,
            expires_at_unix: TEST_NOW + 600,
        };
        (m, r, grant, mb, rb)
    }
    fn fixture() -> (Manifest, Review, Release, Vec<u8>, Vec<u8>) {
        fixture_with_sidecar(SIDECAR_SHA)
    }
    #[test]
    fn phase_c_requires_two_exact_opt_ins() {
        for (a, b) in [
            (None, None),
            (Some(OPT_IN), None),
            (None, Some(FIXTURE_OPT_IN)),
            (Some("yes"), Some(FIXTURE_OPT_IN)),
        ] {
            assert!(!opt_in(a, b));
        }
        assert!(opt_in(Some(OPT_IN), Some(FIXTURE_OPT_IN)));
    }
    #[test]
    fn phase_c_sidecar_pin_rejects_old_and_inconsistent_values() {
        const OLD: &str = "745eb080fbc211f66a3b43e7f1dca76ada64caecc5d8a8332da3f9c8c62e67d6";
        assert_eq!(
            SIDECAR_SHA,
            "bd90ec88d904dde98f9b9345cb6d8cc9ef56fcb3785e10e52fb9df28f0040772"
        );

        let (m, r, g, mb, rb) = fixture();
        assert!(binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));

        let (old, old_r, old_g, old_mb, old_rb) = fixture_with_sidecar(OLD);
        assert!(!binding_ok(
            &old, &old_r, &old_g, &old_mb, &old_rb, &old, TEST_NOW
        ));

        let other_sha = "9".repeat(64);
        let (other, other_r, other_g, other_mb, other_rb) = fixture_with_sidecar(&other_sha);
        assert!(!binding_ok(
            &other, &other_r, &other_g, &other_mb, &other_rb, &other, TEST_NOW
        ));

        let preparation = |sidecar: String| Preparation {
            case: CASE.into(),
            run_id: m.run_id.clone(),
            source: m.pins.source.clone(),
            executable: m.pins.executable.clone(),
            sidecar,
            allowed_preparations: 1,
            expires_at_unix: TEST_NOW + 600,
            owner_source: m.pins.owner_source.clone(),
            owner_executable: m.pins.owner_executable.clone(),
            workspace_manifest: m.pins.workspace_manifest.clone(),
        };
        let current_preparation = preparation(SIDECAR_SHA.into());
        assert!(preparation_ok(&current_preparation, &m.pins, TEST_NOW));
        let old_preparation = preparation(OLD.into());
        assert!(!preparation_ok(&old_preparation, &m.pins, TEST_NOW));
        let old_observed = Pins {
            sidecar: OLD.into(),
            ..m.pins.clone()
        };
        assert!(!preparation_ok(
            &current_preparation,
            &old_observed,
            TEST_NOW
        ));
    }

    #[test]
    fn phase_c_complete_chain_matches_only_same_prepared_case() {
        let (m, r, g, mb, rb) = fixture();
        assert!(binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));
    }
    #[test]
    fn phase_c_old_attempt_internal_consistency_does_not_bind_new_preparation() {
        let (m, r, g, mb, rb) = fixture();
        let mut new = Manifest {
            case: m.case.clone(),
            run_id: m.run_id.clone(),
            pins: m.pins.clone(),
        };
        new.pins.prepared = "6".repeat(64);
        assert!(!binding_ok(&m, &r, &g, &mb, &rb, &new, TEST_NOW));
        new.pins = m.pins.clone();
        new.run_id = "7".repeat(32);
        assert!(!binding_ok(&m, &r, &g, &mb, &rb, &new, TEST_NOW));
    }
    #[test]
    fn phase_c_every_identity_and_authorization_mismatch_refuses() {
        for i in 0..9 {
            let (m, mut r, mut g, mb, rb) = fixture();
            match i {
                0 => r.pins.source = "6".repeat(64),
                1 => r.pins.executable = "6".repeat(64),
                2 => g.pins.sidecar = "6".repeat(64),
                3 => g.pins.prepared = "6".repeat(64),
                4 => r.manifest_sha256 = "6".repeat(64),
                5 => g.review_sha256 = "6".repeat(64),
                6 => g.allowed_invocations = 2,
                7 => r.approved = false,
                _ => g.run_id = "7".repeat(32),
            }
            assert!(!binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));
        }
    }
    #[test]
    fn phase_c_missing_fields_unknown_fields_and_malformed_json_refuse() {
        for b in [b"{}".as_slice(), b"{", br#"{"case":"bad","extra":true}"#] {
            assert!(serde_json::from_slice::<Release>(b).is_err());
        }
    }
    #[test]
    fn phase_c_preparation_permission_is_separate_and_exact() {
        let (m, _, _, _, _) = fixture();
        let mut p = Preparation {
            case: CASE.into(),
            run_id: m.run_id.clone(),
            source: m.pins.source.clone(),
            executable: m.pins.executable.clone(),
            sidecar: m.pins.sidecar.clone(),
            allowed_preparations: 1,
            expires_at_unix: TEST_NOW + 600,
            owner_source: m.pins.owner_source.clone(),
            owner_executable: m.pins.owner_executable.clone(),
            workspace_manifest: m.pins.workspace_manifest.clone(),
        };
        assert!(preparation_ok(&p, &m.pins, TEST_NOW));
        p.allowed_preparations = 2;
        assert!(!preparation_ok(&p, &m.pins, TEST_NOW));
    }
    #[test]
    fn phase_c_exact_inherited_kill_on_close_job_is_required() {
        let kill = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        assert!(owner_evidence(true, true, kill));
        for (inherited, member, flags) in [
            (false, true, kill),
            (true, false, kill),
            (true, true, 0),
            (true, true, kill | JOB_OBJECT_LIMIT_BREAKAWAY_OK),
            (true, true, kill | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK),
        ] {
            assert!(!owner_evidence(inherited, member, flags));
        }
    }
    #[test]
    fn phase_c_listener_requires_exact_unique_child_pid_and_loopback_address() {
        let good = ListenerFact {
            address: Ipv4Addr::LOCALHOST,
            port: 52000,
            pid: 42,
            listening: true,
        };
        assert!(matching_listener(42, 52000, [good]).is_ok());
        assert!(matching_listener(43, 52000, [good]).is_err());
        assert!(matching_listener(42, 52000, []).is_err());
        assert!(matching_listener(42, 52000, [good, good]).is_err());
        assert!(matching_listener(
            42,
            52000,
            [ListenerFact {
                address: Ipv4Addr::UNSPECIFIED,
                ..good
            }]
        )
        .is_err());
        assert!(matching_listener(
            42,
            52000,
            [ListenerFact {
                listening: false,
                ..good
            }]
        )
        .is_err());
        assert!(matching_listener(42, 52001, [good]).is_err());
    }
    #[test]
    fn phase_c_owner_source_executable_and_workspace_pins_must_match() {
        for field in 0..3 {
            let (m, r, mut g, mb, rb) = fixture();
            match field {
                0 => g.pins.owner_source = "9".repeat(64),
                1 => g.pins.owner_executable = "9".repeat(64),
                _ => g.pins.workspace_manifest = "9".repeat(64),
            }
            assert!(!binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));
        }
        let (m, _, _, _, _) = fixture();
        for field in ["owner_source", "owner_executable", "workspace_manifest"] {
            let mut value = serde_json::to_value(&m).unwrap();
            value["pins"].as_object_mut().unwrap().remove(field);
            assert!(serde_json::from_value::<Manifest>(value).is_err());
        }
    }
    #[test]
    fn s32_expired_or_far_future_records_refuse() {
        let (m, mut r, mut g, mb, rb) = fixture();
        assert!(binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));
        // Expired review or release refuses even with a perfect binding.
        r.expires_at_unix = TEST_NOW;
        assert!(!binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));
        r.expires_at_unix = TEST_NOW + 600;
        g.expires_at_unix = TEST_NOW - 1;
        assert!(!binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));
        // Stockpiled far-future records refuse too.
        g.expires_at_unix = TEST_NOW + MAX_RECORD_LIFETIME_SECS + 1;
        assert!(!binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));
        g.expires_at_unix = TEST_NOW + MAX_RECORD_LIFETIME_SECS;
        assert!(binding_ok(&m, &r, &g, &mb, &rb, &m, TEST_NOW));

        let mut p = Preparation {
            case: CASE.into(),
            run_id: m.run_id.clone(),
            source: m.pins.source.clone(),
            executable: m.pins.executable.clone(),
            sidecar: m.pins.sidecar.clone(),
            allowed_preparations: 1,
            expires_at_unix: TEST_NOW,
            owner_source: m.pins.owner_source.clone(),
            owner_executable: m.pins.owner_executable.clone(),
            workspace_manifest: m.pins.workspace_manifest.clone(),
        };
        assert!(!preparation_ok(&p, &m.pins, TEST_NOW));
        p.expires_at_unix = TEST_NOW + MAX_RECORD_LIFETIME_SECS + 1;
        assert!(!preparation_ok(&p, &m.pins, TEST_NOW));
        p.expires_at_unix = TEST_NOW + 600;
        assert!(preparation_ok(&p, &m.pins, TEST_NOW));
    }
}
