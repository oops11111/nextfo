//! Full removal only. No caller-specified paths or child commands.
//! Confirm restoration and guard removal synchronously before SCM deletion.
#![cfg(windows)]
#[path = "msi_remove/cleanup.rs"]
mod cleanup;
#[path = "msi_remove/install.rs"]
mod install;
#[path = "msi_remove/rollback.rs"]
mod rollback;
use nextfo_service::{SERVICE_DISPLAY_NAME, SERVICE_NAME};
use std::{
    ffi::OsStr,
    thread::sleep,
    time::{Duration, Instant},
};
use windows_service::{
    service::{
        Service, ServiceAccess as Access, ServiceDependency, ServiceExitCode, ServiceState,
        ServiceType,
    },
    service_manager::{ServiceManager, ServiceManagerAccess},
};
use windows_sys::Win32::Foundation::{
    ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_MARKED_FOR_DELETE,
};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Failure {
    Guard,
    Restore,
    Data,
    DataBusy,
    PreflightRefused,
    CleanupBusy,
    Identity,
    Query,
    Stop,
    Delete,
    Pending,
}
type Result<T> = std::result::Result<T, Failure>;

fn preflight_failure(problem: cleanup::Problem) -> Failure {
    match problem {
        cleanup::Problem::Busy => Failure::DataBusy,
        cleanup::Problem::Refused => Failure::PreflightRefused,
    }
}

fn cleanup_failure(problem: cleanup::Problem) -> Failure {
    match problem {
        cleanup::Problem::Busy => Failure::CleanupBusy,
        cleanup::Problem::Refused => Failure::Data,
    }
}

trait Removal {
    fn prepare(&mut self) -> Result<()>;
    fn preflight(&mut self) -> Result<()>;
    fn restored(&mut self) -> Result<()>;
    fn unlock(&mut self) -> Result<()>;
    fn exited(&mut self) -> Result<()>;
    fn check_clean(&mut self) -> Result<()>;
    // Retain one and the same service handle through verification, stop and delete.
    fn open(&mut self) -> Result<bool>;
    fn verify(&mut self) -> Result<()>;
    fn state(&mut self) -> Result<ServiceState>;
    fn stop(&mut self) -> Result<()>;
    fn delete_and_close(&mut self) -> Result<()>;
    fn absent(&mut self) -> Result<bool>;
    fn wait(&mut self) -> Result<()>;
}

fn remove(ops: &mut impl Removal) -> Result<()> {
    let present = ops.open()?;
    let running = if present {
        ops.verify()?;
        loop {
            match ops.state()? {
                ServiceState::Running => {
                    ops.prepare()?;
                    break true;
                }
                ServiceState::Stopped => break false,
                ServiceState::StopPending => ops.wait()?,
                _ => return Err(Failure::Stop),
            }
        }
    } else {
        if !ops.absent()? {
            return Err(Failure::Pending);
        }
        false
    };
    // Inspect before the exclusive restoration fence is created. A data
    // issue must not strand a drained user offline, so still verify recovery
    // and explicitly unlock before reporting it. Do not remove the service.
    let data = ops.preflight();
    ops.restored()?;
    if present {
        ops.verify()?;
        let expected = if running {
            ServiceState::Running
        } else {
            ServiceState::Stopped
        };
        if ops.state()? != expected {
            return Err(Failure::Stop);
        }
    } else if !ops.absent()? {
        return Err(Failure::Pending);
    }
    ops.unlock()?;
    ops.check_clean()?;
    data?;
    if present {
        if running {
            ops.stop()?;
        }
        loop {
            match ops.state()? {
                ServiceState::Stopped => break,
                ServiceState::Running | ServiceState::StopPending => ops.wait()?,
                _ => return Err(Failure::Stop),
            }
        }
        ops.exited()?;
        ops.check_clean()?;
        ops.verify()?;
        if ops.state()? != ServiceState::Stopped {
            return Err(Failure::Stop);
        }
        ops.delete_and_close()?;
        while !ops.absent()? {
            ops.wait()?;
        }
    }
    ops.check_clean()
}

