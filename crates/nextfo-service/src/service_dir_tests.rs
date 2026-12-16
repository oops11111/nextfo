use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Good,
    Drift,
    Link,
    CheckError,
    WriteError,
    BadReadback,
    Changed,
}

#[derive(Default)]
struct Fake {
    nodes: BTreeMap<PathBuf, (bool, State)>,
    race: Option<State>,
    scans: Vec<PathBuf>,
    checks: Vec<PathBuf>,
    writes: Vec<PathBuf>,
    creates: Vec<PathBuf>,
    fail_scan: Option<PathBuf>,
}

const ROOT: &str = "Nextfo";

impl Fake {
    fn healthy() -> Self {
        let mut f = Self::default();
        for name in [ROOT, "Nextfo/logs", "Nextfo/run", "Nextfo/config"] {
            f.add(name, true, State::Good);
        }
        f
    }
    fn add(&mut self, name: &str, dir: bool, state: State) {
        self.nodes.insert(name.into(), (dir, state));
    }
    fn run(&mut self) -> [bool; 3] {
        setup(Ok(self), Path::new(ROOT)).map(|result| matches!(result, LogSetup::Enabled(_)))
    }
}

impl Ops for &mut Fake {
    type Pin = PathBuf;
    type Entries = std::vec::IntoIter<Result<(PathBuf, bool), Refusal>>;
    fn open(&mut self, p: &Path, dir: bool, _: bool) -> Result<Option<PathBuf>, Refusal> {
        match self.nodes.get(p) {
            None => Ok(None),
            Some((_, State::Link)) => Err(Refusal::ReparsePoint),
            Some((kind, _)) if *kind != dir => Err(Refusal::NotADirectory),
            Some(_) => Ok(Some(p.into())),
        }
    }
    fn create(&mut self, p: &Path) -> Result<(), Refusal> {
        self.creates.push(p.into());
        let state = self.race.take().unwrap_or(State::Good);
        self.nodes.insert(p.into(), (true, state));
        Ok(())
    }
    fn is_already_secured(&mut self, p: &PathBuf) -> Result<bool, Refusal> {
        self.checks.push(p.clone());
        match self.nodes[p].1 {
            State::CheckError => Err(Refusal::ProbeFailed),
            State::Good => Ok(true),
            _ => Ok(false),
        }
    }
    fn reset(&mut self, p: &PathBuf) -> Result<(), Refusal> {
        self.writes.push(p.clone());
        let state = &mut self.nodes.get_mut(p).unwrap().1;
        match *state {
            State::WriteError => return Err(Refusal::ResetFailed),
            State::Changed => *state = State::CheckError,
            State::BadReadback => {}
            State::Drift => *state = State::Good,
            _ => panic!("unexpected write"),
        }
        Ok(())
    }
    fn scan(&mut self, p: &Path) -> Result<Self::Entries, Refusal> {
        self.scans.push(p.into());
        if self.fail_scan.as_deref() == Some(p) {
            return Err(Refusal::ProbeFailed);
        }
        Ok(self
            .nodes
            .iter()
            .filter(|(name, _)| name.parent() == Some(p))
            .map(|(name, (dir, _))| Ok((name.clone(), *dir)))
            .collect::<Vec<_>>()
            .into_iter())
    }
}

#[test]
fn new_and_existing_secure_trees_have_four_checks_and_zero_resets() {
    for fresh in [true, false] {
        let mut f = if fresh {
            Fake::default()
        } else {
            Fake::healthy()
        };
        assert_eq!(f.run(), [true; 3]);
        assert_eq!(f.creates.len(), if fresh { 4 } else { 0 });
        assert_eq!(f.checks.len(), 4);
        assert_eq!(
            f.checks
                .iter()
                .filter(|p| p.as_path() == Path::new(ROOT))
                .count(),
            1
        );
        assert_eq!(f.scans.len(), 3);
        assert!(f.writes.is_empty());
    }
}

#[test]
fn drift_and_old_audit_files_are_repaired_once_then_read_back() {
    let mut f = Fake::healthy();
    f.add(ROOT, true, State::Drift);
    f.add("Nextfo/logs/audit.log", false, State::Good);
    f.add("Nextfo/logs/AUDIT.LOG.1", false, State::Drift);
    assert_eq!(f.run(), [true; 3]);
    assert_eq!(
        f.writes,
        [
            PathBuf::from(ROOT),
            PathBuf::from("Nextfo/logs/AUDIT.LOG.1")
        ]
    );
    assert_eq!(f.checks.len(), 8);
    assert_eq!(f.run(), [true; 3]);
    assert_eq!(f.writes.len(), 2);
}

