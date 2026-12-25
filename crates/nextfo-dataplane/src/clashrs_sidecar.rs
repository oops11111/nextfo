//! clash-rs sidecar dataplane: write a temporary profile and spawn the binary.
//!
//! The child process name is `clash-rs` / `clash-rs.exe` (not
//! [`nextfo_core::DATAPLANE_PROCESS_NAME`]). The binary must be supplied by
//! the caller and must never be committed to the repository. Temporary
//! profiles are written under the system temp directory (`nextfo-smoke/`) and
//! are deleted in [`ClashRsSidecar::stop`].

use nextfo_core::operation::{Clock, OperationContext, Stage, SystemClock, CLEANUP_BUDGET};
use nextfo_core::Secret;
use std::fs;
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(test)]
use crate::clashrs_config::render_with_tun_runtime;
use crate::clashrs_config::{render_clash_rs_config, CLASH_RS_TAG};
use crate::{ChainConfig, Dataplane, DataplaneError, DataplaneStatus, Inbound};

#[cfg(windows)]
mod tun_job;

/// Fixed launch error. Never expose token metadata or operating system text.
pub const RESTRICTED_SIDECAR_FAILURE: &str = "restricted sidecar token launch failed";

const READY_TIMEOUT: Duration = Duration::from_secs(15);
const TUN_READY_TIMEOUT: Duration = Duration::from_secs(45);
// Usable TUN readiness is distinct from SOCKS readiness and adapter LUID lookup.
// The parent setup deadline and cancellation still cap this Windows phase.
#[cfg(windows)]
pub(crate) const WINDOWS_USABLE_TUN_READY_TIMEOUT: Duration = Duration::from_secs(30);
const CONFIG_FILE: &str = "config.yaml";

// Bind all hosts at their common constructor. Invalid release material must
// fail compilation rather than silently falling back to the banner probe.
const BUILD_CLASH_RS_SHA256: Option<&str> = {
    let pin = option_env!("NEXTFO_BUILD_CLASH_RS_SHA256");
    if let Some(value) = pin {
        assert!(
            is_sha256_hex(value),
            "NEXTFO_BUILD_CLASH_RS_SHA256 must be exactly 64 hexadecimal characters"
        );
    }
    pin
};

/// A passive child observation; never terminates, restores or opens sockets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildObservation {
    NotStarted,
    Running,
    Exited,
    Unknown,
}

fn observe_child(
    result: Option<std::io::Result<Option<std::process::ExitStatus>>>,
) -> ChildObservation {
    match result {
        None => ChildObservation::NotStarted,
        Some(Ok(None)) => ChildObservation::Running,
        Some(Ok(Some(_))) => ChildObservation::Exited,
        Some(Err(_)) => ChildObservation::Unknown,
    }
}

/// A [`Dataplane`] that runs a caller-supplied clash-rs binary as a child process.
pub struct ClashRsSidecar {
    bin: PathBuf,
    expected_bin_sha256: Option<String>,
    child: Option<Child>,
    #[cfg(windows)]
    tun_job: Option<tun_job::TunJob>,
    workdir: Option<PathBuf>,
    status: DataplaneStatus,
    protected_base: Option<PathBuf>,
    outbound_interface: Option<String>,
    dns_policy: crate::TunnelDnsPolicy,
}

impl ClashRsSidecar {
    /// Duplicate this exact process handle, so a later PID reuse cannot
    /// validate a stale operation.
    #[cfg(windows)]
    pub fn child_handle(&self) -> Option<std::os::windows::io::OwnedHandle> {
        use std::os::windows::io::AsHandle;
        if let Some(job) = &self.tun_job {
            return job.root_handle().ok();
        }
        self.child.as_ref()?.as_handle().try_clone_to_owned().ok()
    }

    /// Reports the actual linked Windows TUN policy after feature unification.
    pub const fn restricted_tun_build() -> bool {
        cfg!(all(windows, feature = "restricted-sidecar"))
    }

    pub fn passive_child(&mut self) -> ChildObservation {
        #[cfg(windows)]
        if let Some(job) = &self.tun_job {
            return job.root();
        }
        observe_child(self.child.as_mut().map(Child::try_wait))
    }
    /// Creates a sidecar that will invoke `bin` on [`Dataplane::start`].
    ///
    /// `bin` is not opened until `start` needs to spawn it, so unit tests can
    /// exercise rejection paths with a dummy path.
    pub fn new(bin: impl Into<PathBuf>) -> Self {
        Self {
            bin: bin.into(),
            expected_bin_sha256: BUILD_CLASH_RS_SHA256.map(str::to_ascii_lowercase),
            child: None,
            #[cfg(windows)]
            tun_job: None,
            workdir: None,
            status: DataplaneStatus::Stopped,
            protected_base: None,
            outbound_interface: None,
            dns_policy: Default::default(),
        }
    }

    /// Pins outbound sockets and DNS clients to the preflight-selected physical NIC.
    pub fn set_outbound_interface(&mut self, interface: String) {
        self.outbound_interface = Some(interface);
    }
    pub fn set_dns_policy(&mut self, policy: crate::TunnelDnsPolicy) {
        self.dns_policy = policy;
    }

    /// Checks the actual child process, without logging its output or configuration.
    pub fn check_running(&mut self) -> Result<(), String> {
        match self.passive_child() {
            ChildObservation::Running => Ok(()),
            ChildObservation::Exited | ChildObservation::NotStarted => {
                self.status = DataplaneStatus::Stopped;
                Err("clash-rs dataplane exited; restoring routes and DNS".into())
            }
            ChildObservation::Unknown => {
                Err("cannot inspect clash-rs dataplane; restoring routes and DNS".into())
            }
        }
    }

    /// Directory holding the temporary profile for the current session, if any.
    pub fn workdir(&self) -> Option<&Path> {
        self.workdir.as_deref()
    }

    /// Ownership, not liveness: a stopped process may still own a profile
    /// whose deletion failed. Used when returning a failed-start owner.
    pub fn has_cleanup_resources(&self) -> bool {
        #[cfg(windows)]
        if self.tun_job.is_some() {
            return true;
        }
        self.child.is_some() || self.workdir.is_some()
    }

    fn rollback_start(&mut self, original: DataplaneError) -> DataplaneError {
        #[cfg(windows)]
        crate::windows_helper::begin_scoped_cleanup();
        match self.stop() {
            Ok(()) => original,
            Err(_) => {
                DataplaneError::StartFailed(format!("{original}; startup cleanup remains pending"))
            }
        }
    }

    fn initialize_workdir<T>(
        &mut self,
        create: impl FnOnce() -> Result<PathBuf, DataplaneError>,
        initialize: impl FnOnce(&Path) -> Result<T, DataplaneError>,
    ) -> Result<T, DataplaneError> {
        let directory = create()?;
        self.workdir = Some(directory.clone());
        initialize(&directory).map_err(|error| self.rollback_start(error))
    }

    fn initialize_child(
        &mut self,
        spawn: impl FnOnce() -> Result<Child, DataplaneError>,
        ready: impl FnOnce(&mut Child) -> Result<(), DataplaneError>,
    ) -> Result<(), DataplaneError> {
        self.child = Some(spawn().map_err(|error| self.rollback_start(error))?);
        ready(self.child.as_mut().expect("owned child")).map_err(|error| self.rollback_start(error))
    }

    /// TUN requires a final embedded-Wintun sidecar digest at build time.
    /// This preflight reports its presence only. The copy is checked at start.
    pub const fn tun_build_pinned() -> bool {
        BUILD_CLASH_RS_SHA256.is_some()
    }

    /// Creates session directories under `base` instead of
    /// `%TEMP%\nextfo-smoke`. `base` must already exist with a protected,
    /// inheritable DACL (the service uses `%ProgramData%\Nextfo\run`,
    /// SYSTEM / Administrators only), so the per-user `icacls` tightening is
    /// skipped and everything below inherits the base DACL. Used by the
    /// service, whose `%TEMP%` may be user-writable and whose `USERNAME`
    /// is not a usable trustee (M5 PR-d2).
    pub fn set_protected_base(&mut self, base: impl Into<PathBuf>) {
        self.protected_base = Some(base.into());
    }

    /// Injects the expected SHA-256 (hex) of the clash-rs binary
    /// (P1-23). When set, `start` hashes the exact file it will spawn
    /// (the session copy for TUN, the source path otherwise) and
    /// refuses to start on mismatch, before any secret-bearing profile
    /// is written.
    ///
    /// Set NEXTFO_BUILD_CLASH_RS_SHA256 when compiling Nextfo to bind
    /// CLI and service starts to the trusted digest of the final sidecar
    /// payload (exactly 64 ASCII hex digits). A runtime environment change
    /// cannot alter this pin. The setter can confirm it but cannot replace it.
    /// This setter cannot enable TUN without a build pin. SOCKS development
    /// builds can still check only the version banner when unpinned.
    pub fn set_expected_clash_rs_sha256(&mut self, digest: &str) -> Result<(), DataplaneError> {
        let digest = normalize_sha256_hex(digest).ok_or_else(|| {
            DataplaneError::StartFailed(
                "expected clash-rs SHA-256 must be 64 hexadecimal characters".into(),
            )
        })?;
        if BUILD_CLASH_RS_SHA256.is_some_and(|pin| !pin.eq_ignore_ascii_case(&digest)) {
            return Err(DataplaneError::StartFailed(
                "expected clash-rs SHA-256 conflicts with the build pin".into(),
            ));
        }
        self.expected_bin_sha256 = Some(digest);
        Ok(())
    }
}