fn matches_image(program_files: &str, command: &str) -> bool {
    let exe = format!(r"{program_files}\Nextfo\nextfo-cli.exe");
    command.eq_ignore_ascii_case(&format!("\"{exe}\" service run"))
        || (!exe.contains([' ', '\t'])
            && command.eq_ignore_ascii_case(&format!("{exe} service run")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use ServiceState::*;
    struct Fake {
        states: VecDeque<ServiceState>,
        calls: Vec<&'static str>,
        registered: bool,
        fail: Option<&'static str>,
        budget: u8,
        pending: u8,
        synthetic_data: Option<std::path::PathBuf>,
        fence: Vec<std::fs::File>,
    }
    fn fake(states: &[ServiceState]) -> Fake {
        Fake {
            states: states.iter().copied().collect(),
            calls: vec![],
            registered: !states.is_empty(),
            fail: None,
            budget: 3,
            pending: 0,
            synthetic_data: None,
            fence: Vec::new(),
        }
    }
    impl Fake {
        fn step(&mut self, action: &'static str, cause: Failure) -> Result<()> {
            self.calls.push(action);
            if self.fail == Some(action) {
                Err(cause)
            } else {
                Ok(())
            }
        }
    }
    impl Removal for Fake {
        fn prepare(&mut self) -> Result<()> {
            self.step("drain", Failure::Restore)
        }
        fn preflight(&mut self) -> Result<()> {
            self.step("inventory", Failure::DataBusy)?;
            if let Some(data) = &self.synthetic_data {
                cleanup::tests::preflight_synthetic(data)?;
            }
            Ok(())
        }
        fn restored(&mut self) -> Result<()> {
            self.step("restore", Failure::Restore)?;
            if let Some(data) = &self.synthetic_data {
                self.fence = cleanup::tests::fence_synthetic(data)?;
            }
            Ok(())
        }
        fn unlock(&mut self) -> Result<()> {
            self.step("unlock", Failure::Guard)
        }
        fn exited(&mut self) -> Result<()> {
            self.step("exit", Failure::Stop)
        }
        fn check_clean(&mut self) -> Result<()> {
            let name = if !self.calls.contains(&"post") && !self.calls.contains(&"pre") {
                "pre"
            } else if !self.registered || self.calls.contains(&"delete") {
                "final"
            } else {
                "post"
            };
            self.step(name, Failure::Guard)
        }
        fn open(&mut self) -> Result<bool> {
            self.step("open", Failure::Query)?;
            Ok(self.registered)
        }
        fn verify(&mut self) -> Result<()> {
            self.step("verify", Failure::Identity)
        }
        fn state(&mut self) -> Result<ServiceState> {
            self.step("state", Failure::Query)?;
            Ok(if self.states.len() > 1 {
                self.states.pop_front().unwrap()
            } else {
                self.states[0]
            })
        }
        fn stop(&mut self) -> Result<()> {
            self.step("stop", Failure::Stop)
        }
        fn delete_and_close(&mut self) -> Result<()> {
            self.step("delete", Failure::Delete)
        }
        fn absent(&mut self) -> Result<bool> {
            self.step("absent", Failure::Query)?;
            if self.pending > 0 {
                self.pending -= 1;
                Ok(false)
            } else {
                Ok(true)
            }
        }
        fn wait(&mut self) -> Result<()> {
            self.budget = self.budget.checked_sub(1).ok_or(Failure::Pending)?;
            Ok(())
        }
    }
    #[test]
    fn orphan_checkpoint_stops_before_unlock_with_or_without_a_service() {
        for states in [&[][..], &[Running, Running, Stopped]] {
            let base = cleanup::tests::temp("missing-primary");
            let run = base.join("Nextfo/run");
            std::fs::create_dir_all(&run).unwrap();
            let staging = run.join("network-restore.pending.next");
            std::fs::write(&staging, b"pending").unwrap();
            let mut f = fake(states);
            f.synthetic_data = Some(base.clone());
            assert_eq!(remove(&mut f), Err(Failure::Restore));
            assert!(f.calls.ends_with(&["inventory", "restore"]));
            for forbidden in ["unlock", "stop", "delete"] {
                assert!(!f.calls.contains(&forbidden));
            }
            assert_eq!(std::fs::read(&staging).unwrap(), b"pending");
            // Simulate a subsequent independent successful recovery.
            std::fs::remove_file(staging).unwrap();
            let backup = run.join("archive.yaml");
            std::fs::write(&backup, b"saved").unwrap();
            let mut retry = fake(states);
            retry.synthetic_data = Some(base.clone());
            assert_eq!(remove(&mut retry), Ok(()));
            assert!(retry.calls.ends_with(&["final"]));
            assert_eq!(retry.calls.contains(&"delete"), !states.is_empty());
            assert_eq!(std::fs::read(backup).unwrap(), b"saved");
            drop(retry);
            std::fs::remove_dir_all(base).unwrap();
        }
    }

    #[test]
    fn running_waits_for_stop_and_real_absence() {
        let mut f = fake(&[Running, Running, StopPending, Stopped]);
        f.pending = 1;
        assert_eq!(remove(&mut f), Ok(()));
        assert_eq!(
            f.calls,
            [
                "open",
                "verify",
                "state",
                "drain",
                "inventory",
                "restore",
                "verify",
                "state",
                "unlock",
                "pre",
                "stop",
                "state",
                "state",
                "exit",
                "post",
                "verify",
                "state",
                "delete",
                "absent",
                "absent",
                "final"
            ]
        );
    }
    #[test]
    fn blocked_data_removal_keeps_service_and_allows_retry_after_verified_unlock() {
        let mut f = fake(&[Running, Running]);
        f.fail = Some("inventory");
        assert_eq!(remove(&mut f), Err(Failure::DataBusy));
        assert!(f.calls.ends_with(&["unlock", "pre"]));
        assert!(!f.calls.contains(&"stop"));
        assert!(!f.calls.contains(&"delete"));
        f.fail = None;
        f.states = [Running, Running, Stopped].into();
        assert_eq!(remove(&mut f), Ok(()));
    }

    #[test]
    fn absent_stopped_or_stopping() {
        for states in [&[][..], &[Stopped], &[StopPending, Stopped]] {
            let mut f = fake(states);
            assert_eq!(remove(&mut f), Ok(()));
            assert!(!f.calls.contains(&"stop"));
            assert_eq!(f.calls.contains(&"delete"), !states.is_empty());
        }
    }
    #[test]
    fn no_delete_on_refusal_or_uncertain_stop() {
        for action in [
            "pre", "open", "verify", "state", "drain", "restore", "unlock", "stop", "exit", "post",
        ] {
            let mut f = fake(&[Running, Running, Stopped]);
            f.fail = Some(action);
            assert!(remove(&mut f).is_err());
            assert!(!f.calls.contains(&"delete"));
            if matches!(action, "open" | "verify" | "state" | "drain" | "restore") {
                assert!(!f.calls.contains(&"unlock"));
            }
            if !matches!(action, "post" | "stop" | "exit") {
                assert!(!f.calls.contains(&"stop"));
            }
        }
        for states in [
            &[Running][..],
            &[StartPending],
            &[Stopped, Stopped, Running],
        ] {
            let mut f = fake(states);
            assert!(remove(&mut f).is_err());
            assert!(!f.calls.contains(&"delete"));
        }
    }
    #[test]
    fn marked_or_failed_is_not_success() {
        for action in ["delete", "absent", "final"] {
            let mut f = fake(&[Stopped]);
            f.fail = Some(action);
            assert!(remove(&mut f).is_err());
        }
        let mut f = fake(&[Stopped]);
        f.pending = 10;
        assert_eq!(remove(&mut f), Err(Failure::Pending));
    }
    #[test]
    fn no_service_still_requires_restore_and_explicit_clean_readback() {
        for stage in ["restore", "unlock", "pre", "final"] {
            let mut f = fake(&[]);
            f.fail = Some(stage);
            assert!(remove(&mut f).is_err());
            assert!(!f.calls.contains(&"delete"));
        }
    }
    #[test]
    fn restarted_service_is_not_stopped_or_unlocked() {
        let mut f = fake(&[Stopped, Running]);
        assert_eq!(remove(&mut f), Err(Failure::Stop));
        assert!(!f.calls.contains(&"unlock"));
        assert!(!f.calls.contains(&"stop"));
    }
    #[test]
    fn only_exact_program_files_service_command() {
        let root = r"C:\Program Files";
        let cmd = r#""C:\Program Files\Nextfo\nextfo-cli.exe" service run"#;
        assert!(matches_image(root, cmd));
        for bad in [
            cmd.replace("Files", "FilesX"),
            cmd.replace("run", "uninstall"),
            cmd.replace('"', ""),
            format!("{cmd} x"),
        ] {
            assert!(!matches_image(root, &bad));
        }
    }
}

// Bind only the two shell/allocator functions absent from the service
// feature set, as in cleanup::program_data.
#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(
        id: *const windows_sys::core::GUID,
        flags: u32,
        token: windows_sys::Win32::Foundation::HANDLE,
        path: *mut *mut u16,
    ) -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(ptr: *mut std::ffi::c_void);
}
fn program_files() -> Result<String> {
    // FOLDERID_ProgramFiles. SHGetFolderPathW's MAX_PATH buffer could
    // truncate or fail on a relocated Program Files root and falsely
    // refuse uninstall (I-26); the known-folder API returns the full path.
    const PROGRAM_FILES: windows_sys::core::GUID =
        windows_sys::core::GUID::from_u128(0x905e63b6_c1bf_494e_b29c_65b732d3d21a);
    const KF_FLAG_DONT_VERIFY: u32 = 0x4000;
    let mut p = std::ptr::null_mut();
    // SAFETY: the shell supplies a terminated string on success. Free any
    // allocation even when the call failed. Do not ask the shell to create it.
    let text = unsafe {
        let hr = SHGetKnownFolderPath(
            &PROGRAM_FILES,
            KF_FLAG_DONT_VERIFY,
            std::ptr::null_mut(),
            &mut p,
        );
        let text = (hr >= 0 && !p.is_null()).then(|| {
            let mut len = 0;
            while *p.add(len) != 0 {
                len += 1;
            }
            String::from_utf16(std::slice::from_raw_parts(p, len)).ok()
        });
        CoTaskMemFree(p.cast());
        text.flatten()
    };
    text.filter(|t| t.len() > 2).ok_or(Failure::Identity)
}
struct Local {
    manager: ServiceManager,
    service: Option<Service>,
    deadline: Instant,
    install: u32,
    pins: Vec<std::fs::File>,
    process: Option<std::os::windows::io::OwnedHandle>,
}
impl Local {
    fn service(&self) -> Result<&Service> {
        self.service.as_ref().ok_or(Failure::Query)
    }
}
fn code(e: &windows_service::Error, value: u32) -> bool {
    matches!(e,windows_service::Error::Winapi(io) if io.raw_os_error()==Some(value as i32))
}
impl Removal for Local {
    fn prepare(&mut self) -> Result<()> {
        use nextfo_service::{
            protocol::{Request, Response, UNLOCK_CONFIRM},
            windows::pipe_client::connect_uninstaller,
        };
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE,
        };
        info(self.install, "session drain begin");
        let pid = self
            .service()?
            .query_status()
            .map_err(|error| {
                let code = match error {
                    windows_service::Error::Winapi(e) => e.raw_os_error(),
                    _ => None,
                };
                info(
                    self.install,
                    &format!("U03 QueryServiceStatusEx win32={code:?}"),
                );
                Failure::Query
            })?
            .process_id
            .filter(|pid| *pid != 0)
            .ok_or(Failure::Identity)?;
        // SAFETY: the process handle is retained until the exit barrier.
        let handle = unsafe {
            OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            )
        };
        if handle.is_null() {
            let code = std::io::Error::last_os_error().raw_os_error();
            info(self.install, &format!("U03 OpenProcess win32={code:?}"));
            return Err(Failure::Query);
        }
        self.process = Some(unsafe { OwnedHandle::from_raw_handle(handle) });
        let root = program_files()?;
        let mut image = [0u16; 1024];
        let mut len = image.len() as u32;
        // SAFETY: live owned process and writable buffer, length in UTF-16 units.
        if unsafe { QueryFullProcessImageNameW(handle, 0, image.as_mut_ptr(), &mut len) } == 0
            || !String::from_utf16(&image[..len as usize]).is_ok_and(|path| {
                path.eq_ignore_ascii_case(&format!(r"{}\Nextfo\nextfo-cli.exe", root))
            })
        {
            return Err(Failure::Identity);
        }
        let mut pipe = connect_uninstaller().map_err(|_| Failure::Restore)?;
        pipe.hello("nextfo-msi").map_err(|_| Failure::Restore)?;
        if !matches!(
            pipe.call(Request::PrepareUninstall {
                confirm: UNLOCK_CONFIRM.into()
            }),
            Ok(Response::Disconnected { block_kept: true })
        ) {
            return Err(Failure::Restore);
        }
        self.deadline = Instant::now() + Duration::from_secs(45);
        info(self.install, "session drain ok");
        Ok(())
    }
    fn preflight(&mut self) -> Result<()> {
        info(self.install, "managed data preflight begin");
        cleanup::preflight().map_err(|problem| {
            info(
                self.install,
                &format!("managed data preflight failed {problem:?}"),
            );
            preflight_failure(problem)
        })?;
        info(self.install, "managed data preflight ok");
        Ok(())
    }
    fn restored(&mut self) -> Result<()> {
        info(self.install, "verify session restoration begin");
        self.pins = cleanup::fence().map_err(|_| Failure::Restore)?;
        let limit = Instant::now() + Duration::from_secs(8);
        loop {
            let adapters =
                nextfo_netwatch::windows::enumerate_adapters().map_err(|_| Failure::Restore)?;
            if !adapters.iter().any(|a| {
                a.friendly_name
                    .eq_ignore_ascii_case(nextfo_dataplane::clashrs_config::TUN_ADAPTER_NAME)
            }) {
                break;
            }
            if Instant::now() >= limit {
                return Err(Failure::Restore);
            }
            self.wait()?;
        }
        info(self.install, "restore marker clear and TUN absent");
        Ok(())
    }
    fn unlock(&mut self) -> Result<()> {
        // Arm rollback only after identity and restoration checks succeeded.
        let status = nextfo_guard::engine::status().map_err(|_| Failure::Guard)?;
        let state = if self.service.is_some() {
            Some(self.state()?)
        } else {
            None
        };
        rollback::save(self.install, state, !status.is_clean())?;
        info(self.install, "WFP unlock begin");
        if nextfo_guard::emergency_unlock(true).is_err() {
            info(self.install, "WFP unlock failed");
            return Err(Failure::Guard);
        }
        info(
            self.install,
            "WFP unlock returned success, readback required",
        );
        Ok(())
    }
    fn exited(&mut self) -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::{
            Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
            System::Threading::WaitForSingleObject,
        };
        if let Some(handle) = self.process.take() {
            loop {
                // SAFETY: handle retained from prepare and open throughout.
                match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
                    WAIT_OBJECT_0 => break,
                    WAIT_TIMEOUT => self.wait()?,
                    _ => return Err(Failure::Stop),
                }
            }
        }
        info(
            self.install,
            "SCM stopped and original process exited or already stopped",
        );
        Ok(())
    }
    fn check_clean(&mut self) -> Result<()> {
        if nextfo_guard::engine::status().is_ok_and(|s| s.is_clean()) {
            info(self.install, "WFP readback clean");
            Ok(())
        } else {
            Err(Failure::Guard)
        }
    }
    fn open(&mut self) -> Result<bool> {
        match self.manager.open_service(
            SERVICE_NAME,
            Access::QUERY_STATUS
                | Access::QUERY_CONFIG
                | Access::STOP
                | Access::DELETE
                | Access::START,
        ) {
            Ok(s) => {
                self.service = Some(s);
                Ok(true)
            }
            Err(e) if code(&e, ERROR_SERVICE_DOES_NOT_EXIST) => Ok(false),
            Err(e) if code(&e, ERROR_SERVICE_MARKED_FOR_DELETE) => {
                info(self.install, "SCM already pending deletion, waiting");
                while !self.absent()? {
                    self.wait()?;
                }
                Ok(false)
            }
            Err(_) => Err(Failure::Query),
        }
    }
    fn verify(&mut self) -> Result<()> {
        let cfg = self.service()?.query_config().map_err(|_| Failure::Query)?;
        let exe = cfg.executable_path.to_str().ok_or(Failure::Identity)?;
        if cfg.service_type != ServiceType::OWN_PROCESS
            || cfg.display_name != OsStr::new(SERVICE_DISPLAY_NAME)
            || cfg.account_name.as_deref() != Some(OsStr::new("LocalSystem"))
            || !matches!(cfg.dependencies.as_slice(),[ServiceDependency::Service(name)] if name.eq_ignore_ascii_case("BFE"))
            || !matches_image(&program_files()?, exe)
        {
            return Err(Failure::Identity);
        }
        Ok(())
    }
    fn state(&mut self) -> Result<ServiceState> {
        let s = self.service()?.query_status().map_err(|_| Failure::Query)?;
        if s.current_state == ServiceState::Running {
            if let Some(process) = self.process.as_ref() {
                use std::os::windows::io::AsRawHandle;
                use windows_sys::Win32::{
                    Foundation::WAIT_TIMEOUT,
                    System::Threading::{GetProcessId, WaitForSingleObject},
                };
                // SAFETY: the original process handle is kept through stop.
                let (pid, alive) = unsafe {
                    (
                        GetProcessId(process.as_raw_handle()),
                        WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT,
                    )
                };
                if !alive || pid == 0 || Some(pid) != s.process_id {
                    return Err(Failure::Identity);
                }
            }
        }
        if s.current_state == ServiceState::Stopped && s.exit_code != ServiceExitCode::NO_ERROR {
            return Err(Failure::Stop);
        }
        Ok(s.current_state)
    }
    fn stop(&mut self) -> Result<()> {
        info(self.install, "SCM stop begin");
        self.service()?
            .stop()
            .map(|_| ())
            .map_err(|_| Failure::Stop)
    }
    fn delete_and_close(&mut self) -> Result<()> {
        info(self.install, "SCM delete begin");
        self.service()?.delete().map_err(|_| Failure::Delete)?;
        drop(self.service.take());
        Ok(())
    }
    fn absent(&mut self) -> Result<bool> {
        match self
            .manager
            .open_service(SERVICE_NAME, Access::QUERY_STATUS)
        {
            Ok(_) => Ok(false),
            Err(e) if code(&e, ERROR_SERVICE_DOES_NOT_EXIST) => Ok(true),
            Err(e) if code(&e, ERROR_SERVICE_MARKED_FOR_DELETE) => Ok(false),
            Err(_) => Err(Failure::Query),
        }
    }
    fn wait(&mut self) -> Result<()> {
        if Instant::now() >= self.deadline {
            return Err(Failure::Pending);
        }
        sleep(Duration::from_millis(250));
        Ok(())
    }
}
#[link(name = "msi")]
extern "system" {
    fn MsiGetMode(install: u32, mode: i32) -> i32;
    fn MsiCreateRecord(fields: u32) -> u32;
    fn MsiRecordSetStringW(record: u32, field: u32, text: *const u16) -> u32;
    fn MsiProcessMessage(install: u32, kind: u32, record: u32) -> i32;
    fn MsiCloseHandle(handle: u32) -> u32;
}
fn info(install: u32, text: &str) {
    message(install, 0x04000000, &format!("Nextfo uninstall | {text}"))
}
fn report(install: u32, error: Failure) {
    let msg=match error{
        Failure::Guard=>"无法确认网络保护已解除。请重试卸载。会话已清理时可在管理员终端运行 nextfo-cli guard unlock --i-understand 后重试。 (U01)",
        Failure::Restore=>"无法确认会话、路由、DNS 和隧道已恢复。已暂停卸载，请检查守卫服务后重试。 (U07)",
        Failure::DataBusy=>"守卫规则已解除，数据仍被占用。本次未执行服务或数据删除。请关闭占用程序后重试卸载。 (U09)",
        Failure::PreflightRefused=>"守卫规则已解除，无法安全清理数据。本次未执行服务或数据删除。请检查目录结构和权限后重试卸载。 (U10)",
        Failure::CleanupBusy=>"服务已移除，数据仍被占用，清理未完成。请关闭占用程序后重试卸载。 (U11)",
        Failure::Data=>"服务已移除，数据清理未完成。请检查目录结构、权限和待恢复状态后重试卸载。 (U08)",
        Failure::Identity=>"守卫服务与本安装包不匹配，未删除服务。 (U02)",
        Failure::Query=>"无法核实守卫服务状态，请查看安装日志中的失败步骤和错误码。 (U03)",
        Failure::Stop=>"守卫未正常停止。请检查服务状态后重试卸载。 (U04)",
        Failure::Delete=>"无法删除守卫服务。请检查权限后重试卸载。 (U05)",
        Failure::Pending=>"未确认守卫已停止或删除。请关闭服务管理窗口，稍后重试卸载。 (U06)",
    };
    info(install, &format!("failure {error:?} {msg}"));
    message(install, 0x01000000, msg);
}
fn message(install: u32, kind: u32, msg: &str) {
    let text: Vec<u16> = msg.encode_utf16().chain([0]).collect();
    // SAFETY: fixed format string and a synchronous call with a live MSI record.
    unsafe {
        let record = MsiCreateRecord(0);
        if record != 0 {
            if MsiRecordSetStringW(record, 0, text.as_ptr()) == 0 {
                MsiProcessMessage(install, kind, record);
            }
            MsiCloseHandle(record);
        }
    }
}
/// Native Windows Installer entry point. Do not unwind across the ABI.
#[no_mangle]
pub extern "system" fn NextfoRemoveGuard(install: u32) -> u32 {
    execute(install, false)
}
/// MSI commit only. Never delete data on a failed file removal or repair.
#[no_mangle]
pub extern "system" fn NextfoCommitCleanup(install: u32) -> u32 {
    execute(install, true)
}
/// MSI rollback only (I-21). Sequenced before NextfoRemoveGuard so it is
/// written to the rollback script first and therefore runs after MSI has
/// restored the files. Re-registers/starts the guard service if removal
/// deleted it and re-applies a block-only WFP policy if the guard was
/// unlocked, so a rolled-back uninstall does not leave the product
/// registered but unprotected. The drained session itself is not restored;
/// the user reconnects from the UI (blocked state, fail-closed).
#[no_mangle]
pub extern "system" fn NextfoRollbackGuard(install: u32) -> u32 {
    std::panic::catch_unwind(|| {
        if !authorized_rollback(install) {
            report(install, Failure::Identity);
            return 1603;
        }
        info(install, "rollback guard restore begin");
        match restore_guard_after_rollback(install).and_then(|()| rollback::clear(install)) {
            Ok(()) => {
                info(install, "rollback guard restore ok");
                0
            }
            Err(err) => {
                report(install, err);
                1603
            }
        }
    })
    .unwrap_or_else(|_| {
        info(install, "unexpected internal failure, rollback incomplete");
        1603
    })
}
fn authorized_rollback(install: u32) -> bool {
    // SAFETY: session handle supplied by Windows Installer. Only the
    // rollback phase may run this entry point.
    const ROLLBACK: i32 = 17;
    const COMMIT: i32 = 18;
    let correct_phase =
        unsafe { MsiGetMode(install, ROLLBACK) != 0 && MsiGetMode(install, COMMIT) == 0 };
    correct_phase && nextfo_service::windows::pipe::system_installer_identity()
}
fn restore_guard_after_rollback(install: u32) -> Result<()> {
    let Some(before) = rollback::load(install)? else {
        info(install, "rollback: removal never reached unlock, no change");
        return Ok(());
    };
    if before.block {
        restore_block(install)?;
    }
    if !before.present {
        return Ok(());
    }
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|_| Failure::Query)?;
    let mut local = Local {
        install,
        pins: Vec::new(),
        process: None,
        manager,
        service: None,
        deadline: Instant::now() + Duration::from_secs(45),
    };
    if local.open()? {
        // Removal did not delete the service. Only touch a registration
        // that is exactly ours, and start it if it is stopped.
        local.verify()?;
        if before.running && local.state()? == ServiceState::Stopped {
            local
                .service()?
                .start::<&str>(&[])
                .map_err(|_| Failure::Stop)?;
            info(install, "rollback: existing guard service started");
        }
    } else {
        // Files are restored before this action runs (rollback script
        // order), so the registered executable exists again.
        let exe = format!(r"{}\Nextfo\nextfo-cli.exe", program_files()?);
        nextfo_service::windows::scm::register(std::path::Path::new(&exe), before.running)
            .map_err(|_| Failure::Delete)?;
        info(install, "rollback: guard service registration restored");
    }
    Ok(())
}

