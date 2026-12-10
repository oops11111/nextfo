//! Windows-only implementation. No unit test invokes this module's launcher.
use super::*;
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    mem::size_of,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, Threading::*},
};

const WAIT_MS: u32 = 120_000;
const CONFIRM_BUDGET: Duration = Duration::from_secs(5);
fn native(ok: i32) -> Result<(), Status> {
    if ok == 0 {
        Err(Status::Unknown)
    } else {
        Ok(())
    }
}
struct Handle(Option<HANDLE>);
impl Handle {
    fn new(h: HANDLE) -> Result<Self, Status> {
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            Err(Status::Unknown)
        } else {
            Ok(Self(Some(h)))
        }
    }
    fn get(&self) -> Result<HANDLE, Status> {
        self.0.ok_or(Status::Unknown)
    }
    fn close(&mut self) -> bool {
        self.0.take().is_none_or(|h| unsafe { CloseHandle(h) } != 0)
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
struct Attributes {
    buffer: Vec<usize>,
    initialized: bool,
    handles: Box<[HANDLE; 1]>,
}
impl Attributes {
    fn pointer(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buffer.as_mut_ptr().cast()
    }
    fn new(job: HANDLE) -> Result<Self, Status> {
        let mut bytes = 0;
        let first = unsafe { InitializeProcThreadAttributeList(null_mut(), 1, 0, &mut bytes) };
        let error = unsafe { GetLastError() };
        if first != 0
            || error != ERROR_INSUFFICIENT_BUFFER
            || !(size_of::<usize>()..=65536).contains(&bytes)
        {
            return Err(Status::Unknown);
        }
        let mut a = Self {
            buffer: vec![0; bytes.div_ceil(size_of::<usize>())],
            initialized: false,
            handles: Box::new([job]),
        };
        native(unsafe { InitializeProcThreadAttributeList(a.pointer(), 1, 0, &mut bytes) })?;
        a.initialized = true;
        native(unsafe {
            UpdateProcThreadAttribute(
                a.pointer(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                a.handles.as_ptr().cast(),
                size_of_val(a.handles.as_ref()),
                null_mut(),
                null(),
            )
        })?;
        Ok(a)
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { DeleteProcThreadAttributeList(self.pointer()) };
            self.initialized = false;
        }
    }
}
struct Inputs {
    descriptor: Descriptor,
    owner_hash: String,
    _locks: Vec<File>,
}
fn bounded(path: &Path) -> Result<Vec<u8>, Status> {
    let mut f = locked(path)?;
    if f.metadata().map_err(|_| Status::Refused)?.len() > 65536 {
        return Err(Status::Refused);
    }
    let mut b = Vec::new();
    f.by_ref()
        .take(65537)
        .read_to_end(&mut b)
        .map_err(|_| Status::Refused)?;
    if b.len() > 65536 {
        return Err(Status::Refused);
    }
    Ok(b)
}
fn path_ok(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    path.is_absolute()
        && matches!(path.components().next(),Some(Component::Prefix(p))if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
        && !path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        && path
            .to_str()
            .is_some_and(|s| !s.chars().any(|c| c.is_control()) && s.len() <= 2048)
}
fn locked(path: &Path) -> Result<File, Status> {
    if !path_ok(path) {
        return Err(Status::Refused);
    }
    let meta = fs::symlink_metadata(path).map_err(|_| Status::Refused)?;
    if !meta.is_file() || meta.file_attributes() & 0x400 != 0 {
        return Err(Status::Refused);
    }
    OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
        .map_err(|_| Status::Refused)
}
fn file_hash(file: &mut File) -> Result<String, Status> {
    let mut h = Sha256::new();
    let mut b = [0; 8192];
    loop {
        match file.read(&mut b) {
            Ok(0) => break,
            Ok(n) => h.update(&b[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(Status::Refused),
        }
    }
    Ok(format!("{:x}", h.finalize()))
}
fn inputs(path: &Path) -> Result<Inputs, Status> {
    let descriptor: Descriptor =
        serde_json::from_slice(&bounded(path)?).map_err(|_| Status::Refused)?;
    if !harness_name(&descriptor.test_executable) {
        return Err(Status::Refused);
    }
    let preparation_file = locked(&descriptor.preparation)?;
    let claims: PreparationClaims =
        serde_json::from_slice(&bounded(&descriptor.preparation)?).map_err(|_| Status::Refused)?;
    let owner_path = std::env::current_exe().map_err(|_| Status::Refused)?;
    let mut owner = locked(&owner_path)?;
    let owner_hash = file_hash(&mut owner)?;
    let mut test = locked(&descriptor.test_executable)?;
    let test_hash = file_hash(&mut test)?;
    let mut sidecar = locked(&descriptor.sidecar)?;
    let sidecar_hash = file_hash(&mut sidecar)?;
    if !claims_match(&claims, &test_hash, &sidecar_hash, &owner_hash) {
        return Err(Status::Refused);
    }
    Ok(Inputs {
        descriptor,
        owner_hash,
        _locks: vec![owner, test, sidecar, preparation_file],
    })
}
struct Native {
    inputs: Inputs,
    job: Option<Handle>,
    process: Option<Handle>,
    thread: Option<Handle>,
    attributes: Option<Attributes>,
}
impl Native {
    fn job(&self) -> Result<HANDLE, Status> {
        self.job.as_ref().ok_or(Status::Unknown)?.get()
    }
    fn process(&self) -> Result<HANDLE, Status> {
        self.process.as_ref().ok_or(Status::Unknown)?.get()
    }
    fn active(&self) -> Result<u32, Status> {
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        let mut length = 0;
        native(unsafe {
            QueryInformationJobObject(
                self.job()?,
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&info) as u32,
                &mut length,
            )
        })?;
        if length as usize != size_of_val(&info) {
            return Err(Status::Unknown);
        }
        Ok(info.ActiveProcesses)
    }
    fn wait(&self, ms: u32) -> Result<Observation, Status> {
        match unsafe { WaitForSingleObject(self.process()?, ms) } {
            WAIT_OBJECT_0 => {
                let mut exit = 0;
                native(unsafe { GetExitCodeProcess(self.process()?, &mut exit) })?;
                Ok(Observation::Terminal(exit == 0))
            }
            WAIT_TIMEOUT => Ok(Observation::Timeout),
            _ => Err(Status::Unknown),
        }
    }
    fn env(&self) -> Result<Vec<u16>, Status> {
        let d = &self.inputs.descriptor;
        let utf = |p: &Path| p.to_str().map(str::to_owned).ok_or(Status::Refused);
        let system_root = std::env::var("SystemRoot").map_err(|_| Status::Refused)?;
        environment(vec![
            ("SystemRoot", system_root),
            (
                "NEXTFO_P01_PHASE_C_OPT_IN",
                "source-reviewed-phase-c-only".into(),
            ),
            (
                "NEXTFO_P01_PHASE_C_FIXTURE_OPT_IN",
                "fresh-synthetic-fixture-only".into(),
            ),
            ("NEXTFO_P01_PHASE_C_PREPARATION", utf(&d.preparation)?),
            ("NEXTFO_P01_PHASE_C_SIDECAR", utf(&d.sidecar)?),
            (
                "NEXTFO_P01_PHASE_C_OWNER_JOB",
                (self.job()? as usize).to_string(),
            ),
            ("NEXTFO_P01_OWNER_SOURCE", source_hash()),
            (
                "NEXTFO_P01_OWNER_EXECUTABLE_SHA256",
                self.inputs.owner_hash.clone(),
            ),
            ("NEXTFO_P01_WORKSPACE_MANIFEST", workspace_manifest_sha()),
        ])
    }
    fn close_all(&mut self) -> bool {
        self.attributes.take();
        let mut ok = true;
        for h in [&mut self.thread, &mut self.process, &mut self.job] {
            if let Some(mut handle) = h.take() {
                ok &= handle.close();
            }
        }
        ok
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        let _ = self.close_all();
    }
}
impl Backend for Native {
    fn has_process(&self) -> bool {
        self.process.is_some()
    }
    fn call(&mut self, op: Op) -> Result<Observation, Status> {
        match op {
            Op::CreateJob => {
                self.job = Some(Handle::new(unsafe { CreateJobObjectW(null(), null()) })?);
            }
            Op::SetLimits => {
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                native(unsafe {
                    SetInformationJobObject(
                        self.job()?,
                        JobObjectExtendedLimitInformation,
                        (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                        size_of_val(&info) as u32,
                    )
                })?;
            }
            Op::ReadLimits => {
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
                let mut length = 0;
                native(unsafe {
                    QueryInformationJobObject(
                        self.job()?,
                        JobObjectExtendedLimitInformation,
                        (&mut info as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                        size_of_val(&info) as u32,
                        &mut length,
                    )
                })?;
                if length as usize != size_of_val(&info) {
                    return Err(Status::Unknown);
                }
                return Ok(Observation::Flags(info.BasicLimitInformation.LimitFlags));
            }
            Op::MarkInherited => {
                native(unsafe {
                    SetHandleInformation(self.job()?, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)
                })?;
                let mut flags = 0;
                native(unsafe { GetHandleInformation(self.job()?, &mut flags) })?;
                if flags != HANDLE_FLAG_INHERIT {
                    return Err(Status::Unknown);
                }
            }
            Op::HandleList => {
                self.attributes = Some(Attributes::new(self.job()?)?);
                return Ok(Observation::Handles(1));
            }
            Op::CreateSuspended => {
                let name = self
                    .inputs
                    .descriptor
                    .test_executable
                    .to_str()
                    .ok_or(Status::Refused)?;
                let app: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
                let mut command = command_line(name)?;
                let env = self.env()?;
                let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
                startup.StartupInfo.cb = size_of_val(&startup) as u32;
                startup.lpAttributeList =
                    self.attributes.as_mut().ok_or(Status::Unknown)?.pointer();
                let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
                let ok = unsafe {
                    CreateProcessW(
                        app.as_ptr(),
                        command.as_mut_ptr(),
                        null(),
                        null(),
                        1,
                        CREATE_SUSPENDED
                            | CREATE_NO_WINDOW
                            | EXTENDED_STARTUPINFO_PRESENT
                            | CREATE_UNICODE_ENVIRONMENT,
                        env.as_ptr().cast(),
                        null(),
                        &startup.StartupInfo,
                        &mut info,
                    )
                };
                // Own any returned handles even on a partial/failed create.
                if !info.hProcess.is_null() {
                    self.process = Some(Handle::new(info.hProcess)?);
                }
                if !info.hThread.is_null() {
                    self.thread = Some(Handle::new(info.hThread)?);
                }
                native(ok)?;
                if self.process.is_none() || self.thread.is_none() {
                    return Err(Status::Unknown);
                }
            }
            Op::Assign => {
                native(unsafe { AssignProcessToJobObject(self.job()?, self.process()?) })?
            }
            Op::Member => {
                let mut member = 0;
                native(unsafe { IsProcessInJob(self.process()?, self.job()?, &mut member) })?;
                return Ok(Observation::Member(member != 0));
            }
            Op::Resume => {
                if unsafe { ResumeThread(self.thread.as_ref().ok_or(Status::Unknown)?.get()?) } != 1
                {
                    return Err(Status::Unknown);
                }
            }
            Op::Wait => return self.wait(WAIT_MS),
            Op::Active => return Ok(Observation::Active(self.active()?)),
            Op::TerminateJob => native(unsafe { TerminateJobObject(self.job()?, 1) })?,
            Op::TerminateProcess => {
                if !matches!(self.wait(0)?, Observation::Terminal(_)) {
                    native(unsafe { TerminateProcess(self.process()?, 1) })?;
                }
            }
            Op::Confirm => {
                let end = Instant::now() + CONFIRM_BUDGET;
                loop {
                    let terminal = matches!(self.wait(0)?, Observation::Terminal(_));
                    let empty = self.active()? == 0;
                    if terminal && empty {
                        return Ok(Observation::Confirmed(true));
                    }
                    if Instant::now() >= end {
                        return Ok(Observation::Confirmed(false));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            Op::Close => {
                return if self.close_all() {
                    Ok(Observation::Done)
                } else {
                    Err(Status::Unknown)
                }
            }
        }
        Ok(Observation::Done)
    }
}
pub(super) fn launch(path: &Path) -> Status {
    let inputs = match inputs(path) {
        Ok(inputs) => inputs,
        Err(_) => return Status::Refused,
    };
    let mut native = Native {
        inputs,
        job: None,
        process: None,
        thread: None,
        attributes: None,
    };
    drive(&mut native)
}

pub struct ParentProof {
    parent: Handle,
    _image: File,
    image_sha: String,
}
impl ParentProof {
    pub fn image_sha(&self) -> &str {
        &self.image_sha
    }
    pub fn still_running(&self) -> bool {
        self.parent
            .get()
            .is_ok_and(|h| unsafe { WaitForSingleObject(h, 0) } == WAIT_TIMEOUT)
    }
}
fn creation(process: HANDLE) -> Result<u64, Status> {
    let (mut start, mut end, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    native(unsafe { GetProcessTimes(process, &mut start, &mut end, &mut kernel, &mut user) })?;
    Ok((u64::from(start.dwHighDateTime) << 32) | u64::from(start.dwLowDateTime))
}
pub(super) fn observe_parent(expected_hash: &str) -> Result<ParentProof, Status> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let current = unsafe { GetCurrentProcessId() };
    let snapshot = Handle::new(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) })?;
    let mut row: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    row.dwSize = size_of_val(&row) as u32;
    native(unsafe { Process32FirstW(snapshot.get()?, &mut row) })?;
    let mut candidates = Vec::new();
    let mut count = 0;
    loop {
        count += 1;
        if count > 65536 {
            return Err(Status::Refused);
        }
        if row.th32ProcessID == current {
            candidates.push((current, row.th32ParentProcessID));
        }
        if unsafe { Process32NextW(snapshot.get()?, &mut row) } == 0 {
            let error = unsafe { GetLastError() };
            if error != ERROR_NO_MORE_FILES {
                return Err(Status::Unknown);
            }
            break;
        }
    }
    let pid = parent_from_rows(current, candidates).ok_or(Status::Refused)?;
    let parent = Handle::new(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    })?;
    let observed_pid = unsafe { GetProcessId(parent.get()?) };
    let parent_created = creation(parent.get()?)?;
    let child_created = creation(unsafe { GetCurrentProcess() })?;
    let mut image = vec![0u16; 32768];
    let mut length = image.len() as u32;
    native(unsafe {
        QueryFullProcessImageNameW(parent.get()?, 0, image.as_mut_ptr(), &mut length)
    })?;
    if length == 0 || length as usize >= image.len() || image[..length as usize].contains(&0) {
        return Err(Status::Refused);
    }
    let path = PathBuf::from(OsString::from_wide(&image[..length as usize]));
    let mut file = locked(&path)?;
    let observed_hash = file_hash(&mut file)?;
    let running = unsafe { WaitForSingleObject(parent.get()?, 0) } == WAIT_TIMEOUT;
    if !parent_facts_match(
        pid,
        observed_pid,
        parent_created,
        child_created,
        running,
        &observed_hash,
        expected_hash,
    ) {
        return Err(Status::Refused);
    }
    Ok(ParentProof {
        parent,
        _image: file,
        image_sha: observed_hash,
    })
}
