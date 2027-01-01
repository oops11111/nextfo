//! Windows [`SessionHost`]: runs the shared `nextfo-session` flow inside the
//! service (M5 PR-d2). Never called by default tests.
//!
//! - Client files: [`super::fs_trust::read_client_file`] for the caller SID.
//! - Binaries: [`super::fs_trust::pin_verified_binary`] against the Program
//!   Files roots plus `%ProgramData%\Nextfo\service.json`. The sidecar pin is held for the session.
//! - Work files: the clash-rs session directory (profile with secrets, the
//!   copied clash-rs.exe with embedded Wintun) and the first-hop cache live in
//!   `%ProgramData%\Nextfo\run`, created / reset to SYSTEM + Administrators
//!   at service start, never in the (possibly user-writable) `%TEMP%`.
//! - Per-caller config (`import_landing`): `%ProgramData%\Nextfo\config\<SID>\`
//!   through [`crate::config_store::ConfigStore`], secured at service start.
//! - Status lines from the flow are not logged (they may name the landing);
//!   only the failure step reaches the client, redacted by the caller.

use std::path::PathBuf;

use nextfo_netwatch::{Debouncer, ReapplyOutcome};
use nextfo_session::first_hop_cache::{FileHopCache, RealBlockPresence, CACHE_FILE_NAME};
use nextfo_session::windows::{
    adapter_detector, prepare_checked, PreparationError, PrepareRequest, RealGuard, WindowsTunSteps,
};
use nextfo_session::{ActiveSession, AdapterDetector, Outcome};

use super::fs_trust::{pin_verified_binary, read_client_file, trust_roots, PinnedFile};
use super::process_watch::{while_running, ProcessWatch, Wake};
use crate::config_store::{ConfigStore, NewExit};
use crate::core::LanRefresh;
use crate::exit_list::{ExitId, ExitKind, ExitList};
use crate::fs_trust::{FileRefusal, MAX_CLIENT_FILE_BYTES};
use crate::geo_table;
use crate::http::FetchError;
use crate::service_session::landing_from_bytes;
use crate::service_session::{
    BinKind, SessionHost, SessionPlan, StartFailure, StartPhase, StoreItem,
};

/// clash-rs control SOCKS listener inside a service session.
pub const SERVICE_CONTROL_SOCKS: &str = "127.0.0.1:17890";

/// `%ProgramData%\Nextfo`.
pub fn program_data_dir() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("Nextfo")
}

/// `%ProgramData%\Nextfo\service.json` (admin-owned clash-bin registry).
pub fn service_config_path() -> PathBuf {
    program_data_dir().join("service.json")
}

/// `%ProgramData%\Nextfo\run`.
pub fn run_dir() -> PathBuf {
    program_data_dir().join("run")
}

/// `%ProgramData%\Nextfo\config` (per-caller protected config).
pub fn config_dir() -> PathBuf {
    program_data_dir().join("config")
}

use super::recovery::RestoreMarker;
pub use super::recovery::SESSION_PENDING;

/// A running service session.
pub struct Running {
    // Retire this observer before the owner of the underlying process.
    watch: Option<ProcessWatch>,
    marker: std::sync::Arc<RestoreMarker>,
    session: Option<ActiveSession>,
    steps: WindowsTunSteps,
    detector: AdapterDetector,
    _pins: Vec<PinnedFile>,
}

/// The real host.
pub struct WindowsHost {
    process_wake: Option<Wake>,
    run_dir: Option<PathBuf>,
    store: Option<ConfigStore>,
    registration_done: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    cancelled: std::sync::Arc<dyn Fn() -> bool + Send + Sync>,
}

fn preparation_failure(error: PreparationError) -> StartFailure<Running> {
    use nextfo_dataplane::tun_windows::TunSessionError;
    let (message, phase) = match error {
        PreparationError::Route(TunSessionError::OtherTunOwnsDefault(_)) => (
            "default route conflict".to_string(),
            StartPhase::OtherTunnel,
        ),
        PreparationError::Route(e) => (e.to_string(), StartPhase::Preparation),
        PreparationError::Other(e) => (e, StartPhase::Preparation),
    };
    StartFailure::without_owner(message).at_phase(Some(phase))
}