fn restore_block(install: u32) -> Result<()> {
    // Re-block only when removal actually unlocked. A still-installed
    // session policy is left alone; an unreadable status fails closed
    // by reporting, never by assuming protection.
    let status = nextfo_guard::engine::status().map_err(|_| Failure::Guard)?;
    if status.is_clean() {
        let policy = nextfo_guard::GuardPolicy {
            role: nextfo_guard::HopRole::Landing,
            first_hop_addrs: Vec::new(),
            port: 443,
            transport: nextfo_guard::Transport::Tcp,
            tun: nextfo_guard::TunPermit::Pending,
            lan: Vec::new(),
        };
        nextfo_guard::apply(&policy).map_err(|_| Failure::Guard)?;
        let status = nextfo_guard::engine::status().map_err(|_| Failure::Guard)?;
        if !status.has_default_blocks() {
            return Err(Failure::Guard);
        }
        info(install, "rollback: block-only WFP policy re-applied");
    }
    Ok(())
}
fn authorized_action(install: u32, commit: bool) -> bool {
    // SAFETY: session handle supplied by Windows Installer. Reject immediate,
    // rollback and out-of-phase execution before touching system state.
    const SCHEDULED: i32 = 16;
    const ROLLBACK: i32 = 17;
    const COMMIT: i32 = 18;
    let correct_phase = unsafe {
        MsiGetMode(install, ROLLBACK) == 0
            && (MsiGetMode(install, COMMIT) != 0) == commit
            && (commit || MsiGetMode(install, SCHEDULED) != 0)
    };

    correct_phase && nextfo_service::windows::pipe::system_installer_identity()
}
fn execute(install: u32, commit: bool) -> u32 {
    std::panic::catch_unwind(|| {
        if !authorized_action(install, commit) {
            report(install, Failure::Identity);
            return 1603;
        }
        info(
            install,
            if commit {
                "commit data cleanup begin"
            } else {
                "full removal begin"
            },
        );
        let result = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
            .map_err(|_| Failure::Query)
            .and_then(|manager| {
                let mut local = Local {
                    install,
                    pins: Vec::new(),
                    process: None,
                    manager,
                    service: None,
                    deadline: Instant::now() + Duration::from_secs(45),
                };
                if commit {
                    if !local.absent()? {
                        return Err(Failure::Pending);
                    }
                    local.check_clean()?;
                    let outcome = cleanup::cleanup().map_err(cleanup_failure)?;
                    info(install, "managed data cleanup ok");
                    if rollback::clear(install).is_err() {
                        info(install, "rollback metadata cleanup failed");
                    }
                    if outcome == cleanup::Completion::Preserved {
                        info(
                            install,
                            "unmanaged files and containing directories retained",
                        );
                        // MSI handles warning display according to the active UI level.
                        message(
                            install,
                            0x02000000,
                            "已清理跨步管理的数据。未托管的文件及其所在目录已保留在原处。",
                        );
                    }
                } else {
                    remove(&mut local)?;
                    info(install, "SCM absence confirmed, guard clean");
                }
                Ok(())
            });
        match result {
            Ok(()) => 0,
            Err(err) => {
                report(install, err);
                1603
            }
        }
    })
    .unwrap_or_else(|_| {
        info(install, "unexpected internal failure, removal incomplete");
        1603
    })
}
