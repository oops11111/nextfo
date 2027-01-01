//! Fixed system helpers, owned until their Job and output pipes are quiescent.
//! No reader threads, shell lookup, or detached processes.
use std::cell::RefCell;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{ExitStatus, Output};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use nextfo_core::operation::{OperationContext, OperationFailure, HELPER_BUDGET};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::*;
pub(crate) mod sidecar_launch;

thread_local! { static CONTEXT: RefCell<Option<OperationContext>> = const { RefCell::new(None) }; }

/// Stack-scoped, panic-safe context for the existing synchronous Runner API.
/// No context crosses threads. Host entry points explicitly establish it.
pub fn with_context<T>(context: OperationContext, work: impl FnOnce() -> T) -> T {
    let _reset = enter_context(context);
    work()
}

pub struct ContextScope(
    Option<OperationContext>,
    std::marker::PhantomData<std::rc::Rc<()>>,
);
impl Drop for ContextScope {
    fn drop(&mut self) {
        CONTEXT.with(|c| {
            c.replace(self.0.take());
        });
    }
}
pub fn enter_context(context: OperationContext) -> ContextScope {
    ContextScope(
        CONTEXT.with(|c| c.replace(Some(context))),
        std::marker::PhantomData,
    )
}
pub fn enter_cleanup() -> ContextScope {
    let context = CONTEXT
        .with(|c| c.borrow().as_ref().filter(|c| c.is_cleanup()).cloned())
        .unwrap_or_else(OperationContext::cleanup);
    enter_context(context)
}

/// A failed startup may begin sidecar rollback before the enclosing TUN
/// flow restores DNS/routes. Keep one cleanup deadline across those sequential
/// phases until the enclosing setup scope exits. Never install a sticky
/// context for an unscoped standalone caller.
pub fn begin_scoped_cleanup() {
    CONTEXT.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_some_and(|context| !context.is_cleanup()) {
            *slot = Some(OperationContext::cleanup());
        }
    });
}

pub fn with_cleanup<T>(work: impl FnOnce() -> T) -> T {
    let context = CONTEXT
        .with(|c| c.borrow().as_ref().filter(|c| c.is_cleanup()).cloned())
        .unwrap_or_else(OperationContext::cleanup);
    with_context(context, work)
}

fn current() -> OperationContext {
    CONTEXT
        .with(|c| c.borrow().clone())
        .unwrap_or_else(|| OperationContext::setup(std::sync::Arc::new(|| false)))
}

/// Reuse the current connection/probe scope; callers must not reset its budget.
pub fn current_context() -> OperationContext {
    current()
}
pub fn scoped_context() -> Option<OperationContext> {
    CONTEXT.with(|slot| slot.borrow().clone())
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Handle {
    fn check(raw: HANDLE) -> io::Result<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            Err(failure("helper initialization failed"))
        } else {
            Ok(Self(raw))
        }
    }
}