impl WindowsHost {
    /// `run_dir` is the protected work directory (`None` when it could not
    /// be secured: connect is then refused). Leftover session directories
    /// from a crash (they hold a profile with secrets) are removed.
    pub fn new(run_dir: Option<PathBuf>) -> Self {
        if let Some(dir) = &run_dir {
            crate::startup_trace::count(crate::startup_trace::Counter::DirectoryScan);
            if let Ok(entries) = std::fs::read_dir(dir) {
                for e in entries.flatten() {
                    let is_plain_dir = std::fs::symlink_metadata(e.path())
                        .map(|m| m.is_dir() && !m.file_type().is_symlink())
                        .unwrap_or(false);
                    if is_plain_dir && !crate::audit::is_link(&e.path()).unwrap_or(true) {
                        let _ = std::fs::remove_dir_all(e.path());
                    }
                }
            }
        }
        Self {
            process_wake: None,
            run_dir,
            store: None,
            registration_done: None,
            cancelled: std::sync::Arc::new(|| false),
        }
    }

    /// Sets the per-caller config store (`None`: import refused).
    pub fn with_store(mut self, store: Option<ConfigStore>) -> Self {
        self.store = store;
        self
    }

    pub(super) fn with_registration(
        mut self,
        done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        self.registration_done = Some(done);
        self
    }

    fn ensure_registration_finished(&self) -> Result<(), String> {
        if (self.cancelled)()
            || self
                .registration_done
                .as_ref()
                .is_some_and(|flag| !flag.load(std::sync::atomic::Ordering::Acquire))
        {
            return Err("session startup unavailable".into());
        }
        Ok(())
    }

    pub(super) fn with_control(mut self, control: std::sync::Arc<crate::server::Control>) -> Self {
        let stop = self.cancelled;
        let interrupt = control.cancellation();
        self.cancelled = std::sync::Arc::new(move || {
            stop() || interrupt.load(std::sync::atomic::Ordering::Acquire)
        });
        self
    }

    pub fn with_stop(mut self, stop: super::pipe::StopSignal) -> Self {
        self.cancelled = std::sync::Arc::new(move || stop.is_requested());
        self
    }

    pub(super) fn with_process_wake(mut self, wake: Wake) -> Self {
        self.process_wake = Some(wake);
        self
    }

    fn http_context(&self) -> nextfo_core::operation::OperationContext {
        nextfo_dataplane::windows_helper::scoped_context().unwrap_or_else(|| {
            nextfo_core::operation::OperationContext::setup(self.cancelled.clone())
        })
    }

    fn store(&self) -> Result<&ConfigStore, String> {
        self.store
            .as_ref()
            .ok_or_else(|| "the service config directory could not be secured".to_string())
    }
}

fn outcome_phase(o: &Outcome) -> Option<StartPhase> {
    match o {
        Outcome::Phase1Failed { .. } => Some(StartPhase::GuardPhase1),
        Outcome::FailedBlockKept { step } => match *step {
            "TUN start" => Some(StartPhase::TunStart),
            "plan validation" => Some(StartPhase::PlanValidation),
            "guard phase 2" => Some(StartPhase::GuardPhase2),
            "dataplane liveness" => Some(StartPhase::DataplaneLiveness),
            "DNS setup" => Some(StartPhase::DnsSetup),
            _ => None,
        },
        _ => None,
    }
}

fn outcome_text(o: &Outcome) -> String {
    match o {
        Outcome::Phase1Failed { kept_previous } => format!(
            "guard phase 1 failed; TUN not started{}",
            if *kept_previous {
                " (a previous Nextfo block is still installed)"
            } else {
                ""
            }
        ),
        Outcome::FailedBlockKept { step } => format!("{step} failed"),
        Outcome::RestoreFailedBlockKept => "restoring routes / DNS failed".into(),
        other => format!("{other:?}"),
    }
}

impl SessionHost for WindowsHost {
    fn interrupted_session(&self) -> bool {
        self.run_dir.as_deref().is_some_and(RestoreMarker::pending)
    }