#[test]
fn create_race_reopens_and_rechecks_winner() {
    for state in [State::Good, State::Drift, State::Link] {
        let mut f = Fake::healthy();
        f.nodes.remove(Path::new("Nextfo/run"));
        f.race = Some(state);
        assert_eq!(f.run(), [true, state != State::Link, true]);
        assert_eq!(f.writes.len(), usize::from(state == State::Drift));
    }
}

#[test]
fn failures_are_independent_and_root_failure_blocks_every_subtree() {
    for state in [
        State::Link,
        State::CheckError,
        State::WriteError,
        State::BadReadback,
        State::Changed,
    ] {
        for (name, result) in [
            (ROOT, [false; 3]),
            ("Nextfo/logs", [false, true, true]),
            ("Nextfo/run", [true, false, true]),
            ("Nextfo/config", [true, true, false]),
        ] {
            let mut f = Fake::healthy();
            f.add(name, true, state);
            assert_eq!(f.run(), result);
            if state == State::Link {
                assert!(f.writes.is_empty());
            }
        }
    }
    let mut f = Fake::healthy();
    f.fail_scan = Some("Nextfo/logs".into());
    assert_eq!(f.run(), [false, true, true]);
    let [logs, _, _] = setup(Ok(&mut f), Path::new(ROOT));
    assert!(crate::logdir_policy::sink_for(&logs).degraded());
}

#[test]
fn reparse_and_unproven_descendants_never_receive_a_broader_acl() {
    for state in [State::Link, State::Drift, State::Good] {
        let mut f = Fake::healthy();
        f.add("Nextfo/config/sid", true, State::Good);
        f.add("Nextfo/config/sid/landing", false, state);
        f.add("Nextfo/run/cached", false, state);
        f.add("Nextfo/logs/audit.log", false, State::Link);
        assert_eq!(f.run(), [false, state == State::Good, state == State::Good]);
        assert!(f.writes.is_empty());
    }
}

#[test]
fn refused_root_keeps_only_authorized_emergency_unlock_available() {
    use crate::authz::fakes::{elevated_admin, standard_user};
    use crate::core::{
        fakes::{FakeGuard, FakeSession},
        Connection, ServiceCore,
    };
    use crate::protocol::{Request, RequestLine, Response, PROTOCOL_VERSION, UNLOCK_CONFIRM};
    let [logs, run, config] = setup::<&mut Fake>(Err(Refusal::ProbeFailed), Path::new(ROOT));
    assert!(matches!(run, LogSetup::Disabled(_)));
    assert!(matches!(config, LogSetup::Disabled(_)));
    let mut core = ServiceCore::new(
        FakeGuard {
            installed: true,
            ..Default::default()
        },
        FakeSession::default(),
    )
    .with_audit_box(crate::logdir_policy::sink_for(&logs));
    assert!(core.audit_degraded());
    for (caller, allowed) in [(standard_user(), false), (elevated_admin(), true)] {
        let mut conn = Connection::with_caller(Some(caller));
        core.handle(
            &mut conn,
            RequestLine::new(
                1,
                Request::Hello {
                    version: PROTOCOL_VERSION,
                    client: "fixture".into(),
                },
            ),
        );
        assert!(conn.greeted());
        let reply = core.handle(
            &mut conn,
            RequestLine::new(
                2,
                Request::Unlock {
                    confirm: UNLOCK_CONFIRM.into(),
                },
            ),
        );
        assert_eq!(
            matches!(
                reply.line.result,
                Some(Response::Unlocked {
                    was_noop: false,
                    ..
                })
            ),
            allowed
        );
    }
}

#[cfg(windows)]
#[test]
fn unavailable_config_refuses_reads_and_writes_without_filesystem_access() {
    use crate::service_session::{SessionHost, StoreItem};
    let mut host = crate::windows::session_host::WindowsHost::new(None).with_store(None);
    let sid = "S-1-5-21-1-2-3-1001";
    assert!(host.store_read(sid, StoreItem::Landing).is_err());
    assert!(host.store_write(sid, StoreItem::Landing, b"test").is_err());
    assert!(host.store_subscription(sid, b"test", None).is_err());
}