impl Dataplane for ClashRsSidecar {
    fn start(&mut self, chain: &ChainConfig) -> Result<(), DataplaneError> {
        if self.has_cleanup_resources() {
            self.stop()?;
        }

        let tun_mode = matches!(chain.inbound, Inbound::Tun { .. });
        if tun_mode && !cfg!(windows) {
            return Err(DataplaneError::StartFailed(
                "TUN inbound is only supported on Windows".into(),
            ));
        }
        let tun_pin = if tun_mode {
            Some(BUILD_CLASH_RS_SHA256.ok_or_else(|| {
                DataplaneError::StartFailed("TUN requires the embedded Wintun build pin".into())
            })?)
        } else {
            None
        };
        if !chain.landing.enabled_for_connect() {
            return Err(DataplaneError::StartFailed(
                "landing is parsed only and not enabled for connect".into(),
            ));
        }

        let listen = control_socks_addr(&chain.inbound)?;
        let interface = self.outbound_interface.as_deref().filter(|s| !s.is_empty());
        if tun_mode && interface.is_none() {
            return Err(DataplaneError::StartFailed(
                "physical outbound interface is required for TUN".into(),
            ));
        }
        // The scalar dns.listen config enables UDP only in pinned clash-rs.
        // Reserve that protocol while preparing, then release before spawn.
        // G-29: the freed port could be grabbed by a local racer, so
        // after readiness the UDP table must show the child as the
        // listener's sole owner (see TunJob::wait_dns_listener_owned).
        let dns_reservation = if tun_mode {
            Some(reserve_dns_listener()?)
        } else {
            None
        };
        let yaml = if let Some(udp) = &dns_reservation {
            let interface = interface.expect("TUN interface checked before reservation");
            let port = udp
                .local_addr()
                .map_err(|_| DataplaneError::StartFailed("cannot read DNS listener port".into()))?
                .port();
            crate::clashrs_config::render_with_plan_runtime(
                chain,
                Some((interface, port)),
                self.dns_policy,
            )
        } else {
            render_clash_rs_config(chain)
        }
        .map_err(|e| DataplaneError::StartFailed(e.to_string()))?;
        // The profile carries every credential. `Secret` zeroes the text on
        // all exits, including the early returns below.
        let yaml = Secret::new(yaml);

        // TUN launches a session copy, not the source of the copy.
        let pinned = self.expected_bin_sha256.is_some();
        let binary = launch_image_path(self.bin.clone(), pinned && !tun_mode)?;
        if !binary.is_file() {
            return Err(DataplaneError::StartFailed(format!(
                "clash-rs binary not found: {}",
                self.bin.display()
            )));
        }
        // TUN probes its final session copy below, before writing secrets.
        // Other inbounds retain their existing source-path probe. Either
        // way an injected digest is checked on the file that will spawn.
        let source_pin = if tun_mode {
            None
        } else {
            verify_clash_rs_binary(&binary, self.expected_bin_sha256.as_deref())?
        };

        let protected = self.protected_base.is_some();
        let base = self.protected_base.clone();
        let (exe, config_path, image_pin) = self.initialize_workdir(
            || create_session_directory(base.as_deref()),
            |workdir| {
                if !protected {
                    tighten_acl(workdir)?;
                }
                if let Some(pin) = tun_pin {
                    prepare_tun_session(
                        &binary,
                        workdir,
                        protected,
                        yaml.expose().as_bytes(),
                        pin,
                        verify_clash_rs_version,
                    )
                } else {
                    let config_path = workdir.join(CONFIG_FILE);
                    write_secret_file(&config_path, yaml.expose().as_bytes(), protected)?;
                    Ok((binary, config_path, source_pin))
                }
            },
        )?;
        let workdir = self.workdir.as_ref().expect("owned workdir");

        #[cfg(windows)]
        if tun_mode {
            let launched = tun_job::TunJob::spawn(
                &exe,
                workdir,
                &config_path,
                image_pin,
                yaml.expose().as_bytes(),
                dns_reservation,
            );
            let job = launched.map_err(|error| {
                let message = if crate::windows_helper::sidecar_launch::refused(&error) {
                    RESTRICTED_SIDECAR_FAILURE
                } else {
                    "isolated TUN process creation failed"
                };
                self.rollback_start(DataplaneError::StartFailed(message.into()))
            })?;
            self.tun_job = Some(job);
            let job = self.tun_job.as_ref().expect("owned TUN job");
            let ready = wait_socks_with(
                &setup_context(),
                &SystemClock,
                TUN_READY_TIMEOUT,
                &mut || job.root() == ChildObservation::Running,
                &mut |budget| TcpStream::connect_timeout(&listen, budget).is_ok(),
            )
            .and_then(|()| {
                crate::tun_windows::wait_tun_ready(WINDOWS_USABLE_TUN_READY_TIMEOUT, &mut || {
                    match job.root() {
                        ChildObservation::Running => Ok(()),
                        _ => Err("child unavailable".into()),
                    }
                })
                .map_err(|error| DataplaneError::StartFailed(error.to_string()))
            });
            // G-29: readiness does not prove the child owns the DNS
            // listener — the reservation was dropped at spawn and a
            // local racer could hold the port instead. Fail closed.
            let dns_owned = ready.is_ok() && job.wait_dns_listener_owned();
            ready.map_err(|error| self.rollback_start(error))?;
            if !dns_owned {
                return Err(self.rollback_start(DataplaneError::StartFailed(
                    "loopback DNS listener is not owned by the TUN sidecar".into(),
                )));
            }
            self.status = DataplaneStatus::Running;
            return Ok(());
        }

        // On Windows, only non-TUN inbounds use an ordinary Child.
        // No raw sidecar log file: upstream logs can contain node addresses.
        // Console output is discarded.
        let mut cmd = Command::new(&exe);
        cmd.arg("-d")
            .arg(workdir)
            .arg("-c")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // Keep Ctrl+C on the parent console from killing the child first, so
        // we can stop it and delete the secret-bearing profile ourselves.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP);
        }

        drop(dns_reservation);
        let ready = if tun_mode {
            TUN_READY_TIMEOUT
        } else {
            READY_TIMEOUT
        };
        self.initialize_child(
            || {
                spawn_with_pin(image_pin, || cmd.spawn()).map_err(|e| {
                    DataplaneError::StartFailed(format!("failed to spawn clash-rs: {e}"))
                })
            },
            |child| wait_until_ready(listen, child, ready),
        )?;

        self.status = DataplaneStatus::Running;
        Ok(())
    }

    fn stop(&mut self) -> Result<(), DataplaneError> {
        #[cfg(windows)]
        let _cleanup = crate::windows_helper::enter_cleanup();
        let context = cleanup_context();
        #[cfg(windows)]
        if let Some(job) = self.tun_job.as_mut() {
            terminate_with(job, &context, &SystemClock)?;
            self.tun_job.take();
        }
        if let Some(child) = self.child.as_mut() {
            terminate_with(child, &context, &SystemClock)?;
        }
        self.child.take();

        if let Some(dir) = self.workdir.as_ref() {
            context.remaining().map_err(|_| cleanup_pending())?;
            match fs::remove_dir_all(dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => {
                    return Err(DataplaneError::StopFailed(
                        "failed to delete temporary clash-rs profile; cleanup remains pending"
                            .into(),
                    ))
                }
            }
            self.workdir.take();
        }
        // P1-24: Stopped is reported only once the owned profile is
        // actually deleted; a failed deletion above leaves the status
        // non-Stopped so it cannot be read as "cleanup done".
        self.status = DataplaneStatus::Stopped;
        Ok(())
    }

    fn status(&self) -> DataplaneStatus {
        // P1-24: while this owner still holds a session directory, the
        // secret-bearing profile has not been deleted, so the dataplane
        // is not Stopped even if the child already exited or was never
        // spawned (failed start / failed cleanup). DataplaneStatus has
        // no cleanup-pending variant, so Running is the only honest
        // non-Stopped value; has_cleanup_resources() distinguishes
        // ownership from liveness.
        if self.workdir.is_some() {
            DataplaneStatus::Running
        } else {
            self.status
        }
    }
}

impl Drop for ClashRsSidecar {
    fn drop(&mut self) {
        self.final_cleanup(&mut |category| {
            use std::io::Write;
            // Best effort fixed-category reporting; never panic in Drop or
            // claim stderr is a persistent/durable service log.
            let _ = writeln!(std::io::stderr().lock(), "nextfo: {category}");
        });
    }
}

impl ClashRsSidecar {
    fn final_cleanup(&mut self, report: &mut dyn FnMut(&'static str)) {
        #[cfg(windows)]
        if let Some(job) = self.tun_job.as_mut() {
            while job.exited() != Ok(true) {
                let _ = job.kill();
                std::thread::sleep(Duration::from_millis(10));
            }
            self.tun_job.take();
        }
        if let Some(child) = self.child.as_mut() {
            // Last owner cannot abandon a live child. Exceptional OS failure
            // can keep this stack waiting; ordinary stop remains bounded.
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    _ => {
                        let _ = child.kill();
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.child.take();
        match self.workdir.take() {
            Some(dir) => match fs::remove_dir_all(dir) {
                Ok(()) => self.status = DataplaneStatus::Stopped,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    self.status = DataplaneStatus::Stopped
                }
                Err(_) => report("cleanup_profile_pending"),
            },
            None => self.status = DataplaneStatus::Stopped,
        }
    }
}

fn setup_context() -> OperationContext {
    #[cfg(windows)]
    {
        crate::windows_helper::current_context()
    }
    #[cfg(not(windows))]
    {
        OperationContext::setup(std::sync::Arc::new(|| false))
    }
}
fn cleanup_context() -> OperationContext {
    #[cfg(windows)]
    {
        crate::windows_helper::current_context()
    }
    #[cfg(not(windows))]
    {
        OperationContext::cleanup()
    }
}
fn cleanup_pending() -> DataplaneError {
    DataplaneError::StopFailed("cannot confirm clash-rs cleanup; cleanup remains pending".into())
}

/// Writes a rendered clash-rs profile into `dir/config.yaml`.
///
/// The directory must already exist. Callers must delete the file when the
/// session ends. The YAML contains secrets and must not be logged.
///
/// Only the offline SOCKS profile is written here: a TUN chain is
/// refused, because its profile is only valid with the preflight-selected
/// outbound interface and DNS listener port, which this entry point does
/// not have. TUN callers must use
/// [`render_with_tun_runtime`](crate::clashrs_config::render_with_tun_runtime)
/// with the runtime values instead.
pub fn write_clash_rs_profile(chain: &ChainConfig, dir: &Path) -> Result<PathBuf, DataplaneError> {
    if !chain.landing.enabled_for_connect() {
        return Err(DataplaneError::StartFailed(
            "landing is parsed only and not enabled for connect".into(),
        ));
    }
    if matches!(chain.inbound, Inbound::Tun { .. }) {
        return Err(DataplaneError::StartFailed(
            "TUN profiles need render_with_tun_runtime with the preflight-selected interface and DNS port; write_clash_rs_profile only writes the offline SOCKS profile".into(),
        ));
    }
    let yaml = Secret::new(
        render_clash_rs_config(chain).map_err(|e| DataplaneError::StartFailed(e.to_string()))?,
    );
    let path = dir.join(CONFIG_FILE);
    write_secret_file(&path, yaml.expose().as_bytes(), false)?;
    Ok(path)
}

fn reserve_dns_listener() -> Result<UdpSocket, DataplaneError> {
    for _ in 0..32 {
        let udp = UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).map_err(|_| {
            DataplaneError::StartFailed("cannot reserve loopback DNS listener".into())
        })?;
        let addr = udp
            .local_addr()
            .map_err(|_| DataplaneError::StartFailed("cannot read DNS listener port".into()))?;
        if addr.port() < 1024 {
            continue;
        }
        return Ok(udp);
    }
    Err(DataplaneError::StartFailed(
        "no available loopback DNS listener port".into(),
    ))
}

fn control_socks_addr(inbound: &Inbound) -> Result<SocketAddr, DataplaneError> {
    let listen = match inbound {
        Inbound::Tun { control_socks } => control_socks,
        Inbound::Socks { listen } => listen,
    };
    listen
        .parse::<SocketAddr>()
        .map_err(|_| DataplaneError::StartFailed("invalid socks listen address".into()))
}

/// How long the version probe may run in total (both flag spellings).
const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

enum VersionProbe {
    /// The binary printed the pinned release banner.
    Verified,
    /// The binary answered the flag but named another release.
    WrongBanner,
    /// The flag spelling was rejected (nonzero exit); try the other.
    FlagRejected,
    /// The probe could not run or timed out.
    Failed(String),
}

const fn is_sha256_hex(digest: &str) -> bool {
    if digest.len() != 64 {
        return false;
    }
    let mut i = 0;
    while i < digest.len() {
        if !digest.as_bytes()[i].is_ascii_hexdigit() {
            return false;
        }
        i += 1;
    }
    true
}

/// Normalizes a trimmed host digest to lowercase, or returns `None` on malformed input.
fn normalize_sha256_hex(digest: &str) -> Option<String> {
    let digest = digest.trim();
    if is_sha256_hex(digest) {
        Some(digest.to_ascii_lowercase())
    } else {
        None
    }
}

/// Streams `path` through SHA-256 and returns the lowercase hex digest.
/// Streaming keeps memory flat for a multi-megabyte binary; there is
/// no size cap because the path is host-supplied and hashing is the
/// gate itself.
fn sha256_file_hex(path: &Path) -> Result<String, DataplaneError> {
    let file = fs::File::open(path).map_err(hash_open_error)?;
    sha256_open_file(&file)
}

fn hash_open_error(error: std::io::Error) -> DataplaneError {
    DataplaneError::StartFailed(format!(
        "failed to open clash-rs binary for hashing: {error}"
    ))
}

fn sha256_open_file(mut file: &fs::File) -> Result<String, DataplaneError> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| {
            DataplaneError::StartFailed(format!("failed to read clash-rs binary for hashing: {e}"))
        })?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Prevent Windows process creation from searching PATH for a bare name