    fn recover_interrupted(&mut self) -> bool {
        let Some(dir) = self.run_dir.as_deref() else {
            return false;
        };
        let _cleanup = nextfo_dataplane::windows_helper::enter_cleanup();
        RestoreMarker::recover(dir, |bytes, writer| {
            if nextfo_dataplane::tun_windows::replay_recovery_authenticated(bytes, writer.clone())
                .is_ok()
            {
                return true;
            }
            // G-3/G-10: replay alone can stay pending forever on split
            // defaults (no create receipt, replay never deletes them).
            // Run the exact-match orphan cleanup, then replay once more
            // so the record can retire. Replay first matters: it
            // restores snapshotted DNS originals, which the orphan
            // reset-to-DHCP would otherwise destroy.
            let _ = nextfo_dataplane::tun_windows::recover_orphaned_tun_state();
            nextfo_dataplane::tun_windows::replay_recovery_authenticated(bytes, writer).is_ok()
        })
        .is_ok()
    }

    fn fatal_tun_evidence(&self, running: &Running) -> Option<crate::audit::TunEvidence> {
        let path = running.steps.fatal_path()?;
        Some(crate::audit::TunEvidence {
            adapter_up: path.adapter_up,
            gateway_address: path.gateway_address,
            lower_split: path.lower_split,
            upper_split: path.upper_split,
        })
    }

    fn health_failure(
        &mut self,
        running: &mut Running,
    ) -> Option<crate::diagnostics::DiagnosticFailure> {
        use crate::diagnostics::{DiagnosticFailure, FailureKind as K, FailureStage as S};
        use nextfo_session::windows::HealthFailure as H;
        let (stage, kind) = match running.steps.check_health().err()? {
            H::Plan => (S::Prepare, K::Failed),
            H::Exited => (S::DataPlane, K::Exited),
            H::ProcessUnknown => (S::DataPlane, K::Unknown),
            H::Tun => (S::Tun, K::Failed),
            H::TunUnknown => (S::Tun, K::Unknown),
            H::Dns => (S::Dns, K::Failed),
        };
        Some(DiagnosticFailure { stage, kind })
    }

    fn passive_running(
        &mut self,
        running: &mut Running,
        owner: &crate::diagnostics::OwnerKey,
        context: &crate::diagnostics::ObservationContext,
    ) -> Option<crate::diagnostics::RunningObservation> {
        use crate::diagnostics as d;
        use nextfo_dataplane::clashrs_sidecar::ChildObservation as C;

        let facts = running.steps.passive_observation();
        Some(d::RunningObservation {
            owner: owner.clone(),
            context: context.clone(),
            tun_cleanup: facts.tun_cleanup,
            dns_cleanup: facts.dns_cleanup,
            process: match facts.child {
                C::NotStarted => d::ProcessObservation::NotStarted,
                C::Running => d::ProcessObservation::Running,
                C::Exited => d::ProcessObservation::Exited,
                C::Unknown => d::ProcessObservation::Unknown,
            },
            tun: if facts.tun_ready && running.session.is_some() {
                d::TunEvidence::RecordedReady
            } else {
                d::TunEvidence::RecordedIncomplete
            },
            dns: if facts.dns_applied {
                d::DnsEvidence::RecordedApplied
            } else {
                d::DnsEvidence::NotApplied
            },
        })
    }
    type Pin = PinnedFile;
    type Running = Running;

    fn read_client_file(
        &mut self,
        path: &str,
        caller_sid: Option<&str>,
    ) -> Result<Vec<u8>, FileRefusal> {
        read_client_file(path, caller_sid, MAX_CLIENT_FILE_BYTES)
    }

    fn default_binary(&self, kind: BinKind) -> Option<String> {
        match kind {
            BinKind::ClashRs => std::env::var("ProgramFiles")
                .ok()
                .map(|pf| format!("{pf}\\Nextfo\\clash-rs.exe")),
        }
    }

