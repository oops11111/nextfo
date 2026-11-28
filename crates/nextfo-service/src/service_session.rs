//! Service-side connect sessions (M5 PR-d2), platform-independent.
//!
//! [`ServiceSession`] is the real [`SessionBackend`] of the NextfoGuard
//! service. It turns a `connect` request (references only: absolute paths
//! plus a front id / name) into a session plan and hands it to a
//! [`SessionHost`]; the Windows host runs the shared `nextfo-session` flow
//! (the same code as `nextfo-cli connect --tun --guard`).
//!
//! Order on `connect`:
//!
//! 1. selector sanity (`sub_file` ⇔ front id / name), before any file is
//!    opened;
//! 2. the exit file and the subscription file are read through
//!    [`SessionHost::read_client_file`] for the **caller's SID** (owner must be
//!    the caller or Administrators, no reparse point; see
//!    [`crate::fs_trust`]);
//! 3. the landing must be connect-ready; the front is picked with the shared
//!    `nextfo_session::front` rules;
//! 4. clash-rs and wintun.dll are pinned and verified
//!    ([`SessionHost::pin_binary`]: admin-only location and ACL, pinned with
//!    read-only sharing until the session ends);
//! 5. [`SessionHost::start`] runs phase 1 → TUN / routes → phase 2 → DNS.
//!
//! Errors returned to the client never carry node information: parse and
//! selection errors are replaced by fixed texts, and host errors are passed
//! through [`redact`] (node names / servers / ids and anything IP-like are
//! withheld).
//!
//! `disconnect` restores TUN / routes / DNS through the host and never
//! unlocks: removing the block for `unlock_on_exit` is done by
//! [`crate::core::ServiceCore`] after an authorized disconnect, and never on
//! service stop or crash.

use nextfo_core::{LandingConfig, ProxyNode};

use crate::authz::CallerIdentity;
use crate::core::{LanRefresh, SessionBackend, SessionError};
use crate::fs_trust::FileRefusal;
use crate::protocol::ConnectParams;

/// Which binary a path is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinKind {
    /// The clash-rs executable.
    ClashRs,
    /// wintun.dll.
    Wintun,
}

/// What the host gets to start a session.
pub struct SessionPlan<P> {
    /// Landing (connect-ready).
    pub landing: LandingConfig,
    /// Optional front hop.
    pub front: Option<ProxyNode>,
    /// Verified clash-rs path.
    pub clash_bin: String,
    /// Verified wintun.dll path.
    pub wintun_dll: String,
    /// Pins of both binaries; the host keeps them until the session ends.
    pub pins: Vec<P>,
}

/// Host operations (real: `windows::session_host::WindowsHost`).
pub trait SessionHost {
    /// A pinned, verified binary.
    type Pin;
    /// A running session.
    type Running;
    /// Reads a client file for `caller_sid` ([`crate::fs_trust`] rules).
    fn read_client_file(
        &mut self,
        path: &str,
        caller_sid: Option<&str>,
    ) -> Result<Vec<u8>, FileRefusal>;
    /// Default path of a binary when the request names none.
    fn default_binary(&self, kind: BinKind) -> Option<String>;
    /// Pins and verifies a binary. Error texts carry no path.
    fn pin_binary(&mut self, path: &str, kind: BinKind) -> Result<Self::Pin, String>;
    /// Starts the guarded session (phase 1 → TUN → phase 2 → DNS). On error
    /// TUN / routes / DNS are restored and any block stays.
    fn start(&mut self, plan: SessionPlan<Self::Pin>) -> Result<Self::Running, String>;
    /// Re-detects the LAN and re-applies in one transaction.
    fn refresh(&mut self, running: &mut Self::Running) -> Result<LanRefresh, String>;
    /// Restores TUN / routes / DNS. Never unlocks.
    fn stop(&mut self, running: Self::Running) -> Result<(), String>;
}

/// Replaces `msg` with a fixed text if it mentions any of `secrets` or
/// anything IP-like.
pub fn redact(msg: &str, secrets: &[String]) -> String {
    let leaks = secrets
        .iter()
        .filter(|s| s.len() >= 3)
        .any(|s| msg.to_ascii_lowercase().contains(&s.to_ascii_lowercase()))
        || crate::audit::contains_ip_like(msg);
    if leaks {
        "details withheld (they mention node information)".into()
    } else {
        msg.to_string()
    }
}