/// Panic/early-return safety begins immediately after CreateProcess succeeds.
/// Drop holds every process/Job handle until termination is confirmed; it
/// may wait under an exceptional OS failure rather than abandon ownership.
struct ProcessOwner {
    process: Handle,
    thread: Handle,
    job: Handle,
    assigned: bool,
    confirmed: bool,
}
impl Drop for ProcessOwner {
    fn drop(&mut self) {
        if self.confirmed {
            return;
        }
        unsafe {
            loop {
                if self.assigned {
                    TerminateJobObject(self.job.0, 1);
                } else {
                    TerminateProcess(self.process.0, 1);
                }
                let root_done = WaitForSingleObject(self.process.0, 0) == WAIT_OBJECT_0;
                let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
                let job_done = !self.assigned
                    || (QueryInformationJobObject(
                        self.job.0,
                        JobObjectBasicAccountingInformation,
                        (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                        size_of_val(&accounting) as u32,
                        null_mut(),
                    ) != 0
                        && accounting.ActiveProcesses == 0);
                if root_done && job_done {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
fn failure(message: &'static str) -> io::Error {
    io::Error::other(message)
}
fn helper_deadline_error() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "helper deadline exceeded")
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Resolve only protected built-in helpers. Never search PATH or COMSPEC.
pub fn system_helper(program: &str) -> io::Result<PathBuf> {
    let relative = match program {
        "powershell" => "WindowsPowerShell\\v1.0\\powershell.exe",
        "icacls" => "icacls.exe",
        _ => return Err(failure("unsupported system helper")),
    };
    let mut dir = vec![0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    if n == 0 || n >= dir.len() {
        return Err(failure("system directory unavailable"));
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&dir[..n])).join(relative))
}

/// Windows argv quoting, including backslashes before quote/end.
pub(crate) fn quote(arg: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for ch in arg.chars() {
        if ch == '\\' {
            slashes += 1;
            continue;
        }
        result.extend(std::iter::repeat_n(
            '\\',
            slashes * if ch == '"' { 2 } else { 1 },
        ));
        slashes = 0;
        if ch == '"' {
            result.push('\\');
        }
        result.push(ch);
    }
    result.extend(std::iter::repeat_n('\\', slashes * 2));
    result.push('"');
    result
}

pub(crate) struct Attributes {
    _storage: Vec<usize>,
    _handles: Box<[HANDLE]>,
    _job: Option<Box<HANDLE>>,
    pub(crate) list: LPPROC_THREAD_ATTRIBUTE_LIST,
}
impl Attributes {
    fn new(handles: &[HANDLE]) -> io::Result<Self> {
        Self::build(handles, None)
    }

    pub(crate) fn for_tun(null_device: HANDLE, job: HANDLE) -> io::Result<Self> {
        Self::build(&[null_device], Some(Box::new(job)))
    }

    fn build(handles: &[HANDLE], job: Option<Box<HANDLE>>) -> io::Result<Self> {
        let count = 1 + u32::from(job.is_some());
        let handles: Box<[HANDLE]> = handles.into();
        unsafe {
            let mut bytes = 0;
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes);
            if bytes == 0 {
                return Err(failure("attribute sizing failed"));
            }
            let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
            let list = storage.as_mut_ptr().cast();
            if InitializeProcThreadAttributeList(list, count, 0, &mut bytes) == 0 {
                return Err(failure("helper handle whitelist failed"));
            }
            let result = Self {
                _storage: storage,
                _handles: handles,
                _job: job,
                list,
            };
            if UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                result._handles.as_ptr().cast(),
                size_of_val(result._handles.as_ref()),
                null_mut(),
                null(),
            ) == 0
            {
                return Err(failure("helper handle whitelist failed"));
            }
            if let Some(job) = result._job.as_deref() {
                // Windows keeps the pointer until the attribute list is destroyed.
                // The sole job handle stays in the parent; it is not whitelisted.
                if UpdateProcThreadAttribute(
                    list,
                    0,
                    PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                    std::ptr::from_ref(job).cast(),
                    size_of::<HANDLE>(),
                    null_mut(),
                    null(),
                ) == 0
                {
                    return Err(failure("atomic job assignment unavailable"));
                }
            }
            Ok(result)
        }
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            DeleteProcThreadAttributeList(self.list);
        }
    }
}

struct Capture {
    read: Handle,
    bytes: Vec<u8>,
    eof: bool,
}
impl Capture {
    // Only called after root termination AND an empty Job. No legitimate
    // producer remains. Never spin on an unexpected outstanding writer or
    // accept partial output as a successful network observation.
    fn finish_after_exit(&mut self) -> io::Result<()> {
        while !self.eof {
            let before = self.bytes.len();
            if self.drain()? {
                return Err(failure("helper output limit exceeded"));
            }
            if !self.eof && self.bytes.len() == before {
                return Err(failure("helper output did not close after exit"));
            }
        }
        Ok(())
    }