    fn pin_binary(&mut self, path: &str, _kind: BinKind) -> Result<PinnedFile, String> {
        self.ensure_registration_finished()?;
        if !nextfo_dataplane::ClashRsSidecar::tun_build_pinned() {
            return Err("TUN requires a SHA-256 pinned embedded Wintun build".into());
        }
        let config = service_config_path();
        let roots = trust_roots(config.to_str().unwrap_or_default())?;
        pin_verified_binary(path, &roots).map_err(|e| e.to_string())
    }

    fn start(&mut self, plan: SessionPlan<PinnedFile>) -> Result<Running, StartFailure<Running>> {
        let wake = self
            .process_wake
            .clone()
            .ok_or_else(|| StartFailure::without_owner("data plane supervision unavailable"))?;
        let _operation = nextfo_dataplane::windows_helper::enter_context(
            nextfo_core::operation::OperationContext::setup(self.cancelled.clone()),
        );
        let run_dir = self.run_dir.clone().ok_or_else(|| {
            StartFailure::without_owner(
                "the service work directory could not be secured; connect refused",
            )
        })?;
        // Canonical first-hop cache location (S-17). The legacy
        // user-profile cache is never read here: a user-writable file
        // must not choose the address the service permits.
        let mut cache = FileHopCache::new(run_dir.join(CACHE_FILE_NAME));
        let mut quiet = |_line: String| {};
        let prepared = prepare_checked(
            PrepareRequest {
                landing: &plan.landing,
                front: plan.front.as_ref(),
                control_socks: SERVICE_CONTROL_SOCKS.into(),
                ticket: plan.ticket,
                revision: plan.revision.clone(),
            },
            &mut cache,
            &RealBlockPresence,
            &mut quiet,
            &mut |_w: String| {},
        )
        .map_err(preparation_failure)?;
        self.ensure_registration_finished()
            .map_err(StartFailure::without_owner)?;
        let store = self.store.clone();
        let sources = plan.sources;
        let revision = plan.revision;
        let source_check = Box::new(move || {
            crate::service_session::verify_plan_sources(&sources, &revision, &mut |source| {
                match source {
                    crate::service_session::ConfigSource::Client { path, caller_sid } => {
                        read_client_file(path, caller_sid.as_deref(), MAX_CLIENT_FILE_BYTES)
                            .map_err(|_| "connection plan source unreadable".to_string())
                    }
                    crate::service_session::ConfigSource::Stored { sid, item } => store
                        .as_ref()
                        .ok_or("connection plan store unavailable")?
                        .read(sid, *item)?
                        .ok_or_else(|| "connection plan source missing".into()),
                }
            })
        });
        let (mut steps, hop, lan, if_index) =
            WindowsTunSteps::new(prepared, PathBuf::from(&plan.clash_bin), source_check);
        let marker = RestoreMarker::begin(&run_dir)
            .map_err(|_| StartFailure::without_owner("network cleanup is unconfirmed"))?;
        let checkpoint = marker.clone();
        // G-31: a refused writer means no durable checkpoints; do not
        // start a session that cannot be recovered after a crash.
        steps
            .set_recovery_writer(std::sync::Arc::new(move |data| checkpoint.checkpoint(data)))
            .map_err(|_| StartFailure::without_owner("network cleanup is unconfirmed"))?;
        steps.set_protected_base(run_dir);
        // Own steps and pins before flow.start can produce any side effect.
        let mut running = Running {
            watch: None,
            marker,
            session: None,
            steps,
            detector: adapter_detector(if_index),
            _pins: plan.pins,
        };
        let mut warns: Vec<String> = Vec::new();
        let result = nextfo_session::start(
            &mut RealGuard,
            &mut running.steps,
            &hop,
            &lan,
            Debouncer::default(),
            &mut quiet,
            &mut |w| warns.push(w),
        );
        match result {
            Ok(session) => {
                running.session = Some(session);
                let observer = running
                    .steps
                    .child_handle()
                    .and_then(|child| ProcessWatch::arm(child, wake).ok());
                let Some(observer) = observer else {
                    // The session already owns a WFP policy and network state.
                    // Never return a working session without its exit observer.
                    let failure = "data plane supervision unavailable";
                    return Err(if self.stop(&mut running).is_ok() {
                        StartFailure::without_owner(failure)
                    } else {
                        StartFailure::with_owner(failure, running)
                    });
                };
                running.watch = Some(observer);
                Ok(running)
            }
            Err(outcome) => {
                let phase = outcome_phase(&outcome);
                let message = match warns.first() {
                    Some(first) => format!("{}: {first}", outcome_text(&outcome)),
                    None => outcome_text(&outcome),
                };
                if running.steps.has_cleanup_resources() || running.marker.clear().is_err() {
                    Err(StartFailure::with_owner(message, running).at_phase(phase))
                } else {
                    Err(StartFailure::without_owner(message).at_phase(phase))
                }
            }
        }
    }

