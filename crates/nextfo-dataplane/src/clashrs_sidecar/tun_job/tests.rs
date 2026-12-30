//! Synthetic Windows test binaries only. No sidecar, adapter or network calls.
use super::*;
use crate::clashrs_sidecar::{session_dir_name, ClashRsSidecar};
use crate::Dataplane;
use std::fs;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const ROOT: &str = "clashrs_sidecar::tun_job::tests::fixture_root";
const HOST: &str = "clashrs_sidecar::tun_job::tests::fixture_host";
const LEAF: &str = "clashrs_sidecar::tun_job::tests::fixture_leaf";

fn scratch() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nextfo job 测试 {}", session_dir_name()));
    fs::create_dir(&dir).unwrap();
    dir
}

fn fixture_dir() -> bool {
    std::env::current_dir()
        .unwrap()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("nextfo job 测试 ")
}

fn until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "fixture deadline"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn spawn_fixture(dir: &Path, role: &str) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .current_dir(dir)
        .args(["--exact", role, "--ignored"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap()
}

fn launch_tree(dir: &Path) -> TunJob {
    TunJob::launch(
        &std::env::current_exe().unwrap(),
        &["--exact", ROOT, "--ignored"],
        dir,
        Vec::new(),
        None,
        None,
    )
    .unwrap()
}

fn open_fixture(dir: &Path, role: &str) -> OwnedHandle {
    let file = dir.join(role);
    let mut pid = None;
    until(|| {
        pid = fs::read_to_string(&file)
            .ok()
            .and_then(|s| s.parse::<u32>().ok());
        pid.is_some()
    });
    // SAFETY: wait and membership-query access to a process started in this fixture.
    let process = unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_INFORMATION,
            0,
            pid.unwrap(),
        )
    };
    assert!(!process.is_null());
    unsafe { OwnedHandle::from_raw_handle(process) }
}

#[track_caller]
fn assert_exit(process: &OwnedHandle, timeout: u32, expected: u32) {
    // SAFETY: the process remains pinned across the bounded wait.
    assert_eq!(
        unsafe { WaitForSingleObject(process.as_raw_handle(), timeout) },
        expected,
        "fixture process wait; timeout_ms={timeout}"
    );
}

#[test]
#[ignore = "only spawned by the synthetic host lifecycle test"]
fn fixture_host() {
    if !fixture_dir() {
        return;
    }
    let _job = launch_tree(&std::env::current_dir().unwrap());
    std::thread::sleep(Duration::from_secs(45));
}