/// or adding an implicit extension after we hashed a different file.
fn launch_image_path(path: PathBuf, pinned: bool) -> Result<PathBuf, DataplaneError> {
    if !cfg!(windows) || !pinned {
        return Ok(path);
    }
    let bytes = path.as_os_str().as_encoded_bytes();
    if !bytes[bytes.len().saturating_sub(4)..].eq_ignore_ascii_case(b".exe") {
        return Err(DataplaneError::StartFailed(
            "pinned clash-rs requires an explicit .exe file name".into(),
        ));
    }
    std::path::absolute(path).map_err(|_| {
        DataplaneError::StartFailed("could not resolve the pinned clash-rs path".into())
    })
}

/// With an expected digest the returned handle owns the exact file read
/// for hashing. On Windows only read sharing is permitted until spawn
/// returns. Probing and spawning still use a path, so the executable name
/// and its parent directories must be trusted and stable. This does not
/// secure path redirection or any DLLs. Other platforms keep their native
/// sharing semantics. The unpinned development path only checks the banner.
fn verify_clash_rs_binary(
    bin: &Path,
    expected_sha256: Option<&str>,
) -> Result<Option<fs::File>, DataplaneError> {
    verify_clash_rs_binary_with(bin, expected_sha256, verify_clash_rs_version)
}

fn verify_clash_rs_binary_with(
    bin: &Path,
    expected_sha256: Option<&str>,
    probe: impl FnOnce(&Path) -> Result<(), DataplaneError>,
) -> Result<Option<fs::File>, DataplaneError> {
    let pin = if let Some(expected) = expected_sha256 {
        let expected = normalize_sha256_hex(expected).ok_or_else(|| {
            DataplaneError::StartFailed(
                "expected clash-rs SHA-256 must be 64 hexadecimal characters".into(),
            )
        })?;
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
        }
        let file = options.open(bin).map_err(hash_open_error)?;
        if sha256_open_file(&file)? != expected {
            return Err(DataplaneError::StartFailed(
                "clash-rs binary digest does not match the pinned SHA-256; refusing to start"
                    .into(),
            ));
        }
        Some(file)
    } else {
        None
    };
    probe(bin)?;
    Ok(pin)
}

fn spawn_with_pin<T>(pin: Option<fs::File>, spawn: impl FnOnce() -> T) -> T {
    let result = spawn();
    // A failed spawn rolls back the session directory immediately.
    drop(pin);
    result
}

/// Runs `<bin> -v` (falling back to `--version`) and requires the output
/// to name the pinned clash-rs release ([`CLASH_RS_TAG`]).
///
/// On its own this is partial verification only (P1-23): with no
/// expected digest a same-version foreign binary would pass; see
/// [`ClashRsSidecar::set_expected_clash_rs_sha256`]. The probe output
/// is never logged: a foreign binary could print anything.
fn verify_clash_rs_version(bin: &Path) -> Result<(), DataplaneError> {
    verify_clash_rs_version_with_timeout(bin, VERSION_PROBE_TIMEOUT)
}

fn verify_clash_rs_version_with_timeout(
    bin: &Path,
    timeout: Duration,
) -> Result<(), DataplaneError> {
    let deadline = Instant::now() + timeout;
    for args in [&["-v"][..], &["--version"][..]] {
        match run_version_probe(bin, args, deadline) {
            VersionProbe::Verified => return Ok(()),
            VersionProbe::WrongBanner => {
                return Err(DataplaneError::StartFailed(format!(
                    "clash-rs binary is not the pinned release {CLASH_RS_TAG}"
                )));
            }
            VersionProbe::FlagRejected => continue,
            VersionProbe::Failed(message) => {
                return Err(DataplaneError::StartFailed(message));
            }
        }
    }
    Err(DataplaneError::StartFailed(format!(
        "could not verify the clash-rs version banner (expected {CLASH_RS_TAG})"
    )))
}

/// Whether probe output names the pinned release as whole tokens
/// (C-17): substring matching accepted adjacent versions such as
/// `0.11.00` or `10.11.0`. Tokens are split on characters other
/// than alphanumerics, `-` and `.`; the banner must contain the
/// `clash-rs` token and the exact version token (`0.11.0` or
/// `v0.11.0`).
fn banner_matches_pinned_release(text: &str) -> bool {
    let version = CLASH_RS_TAG.strip_prefix('v').unwrap_or(CLASH_RS_TAG);
    let mut name = false;
    let mut exact = false;
    for token in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '.')) {
        let token = token.trim_matches('.');
        if token == "clash-rs" {
            name = true;
        }
        if token == version || token.strip_prefix('v') == Some(version) {
            exact = true;
        }
    }
    name && exact
}

#[cfg(windows)]
fn run_version_probe(bin: &Path, args: &[&str], deadline: Instant) -> VersionProbe {
    match crate::windows_helper::run_version_probe(bin, args, deadline) {
        Ok(output) => classify_windows_version_output(output),
        Err(error) if crate::windows_helper::sidecar_launch::refused(&error) => {
            VersionProbe::Failed(RESTRICTED_SIDECAR_FAILURE.into())
        }
        Err(error) => {
            VersionProbe::Failed(format!("failed to run the clash-rs version probe: {error}"))
        }
    }
}

#[cfg(windows)]
fn classify_windows_version_output(output: std::process::Output) -> VersionProbe {
    if !output.status.success() {
        return VersionProbe::FlagRejected;
    }
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    if banner_matches_pinned_release(&text) {
        VersionProbe::Verified
    } else {
        VersionProbe::WrongBanner
    }
}

#[cfg(not(windows))]
fn run_version_probe(bin: &Path, args: &[&str], deadline: Instant) -> VersionProbe {
    let mut child = match Command::new(bin)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            return VersionProbe::Failed(format!(
                "failed to run the clash-rs version probe: {error}"
            ));
        }
    };
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = match child.wait_with_output() {
                    Ok(output) => output,
                    Err(error) => {
                        return VersionProbe::Failed(format!(
                            "failed to read the clash-rs version probe output: {error}"
                        ));
                    }
                };
                if !status.success() {
                    return VersionProbe::FlagRejected;
                }
                let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
                text.push_str(&String::from_utf8_lossy(&output.stderr));
                if banner_matches_pinned_release(&text) {
                    return VersionProbe::Verified;
                }
                return VersionProbe::WrongBanner;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return VersionProbe::Failed("clash-rs version probe timed out".to_string());
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                return VersionProbe::Failed(format!(
                    "failed to wait for the clash-rs version probe: {error}"
                ));
            }
        }
    }
}

/// Copies the clash-rs binary into the session directory (C-5).
///
/// The destination is created with `create_new`: a pre-existing entry
/// (planted file, symlink, or leftover) is refused, never overwritten
/// or followed. After writing, the copy is hashed and compared with
/// the source; any mismatch (torn write, source swapped mid-copy,
/// storage corruption) refuses the start before the copy is probed or
/// any secret is staged. Source permissions are carried over, as
/// `fs::copy` did, so the copy stays executable on Unix.
fn copy_tun_sidecar_exe(source: &Path, dest: &Path) -> Result<(), DataplaneError> {
    use std::io::{Read, Write};
    let fail = |e: std::io::Error| {
        DataplaneError::StartFailed(format!(
            "failed to copy clash-rs into the session directory: {e}"
        ))
    };
    let mut input = fs::File::open(source).map_err(fail)?;
    let permissions = input.metadata().map_err(fail)?.permissions();
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)
        .map_err(fail)?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = input.read(&mut buf).map_err(fail)?;
        if n == 0 {
            break;
        }
        output.write_all(&buf[..n]).map_err(fail)?;
    }
    output.sync_all().map_err(fail)?;
    drop(output);
    fs::set_permissions(dest, permissions).map_err(fail)?;
    if sha256_file_hex(dest)? != sha256_file_hex(source)? {
        return Err(DataplaneError::StartFailed(
            "clash-rs session copy digest does not match the source; refusing to start".into(),
        ));
    }
    Ok(())
}