    fn refresh(&mut self, running: &mut Running) -> Result<LanRefresh, String> {
        let _operation = nextfo_dataplane::windows_helper::enter_context(
            nextfo_core::operation::OperationContext::setup(self.cancelled.clone()),
        );
        let session = running
            .session
            .as_mut()
            .ok_or("session cleanup is pending; active refresh is unavailable")?;
        let outcome =
            session.refresh_with_steps(&mut RealGuard, &mut running.detector, &mut running.steps);
        if running.steps.invalidated() {
            return Err("connection plan invalidated; cleanup required and block kept".into());
        }
        match outcome {
            ReapplyOutcome::NotDue | ReapplyOutcome::Unchanged => Ok(LanRefresh::Unchanged),
            ReapplyOutcome::Applied { lan } => Ok(LanRefresh::Applied {
                prefixes: lan.len(),
            }),
            ReapplyOutcome::KeptPrevious { reason } => Err(reason),
        }
    }
    fn plan_invalidated(&self, running: &Running) -> bool {
        running.steps.invalidated()
    }

    fn stop(&mut self, running: &mut Running) -> Result<(), String> {
        drop(running.watch.take());
        let _cleanup = nextfo_dataplane::windows_helper::enter_cleanup();
        let Some(session) = running.session.take() else {
            // A previous stop consumed only the active policy handle.
            // Routes/DNS/profile and binary pins still belong to Running.
            nextfo_session::TunSteps::restore(&mut running.steps)?;
            return running.marker.clear();
        };
        let mut quiet = |_line: String| {};
        let mut warns: Vec<String> = Vec::new();
        // unlock_on_exit = false: unlocking is ServiceCore's job after an
        // authorized disconnect, and never happens on service stop.
        let outcome = nextfo_session::stop(
            session,
            &mut RealGuard,
            &mut running.steps,
            false,
            Ok(()),
            &mut quiet,
            &mut |w| warns.push(w),
        );
        match outcome {
            Outcome::StoppedBlockKept => running.marker.clear(),
            other => Err(outcome_text(&other)),
        }
    }

    fn store_write(&mut self, sid: &str, item: StoreItem, bytes: &[u8]) -> Result<(), String> {
        self.store()?.write(sid, item, bytes)
    }

    fn store_read(&mut self, sid: &str, item: StoreItem) -> Result<Option<Vec<u8>>, String> {
        self.store()?.read(sid, item)
    }

    fn use_node(
        &mut self,
        sid: &str,
        name: &str,
        protocol: &str,
        bytes: &[u8],
    ) -> Result<(), String> {
        let exit = NewExit {
            kind: ExitKind::LinkNode,
            name,
            protocol,
            country: None,
            imported_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
        };
        let store = self.store()?;
        let (id, _) = store.record_exit(sid, exit, bytes)?;
        store.activate_exit(sid, id)
    }
    fn record_exit(
        &mut self,
        sid: &str,
        kind: ExitKind,
        name: &str,
        protocol: &str,
        bytes: &[u8],
    ) -> Result<bool, String> {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        // Only an address literal is looked up: a host name is never resolved
        // for a label.
        let address = landing_from_bytes(bytes)
            .ok()
            .and_then(|file| file.landing.server.parse::<std::net::IpAddr>().ok());
        let country = address.and_then(|ip| geo_table::installed()?.lookup(ip));
        let exit = NewExit {
            kind,
            name,
            protocol,
            country,
            imported_at: now.map_or(0, |d| d.as_secs()),
        };
        self.store()?
            .record_exit(sid, exit, bytes)
            .map(|(_, added)| added)
    }