fn node_strings(landing: &LandingConfig, front: Option<&ProxyNode>) -> Vec<String> {
    let mut v = vec![landing.name.clone(), landing.server.clone()];
    if let Some(f) = front {
        v.push(f.name.clone());
        v.push(f.server.clone());
        v.push(f.id.as_str().to_string());
    }
    v
}

fn failed(msg: impl Into<String>) -> SessionError {
    SessionError::Failed(msg.into())
}

/// Path of `wintun.dll` next to `clash_bin`.
pub fn wintun_next_to(clash_bin: &str) -> Option<String> {
    let cut = clash_bin.rfind(['\\', '/'])?;
    Some(format!("{}\\wintun.dll", &clash_bin[..cut]))
}

/// The service's session backend.
pub struct ServiceSession<H: SessionHost> {
    host: H,
    running: Option<(H::Running, Vec<String>)>,
}

impl<H: SessionHost> ServiceSession<H> {
    /// A backend over `host`, no session.
    pub fn new(host: H) -> Self {
        Self {
            host,
            running: None,
        }
    }

    /// Whether a session runs.
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The host (tests inspect fakes).
    pub fn host(&self) -> &H {
        &self.host
    }

    fn plan(
        &mut self,
        params: &ConnectParams,
        caller: Option<&CallerIdentity>,
    ) -> Result<SessionPlan<H::Pin>, SessionError> {
        let has_selector = params.front_id.is_some() || params.front_name.is_some();
        match (&params.sub_file, has_selector) {
            (None, true) => return Err(failed("front id / name require a subscription file")),
            (Some(_), false) => {
                return Err(failed(
                    "a subscription file needs a front id or name; refusing a single-hop session",
                ))
            }
            _ => {}
        }
        let sid = caller.map(|c| c.sid.as_str());
        let exit = self
            .host
            .read_client_file(&params.exit_file, sid)
            .map_err(|e| failed(format!("exit file refused: {e}")))?;
        let file = nextfo_exitfile::parse_bytes(&exit)
            .map_err(|_| failed("exit file could not be parsed (details withheld)"))?;
        if !file.landing.enabled_for_connect() {
            return Err(failed(
                "the landing is parsed only and not enabled for connect",
            ));
        }
        let front = match &params.sub_file {
            None => None,
            Some(path) => {
                let bytes = self
                    .host
                    .read_client_file(path, sid)
                    .map_err(|e| failed(format!("subscription file refused: {e}")))?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| failed("subscription file is not UTF-8"))?;
                let parsed = nextfo_sub::parse_subscription(&text).map_err(|_| {
                    failed("subscription file could not be parsed (details withheld)")
                })?;
                let node = nextfo_session::front::pick_front(
                    &parsed,
                    params.front_id.as_deref(),
                    params.front_name.as_deref(),
                )
                .map_err(|e| failed(e.redacted()))?;
                Some(node)
            }
        };
        let clash_bin = match &params.clash_bin {
            Some(p) => p.clone(),
            None => self
                .host
                .default_binary(BinKind::ClashRs)
                .ok_or_else(|| failed("no clash-rs binary configured for the service"))?,
        };
        let wintun_dll = match &params.wintun_dll {
            Some(p) => p.clone(),
            None => wintun_next_to(&clash_bin)
                .ok_or_else(|| failed("no wintun.dll configured for the service"))?,
        };
        let clash_pin = self
            .host
            .pin_binary(&clash_bin, BinKind::ClashRs)
            .map_err(failed)?;
        let wintun_pin = self
            .host
            .pin_binary(&wintun_dll, BinKind::Wintun)
            .map_err(failed)?;
        Ok(SessionPlan {
            landing: file.landing,
            front,
            clash_bin,
            wintun_dll,
            pins: vec![clash_pin, wintun_pin],
        })
    }
}