fn prepare_tun_session(
    clash_bin: &Path,
    workdir: &Path,
    protected: bool,
    yaml: &[u8],
    build_pin: &str,
    probe: impl FnOnce(&Path) -> Result<(), DataplaneError>,
) -> Result<(PathBuf, PathBuf, Option<fs::File>), DataplaneError> {
    let exe_name = if cfg!(windows) {
        "clash-rs.exe"
    } else {
        "clash-rs"
    };
    let dest_exe = launch_image_path(workdir.join(exe_name), true)?;
    copy_tun_sidecar_exe(clash_bin, &dest_exe)?;
    // A fresh TUN session contains exactly one executable before the probe.
    // Refuse unexpected neighbors, including a planted external DLL.
    let unexpected = || DataplaneError::StartFailed("unexpected TUN session contents".into());
    for entry in fs::read_dir(workdir).map_err(|_| unexpected())? {
        if entry.map_err(|_| unexpected())?.file_name() != exe_name {
            return Err(unexpected());
        }
    }
    // Keep the exact hashed image read-locked through the probe and spawn.
    let pin = verify_clash_rs_binary_with(&dest_exe, Some(build_pin), probe)?;
    let config_path = workdir.join(CONFIG_FILE);
    // G-30: same exclusive-create path as the offline profile.
    write_secret_file(&config_path, yaml, protected).map_err(|_| {
        DataplaneError::StartFailed("failed to create temporary TUN profile".into())
    })?;
    Ok((dest_exe, config_path, pin))
}

/// Only creates a genuinely new directory. The sidecar records the path
/// immediately after success, before securing/initializing its contents.
fn create_session_directory(protected_base: Option<&Path>) -> Result<PathBuf, DataplaneError> {
    if let Some(base) = protected_base {
        // The base exists with a protected inheritable DACL; never create
        // or re-ACL it here.
        let dir = base.join(session_dir_name());
        fs::create_dir(&dir).map_err(|e| {
            DataplaneError::StartFailed(format!("failed to create session directory: {e}"))
        })?;
        return Ok(dir);
    }
    let base = std::env::temp_dir().join("nextfo-smoke");
    fs::create_dir_all(&base).map_err(|e| {
        DataplaneError::StartFailed(format!("failed to create temp directory: {e}"))
    })?;
    tighten_acl(&base)?;
    let dir = base.join(session_dir_name());
    fs::create_dir(&dir).map_err(|e| {
        DataplaneError::StartFailed(format!("failed to create temp directory: {e}"))
    })?;
    Ok(dir)
}

fn session_dir_name() -> String {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nonce}", std::process::id())
}

/// G-30: create the secret-bearing profile exclusively. `fs::write`
/// followed a pre-planted symlink at `path` and truncated whatever it
/// pointed at, then tightened the ACL only after the secrets were
/// already on disk under inherited permissions. `create_new` refuses
/// any existing entry (link included); on Unix the file is 0600 from
/// creation, on Windows it is share-read while written. A failed
/// write/tighten removes the partial file rather than leaving secrets
/// behind under an unconfirmed ACL.
fn write_secret_file(path: &Path, bytes: &[u8], protected: bool) -> Result<(), DataplaneError> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ);
    }
    let fail = |e: std::io::Error| {
        DataplaneError::StartFailed(format!("failed to write temporary profile: {e}"))
    };
    let mut file = options.open(path).map_err(fail)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = written {
        let _ = fs::remove_file(path);
        return Err(fail(e));
    }
    if !protected {
        if let Err(e) = tighten_acl(path) {
            let _ = fs::remove_file(path);
            return Err(e);
        }
    }
    Ok(())
}

fn tighten_acl(path: &Path) -> Result<(), DataplaneError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|e| {
            DataplaneError::StartFailed(format!("failed to restrict temp path permissions: {e}"))
        })?;
    }
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").map_err(|_| {
            DataplaneError::StartFailed("USERNAME is not set; cannot tighten ACL".into())
        })?;
        let grant = if path.is_dir() {
            format!("{user}:(OI)(CI)F")
        } else {
            format!("{user}:F")
        };
        let path = path
            .to_str()
            .ok_or_else(|| DataplaneError::StartFailed("invalid profile path".into()))?;
        let status =
            crate::windows_helper::run("icacls", &[path, "/inheritance:r", "/grant:r", &grant])
                .map(|output| output.status)
                .map_err(|e| DataplaneError::StartFailed(format!("failed to run icacls: {e}")))?;
        if !status.success() {
            return Err(DataplaneError::StartFailed(format!(
                "icacls failed with status {status}"
            )));
        }
    }
    Ok(())
}

fn wait_until_ready(
    addr: SocketAddr,
    child: &mut Child,
    timeout: Duration,
) -> Result<(), DataplaneError> {
    wait_socks_with(
        &setup_context(),
        &SystemClock,
        timeout,
        &mut || matches!(child.try_wait(), Ok(None)),
        &mut |budget| TcpStream::connect_timeout(&addr, budget).is_ok(),
    )
}

fn wait_socks_with(
    context: &OperationContext,
    clock: &dyn Clock,
    timeout: Duration,
    alive: &mut dyn FnMut() -> bool,
    connect: &mut dyn FnMut(Duration) -> bool,
) -> Result<(), DataplaneError> {
    let stage = Stage::new(context.clone(), timeout, clock);
    let budget_error =
        || DataplaneError::StartFailed("clash-rs readiness cancelled or deadline exceeded".into());
    loop {
        stage.remaining().map_err(|_| budget_error())?;
        if !alive() {
            return Err(DataplaneError::StartFailed(
                "clash-rs unavailable before readiness".into(),
            ));
        }
        let remaining = stage.remaining().map_err(|_| budget_error())?;
        let ready = connect(remaining.min(Duration::from_millis(100)));
        stage.remaining().map_err(|_| budget_error())?;
        if !alive() {
            return Err(DataplaneError::StartFailed(
                "clash-rs unavailable during readiness".into(),
            ));
        }
        stage.remaining().map_err(|_| budget_error())?;
        if ready {
            return Ok(());
        }
        stage
            .pause(Duration::from_millis(50))
            .map_err(|_| budget_error())?;
    }
}

trait ChildControl {
    fn exited(&mut self) -> Result<bool, ()>;
    fn kill(&mut self) -> Result<(), ()>;
}
impl ChildControl for Child {
    fn exited(&mut self) -> Result<bool, ()> {
        self.try_wait().map(|s| s.is_some()).map_err(|_| ())
    }
    fn kill(&mut self) -> Result<(), ()> {
        Child::kill(self).map_err(|_| ())
    }
}
fn terminate_with(
    child: &mut dyn ChildControl,
    context: &OperationContext,
    clock: &dyn Clock,
) -> Result<(), DataplaneError> {
    let stage = Stage::new(context.clone(), CLEANUP_BUDGET, clock);
    stage.remaining().map_err(|_| cleanup_pending())?;
    if child.exited().map_err(|_| cleanup_pending())? {
        return Ok(());
    }
    if child.kill().is_err() {
        return if child.exited() == Ok(true) {
            Ok(())
        } else {
            Err(cleanup_pending())
        };
    }
    loop {
        stage.remaining().map_err(|_| cleanup_pending())?;
        if child.exited().map_err(|_| cleanup_pending())? {
            return Ok(());
        }
        stage
            .pause(Duration::from_millis(10))
            .map_err(|_| cleanup_pending())?;
    }
}
#[cfg(test)]
mod tests {
    use crate::test_clock::TestClock;
    use nextfo_core::operation::{Clock, OperationContext};
    use std::sync::Arc;