    fn listed_exit_bytes(
        &mut self,
        sid: &str,
        id: ExitId,
    ) -> Option<nextfo_core::secret::SecretBytes> {
        let store = self.store().ok()?;
        let (list, _) = store.list_exits(sid).ok()?;
        if !list.entries().iter().any(|e| e.id == id) {
            return None;
        }
        store
            .read_exit_blob(sid, id)
            .ok()?
            .map(nextfo_core::secret::SecretBytes::from)
    }
    fn list_exits(&mut self, sid: &str) -> Result<(ExitList, Option<ExitId>), String> {
        self.store()?.list_exits(sid)
    }

    fn remove_exit(&mut self, sid: &str, id: ExitId) -> Result<(), String> {
        self.store()?.remove_exit(sid, id)
    }

    fn activate_exit(&mut self, sid: &str, id: ExitId) -> Result<(), String> {
        self.store()?.activate_exit(sid, id)
    }

    fn store_subscription(
        &mut self,
        sid: &str,
        copy: &[u8],
        new_url: Option<&[u8]>,
    ) -> Result<(), String> {
        self.store()?.write_subscription(sid, copy, new_url)
    }

    fn front_port_context(&self) -> Option<nextfo_core::operation::OperationContext> {
        self.ensure_registration_finished().ok()?;
        Some(nextfo_core::operation::OperationContext::with_budget(
            std::time::Duration::from_secs(3),
            self.cancelled.clone(),
        ))
    }

    fn front_port_lookup(
        &mut self,
        host: &str,
        context: &nextfo_core::operation::OperationContext,
    ) -> Option<Vec<std::net::IpAddr>> {
        nextfo_dataplane::windows_dns::resolve_with_context(host, context).ok()
    }

    fn front_port_dial(
        &mut self,
        target: std::net::SocketAddr,
        timeout: std::time::Duration,
    ) -> Option<bool> {
        match std::net::TcpStream::connect_timeout(&target, timeout) {
            Ok(stream) => {
                drop(stream);
                Some(true)
            }
            Err(_) => Some(false),
        }
    }

    fn subscription_context(
        &self,
        running: &Running,
    ) -> Option<nextfo_core::operation::OperationContext> {
        while_running(self.http_context(), running.steps.child_handle())
    }

    fn http_get(&mut self, url: &str, max_bytes: usize) -> Result<Vec<u8>, FetchError> {
        let context = self.http_context();
        if context.is_cleanup() {
            return Err(FetchError::Network);
        }
        let _scope = nextfo_dataplane::windows_helper::enter_context(context.clone());
        super::winhttp::get_with_context(url, max_bytes, &context)
    }

    fn landing_for_probe(&mut self, running: &Running, _: &str) -> Vec<std::net::IpAddr> {
        running.steps.pinned_landing().into_iter().collect()
    }

    fn active_probe_context(
        &mut self,
        running: &Running,
    ) -> Option<nextfo_core::operation::OperationContext> {
        let parent = nextfo_core::operation::OperationContext::with_budget(
            nextfo_core::operation::PROBE_BUDGET,
            self.cancelled.clone(),
        );
        while_running(parent, running.steps.child_handle())
    }

    fn first_hop_cache_present(&mut self) -> Option<bool> {
        let dir = self.run_dir.as_ref()?;
        // S-17 convergence: canonical counts only as a real regular
        // file in the secured run directory; a planted link must not
        // read as converged (G-14 trust boundary).
        let path = dir.join(CACHE_FILE_NAME);
        Some(
            std::fs::symlink_metadata(&path)
                .map(|m| m.is_file() && !m.file_type().is_symlink())
                .unwrap_or(false),
        )
    }
}