    /// Single reader, byte pipe: read no more than Peek reported available.
    /// A fixed chunk per stream keeps stderr/stdout and cancellation fair.
    fn drain(&mut self) -> io::Result<bool> {
        if self.eof {
            return Ok(false);
        }
        unsafe {
            let mut available = 0;
            if PeekNamedPipe(
                self.read.0,
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            ) == 0
            {
                if GetLastError() == ERROR_BROKEN_PIPE {
                    self.eof = true;
                    return Ok(false);
                }
                return Err(failure("helper output read failed"));
            }
            if available == 0 {
                return Ok(false);
            }
            let mut buf = [0u8; 8192];
            let mut read = 0;
            if ReadFile(
                self.read.0,
                buf.as_mut_ptr(),
                available.min(buf.len() as u32),
                &mut read,
                null_mut(),
            ) == 0
            {
                if GetLastError() == ERROR_BROKEN_PIPE {
                    self.eof = true;
                    return Ok(false);
                }
                return Err(failure("helper output read failed"));
            }
            let remaining = (64 * 1024usize).saturating_sub(self.bytes.len());
            self.bytes
                .extend_from_slice(&buf[..(read as usize).min(remaining)]);
            Ok(read as usize > remaining)
        }
    }
}

fn pipe(sa: &SECURITY_ATTRIBUTES) -> io::Result<(Capture, Handle)> {
    unsafe {
        let mut read = null_mut();
        let mut write = null_mut();
        if CreatePipe(&mut read, &mut write, sa, 0) == 0 {
            return Err(failure("helper pipe creation failed"));
        }
        let read = Handle(read);
        let write = Handle(write);
        if SetHandleInformation(read.0, HANDLE_FLAG_INHERIT, 0) == 0 {
            return Err(failure("helper pipe security failed"));
        }
        Ok((
            Capture {
                read,
                bytes: Vec::new(),
                eof: false,
            },
            write,
        ))
    }
}

pub fn run(program: &str, args: &[&str]) -> io::Result<Output> {
    run_path(&system_helper(program)?, args, &current())
}

/// Only sidecar version flags may use this owned, bounded-output path.
/// The caller supplies one shared deadline for both flag spellings.
pub(crate) fn run_version_probe(
    path: &std::path::Path,
    args: &[&str],
    deadline: Instant,
) -> io::Result<Output> {
    probe_observed(path, args, deadline, &mut |_, _| {})
}

fn probe_observed(
    path: &std::path::Path,
    args: &[&str],
    deadline: Instant,
    before_resume: &mut dyn FnMut(HANDLE, HANDLE),
) -> io::Result<Output> {
    run_version_probe_with(path, args, deadline, |path, args, ctx| {
        run_observed(
            path,
            args,
            ctx,
            Helper::Version(before_resume),
            &mut |_, _, _| {},
        )
    })
}

fn run_version_probe_with(
    path: &std::path::Path,
    args: &[&str],
    deadline: Instant,
    run: impl FnOnce(&std::path::Path, &[&str], &OperationContext) -> io::Result<Output>,
) -> io::Result<Output> {
    if !matches!(args, ["-v"] | ["--version"]) {
        return Err(failure("unsupported sidecar version argument"));
    }
    let context = current().capped(deadline);
    context.remaining().map_err(context_error)?;
    run(path, args, &context)
}

/// All process/Job handles remain on this stack until confirmed quiescent.
/// Exceptional OS failure can keep this waiting (SCM StopPending), never detach.
fn run_path(
    path: &std::path::Path,
    args: &[&str],
    context: &OperationContext,
) -> io::Result<Output> {
    run_observed(path, args, context, Helper::System, &mut |_, _, _| {})
}

enum Helper<'a> {
    System,
    Version(&'a mut dyn FnMut(HANDLE, HANDLE)),
}

fn run_observed(
    path: &std::path::Path,
    args: &[&str],
    context: &OperationContext,
    helper: Helper<'_>,
    observed: &mut dyn FnMut(HANDLE, HANDLE, u32),
) -> io::Result<Output> {
    context.remaining().map_err(context_error)?;
    let deadline = context.deadline().min(Instant::now() + HELPER_BUDGET);
    let application = path
        .to_str()
        .ok_or_else(|| failure("invalid helper path"))?;
    if args.iter().any(|s| s.contains('\0')) {
        return Err(failure("invalid helper argument"));
    }
    let app = wide(application);
    let mut command = wide(
        &std::iter::once(application)
            .chain(args.iter().copied())
            .map(quote)
            .collect::<Vec<_>>()
            .join(" "),
    );
    if command.len() > 32767 {
        return Err(failure("helper command too long"));
    }
    unsafe {
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: null_mut(),
            bInheritHandle: 1,
        };
        let (mut stdout, stdout_write) = pipe(&sa)?;
        let (mut stderr, stderr_write) = pipe(&sa)?;
        let input = Handle::check(CreateFileW(
            wide("NUL").as_ptr(),
            FILE_GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            &sa,
            OPEN_EXISTING,
            0,
            null_mut(),
        ))?;
        let job = Handle::check(CreateJobObjectW(null(), null()))?;
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&limits) as u32,
        ) == 0
        {
            return Err(failure("helper job initialization failed"));
        }
        let handles = [input.0, stdout_write.0, stderr_write.0];
        let (identity, attributes) = match helper {
            Helper::System => (
                sidecar_launch::ChildToken::Caller,
                Attributes::new(&handles)?,
            ),
            Helper::Version(_) => (
                sidecar_launch::ChildToken::sidecar()?,
                Attributes::build(&handles, Some(Box::new(job.0)))?,
            ),
        };
        let mut startup: STARTUPINFOEXW = zeroed();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = input.0;
        startup.StartupInfo.hStdOutput = stdout_write.0;
        startup.StartupInfo.hStdError = stderr_write.0;
        startup.lpAttributeList = attributes.list;
        let mut process_info: PROCESS_INFORMATION = zeroed();
        context.remaining().map_err(context_error)?;
        if Instant::now() >= deadline {
            return Err(helper_deadline_error());
        }
        identity.create(
            &app,
            &mut command,
            None,
            CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW,
            &startup,
            &mut process_info,
        )?;
        let mut owner = ProcessOwner {
            process: Handle(process_info.hProcess),
            thread: Handle(process_info.hThread),
            job,
            assigned: matches!(helper, Helper::Version(_)),
            confirmed: false,
        };
        // Attribute storage and its HANDLE list stay valid through deletion.
        drop(attributes);
        drop(stdout_write);
        drop(stderr_write);
        drop(input);
        match helper {
            Helper::System => {
                owner.assigned = AssignProcessToJobObject(owner.job.0, owner.process.0) != 0;
                if !owner.assigned {
                    return Err(failure("helper job assignment failed"));
                }
            }
            Helper::Version(before_resume) => before_resume(owner.process.0, owner.job.0),
        }
        let mut error = context.remaining().err().map(context_error);
        if error.is_none() && ResumeThread(owner.thread.0) == u32::MAX {
            error = Some(failure("helper resume failed"));
        }
        loop {
            if error.is_none() {
                error = context.remaining().err().map(context_error);
                if error.is_none() && Instant::now() >= deadline {
                    error = Some(helper_deadline_error());
                }
            }
            for stream in [&mut stdout, &mut stderr] {
                match stream.drain() {
                    Ok(true) if error.is_none() => {
                        error = Some(failure("helper output limit exceeded"))
                    }
                    Err(e) if error.is_none() => error = Some(e),
                    _ => {}
                }
            }
            if error.is_some() {
                TerminateJobObject(owner.job.0, 1);
            }
            let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
            if QueryInformationJobObject(
                owner.job.0,
                JobObjectBasicAccountingInformation,
                (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&accounting) as u32,
                null_mut(),
            ) == 0
            {
                error.get_or_insert_with(|| failure("helper job inspection failed"));
            } else {
                observed(owner.process.0, owner.job.0, accounting.ActiveProcesses);
                if accounting.ActiveProcesses == 0
                    && WaitForSingleObject(owner.process.0, 0) == WAIT_OBJECT_0
                {
                    for stream in [&mut stdout, &mut stderr] {
                        if let Err(e) = stream.finish_after_exit() {
                            error.get_or_insert(e);
                        }
                    }
                    owner.confirmed = true;
                    if let Some(e) = error {
                        return Err(e);
                    }
                    let mut code = 0;
                    if GetExitCodeProcess(owner.process.0, &mut code) == 0 {
                        return Err(failure("helper exit inspection failed"));
                    }
                    return Ok(Output {
                        status: ExitStatus::from_raw(code),
                        stdout: stdout.bytes,
                        stderr: stderr.bytes,
                    });
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

fn context_error(error: OperationFailure) -> io::Error {
    match error {
        OperationFailure::Cancelled => {
            io::Error::new(io::ErrorKind::Interrupted, "helper cancelled")
        }
        OperationFailure::Deadline => {
            io::Error::new(io::ErrorKind::TimedOut, "operation deadline exceeded")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };

    #[test]
    fn post_exit_capture_requires_eof_even_with_buffered_data() {
        use windows_sys::Win32::Storage::FileSystem::WriteFile;
        for held in [false, true] {
            let (mut capture, writer) = pipe(&SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: null_mut(),
                bInheritHandle: 0,
            })
            .unwrap();
            let mut written = 0;
            // SAFETY: synchronous, local pipe with both ends alive.
            assert_ne!(
                unsafe { WriteFile(writer.0, b"abc".as_ptr(), 3, &mut written, null_mut()) },
                0
            );
            assert_eq!(written, 3);
            let retained = held.then_some(writer);
            assert_eq!(capture.finish_after_exit().is_err(), held);
            assert_eq!(capture.bytes, b"abc");
            assert_eq!(capture.eof, !held);
            drop(retained);
        }
    }

    #[test]
    fn version_probe_rejects_arguments_without_starting_work() {
        for args in [
            vec![],
            vec!["--config"],
            vec!["-v", "--version"],
            vec!["-v\0"],
        ] {
            let mut called = false;
            let result = run_version_probe_with(
                std::path::Path::new("synthetic-not-executed"),
                &args,
                Instant::now() + Duration::from_secs(5),
                |_, _, _| {
                    called = true;
                    unreachable!()
                },
            );
            assert_eq!(
                result.unwrap_err().to_string(),
                "unsupported sidecar version argument"
            );
            assert!(!called);
        }
    }

    #[test]
    fn version_probe_preserves_scope_and_shared_deadline_without_execution() {
        let path = std::path::Path::new("synthetic-not-executed");
        let scope = OperationContext::with_budget(Duration::from_secs(30), Arc::new(|| false));
        let deadline = Instant::now() + Duration::from_secs(5);
        with_context(scope.clone(), || {
            for args in [["-v"], ["--version"]] {
                let result =
                    run_version_probe_with(path, &args, deadline, |candidate, flags, context| {
                        assert_eq!(candidate, path);
                        assert_eq!(flags, args);
                        assert_eq!(context.deadline(), deadline);
                        assert!(!context.is_cleanup());
                        Err(failure("synthetic runner failure"))
                    });
                assert_eq!(result.unwrap_err().to_string(), "synthetic runner failure");
                assert_eq!(current().deadline(), scope.deadline());
            }
        });
        let earlier = Instant::now() + Duration::from_secs(1);
        with_context(scope.capped(earlier), || {
            let _ = run_version_probe_with(path, &["-v"], deadline, |_, _, context| {
                assert_eq!(context.deadline(), earlier);
                Err(failure("synthetic runner failure"))
            });
        });
        for context in [
            OperationContext::with_budget(Duration::ZERO, Arc::new(|| false)),
            OperationContext::with_budget(Duration::from_secs(30), Arc::new(|| true)),
        ] {
            with_context(context, || {
                let mut called = false;
                assert!(run_version_probe_with(path, &["-v"], deadline, |_, _, _| {
                    called = true;
                    unreachable!()
                })
                .is_err());
                assert!(!called);
            });
        }
    }

    #[test]
    fn known_operation_failures_preserve_fixed_messages_and_io_kinds() {
        let deadline = context_error(OperationFailure::Deadline);
        assert_eq!(deadline.kind(), io::ErrorKind::TimedOut);
        assert_eq!(deadline.to_string(), "operation deadline exceeded");
        let cancelled = context_error(OperationFailure::Cancelled);
        assert_eq!(cancelled.kind(), io::ErrorKind::Interrupted);
        assert_eq!(cancelled.to_string(), "helper cancelled");
        let helper = helper_deadline_error();
        assert_eq!(helper.kind(), io::ErrorKind::TimedOut);
        assert_eq!(helper.to_string(), "helper deadline exceeded");
        assert_eq!(
            failure("helper creation failed").kind(),
            io::ErrorKind::Other
        );
    }

    #[test]
    fn quoting_and_fixed_system_allowlist() {
        assert_eq!(quote("a b\\"), "\"a b\\\\\"");
        assert_eq!(quote("a\"b"), "\"a\\\"b\"");
        assert!(system_helper("cmd").is_err());
        assert!(system_helper("powershell").unwrap().is_absolute());
    }

    #[test]
    fn cleanup_scope_replaces_expired_setup_and_nested_cleanup_shares_budget() {
        let expired = OperationContext::with_budget(Duration::ZERO, Arc::new(|| true));
        with_context(expired, || {
            assert!(current().remaining().is_err());
            with_cleanup(|| {
                let first = current();
                assert!(first.is_cleanup());
                assert!(first.remaining().unwrap() > Duration::from_secs(29));
                assert!(first.remaining().unwrap() <= nextfo_core::operation::CLEANUP_BUDGET);
                with_cleanup(|| {
                    assert_eq!(first.deadline(), current().deadline());
                    let later = Instant::now() + nextfo_core::operation::CLEANUP_BUDGET;
                    assert!(first.remaining_at(later).is_err());
                    assert!(current().remaining_at(later).is_err());
                });
            });
            assert!(current().remaining().is_err());
        });
    }
    #[test]
    fn sequential_startup_rollback_and_routes_share_one_cleanup_deadline() {
        assert!(CONTEXT.with(|slot| slot.borrow().is_none()));
        begin_scoped_cleanup();
        assert!(CONTEXT.with(|slot| slot.borrow().is_none()));
        with_context(OperationContext::setup(Arc::new(|| true)), || {
            begin_scoped_cleanup();
            let first = current();
            assert!(first.is_cleanup() && first.remaining().is_ok());
            with_cleanup(|| assert_eq!(current().deadline(), first.deadline()));
            // The first sidecar stop scope has returned; the next route
            // restore must still inherit that exact deadline.
            begin_scoped_cleanup();
            with_cleanup(|| assert_eq!(current().deadline(), first.deadline()));
        });
        assert!(CONTEXT.with(|slot| slot.borrow().is_none()));
    }

    // Child fixtures run only under the explicit native parent below. They
    // never run a system-modifying helper, network, sidecar or production pipe.
    #[test]
    #[ignore = "synthetic helper child; parent supplies NEXTFO_HELPER_FIXTURE"]
    fn fixture_child() {
        let Ok(mode) = std::env::var("NEXTFO_HELPER_FIXTURE") else {
            return;
        };
        match mode.as_str() {
            "argv" => {
                let args: Vec<_> = std::env::args().skip_while(|a| a != "--").skip(1).collect();
                println!("NEXTFO_ARGV={}", serde_json::to_string(&args).unwrap());
            }
            "normal" => {
                print!("fixture stdout");
                eprint!("fixture stderr");
            }
            "flood" => loop {
                print!("{}", "x".repeat(8192));
                eprint!("{}", "y".repeat(8192));
            },
            "hang" => loop {
                std::thread::sleep(Duration::from_millis(20));
            },
            "tree" => {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                        "windows_helper::tests::fixture_child",
                        "--ignored",
                        "--nocapture",
                    ])
                    .env("NEXTFO_HELPER_FIXTURE", "hang")
                    .spawn()
                    .unwrap();
                let _ = child.wait();
            }
            "inherit" => {
                let event = std::env::var("NEXTFO_HELPER_EVENT")
                    .unwrap()
                    .parse::<usize>()
                    .unwrap() as HANDLE;
                // If the non-whitelisted event leaked, this signals the
                // parent's exact kernel object. Parent asserts it stayed unset.
                unsafe {
                    SetEvent(event);
                }
                print!("whitelist fixture");
            }
            _ => panic!("unknown synthetic fixture"),
        }
    }

    #[test]
    #[ignore = "explicit isolated synthetic processes; run --exact with --test-threads=1"]
    fn native_helper_lifecycle() {
        struct EnvReset;
        impl Drop for EnvReset {
            fn drop(&mut self) {
                std::env::remove_var("NEXTFO_HELPER_FIXTURE");
                std::env::remove_var("NEXTFO_HELPER_EVENT");
            }
        }
        assert!(std::env::var_os("NEXTFO_HELPER_FIXTURE").is_none());
        assert!(std::env::var_os("NEXTFO_HELPER_EVENT").is_none());
        let _reset = EnvReset;
        let exe = std::env::current_exe().unwrap();
        let args = [
            "--exact",
            "windows_helper::tests::fixture_child",
            "--ignored",
            "--nocapture",
        ];
        let context = || OperationContext::with_budget(Duration::from_secs(5), Arc::new(|| false));
        std::env::set_var("NEXTFO_HELPER_FIXTURE", "normal");
        let output = run_path(&exe, &args, &context()).unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("fixture stdout"));
        assert!(String::from_utf8_lossy(&output.stderr).contains("fixture stderr"));

        std::env::set_var("NEXTFO_HELPER_FIXTURE", "argv");
        let values = [
            "",
            "two words",
            "中文",
            "a\"b",
            "before\\\"quote",
            "trailing\\",
        ];
        let mut argv = args.to_vec();
        argv.push("--");
        argv.extend(values);
        let output = run_path(&exe, &argv, &context()).unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8(output.stdout).unwrap();
        let json = stdout
            .lines()
            .find_map(|line| line.split_once("NEXTFO_ARGV=").map(|(_, json)| json))
            .unwrap();
        let actual: Vec<String> = serde_json::from_str(json).unwrap();
        assert_eq!(actual, values);
        assert_eq!(
            run_path(&exe, &["nul\0argument"], &context())
                .unwrap_err()
                .to_string(),
            "invalid helper argument"
        );
        assert_eq!(
            run_path(&exe, &[&"x".repeat(32768)], &context())
                .unwrap_err()
                .to_string(),
            "helper command too long"
        );

        std::env::set_var("NEXTFO_HELPER_FIXTURE", "flood");
        assert_eq!(
            run_path(&exe, &args, &context()).unwrap_err().to_string(),
            "helper output limit exceeded"
        );

        for mode in ["hang", "tree"] {
            std::env::set_var("NEXTFO_HELPER_FIXTURE", mode);
            let start = Instant::now();
            let op = OperationContext::with_budget(Duration::from_millis(400), Arc::new(|| false));
            assert_eq!(
                run_path(&exe, &args, &op).unwrap_err().kind(),
                io::ErrorKind::TimedOut
            );
            assert!(start.elapsed() < Duration::from_secs(5));
        }

        std::env::set_var("NEXTFO_HELPER_FIXTURE", "tree");
        let cancelled = Arc::new(AtomicBool::new(false));
        let set = cancelled.clone();
        let trigger = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            set.store(true, Ordering::SeqCst);
        });
        let op = OperationContext::with_budget(
            Duration::from_secs(5),
            Arc::new(move || cancelled.load(Ordering::SeqCst)),
        );
        let failure = run_path(&exe, &args, &op).unwrap_err();
        assert_eq!(failure.to_string(), "helper cancelled");
        assert_eq!(failure.kind(), io::ErrorKind::Interrupted);
        trigger.join().unwrap();

        // Observe a real descendant before injecting a cancellation-callback
        // panic; unwind must synchronously reap the entire owned Job.
        std::env::set_var("NEXTFO_HELPER_FIXTURE", "tree");
        let tree_seen = Arc::new(AtomicBool::new(false));
        let panic_when_tree = tree_seen.clone();
        let op = OperationContext::with_budget(
            Duration::from_secs(5),
            Arc::new(move || {
                assert!(
                    !panic_when_tree.load(Ordering::SeqCst),
                    "synthetic cancellation callback panic"
                );
                false
            }),
        );
        let mut duplicate_root = None;
        let mut duplicate_job = None;
        let unwind = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_observed(
                &exe,
                &args,
                &op,
                Helper::System,
                &mut |root, job, active| {
                    if active >= 2 && !tree_seen.load(Ordering::SeqCst) {
                        unsafe {
                            let mut copy = null_mut();
                            assert_ne!(
                                DuplicateHandle(
                                    GetCurrentProcess(),
                                    root,
                                    GetCurrentProcess(),
                                    &mut copy,
                                    0,
                                    0,
                                    DUPLICATE_SAME_ACCESS
                                ),
                                0
                            );
                            duplicate_root = Some(Handle(copy));
                            assert_ne!(
                                DuplicateHandle(
                                    GetCurrentProcess(),
                                    job,
                                    GetCurrentProcess(),
                                    &mut copy,
                                    0,
                                    0,
                                    DUPLICATE_SAME_ACCESS
                                ),
                                0
                            );
                            duplicate_job = Some(Handle(copy));
                        }
                        tree_seen.store(true, Ordering::SeqCst);
                    }
                },
            )
        }));
        assert!(
            tree_seen.load(Ordering::SeqCst),
            "fixture must really spawn a descendant"
        );
        assert!(unwind.is_err());
        unsafe {
            assert_eq!(
                WaitForSingleObject(duplicate_root.as_ref().unwrap().0, 0),
                WAIT_OBJECT_0
            );
            let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
            assert_ne!(
                QueryInformationJobObject(
                    duplicate_job.as_ref().unwrap().0,
                    JobObjectBasicAccountingInformation,
                    (&mut accounting as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of_val(&accounting) as u32,
                    null_mut()
                ),
                0
            );
            assert_eq!(accounting.ActiveProcesses, 0);
        }

        unsafe {
            let sa = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: null_mut(),
                bInheritHandle: 1,
            };
            let event = Handle::check(CreateEventW(&sa, 1, 0, null())).unwrap();
            std::env::set_var("NEXTFO_HELPER_EVENT", (event.0 as usize).to_string());
            std::env::set_var("NEXTFO_HELPER_FIXTURE", "inherit");
            assert!(run_path(&exe, &args, &context()).unwrap().status.success());
            assert_eq!(WaitForSingleObject(event.0, 0), WAIT_TIMEOUT);
        }
    }
}