impl<H: SessionHost> SessionBackend for ServiceSession<H> {
    fn connect(
        &mut self,
        params: &ConnectParams,
        caller: Option<&CallerIdentity>,
    ) -> Result<(), SessionError> {
        if self.running.is_some() {
            return Err(failed("a session is already running"));
        }
        let plan = self.plan(params, caller)?;
        let secrets = node_strings(&plan.landing, plan.front.as_ref());
        match self.host.start(plan) {
            Ok(r) => {
                self.running = Some((r, secrets));
                Ok(())
            }
            Err(e) => Err(failed(format!(
                "session start failed: {}; TUN / routes / DNS restored, any Nextfo block stays",
                redact(&e, &secrets)
            ))),
        }
    }

    fn disconnect(&mut self) -> Result<(), SessionError> {
        let Some((running, secrets)) = self.running.take() else {
            return Ok(());
        };
        self.host.stop(running).map_err(|e| {
            failed(format!(
                "session stopped with errors: {}; the Nextfo block stays",
                redact(&e, &secrets)
            ))
        })
    }

    fn refresh_lan(&mut self) -> Result<LanRefresh, SessionError> {
        let Some((running, secrets)) = self.running.as_mut() else {
            return Ok(LanRefresh::Unchanged);
        };
        self.host
            .refresh(running)
            .map_err(|e| failed(redact(&e, secrets)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::authz::fakes::{elevated_admin, standard_user};
    use std::collections::BTreeMap;

    const EXIT: &str = include_str!("../../../fixtures/exit/vless-reality-vision.yaml");
    const HY2: &str = include_str!("../../../fixtures/exit/hysteria2.yaml");
    const SUB: &str = include_str!("../../../fixtures/sub/clash-ss-plugin.yaml");

    #[derive(Default)]
    struct FakeHost {
        files: BTreeMap<String, (String, Vec<u8>)>,
        log: Vec<String>,
        refuse_bin: Option<BinKind>,
        start_error: Option<String>,
        stop_error: Option<String>,
        refresh_result: Option<Result<LanRefresh, String>>,
        started: Vec<(String, Option<String>, String, String, usize)>,
        live_pins: std::rc::Rc<std::cell::Cell<usize>>,
    }

    struct Pin(std::rc::Rc<std::cell::Cell<usize>>);
    impl Drop for Pin {
        fn drop(&mut self) {
            self.0.set(self.0.get() - 1);
        }
    }

    struct Running {
        _pins: Vec<Pin>,
    }

    impl SessionHost for FakeHost {
        type Pin = Pin;
        type Running = Running;
        fn read_client_file(
            &mut self,
            path: &str,
            caller_sid: Option<&str>,
        ) -> Result<Vec<u8>, FileRefusal> {
            self.log.push(format!("read {path}"));
            let (owner, body) = self.files.get(path).ok_or(FileRefusal::Unreadable)?;
            let facts = crate::fs_trust::ObjectFacts {
                owner_sid: owner.clone(),
                size: body.len() as u64,
                ..Default::default()
            };
            crate::fs_trust::check_client_file(&facts, caller_sid, 1 << 20)?;
            Ok(body.clone())
        }
        fn default_binary(&self, kind: BinKind) -> Option<String> {
            (kind == BinKind::ClashRs).then(|| r"C:\Program Files\Nextfo\clash-rs.exe".into())
        }
        fn pin_binary(&mut self, path: &str, kind: BinKind) -> Result<Pin, String> {
            self.log.push(format!("pin {path}"));
            if self.refuse_bin == Some(kind) {
                return Err(crate::fs_trust::BinRefusal::NotInTrustedLocation.to_string());
            }
            self.live_pins.set(self.live_pins.get() + 1);
            Ok(Pin(std::rc::Rc::clone(&self.live_pins)))
        }
        fn start(&mut self, plan: SessionPlan<Pin>) -> Result<Running, String> {
            self.log.push("start".into());
            self.started.push((
                plan.landing.name.clone(),
                plan.front.as_ref().map(|f| f.name.clone()),
                plan.clash_bin.clone(),
                plan.wintun_dll.clone(),
                plan.pins.len(),
            ));
            if let Some(e) = &self.start_error {
                return Err(e.clone());
            }
            Ok(Running { _pins: plan.pins })
        }
        fn refresh(&mut self, _r: &mut Running) -> Result<LanRefresh, String> {
            self.log.push("refresh".into());
            self.refresh_result
                .clone()
                .unwrap_or(Ok(LanRefresh::Unchanged))
        }
        fn stop(&mut self, r: Running) -> Result<(), String> {
            self.log.push("stop".into());
            drop(r);
            match &self.stop_error {
                Some(e) => Err(e.clone()),
                None => Ok(()),
            }
        }
    }

    const EXIT_PATH: &str = r"C:\Users\me\nextfo\exit.yaml";
    const SUB_PATH: &str = r"C:\Users\me\nextfo\sub.yaml";

    fn host_for(owner: &str) -> FakeHost {
        let mut h = FakeHost::default();
        h.files
            .insert(EXIT_PATH.into(), (owner.into(), EXIT.as_bytes().to_vec()));
        h.files
            .insert(SUB_PATH.into(), (owner.into(), SUB.as_bytes().to_vec()));
        h
    }

    fn params() -> ConnectParams {
        ConnectParams {
            exit_file: EXIT_PATH.into(),
            sub_file: None,
            front_id: None,
            front_name: None,
            unlock_on_exit: false,
            clash_bin: None,
            wintun_dll: None,
        }
    }

    #[test]
    fn single_hop_connect_reads_as_caller_pins_both_binaries_and_starts() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        s.connect(&params(), Some(&user)).unwrap();
        assert!(s.is_running());
        let h = s.host();
        assert_eq!(
            h.log,
            vec![
                format!("read {EXIT_PATH}"),
                r"pin C:\Program Files\Nextfo\clash-rs.exe".to_string(),
                r"pin C:\Program Files\Nextfo\wintun.dll".to_string(),
                "start".to_string(),
            ]
        );
        let (landing, front, bin, dll, pins) = &h.started[0];
        assert_eq!(landing, "my-vps");
        assert!(front.is_none());
        assert_eq!(bin, r"C:\Program Files\Nextfo\clash-rs.exe");
        assert_eq!(dll, r"C:\Program Files\Nextfo\wintun.dll");
        assert_eq!(*pins, 2);
        // Pins are held while the session runs, released after stop.
        assert_eq!(h.live_pins.get(), 2);
        s.disconnect().unwrap();
        assert!(!s.is_running());
        assert_eq!(s.host().live_pins.get(), 0);
        assert_eq!(s.host().log.last().unwrap(), "stop");
    }

    #[test]
    fn two_hop_connect_picks_the_front_from_the_callers_subscription() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        let p = ConnectParams {
            sub_file: Some(SUB_PATH.into()),
            front_name: Some("ss-plain".into()),
            clash_bin: Some(r"D:\Tools\clash-rs.exe".into()),
            ..params()
        };
        s.connect(&p, Some(&user)).unwrap();
        let (_, front, bin, dll, _) = &s.host().started[0];
        assert_eq!(front.as_deref(), Some("ss-plain"));
        assert_eq!(bin, r"D:\Tools\clash-rs.exe");
        assert_eq!(dll, r"D:\Tools\wintun.dll");
    }

    #[test]
    fn files_owned_by_someone_else_are_refused_before_any_binary_or_start() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&elevated_admin().sid));
        let e = s.connect(&params(), Some(&user)).unwrap_err();
        let SessionError::Failed(m) = e else { panic!() };
        assert!(m.contains("owned by the requesting user"), "{m}");
        assert!(!m.contains("exit.yaml") && !m.contains("Users"), "{m}");
        assert!(s.host().started.is_empty());
        assert!(!s.host().log.iter().any(|l| l.starts_with("pin")));
        assert!(!s.is_running());
    }

    #[test]
    fn administrators_owned_files_are_accepted_for_any_caller() {
        let mut s = ServiceSession::new(host_for(crate::fs_trust::SID_ADMINISTRATORS));
        s.connect(&params(), Some(&standard_user())).unwrap();
        assert!(s.is_running());
    }

    #[test]
    fn selector_rules_are_checked_before_files_are_read() {
        let user = standard_user();
        let mut s = ServiceSession::new(host_for(&user.sid));
        for p in [
            ConnectParams {
                front_name: Some("ss-plain".into()),
                ..params()
            },
            ConnectParams {
                sub_file: Some(SUB_PATH.into()),
                ..params()
            },
        ] {
            assert!(s.connect(&p, Some(&user)).is_err());
        }
        assert!(s.host().log.is_empty());
    }

    #[test]
    fn errors_never_carry_node_information() {
        let user = standard_user();
        // Unknown front name: the text does not echo it.
        let mut s = ServiceSession::new(host_for(&user.sid));
        let p = ConnectParams {
            sub_file: Some(SUB_PATH.into()),
            front_name: Some("front-example.com".into()),
            ..params()
        };
        let SessionError::Failed(m) = s.connect(&p, Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("front-example.com"), "{m}");
        // Host error mentioning the landing server / an address is withheld.
        let mut h = host_for(&user.sid);
        h.start_error = Some("route to 203.0.113.10 failed".into());
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("203.0.113"), "{m}");
        assert!(m.contains("withheld") && m.contains("block stays"), "{m}");
        assert!(!s.is_running());
        // Pins are released when start fails.
        assert_eq!(s.host().live_pins.get(), 0);
        // A parse-only landing: fixed text.
        let mut h = host_for(&user.sid);
        h.files.insert(
            EXIT_PATH.into(),
            (user.sid.clone(), HY2.as_bytes().to_vec()),
        );
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(m.contains("not enabled for connect"), "{m}");
        // Garbage exit file: fixed text.
        let mut h = host_for(&user.sid);
        h.files.insert(
            EXIT_PATH.into(),
            (user.sid.clone(), b"server: 203.0.113.99\n".to_vec()),
        );
        let mut s = ServiceSession::new(h);
        let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("203.0.113"), "{m}");
    }

    #[test]
    fn untrusted_binary_refuses_before_start() {
        let user = standard_user();
        for kind in [BinKind::ClashRs, BinKind::Wintun] {
            let mut h = host_for(&user.sid);
            h.refuse_bin = Some(kind);
            let mut s = ServiceSession::new(h);
            let SessionError::Failed(m) = s.connect(&params(), Some(&user)).unwrap_err() else {
                panic!()
            };
            assert!(m.contains("Program Files"), "{m}");
            assert!(s.host().started.is_empty());
            assert_eq!(s.host().live_pins.get(), 0);
        }
    }

    #[test]
    fn refresh_and_disconnect_semantics() {
        let user = standard_user();
        let mut h = host_for(&user.sid);
        h.refresh_result = Some(Ok(LanRefresh::Applied { prefixes: 2 }));
        let mut s = ServiceSession::new(h);
        // No session: refresh is a no-op, disconnect is Ok.
        assert_eq!(s.refresh_lan(), Ok(LanRefresh::Unchanged));
        assert_eq!(s.disconnect(), Ok(()));
        assert!(s.host().log.is_empty());
        s.connect(&params(), Some(&user)).unwrap();
        assert_eq!(s.refresh_lan(), Ok(LanRefresh::Applied { prefixes: 2 }));
        assert!(
            s.connect(&params(), Some(&user)).is_err(),
            "one session at a time"
        );
        s.disconnect().unwrap();
        // Stop errors are reported (redacted) and the session is gone.
        let mut h = host_for(&user.sid);
        h.stop_error = Some("restore of 192.168.50.1 failed".into());
        let mut s = ServiceSession::new(h);
        s.connect(&params(), Some(&user)).unwrap();
        let SessionError::Failed(m) = s.disconnect().unwrap_err() else {
            panic!()
        };
        assert!(!m.contains("192.168"), "{m}");
        assert!(!s.is_running());
    }

    #[test]
    fn wintun_default_is_next_to_clash_rs() {
        assert_eq!(
            wintun_next_to(r"C:\Program Files\Nextfo\clash-rs.exe").as_deref(),
            Some(r"C:\Program Files\Nextfo\wintun.dll")
        );
        assert_eq!(wintun_next_to("clash-rs.exe"), None);
    }

    #[test]
    fn redact_rules() {
        let secrets = vec!["my-vps".to_string(), "example.com".to_string()];
        assert_eq!(
            redact("guard phase 1 failed", &secrets),
            "guard phase 1 failed"
        );
        assert!(redact("MY-VPS unreachable", &secrets).contains("withheld"));
        assert!(redact("sni example.com", &secrets).contains("withheld"));
        assert!(redact("addr 2001:db8::1", &secrets).contains("withheld"));
    }
}