#[cfg(test)]
mod operation_tests {
    use super::*;
    #[test]
    fn registration_gate_is_closed_until_settled_and_cannot_override_stop() {
        use std::sync::{
            atomic::{AtomicBool, Ordering},
            Arc,
        };
        let stop = super::super::pipe::StopSignal::new().unwrap();
        let done = Arc::new(AtomicBool::new(false));
        let host = WindowsHost::new(None)
            .with_stop(stop.clone())
            .with_registration(done.clone());
        assert!(host.ensure_registration_finished().is_err());
        done.store(true, Ordering::Release);
        assert!(host.ensure_registration_finished().is_ok());
        stop.request();
        done.store(true, Ordering::Release);
        assert!(host.ensure_registration_finished().is_err());
    }

    #[test]
    fn http_scope_reuses_probe_and_subscription_inherits_stop() {
        use nextfo_core::operation::{OperationContext, OperationFailure, PROBE_BUDGET};
        let stop = super::super::pipe::StopSignal::new().unwrap();
        let host = WindowsHost::new(None).with_stop(stop.clone());
        {
            let probe = OperationContext::with_budget(PROBE_BUDGET, std::sync::Arc::new(|| false));
            let _scope = nextfo_dataplane::windows_helper::enter_context(probe.clone());
            assert_eq!(host.http_context().deadline(), probe.deadline());
        }
        let subscription = host.http_context();
        assert!(subscription.remaining().unwrap() > std::time::Duration::from_secs(119));
        stop.request();
        assert_eq!(subscription.remaining(), Err(OperationFailure::Cancelled));
        let _scope = nextfo_dataplane::windows_helper::enter_cleanup();
        assert!(host.http_context().is_cleanup());
    }
    #[test]
    fn emergency_interrupt_does_not_cancel_cleanup_or_future_setup() {
        use std::sync::{atomic::Ordering, Arc};
        let control = Arc::new(crate::server::Control::new());
        let host = WindowsHost::new(None).with_control(control.clone());
        control.cancellation().store(true, Ordering::Release);
        assert!(host.ensure_registration_finished().is_err());
        assert!(nextfo_core::operation::OperationContext::cleanup()
            .remaining()
            .is_ok());
        control.cancellation().store(false, Ordering::Release);
        assert!(host.ensure_registration_finished().is_ok());
    }

    #[test]
    fn host_stop_signal_cancels_setup_but_not_recovery_budget() {
        let stop = super::super::pipe::StopSignal::new().unwrap();
        let host = WindowsHost::new(None).with_stop(stop.clone());
        let setup = nextfo_core::operation::OperationContext::setup(host.cancelled.clone());
        assert!(setup.remaining().is_ok());
        stop.request();
        assert_eq!(
            setup.remaining(),
            Err(nextfo_core::operation::OperationFailure::Cancelled)
        );
        assert!(nextfo_core::operation::OperationContext::cleanup()
            .remaining()
            .is_ok());
    }
}

#[cfg(test)]
mod startup_phase_tests {
    use super::*;

    #[test]
    fn foreign_tunnel_category_drops_route_details() {
        let err = preparation_failure(PreparationError::Route(
            nextfo_dataplane::tun_windows::TunSessionError::OtherTunOwnsDefault(
                "Private 0.0.0.0/0".into(),
            ),
        ));
        assert_eq!(err.phase, Some(StartPhase::OtherTunnel));
        assert_eq!(err.message, "default route conflict");
    }

    #[test]
    fn known_outcomes_only() {
        assert_eq!(
            outcome_phase(&Outcome::Phase1Failed {
                kept_previous: false
            }),
            Some(StartPhase::GuardPhase1)
        );
        for (step, phase) in [
            ("TUN start", StartPhase::TunStart),
            ("plan validation", StartPhase::PlanValidation),
            ("guard phase 2", StartPhase::GuardPhase2),
            ("dataplane liveness", StartPhase::DataplaneLiveness),
            ("DNS setup", StartPhase::DnsSetup),
        ] {
            assert_eq!(
                outcome_phase(&Outcome::FailedBlockKept { step }),
                Some(phase)
            );
        }
        assert_eq!(
            outcome_phase(&Outcome::FailedBlockKept { step: "unknown" }),
            None
        );
        assert_eq!(outcome_phase(&Outcome::RestoreFailedBlockKept), None);
    }
}