#[test]
#[ignore = "only spawned by the synthetic job lifecycle tests"]
fn fixture_root() {
    if !fixture_dir() {
        return;
    }
    let dir = std::env::current_dir().unwrap();
    fs::write("root", std::process::id().to_string()).unwrap();
    let mut leaf = spawn_fixture(&dir, LEAF);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(45) && leaf.try_wait().unwrap().is_none() {
        if Path::new("exit-root").exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "only spawned by the synthetic job lifecycle tests"]
fn fixture_leaf() {
    if !fixture_dir() {
        return;
    }
    fs::write("leaf", std::process::id().to_string()).unwrap();
    std::thread::sleep(Duration::from_secs(45));
}

#[test]
fn config_pin_denies_changes_and_refuses_mismatch() {
    let dir = scratch();
    let path = dir.join(CONFIG_FILE);
    fs::write(&path, b"mock").unwrap();
    assert!(pin_config(&path, b"xxxx").is_err());
    let pin = pin_config(&path, b"mock").unwrap();
    assert!(fs::write(&path, b"edit").is_err());
    assert!(fs::remove_file(&path).is_err());
    drop(pin);
    fs::remove_dir_all(dir).unwrap();
    assert!(wide("ab\0cd").is_err());
    assert!(path_text(Path::new("relative.exe")).is_err());
}

#[test]
fn directory_pin_denies_write_open_but_allows_new_files_inside() {
    // G-28: the session directory pin must not share write. Another
    // process opening the directory for write (entry add/delete) is
    // refused, while creating a new file inside — what the sidecar
    // does for its cache — still works.
    let dir = scratch();
    let pin = pin_directory(&dir).unwrap();
    assert!(OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&dir)
        .is_err());
    assert!(fs::remove_dir(&dir).is_err());
    fs::write(dir.join("cache.db"), b"sidecar").unwrap();
    drop(pin);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn dns_listener_rows_must_be_solely_owned_by_the_child() {
    // G-29 raw table values: address/port in network byte order.
    let addr = u32::from_ne_bytes([127, 0, 0, 1]);
    let port = 49_152u16;
    let raw_port = u32::from(port.swap_bytes());
    assert!(dns_rows_owned_by(&[(addr, raw_port, 42)], port, 42));
    // A racer holding the freed port rejects, alone or alongside.
    assert!(!dns_rows_owned_by(&[(addr, raw_port, 7)], port, 42));
    assert!(!dns_rows_owned_by(
        &[(addr, raw_port, 42), (addr, raw_port, 7)],
        port,
        42
    ));
    // No listener yet, another port, or a wildcard bind do not count.
    assert!(!dns_rows_owned_by(&[], port, 42));
    assert!(!dns_rows_owned_by(
        &[(addr, u32::from(53u16.swap_bytes()), 42)],
        port,
        42
    ));
    assert!(!dns_rows_owned_by(&[(0, raw_port, 42)], port, 42));
}

#[test]
fn refuse_profile_created_during_version_probe() {
    use crate::clashrs_sidecar::{prepare_tun_session, sha256_file_hex};
    let dir = scratch();
    let workdir = dir.join("work");
    fs::create_dir(&workdir).unwrap();
    let binary = dir.join("fixture.exe");
    fs::write(&binary, b"fixture").unwrap();
    let path = workdir.join(CONFIG_FILE);
    let staged = prepare_tun_session(
        &binary,
        &workdir,
        true,
        b"new",
        &sha256_file_hex(&binary).unwrap(),
        |_| {
            fs::write(&path, b"existing").unwrap();
            Ok(())
        },
    );
    assert!(staged.is_err());
    assert_eq!(fs::read(path).unwrap(), b"existing");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "stages only a copy of this test executable, no sidecar or network"]
fn native_job_pinned_spawn() {
    use crate::clashrs_sidecar::{prepare_tun_session, sha256_file_hex};
    let dir = scratch();
    let binary = std::env::current_exe().unwrap();
    let (exe, profile, image) = prepare_tun_session(
        &binary,
        &dir,
        true,
        b"mock",
        &sha256_file_hex(&binary).unwrap(),
        |_| Ok(()),
    )
    .unwrap();
    let copy_pin = || image.as_ref().unwrap().try_clone().unwrap();
    assert!(TunJob::spawn(&binary, &dir, &profile, Some(copy_pin()), b"mock", None).is_err());
    assert!(TunJob::spawn(
        &exe,
        &dir,
        &profile,
        Some(File::open(&binary).unwrap()),
        b"mock",
        None
    )
    .is_err());
    assert!(TunJob::spawn(&exe, &dir, &profile, Some(copy_pin()), b"edit", None).is_err());
    assert!(TunJob::spawn(&exe, &dir, &profile, None, b"mock", None).is_err());
    // libtest rejects the sidecar's -d/-c arguments immediately. This covers
    // the actual create path and the production short-lived root case.
    let mut job = TunJob::spawn(&exe, &dir, &profile, image, b"mock", None).unwrap();
    assert_exit(&job.root_handle().unwrap(), 15000, WAIT_OBJECT_0);
    until(|| job.exited() == Ok(true));
    assert!(fs::write(&profile, b"edit").is_err());
    drop(job);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "explicit cancelled synthetic process on local disk, no network"]
fn native_job_rejects_expired_setup_before_creation() {
    use nextfo_core::operation::OperationContext;
    let dir = scratch();
    let expired = OperationContext::with_budget(Duration::ZERO, std::sync::Arc::new(|| false));
    let error = crate::windows_helper::with_context(expired, || {
        TunJob::launch(
            &std::env::current_exe().unwrap(),
            &["--exact", ROOT, "--ignored"],
            &dir,
            Vec::new(),
            None,
            None,
        )
        .err()
        .expect("expired launch")
    });
    assert_eq!(error.to_string(), "TUN launch cancelled or expired");
    assert!(!dir.join("root").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
#[ignore = "explicit local synthetic tree, no network"]
fn native_job_tree_stop_and_retry() {
    #[cfg(feature = "restricted-sidecar")]
    use crate::windows_helper::sidecar_launch::tests::{assert_restricted, parent_privileges};
    use nextfo_core::operation::OperationContext;
    #[cfg(feature = "restricted-sidecar")]
    let before = parent_privileges();
    for exit_root in [false, true] {
        let dir = scratch();
        let mut owner = ClashRsSidecar::new("unused");
        let sentinel = dir.join("not-inherited");
        let denied = OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&sentinel)
            .unwrap();
        // SAFETY: changes only this test file's handle. It is not whitelisted.
        use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
        assert_ne!(
            unsafe {
                SetHandleInformation(
                    denied.as_raw_handle(),
                    HANDLE_FLAG_INHERIT,
                    HANDLE_FLAG_INHERIT,
                )
            },
            0
        );
        owner.tun_job = Some(launch_tree(&dir));
        drop(denied);
        owner.workdir = Some(dir.clone());
        let root = owner.child_handle().unwrap();
        let leaf = open_fixture(&dir, "leaf");
        fs::remove_file(sentinel).unwrap();
        // Console hosts may also be present. Require both actual fixture
        // processes in this exact job, then verify zero through a second handle.
        let owned = owner.tun_job.as_ref().unwrap();
        let probe = TunJob {
            process: owned.root_handle().unwrap(),
            job: owned.job.try_clone().unwrap(),
            _pins: Vec::new(),
            pid: owned.pid,
            dns_port: None,
        };
        assert!(probe.active().unwrap() >= 2);
        // SAFETY: GetProcessId requires query rights not granted to the waiter.
        assert_eq!(unsafe { GetProcessId(root.as_raw_handle()) }, 0);
        for child in [&owned.process, &leaf] {
            #[cfg(feature = "restricted-sidecar")]
            assert_restricted(child.as_raw_handle());
            let mut member = 0;
            // SAFETY: both handles live through the query, member is writable.
            assert_ne!(
                unsafe {
                    IsProcessInJob(
                        child.as_raw_handle(),
                        probe.job.as_raw_handle(),
                        &mut member,
                    )
                },
                0
            );
            assert_ne!(member, 0);
        }
        assert_eq!(owner.passive_child(), ChildObservation::Running);
        owner.check_running().unwrap();
        if exit_root {
            fs::write(dir.join("exit-root"), []).unwrap();
            assert_exit(&root, 10000, WAIT_OBJECT_0);
            assert_exit(&leaf, 0, WAIT_TIMEOUT);
            assert_eq!(owner.passive_child(), ChildObservation::Exited);
            assert!(owner.check_running().is_err());
            assert_eq!(owner.tun_job.as_mut().unwrap().exited(), Ok(false));
        }
        let expired = OperationContext::cleanup().capped(Instant::now());
        crate::windows_helper::with_context(expired, || assert!(owner.stop().is_err()));
        assert!(owner.child_handle().is_some() && owner.has_cleanup_resources() && dir.is_dir());
        owner.stop().unwrap();
        assert_eq!(probe.active(), Ok(0));
        assert_exit(&root, 0, WAIT_OBJECT_0);
        assert_exit(&leaf, 0, WAIT_OBJECT_0);
        assert!(!owner.has_cleanup_resources() && !dir.exists());
        owner.stop().unwrap();
        #[cfg(feature = "restricted-sidecar")]
        assert!(before == parent_privileges());
    }
}

#[test]
#[ignore = "explicit abrupt loss of the synthetic host, no network"]
fn native_job_host_exit_reaps_descendants() {
    let dir = scratch();
    let mut host = spawn_fixture(&dir, HOST);
    let root = open_fixture(&dir, "root");
    let leaf = open_fixture(&dir, "leaf");
    assert_exit(&root, 0, WAIT_TIMEOUT);
    assert_exit(&leaf, 0, WAIT_TIMEOUT);
    host.kill().unwrap();
    host.wait().unwrap();
    assert_exit(&root, 10000, WAIT_OBJECT_0);
    assert_exit(&leaf, 10000, WAIT_OBJECT_0);
    fs::remove_dir_all(dir).unwrap();
}