    #[test]
    #[ignore = "synthetic sleep-only test child; parent supplies local fixture flag"]
    fn synthetic_wait_child() {
        if std::env::var_os("NEXTFO_SIDECAR_WAIT_FIXTURE").is_some() {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    }

    #[test]
    fn passive_inspection_error_is_unknown_without_raw_error_or_health_claim() {
        let observed = observe_child(Some(Err(std::io::Error::other("SENSITIVE_PROCESS_DETAIL"))));
        assert_eq!(observed, ChildObservation::Unknown);
        assert!(!format!("{observed:?}").contains("SENSITIVE"));
        assert_eq!(observe_child(None), ChildObservation::NotStarted);
        assert_eq!(observe_child(Some(Ok(None))), ChildObservation::Running);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "explicit synthetic child only; no sidecar or network"]
    fn native_passive_child_observes_exit_without_dropping_owner() {
        use std::os::windows::process::CommandExt;
        let mut sidecar = ClashRsSidecar::new("unused");
        assert_eq!(sidecar.passive_child(), ChildObservation::NotStarted);
        sidecar.child = Some(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "clashrs_sidecar::tests::synthetic_wait_child",
                    "--ignored",
                ])
                .env("NEXTFO_SIDECAR_WAIT_FIXTURE", "1")
                .creation_flags(0x08000000)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        assert_eq!(sidecar.passive_child(), ChildObservation::Running);
        sidecar.child.as_mut().unwrap().kill().unwrap();
        sidecar.child.as_mut().unwrap().wait().unwrap();
        for _ in 0..2 {
            assert_eq!(sidecar.passive_child(), ChildObservation::Exited);
        }
        assert!(sidecar.child.is_some() && sidecar.has_cleanup_resources());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "explicit synthetic local child, no sidecar/network/system changes"]
    fn native_child_budget_retains_owner_and_final_drop_confirms_exit() {
        use super::*;
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows_sys::Win32::Foundation::{
            DuplicateHandle, DUPLICATE_SAME_ACCESS, WAIT_OBJECT_0,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, WaitForSingleObject};
        let spawn = || {
            use std::os::windows::process::CommandExt;
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "clashrs_sidecar::tests::synthetic_wait_child",
                    "--ignored",
                ])
                .env("NEXTFO_SIDECAR_WAIT_FIXTURE", "1")
                .creation_flags(0x08000000)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        };
        for final_drop in [false, true] {
            let mut sidecar = ClashRsSidecar::new("unused");
            sidecar.child = Some(spawn());
            assert!(sidecar
                .child
                .as_mut()
                .unwrap()
                .try_wait()
                .unwrap()
                .is_none());
            let path = startup_fixture_path("native-stop-budget");
            fs::create_dir(&path).unwrap();
            sidecar.workdir = Some(path.clone());
            let raw = sidecar.child.as_ref().unwrap().as_raw_handle();
            let duplicate = unsafe {
                let mut copy = std::ptr::null_mut();
                assert_ne!(
                    DuplicateHandle(
                        GetCurrentProcess(),
                        raw,
                        GetCurrentProcess(),
                        &mut copy,
                        0,
                        0,
                        DUPLICATE_SAME_ACCESS
                    ),
                    0
                );
                std::fs::File::from_raw_handle(copy)
            };
            {
                let context = OperationContext::cleanup().capped(std::time::Instant::now());
                let _scope = crate::windows_helper::enter_context(context);
                assert!(sidecar.stop().is_err());
                assert!(sidecar.child.is_some() && sidecar.workdir.is_some());
                assert!(sidecar
                    .child
                    .as_mut()
                    .unwrap()
                    .try_wait()
                    .unwrap()
                    .is_none());
            }
            if final_drop {
                drop(sidecar);
            } else {
                sidecar.stop().unwrap();
                assert!(!sidecar.has_cleanup_resources());
            }
            assert_eq!(
                unsafe { WaitForSingleObject(duplicate.as_raw_handle(), 0) },
                WAIT_OBJECT_0
            );
            assert!(!path.exists());
        }
    }

    #[test]
    fn socks_readiness_counts_probe_time_and_rechecks_child_before_connect() {
        let clock = TestClock::default();
        let context = OperationContext::setup(Arc::new(|| false));
        assert!(super::wait_socks_with(
            &context,
            &clock,
            std::time::Duration::from_millis(50),
            &mut || true,
            &mut |budget| {
                assert_eq!(budget, std::time::Duration::from_millis(50));
                clock.advance(std::time::Duration::from_millis(51));
                true
            }
        )
        .is_err());
        let clock = TestClock::default();
        let mut probes = 0;
        assert!(super::wait_socks_with(
            &context,
            &clock,
            std::time::Duration::from_millis(50),
            &mut || {
                clock.advance(std::time::Duration::from_millis(51));
                true
            },
            &mut |_| {
                probes += 1;
                true
            }
        )
        .is_err());
        assert_eq!(probes, 0);
    }
    #[test]
    fn socks_late_or_cancelled_second_child_check_cannot_report_ready() {
        use std::sync::atomic::{AtomicBool, Ordering};
        for cancel in [false, true] {
            let clock = TestClock::default();
            let flag = Arc::new(AtomicBool::new(false));
            let observe = flag.clone();
            let context = OperationContext::setup(Arc::new(move || observe.load(Ordering::SeqCst)));
            let mut checked = 0;
            assert!(super::wait_socks_with(
                &context,
                &clock,
                std::time::Duration::from_millis(50),
                &mut || {
                    checked += 1;
                    if checked == 2 {
                        if cancel {
                            flag.store(true, Ordering::SeqCst);
                        } else {
                            clock.advance(std::time::Duration::from_millis(51));
                        }
                    }
                    true
                },
                &mut |_| true
            )
            .is_err());
            assert_eq!(checked, 2);
        }
    }
    #[test]
    fn stop_during_readiness_pause_prevents_another_connect_probe() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let flag = Arc::new(AtomicBool::new(false));
        let observed = flag.clone();
        let context = OperationContext::setup(Arc::new(move || observed.load(Ordering::SeqCst)));
        let clock = TestClock::new(|_| flag.store(true, Ordering::SeqCst));
        let mut probes = 0;
        assert!(super::wait_socks_with(
            &context,
            &clock,
            std::time::Duration::from_secs(1),
            &mut || true,
            &mut |_| {
                probes += 1;
                false
            }
        )
        .is_err());
        assert_eq!(probes, 1);
    }
    struct FakeChild {
        polls: usize,
        killed: usize,
        exit_at: usize,
    }
    impl super::ChildControl for FakeChild {
        fn exited(&mut self) -> Result<bool, ()> {
            self.polls += 1;
            Ok(self.polls >= self.exit_at)
        }
        fn kill(&mut self) -> Result<(), ()> {
            self.killed += 1;
            Ok(())
        }
    }
    #[test]
    fn cleanup_timeout_keeps_the_same_child_for_a_later_budget() {
        let clock = TestClock::default();
        let context =
            OperationContext::cleanup().capped(clock.now() + std::time::Duration::from_millis(25));
        let mut child = FakeChild {
            polls: 0,
            killed: 0,
            exit_at: usize::MAX,
        };
        assert!(super::terminate_with(&mut child, &context, &clock).is_err());
        assert_eq!(child.killed, 1);
        child.exit_at = child.polls + 1;
        super::terminate_with(&mut child, &OperationContext::cleanup(), &clock).unwrap();
        assert_eq!(child.killed, 1);
    }
    #[test]
    fn final_profile_failure_is_reported_as_a_fixed_category_once() {
        let path = startup_fixture_path("final-profile-failure");
        std::fs::write(&path, b"synthetic non-directory").unwrap();
        let mut sidecar = super::ClashRsSidecar::new("unused");
        sidecar.workdir = Some(path.clone());
        let mut notices = Vec::new();
        sidecar.final_cleanup(&mut |category| notices.push(category));
        assert_eq!(notices, ["cleanup_profile_pending"]);
        assert!(path.is_file());
        assert!(!sidecar.has_cleanup_resources());
        drop(sidecar);
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn dns_reservation_holds_and_releases_the_actual_udp_listener_port() {
        // After drop this port is unreserved: another parallel test/process
        // can acquire it before our bind. Retry that race with a fresh socket,
        // but require a real successful rebind (never accept exhaustion).
        for _ in 0..32 {
            let udp = super::reserve_dns_listener().unwrap();
            let addr = udp.local_addr().unwrap();
            assert!(addr.ip().is_loopback());
            assert!(addr.port() >= 1024);
            assert_eq!(
                UdpSocket::bind(addr).unwrap_err().kind(),
                std::io::ErrorKind::AddrInUse,
                "UDP reservation must stay held before spawn"
            );
            drop(udp);
            match UdpSocket::bind(addr) {
                Ok(_rebound) => return,
                Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => continue,
                Err(error) => panic!("released UDP port rebind failed: {error}"),
            }
        }
        panic!("no released UDP port could be rebound in 32 attempts");
    }

    #[test]
    fn dns_reservation_port_matches_the_scalar_udp_runtime_config() {
        let udp = super::reserve_dns_listener().unwrap();
        let port = udp.local_addr().unwrap().port();
        let text = render_with_tun_runtime(
            &ss_chain(Inbound::tun_default()),
            Some(("fixture-physical", port)),
        )
        .unwrap();
        let yaml: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        assert_eq!(yaml["interface"].as_str(), Some("fixture-physical"));
        assert_eq!(
            yaml["dns"]["listen"].as_str(),
            Some(format!("127.0.0.1:{port}").as_str())
        );
        assert!(
            yaml["dns"]["listen"].as_mapping().is_none(),
            "no TCP listener is requested"
        );
    }

    #[test]
    fn actual_child_exit_is_detected() {
        let mut sidecar = super::ClashRsSidecar::new("unused");
        let mut command = std::process::Command::new(if cfg!(windows) { "cmd" } else { "sh" });
        if cfg!(windows) {
            command.args(["/c", "exit", "0"]);
        } else {
            command.args(["-c", "exit 0"]);
        }
        let mut child = command.spawn().unwrap();
        child.wait().unwrap();
        sidecar.child = Some(child);
        sidecar.status = crate::DataplaneStatus::Running;
        assert!(sidecar.check_running().is_err());
        assert_eq!(sidecar.status, crate::DataplaneStatus::Stopped);
    }

    use super::*;

    fn startup_fixture_path(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "nextfo-start-{label}-{}-{nonce}",
            std::process::id()
        ))
    }

    #[cfg(windows)]
    fn assert_read_only_pin(path: &Path) {
        assert!(fs::File::open(path).is_ok());
        assert!(fs::OpenOptions::new().write(true).open(path).is_err());
        assert!(fs::rename(path, path.with_extension("moved")).is_err());
        assert!(fs::remove_file(path).is_err());
    }

    #[test]
    fn image_pin_uses_explicit_windows_executable_paths() {
        for name in ["sidecar.ExE", "session/clash-rs.exe"] {
            let input = PathBuf::from(name);
            let actual = launch_image_path(input.clone(), true).unwrap();
            if cfg!(windows) {
                assert!(actual.is_absolute());
                assert_eq!(actual, std::path::absolute(&input).unwrap());
                assert_eq!(launch_image_path(actual.clone(), true).unwrap(), actual);
            } else {
                assert_eq!(actual, input);
            }
            assert_eq!(launch_image_path(input.clone(), false).unwrap(), input);
        }
        for name in ["sidecar", "sidecar.exe.cmd", "sidecar.exe.", "sidecar.exe/"] {
            let input = PathBuf::from(name);
            let actual = launch_image_path(input.clone(), true);
            if cfg!(windows) {
                assert!(actual.is_err());
            } else {
                assert_eq!(actual.unwrap(), input);
            }
            assert_eq!(launch_image_path(input.clone(), false).unwrap(), input);
        }
    }

    #[cfg(windows)]
    #[test]
    fn image_pin_denies_writes_through_probe_and_spawn_then_releases() {
        let path = startup_fixture_path("pin-source");
        fs::write(&path, b"synthetic image").unwrap();
        let digest = sha256_file_hex(&path).unwrap();
        let pin = verify_clash_rs_binary_with(&path, Some(&digest), |source| {
            assert_read_only_pin(source);
            Ok(())
        })
        .unwrap();
        let outcome = spawn_with_pin(pin, || {
            assert_read_only_pin(&path);
            7
        });
        assert_eq!(outcome, 7);
        let writer = fs::OpenOptions::new().write(true).open(&path).unwrap();
        assert!(
            verify_clash_rs_binary_with(&path, Some(&digest), |_| panic!("already writable"))
                .is_err()
        );
        drop(writer);
        let renamed = path.with_extension("moved");
        fs::rename(&path, &renamed).unwrap();
        fs::remove_file(renamed).unwrap();
    }

    #[test]
    fn image_pin_checks_digest_before_probe_and_releases_on_probe_error() {
        let path = startup_fixture_path("pin-rejection");
        fs::write(&path, b"synthetic image").unwrap();
        let digest = sha256_file_hex(&path).unwrap();
        let wrong = "0".repeat(64);
        for invalid in ["invalid", &wrong] {
            assert!(
                verify_clash_rs_binary_with(&path, Some(invalid), |_| panic!("unexpected probe"))
                    .is_err()
            );
        }
        assert!(verify_clash_rs_binary_with(&path, Some(&digest), |_| Err(
            DataplaneError::StartFailed("synthetic probe error".into())
        ))
        .is_err());
        fs::write(&path, b"still writable").unwrap();
        assert!(verify_clash_rs_binary_with(&path, None, |_| Ok(()))
            .unwrap()
            .is_none());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn image_pin_released_before_tun_preparation_and_spawn_rollback() {
        let root = startup_fixture_path("pin-copy");
        fs::create_dir(&root).unwrap();
        let binary = root.join("synthetic-sidecar");
        fs::write(&binary, b"synthetic executable bytes").unwrap();
        let digest = sha256_file_hex(&binary).unwrap();
        for failure in ["digest", "prepare", "spawn"] {
            let mut sidecar = ClashRsSidecar::new(&binary);
            let workdir = root.join(failure);
            let result = sidecar.initialize_workdir(
                || {
                    fs::create_dir(&workdir).unwrap();
                    Ok(workdir.clone())
                },
                |owned| {
                    let wrong = "0".repeat(64);
                    let expected = if failure == "digest" { &wrong } else { &digest };
                    let staged = prepare_tun_session(
                        &binary,
                        owned,
                        true,
                        b"synthetic profile",
                        expected,
                        |path| {
                            assert_ne!(failure, "digest", "wrong hash reached probe");
                            assert!(path.is_absolute());
                            assert_eq!(path.parent(), Some(owned));
                            assert_ne!(path, binary);
                            #[cfg(windows)]
                            assert_read_only_pin(path);
                            if failure == "prepare" {
                                fs::create_dir(owned.join(CONFIG_FILE)).unwrap();
                            }
                            Ok(())
                        },
                    );
                    if failure == "digest" {
                        assert!(!owned.join(CONFIG_FILE).exists());
                        assert!(staged
                            .as_ref()
                            .unwrap_err()
                            .to_string()
                            .contains("digest does not match"));
                    }
                    staged
                },
            );
            if failure == "spawn" {
                let (exe, config, pin) = result.unwrap();
                assert!(config.is_file() && exe.is_file());
                let error = sidecar
                    .initialize_child(
                        || {
                            spawn_with_pin(pin, || {
                                #[cfg(windows)]
                                assert_read_only_pin(&exe);
                                Err(DataplaneError::StartFailed("synthetic spawn error".into()))
                            })
                        },
                        |_| panic!("unreachable readiness"),
                    )
                    .unwrap_err();
                assert!(error.to_string().contains("synthetic spawn error"));
            } else {
                assert!(result.is_err());
            }
            assert!(!workdir.exists());
            assert!(!sidecar.has_cleanup_resources());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tun_session_probe_checks_final_exe_before_config_without_external_dll() {
        let root = startup_fixture_path("staged-probe-success");
        fs::create_dir(&root).unwrap();
        let binary = root.join("synthetic-sidecar");
        let original = b"synthetic executable bytes, never executed";
        fs::write(&binary, original).unwrap();
        let digest = sha256_file_hex(&binary).unwrap();
        let workdir = root.join("owned-session");
        fs::create_dir(&workdir).unwrap();
        let mut probed = None;
        let (exe, config, pin) = prepare_tun_session(
            &binary,
            &workdir,
            true,
            b"synthetic profile",
            &digest,
            |candidate| {
                assert_eq!(candidate.parent(), Some(workdir.as_path()));
                assert_ne!(candidate, binary);
                assert_eq!(fs::read(candidate).unwrap(), original);
                assert!(!workdir.join(CONFIG_FILE).exists());
                assert!(!workdir.join("wintun.dll").exists());
                probed = Some(candidate.to_path_buf());
                fs::write(&binary, b"source changed after final-copy probe").unwrap();
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(probed.as_deref(), Some(exe.as_path()));
        assert_eq!(fs::read(exe).unwrap(), original);
        assert_eq!(fs::read(config).unwrap(), b"synthetic profile");
        assert!(!workdir.join("wintun.dll").exists());
        assert_eq!(fs::read_dir(&workdir).unwrap().count(), 2);
        drop(pin);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tun_session_probe_failure_rolls_back_without_config_or_dll() {
        let root = startup_fixture_path("staged-probe-failure");
        fs::create_dir(&root).unwrap();
        let binary = root.join("synthetic-sidecar");
        fs::write(&binary, b"synthetic executable, never executed").unwrap();
        let digest = sha256_file_hex(&binary).unwrap();
        let workdir = root.join("owned-session");
        let mut sidecar = ClashRsSidecar::new(&binary);
        let mut calls = 0;
        let result = sidecar.initialize_workdir(
            || {
                fs::create_dir(&workdir).unwrap();
                Ok(workdir.clone())
            },
            |owned| {
                prepare_tun_session(
                    &binary,
                    owned,
                    true,
                    b"must not be written",
                    &digest,
                    |candidate| {
                        calls += 1;
                        assert!(candidate.is_file());
                        assert!(!owned.join(CONFIG_FILE).exists());
                        assert!(!owned.join("wintun.dll").exists());
                        Err::<(), _>(DataplaneError::StartFailed("synthetic wrong banner".into()))
                    },
                )
            },
        );
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("synthetic wrong banner"));
        assert_eq!(calls, 1);
        assert!(!workdir.exists());
        assert!(sidecar.child.is_none());
        assert!(sidecar.workdir().is_none());
        assert!(!sidecar.has_cleanup_resources());
        assert_eq!(sidecar.status(), DataplaneStatus::Stopped);
        assert!(binary.is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tun_replaced_source_is_rejected_before_probe_or_profile() {
        let root = startup_fixture_path("exe-source-replaced");
        fs::create_dir(&root).unwrap();
        let binary = root.join("synthetic-sidecar");
        let workdir = root.join("owned-session");
        fs::create_dir(&workdir).unwrap();
        fs::write(&binary, b"original embedded image").unwrap();
        let expected = sha256_file_hex(&binary).unwrap();
        fs::write(&binary, b"replacement").unwrap();
        for pin in [&expected[..], "", "invalid"] {
            let error = prepare_tun_session(&binary, &workdir, true, b"never written", pin, |_| {
                panic!("pin mismatch reached probe")
            })
            .unwrap_err();
            assert!(error.to_string().contains("SHA-256"));
            assert!(!workdir.join(CONFIG_FILE).exists());
            assert!(!workdir.join("wintun.dll").exists());
            fs::remove_file(workdir.join(if cfg!(windows) {
                "clash-rs.exe"
            } else {
                "clash-rs"
            }))
            .unwrap();
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tun_session_refuses_preexisting_dll_before_probe_or_profile() {
        let root = startup_fixture_path("dll-collision");
        fs::create_dir(&root).unwrap();
        let binary = root.join("synthetic-sidecar");
        let workdir = root.join("owned-session");
        fs::create_dir(&workdir).unwrap();
        fs::write(&binary, b"synthetic, never executed").unwrap();
        let digest = sha256_file_hex(&binary).unwrap();
        let destination = workdir.join("wintun.dll");
        fs::write(&destination, b"existing sentinel").unwrap();
        assert!(prepare_tun_session(
            &binary,
            &workdir,
            true,
            b"synthetic config",
            &digest,
            |_| panic!("unexpected neighbor reached probe")
        )
        .is_err());
        assert!(!workdir.join(CONFIG_FILE).exists());
        assert_eq!(fs::read(&destination).unwrap(), b"existing sentinel");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tun_sidecar_copy_never_overwrites_an_existing_destination() {
        // C-5: create_new semantics for the executable copy.
        // A planted destination (file or symlink) is
        // refused untouched, and no config/DLL is staged.
        let root = startup_fixture_path("exe-collision");
        fs::create_dir(&root).unwrap();
        let binary = root.join("synthetic-sidecar");
        fs::write(&binary, b"synthetic sidecar, never executed").unwrap();
        let digest = sha256_file_hex(&binary).unwrap();
        for planted in ["file", "symlink"] {
            let workdir = root.join(format!("owned-{planted}"));
            fs::create_dir(&workdir).unwrap();
            let exe_name = if cfg!(windows) {
                "clash-rs.exe"
            } else {
                "clash-rs"
            };
            let destination = workdir.join(exe_name);
            let sentinel = root.join(format!("sentinel-{planted}"));
            fs::write(&sentinel, b"existing sentinel").unwrap();
            if planted == "file" {
                fs::write(&destination, b"existing sentinel").unwrap();
            } else {
                #[cfg(unix)]
                std::os::unix::fs::symlink(&sentinel, &destination).unwrap();
                #[cfg(not(unix))]
                fs::write(&destination, b"existing sentinel").unwrap();
            }
            let mut probed = false;
            assert!(prepare_tun_session(
                &binary,
                &workdir,
                true,
                b"synthetic config",
                &digest,
                |_| {
                    probed = true;
                    Ok(())
                }
            )
            .is_err());
            assert!(!probed, "planted destination must not be probed");
            assert_eq!(fs::read(&sentinel).unwrap(), b"existing sentinel");
            assert!(!workdir.join(CONFIG_FILE).exists());
            assert!(!workdir.join("wintun.dll").exists());
        }
        // Happy path: the copy is digest-equal to the source (C-5).
        let workdir = root.join("owned-clean");
        fs::create_dir(&workdir).unwrap();
        let (exe, _, pin) = prepare_tun_session(
            &binary,
            &workdir,
            true,
            b"synthetic config",
            &digest,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(
            sha256_file_hex(&exe).unwrap(),
            sha256_file_hex(&binary).unwrap()
        );
        drop(pin);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn tun_unexpected_dll_directory_uses_existing_owner_rollback() {
        let root = startup_fixture_path("dll-rollback");
        fs::create_dir(&root).unwrap();
        let binary = root.join("synthetic-sidecar");
        let workdir = root.join("owned-session");
        fs::write(&binary, b"synthetic, never executed").unwrap();
        let digest = sha256_file_hex(&binary).unwrap();
        let mut sidecar = ClashRsSidecar::new("unused");
        let result = sidecar.initialize_workdir(
            || {
                fs::create_dir(&workdir).unwrap();
                Ok(workdir.clone())
            },
            |owned| {
                fs::create_dir(owned.join("wintun.dll")).unwrap();
                prepare_tun_session(&binary, owned, true, b"synthetic config", &digest, |_| {
                    Ok(())
                })
            },
        );
        assert!(result.is_err());
        assert!(!workdir.exists());
        assert!(sidecar.child.is_none() && !sidecar.has_cleanup_resources());
        fs::remove_dir_all(root).unwrap();
    }

    fn finish_file_recovery(sidecar: &mut ClashRsSidecar, path: &Path) {
        fs::remove_file(path).unwrap();
        fs::create_dir(path).unwrap();
        sidecar.stop().unwrap();
        assert!(!sidecar.has_cleanup_resources());
    }

    #[test]
    fn startup_create_collision_never_claims_or_removes_the_existing_directory() {
        let path = startup_fixture_path("preexisting");
        fs::create_dir(&path).unwrap();
        let mut sidecar = ClashRsSidecar::new("unused");
        let result: Result<(), _> = sidecar.initialize_workdir(
            || {
                fs::create_dir(&path)
                    .map(|_| path.clone())
                    .map_err(|_| DataplaneError::StartFailed("create collision fixture".into()))
            },
            |_| panic!("preexisting directory must not be initialized"),
        );
        assert!(result.is_err());
        assert!(!sidecar.has_cleanup_resources());
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
    }

    #[test]
    fn startup_security_failure_retains_the_new_directory_when_rollback_fails() {
        let path = startup_fixture_path("security");
        let mut sidecar = ClashRsSidecar::new("unused");
        let result: Result<(), _> = sidecar.initialize_workdir(
            || {
                fs::create_dir(&path).unwrap();
                Ok(path.clone())
            },
            |directory| {
                assert!(
                    !directory.join(CONFIG_FILE).exists(),
                    "security precedes profile contents"
                );
                fs::remove_dir(directory).unwrap();
                fs::write(directory, b"synthetic rollback fault").unwrap();
                Err(DataplaneError::StartFailed(
                    "security fixture failed".into(),
                ))
            },
        );
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("startup cleanup remains pending"));
        assert!(sidecar.has_cleanup_resources());
        assert_eq!(sidecar.workdir(), Some(path.as_path()));
        finish_file_recovery(&mut sidecar, &path);
    }

    #[test]
    fn startup_profile_write_failure_retains_the_registered_owner() {
        let path = startup_fixture_path("profile");
        let mut sidecar = ClashRsSidecar::new("unused");
        let result: Result<(), _> = sidecar.initialize_workdir(
            || {
                fs::create_dir(&path).unwrap();
                Ok(path.clone())
            },
            |directory| {
                // Writing to a directory fails without creating secrets.
                let error = write_secret_file(directory, b"synthetic fixture", true).unwrap_err();
                fs::remove_dir(directory).unwrap();
                fs::write(directory, b"synthetic rollback fault").unwrap();
                Err(error)
            },
        );
        assert!(result.is_err() && sidecar.has_cleanup_resources());
        finish_file_recovery(&mut sidecar, &path);
    }

    #[test]
    fn startup_spawn_failure_keeps_failed_profile_cleanup_for_retry() {
        let path = startup_fixture_path("spawn");
        fs::write(&path, b"synthetic rollback fault").unwrap();
        let mut sidecar = ClashRsSidecar::new("unused");
        sidecar.workdir = Some(path.clone());
        let result = sidecar.initialize_child(
            || Err(DataplaneError::StartFailed("spawn fixture failed".into())),
            |_| panic!("no child exists after spawn failure"),
        );
        assert!(result.is_err() && sidecar.has_cleanup_resources());
        assert!(sidecar.child.is_none());
        finish_file_recovery(&mut sidecar, &path);
    }

    #[test]
    #[ignore = "explicit synthetic exit-only child; no real sidecar, service or network"]
    fn startup_readiness_failure_keeps_profile_owner_with_a_synthetic_child() {
        let path = startup_fixture_path("readiness");
        fs::write(&path, b"synthetic rollback fault").unwrap();
        let mut sidecar = ClashRsSidecar::new("unused");
        sidecar.workdir = Some(path.clone());
        let result = sidecar.initialize_child(
            || {
                let mut command = Command::new(if cfg!(windows) { "cmd" } else { "sh" });
                if cfg!(windows) {
                    command.args(["/c", "exit", "0"]);
                } else {
                    command.args(["-c", "exit 0"]);
                }
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    command.creation_flags(0x08000000);
                }
                command
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .map_err(|_| DataplaneError::StartFailed("synthetic spawn failed".into()))
            },
            |child| {
                assert!(child.id() != 0);
                Err(DataplaneError::StartFailed(
                    "readiness fixture failed".into(),
                ))
            },
        );
        assert!(result.is_err());
        assert!(
            sidecar.child.is_none(),
            "the owned synthetic child was reaped by rollback"
        );
        assert!(
            sidecar.has_cleanup_resources(),
            "profile cleanup still needs the owner"
        );
        finish_file_recovery(&mut sidecar, &path);
    }

    #[test]
    fn failed_profile_cleanup_keeps_its_owner_for_a_real_retry() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "nextfo-profile-recovery-{}-{nonce}",
            std::process::id()
        ));
        // A file replacing the expected directory forces a deterministic
        // filesystem error without starting a sidecar or changing ACLs.
        fs::write(&path, b"synthetic fixture").unwrap();
        let mut sidecar = ClashRsSidecar::new("unused");
        sidecar.workdir = Some(path.clone());
        let error = sidecar.stop().unwrap_err().to_string();
        assert!(error.contains("cleanup remains pending"));
        assert_eq!(sidecar.workdir(), Some(path.as_path()));
        // P1-24: deletion failed, so status must not report Stopped
        // while the owned profile still exists.
        assert_eq!(sidecar.status(), DataplaneStatus::Running);
        assert!(
            sidecar.has_cleanup_resources(),
            "stopped is not proof that the owned profile was deleted"
        );
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        sidecar.stop().unwrap();
        assert_eq!(sidecar.status(), DataplaneStatus::Stopped);
        assert_eq!(sidecar.workdir(), None);
        assert!(!sidecar.has_cleanup_resources());
        assert!(!path.exists());
    }

    #[test]
    fn protected_base_session_dir_is_created_below_base_without_acl_changes() {
        let base =
            std::env::temp_dir().join(format!("nextfo-protected-base-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let dir = create_session_directory(Some(&base)).unwrap();
        assert_eq!(dir.parent(), Some(base.as_path()));
        assert!(dir.is_dir());
        // A missing base is an error, never created here.
        let missing = base.join("missing");
        assert!(create_session_directory(Some(&missing)).is_err());
        assert!(!missing.exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn set_protected_base_is_recorded() {
        let mut s = ClashRsSidecar::new("clash-rs.exe");
        assert!(s.protected_base.is_none());
        s.set_protected_base(std::env::temp_dir());
        assert!(s.protected_base.is_some());
    }
    use std::net::TcpListener;

    use nextfo_core::{LandingConfig, LandingParams, LandingSupport, Secret, SsMethod};
    use nextfo_exitfile::parse_path;

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
    }

    fn ss_chain(inbound: Inbound) -> ChainConfig {
        let landing = parse_path(&fixtures().join("exit/ss-aead-no-checkurl.yaml"))
            .unwrap()
            .landing;
        ChainConfig {
            landing,
            front: None,
            inbound,
        }
    }

    #[cfg(windows)]
    #[test]
    fn tun_host_digest_cannot_substitute_for_compile_time_pin() {
        if option_env!("NEXTFO_BUILD_CLASH_RS_SHA256").is_some() {
            return;
        }
        let root = startup_fixture_path("checksum-rejection");
        fs::create_dir(&root).unwrap();
        let binary = root.join("never-created-sidecar.exe");
        let protected = root.join("never-created-session-root");
        let mut dp = ClashRsSidecar::new(&binary);
        dp.set_expected_clash_rs_sha256(&"ab".repeat(32)).unwrap();
        dp.protected_base = Some(protected.clone());

        let error = dp.start(&ss_chain(Inbound::tun_default())).unwrap_err();

        assert!(error.to_string().contains("embedded Wintun build pin"));
        assert_eq!(dp.status(), DataplaneStatus::Stopped);
        assert_eq!(dp.passive_child(), super::ChildObservation::NotStarted);
        assert!(dp.child.is_none());
        assert!(dp.workdir().is_none());
        assert!(!dp.has_cleanup_resources());
        assert!(!protected.exists());
        assert!(!binary.exists());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn start_rejects_tun_without_spawning_when_preconditions_fail() {
        let mut dp = ClashRsSidecar::new("clash-rs-not-a-real-binary");
        let err = dp
            .start(&ss_chain(Inbound::tun_default()))
            .expect_err("tun must fail closed");
        let msg = err.to_string();
        assert!(
            msg.contains("Windows")
                || msg.contains("embedded Wintun build pin")
                || msg.contains("physical outbound interface is required for TUN"),
            "unexpected error: {err}"
        );
        assert_eq!(dp.status(), DataplaneStatus::Stopped);
        assert!(!PathBuf::from("clash-rs-not-a-real-binary").is_file());
    }

    #[cfg(windows)]
    #[test]
    fn windows_version_probe_classifies_fake_output_without_execution() {
        use std::os::windows::process::ExitStatusExt;
        let output = |code, stdout: &[u8], stderr: &[u8]| std::process::Output {
            status: std::process::ExitStatus::from_raw(code),
            stdout: stdout.to_vec(),
            stderr: stderr.to_vec(),
        };
        let good = format!("clash-rs {}", CLASH_RS_TAG.trim_start_matches('v'));
        for (stdout, stderr) in [(good.as_bytes(), &b""[..]), (&b""[..], good.as_bytes())] {
            assert!(matches!(
                super::classify_windows_version_output(output(0, stdout, stderr)),
                super::VersionProbe::Verified
            ));
        }
        assert!(matches!(
            super::classify_windows_version_output(output(1, good.as_bytes(), b"")),
            super::VersionProbe::FlagRejected
        ));
        for text in [
            &b""[..],
            &b"clash-rs 0.0.0"[..],
            // C-17: adjacent versions must not substring-match.
            &b"clash-rs 0.11.00"[..],
            &b"clash-rs 10.11.0"[..],
            &b"clash-rs v0.11.00"[..],
            &b"notclash-rs 0.11.0"[..],
            &b"unrelated output"[..],
            &b"\xff\xfe"[..],
        ] {
            assert!(matches!(
                super::classify_windows_version_output(output(0, text, b"")),
                super::VersionProbe::WrongBanner
            ));
        }
    }

    #[test]
    fn banner_matching_requires_exact_version_token() {
        for good in [
            "clash-rs 0.11.0",
            "clash-rs v0.11.0 (commit fixture)",
            "clash-rs/0.11.0",
        ] {
            assert!(super::banner_matches_pinned_release(good), "{good}");
        }
        for bad in [
            "clash-rs 0.11.00",
            "clash-rs 10.11.0",
            "clash-rs 0.11.1",
            "other 0.11.0",
            "clash-rs",
        ] {
            assert!(!super::banner_matches_pinned_release(bad), "{bad}");
        }
    }

    #[cfg(unix)]
    fn fake_bin(dir: &Path, name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn version_probe_accepts_pinned_banner_rejects_other_releases_and_times_out() {
        let dir = tempfile_dir();
        // Pinned banner on the first flag spelling.
        let good = fake_bin(
            &dir,
            "good",
            "#!/bin/sh\necho 'clash-rs 0.11.0 (commit fixture)'\n",
        );
        assert!(verify_clash_rs_version(&good).is_ok());
        // Wrong release answering the flag: fatal, no fallback.
        let stale = fake_bin(&dir, "stale", "#!/bin/sh\necho 'clash-rs 0.9.0'\n");
        let err = verify_clash_rs_version(&stale).unwrap_err();
        assert!(err.to_string().contains("not the pinned release"), "{err}");
        // Rejected flag spelling falls back to --version.
        let long_only = fake_bin(
            &dir,
            "long-only",
            "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'clash-rs 0.11.0'; else exit 2; fi\n",
        );
        assert!(verify_clash_rs_version(&long_only).is_ok());
        // Both spellings rejected.
        let rejects = fake_bin(&dir, "rejects", "#!/bin/sh\nexit 2\n");
        assert!(verify_clash_rs_version(&rejects).is_err());
        // A hanging binary is killed at the deadline, not waited out.
        let hangs = fake_bin(&dir, "hangs", "#!/bin/sh\nsleep 30\n");
        let err =
            verify_clash_rs_version_with_timeout(&hangs, Duration::from_millis(100)).unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidecar_build_pin_is_inherited_and_cannot_be_replaced() {
        let mut sidecar = ClashRsSidecar::new("unused");
        let built = option_env!("NEXTFO_BUILD_CLASH_RS_SHA256").map(str::to_ascii_lowercase);
        assert!(sidecar.expected_bin_sha256 == built);
        assert!(sidecar.set_expected_clash_rs_sha256("xyz").is_err());
        assert!(sidecar.expected_bin_sha256 == built);

        let digest = built.unwrap_or_else(|| "ab".repeat(32));
        sidecar
            .set_expected_clash_rs_sha256(&digest.to_ascii_uppercase())
            .unwrap();
        assert!(sidecar.expected_bin_sha256.as_deref() == Some(&digest));
        let other = if digest.starts_with('0') { "1" } else { "0" }.repeat(64);
        let result = sidecar.set_expected_clash_rs_sha256(&other);
        if option_env!("NEXTFO_BUILD_CLASH_RS_SHA256").is_some() {
            let error = result.unwrap_err().to_string();
            assert!(!error.contains(&digest) && !error.contains(&other));
            assert!(sidecar.expected_bin_sha256.as_deref() == Some(&digest));
        } else {
            result.unwrap();
            assert!(sidecar.expected_bin_sha256.as_deref() == Some(&other));
        }
    }

    #[cfg(unix)]
    #[test]
    fn injected_digest_gates_the_binary_before_the_banner_probe() {
        // P1-23: a same-version foreign binary passes the banner probe
        // alone, so an injected digest must refuse it without executing
        // it; the matching digest passes; no digest keeps banner-only
        // behaviour (documented on the setter).
        let dir = tempfile_dir();
        let marker = dir.join("executed");
        let foreign = fake_bin(
            &dir,
            "foreign",
            &format!(
                "#!/bin/sh\ntouch '{}'\necho 'clash-rs 0.11.0'\n",
                marker.display()
            ),
        );
        let digest = sha256_file_hex(&foreign).unwrap();
        assert_eq!(
            digest,
            crate::wintun::sha256_hex(&fs::read(&foreign).unwrap())
        );
        // Banner-only (uninjected) passes the same-version binary.
        assert!(verify_clash_rs_binary(&foreign, None).is_ok());
        assert!(marker.exists());
        fs::remove_file(&marker).unwrap();
        // Matching digest (any hex case) passes.
        assert!(verify_clash_rs_binary(&foreign, Some(&digest.to_ascii_uppercase())).is_ok());
        fs::remove_file(&marker).unwrap();
        // Mismatched digest refuses before executing the binary.
        let wrong = crate::wintun::sha256_hex(b"some other binary");
        let err = verify_clash_rs_binary(&foreign, Some(&wrong)).unwrap_err();
        assert!(err.to_string().contains("digest does not match"), "{err}");
        assert!(!marker.exists(), "foreign binary must not be executed");
        // Malformed expected digest is refused, never ignored.
        assert!(verify_clash_rs_binary(&foreign, Some("not-a-digest")).is_err());
        assert!(!marker.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_rejects_hysteria2_without_spawning() {
        let landing = parse_path(&fixtures().join("exit/hysteria2.yaml"))
            .unwrap()
            .landing;
        assert!(!landing.enabled_for_connect());
        let mut dp = ClashRsSidecar::new("clash-rs-not-a-real-binary");
        let err = dp
            .start(&ChainConfig {
                landing,
                front: None,
                inbound: Inbound::Socks {
                    listen: "127.0.0.1:17890".into(),
                },
            })
            .expect_err("hy2 must fail");
        assert!(
            matches!(
                err,
                DataplaneError::StartFailed(ref msg) if msg.contains("parsed only")
            ),
            "unexpected error: {err}"
        );
        assert_eq!(dp.status(), DataplaneStatus::Stopped);
    }

    #[test]
    fn write_profile_uses_only_fixture_addresses() {
        let dir = tempfile_dir();
        let chain = ss_chain(Inbound::Socks {
            listen: "127.0.0.1:17890".into(),
        });
        let path = write_clash_rs_profile(&chain, &dir).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_allowed_addresses(&text);
        assert!(text.contains("203.0.113.10"), "fixture server missing");
        assert!(text.contains("127.0.0.1"), "loopback bind missing");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn secret_profile_refuses_existing_file_or_link() {
        // G-30: a pre-planted entry at the profile path must be
        // refused, never followed/truncated.
        let dir = tempfile_dir();
        let target = dir.join("target.txt");
        fs::write(&target, b"keep").unwrap();
        let path = dir.join(CONFIG_FILE);
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &path).unwrap();
        #[cfg(not(unix))]
        fs::write(&path, b"planted").unwrap();
        assert!(write_secret_file(&path, b"secret", false).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        // A second write over a real profile is refused too.
        let fresh = dir.join("fresh.yaml");
        write_secret_file(&fresh, b"secret", false).unwrap();
        assert!(write_secret_file(&fresh, b"overwrite", false).is_err());
        assert_eq!(fs::read(&fresh).unwrap(), b"secret");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_profile_rejects_tun_and_hy2() {
        let dir = tempfile_dir();
        // A TUN chain must not get the offline fallback profile: the
        // runtime interface and DNS port are unknown here.
        let tun_err = write_clash_rs_profile(&ss_chain(Inbound::tun_default()), &dir).unwrap_err();
        assert!(
            matches!(
                tun_err,
                DataplaneError::StartFailed(ref msg) if msg.contains("render_with_tun_runtime")
            ),
            "unexpected error: {tun_err}"
        );
        assert!(!dir.join(CONFIG_FILE).exists());

        let landing = parse_path(&fixtures().join("exit/hysteria2.yaml"))
            .unwrap()
            .landing;
        let hy2_err = write_clash_rs_profile(
            &ChainConfig {
                landing,
                front: None,
                inbound: Inbound::Socks {
                    listen: "127.0.0.1:17890".into(),
                },
            },
            &dir,
        )
        .unwrap_err();
        assert!(matches!(
            hy2_err,
            DataplaneError::StartFailed(ref msg) if msg.contains("parsed only")
        ));
        assert!(!dir.join(CONFIG_FILE).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_profile_vless_fixture_addresses_only() {
        let dir = tempfile_dir();
        let landing = parse_path(&fixtures().join("exit/vless-reality-vision.yaml"))
            .unwrap()
            .landing;
        let path = write_clash_rs_profile(
            &ChainConfig {
                landing,
                front: None,
                inbound: Inbound::Socks {
                    listen: "127.0.0.1:17890".into(),
                },
            },
            &dir,
        )
        .unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_allowed_addresses(&text);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn constructed_ss_chain_also_stays_in_doc_ranges() {
        // Guard against accidentally substituting a real address in a helper.
        let chain = ChainConfig {
            landing: LandingConfig {
                name: "ss-vps".into(),
                server: "203.0.113.10".into(),
                port: 8388,
                params: LandingParams::SsAead {
                    method: SsMethod::Aes256Gcm,
                    password: Secret::new("example-password-not-real"),
                },
                support: LandingSupport::ConnectReady,
            },
            front: None,
            inbound: Inbound::Socks {
                listen: "127.0.0.1:17890".into(),
            },
        };
        let dir = tempfile_dir();
        let path = write_clash_rs_profile(&chain, &dir).unwrap();
        assert_allowed_addresses(&fs::read_to_string(path).unwrap());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore]
    fn sidecar_listens_then_cleans_up() {
        let bin = std::env::var_os("NEXTFO_CLASH_BIN").expect("NEXTFO_CLASH_BIN");
        let port = free_loopback_port();
        let listen = format!("127.0.0.1:{port}");
        let addr: SocketAddr = listen.parse().unwrap();
        let mut dp = ClashRsSidecar::new(bin);
        dp.start(&ss_chain(Inbound::Socks {
            listen: listen.clone(),
        }))
        .expect("sidecar start");
        assert_eq!(dp.status(), DataplaneStatus::Running);
        let workdir = dp.workdir().map(PathBuf::from).unwrap();
        assert!(workdir.join(CONFIG_FILE).is_file());
        TcpStream::connect_timeout(&addr, Duration::from_secs(1)).expect("socks up");
        dp.stop().expect("sidecar stop");
        assert_eq!(dp.status(), DataplaneStatus::Stopped);
        assert!(
            TcpStream::connect_timeout(&addr, Duration::from_millis(400)).is_err(),
            "socks still accepting after stop"
        );
        assert!(!workdir.exists(), "temp profile directory was not deleted");
    }

    fn tempfile_dir() -> PathBuf {
        let base = std::env::temp_dir().join("nextfo-smoke-tests");
        fs::create_dir_all(&base).unwrap();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = base.join(format!("t-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn free_loopback_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port()
    }

    fn assert_allowed_addresses(text: &str) {
        for cap in ipv4_candidates(text) {
            // Skip version-like dotted numbers that are not IPv4 (e.g. "0.11.0").
            if cap.parse::<std::net::Ipv4Addr>().is_err() {
                continue;
            }
            assert!(
                is_allowed_ipv4(&cap),
                "unexpected address {cap} in generated profile"
            );
        }
    }

    fn ipv4_candidates(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i].is_ascii_digit() {
                let start = i;
                let mut dots = 0;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    if bytes[i] == b'.' {
                        dots += 1;
                    }
                    i += 1;
                }
                if dots == 3 {
                    out.push(text[start..i].to_string());
                }
            } else {
                i += 1;
            }
        }
        out
    }

    fn is_allowed_ipv4(s: &str) -> bool {
        let parts: Vec<&str> = s.split('.').collect();
        if parts.len() != 4 {
            return false;
        }
        let nums: Option<Vec<u8>> = parts.iter().map(|p| p.parse().ok()).collect();
        let Some(n) = nums else {
            return false;
        };
        // Loopback, documentation range 203.0.113.0/24 (RFC 5737),
        // TUN/benchmark 198.18.0.0/15, and well-known public DNS anycast
        // used only as nameserver addresses in TUN profiles.
        n[0] == 127 && n[1] == 0 && n[2] == 0 && n[3] == 1
            || n[0] == 203 && n[1] == 0 && n[2] == 113
            || n[0] == 198 && (n[1] == 18 || n[1] == 19)
            || n == [1, 1, 1, 1]
            || n == [8, 8, 8, 8]
    }
}
