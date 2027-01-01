//! The pipe threads own authentication and framing. Only the serialized
//! owner can touch network state. A receipt never implies a successful change.
use super::*;
use crate::core::Reply;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lane {
    Normal,
    Status,
    Emergency,
}

pub(super) struct Dispatch<'a, G, S, C> {
    pub core: &'a Mutex<ServiceCore<G, S>>,
    pub conn: &'a mut Connection,
    pub lane: Lane,
    pub stopping: &'a C,
}
// A disconnect may wait briefly for a passive sample. Only the winner of
// this one-shot claim can either start cleanup or refuse it before execution.
const ADMISSION: Duration = Duration::from_millis(750);
struct Task {
    admission: Option<(Instant, Arc<AtomicBool>)>,
    epoch: u64,
    conn: Connection,
    request: RequestLine,
    answer: mpsc::SyncSender<Reply>,
}
struct Publication {
    #[cfg(windows)]
    channel: Option<crate::windows::shared_status::Writer>,
    sequence: u64,
    captured: Option<(Instant, Response)>,
}
pub struct Control {
    sender: OnceLock<mpsc::SyncSender<Task>>,
    next: AtomicU64,
    epoch: AtomicU64,
    active: AtomicBool,
    waiting: AtomicBool,
    interrupt: Arc<AtomicBool>,
    publication: Mutex<Publication>,
    changed: Condvar,
}
impl Default for Control {
    fn default() -> Self {
        Self::new()
    }
}
fn reject(id: u64, code: ErrorCode, reason: &str) -> Reply {
    Reply {
        line: ResponseLine::err(id, ProtocolError::new(code, reason)),
        close: false,
    }
}
fn busy(id: u64) -> Reply {
    reject(id, ErrorCode::Failed, BUSY)
}
#[test]
fn short_read_contention_is_bounded_and_skips_active_commands() {
    let ctl = Control::new();
    let core = Mutex::new(1);
    let mut held = Some(core.lock().unwrap());
    let owner = ctl
        .read_owner(&core, &|| false, 5, || {
            drop(held.take());
        })
        .unwrap();
    let mut pauses = 0;
    assert!(ctl
        .read_owner(&core, &|| false, 5, || pauses += 1)
        .is_none());
    assert_eq!(pauses, 5);
    ctl.active.store(true, std::sync::atomic::Ordering::Release);
    assert!(ctl.read_owner(&core, &|| false, 5, || panic!()).is_none());
    drop(owner);
    assert!(ctl.read_owner(&core, &|| true, 5, || panic!()).is_none());
}

struct Reset<'a>(&'a AtomicBool);
impl Drop for Reset<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release)
    }
}
impl Control {
    // Give a short passive sample time to publish. Never block on the owner
    // mutex, queue a command, or use an old snapshot as proof of protection.
    fn read_owner<'a, T>(
        &self,
        core: &'a Mutex<T>,
        stop: &impl Fn() -> bool,
        attempts: usize,
        mut pause: impl FnMut(),
    ) -> Option<std::sync::MutexGuard<'a, T>> {
        for attempt in 0..=attempts {
            if stop() {
                return None;
            }
            match core.try_lock() {
                Ok(owner) => return Some(owner),
                Err(std::sync::TryLockError::WouldBlock)
                    if attempt < attempts
                        && !self.active.load(Ordering::Acquire)
                        && !self.interrupt.load(Ordering::Acquire) =>
                {
                    pause()
                }
                _ => return None,
            }
        }
        None
    }

    pub fn new() -> Self {
        Self {
            sender: OnceLock::new(),
            next: AtomicU64::new(1),
            epoch: AtomicU64::new(0),
            active: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
            interrupt: Arc::new(AtomicBool::new(false)),
            publication: Mutex::new(Publication {
                #[cfg(windows)]
                channel: None,
                sequence: 1,
                captured: None,
            }),
            changed: Condvar::new(),
        }
    }
    pub fn cancellation(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.interrupt)
    }
    pub fn invalidate(&self) {
        let mut p = self.publication.lock().unwrap();
        p.sequence = p.sequence.wrapping_add(1);
        p.captured = None;
        #[cfg(windows)]
        if let Some(channel) = &mut p.channel {
            channel.publish(None);
        }
        self.changed.notify_all();
    }
    pub fn sequence(&self) -> u64 {
        self.publication.lock().unwrap().sequence
    }
    pub(super) fn watching(&self) -> bool {
        #[cfg(windows)]
        if self
            .publication
            .lock()
            .unwrap()
            .channel
            .as_ref()
            .is_some_and(|ch| ch.subscribed())
        {
            return true;
        }
        self.waiting.load(Ordering::Acquire)
    }
    pub fn wait_change(&self, after: u64) -> u64 {
        let p = self.publication.lock().unwrap();
        self.changed
            .wait_timeout_while(p, Duration::from_millis(900), |p| p.sequence == after)
            .unwrap()
            .0
            .sequence
    }
    pub fn spawn<G: GuardBackend + Send + 'static, S: SessionBackend + Send + 'static>(
        self: &Arc<Self>,
        core: Arc<Mutex<ServiceCore<G, S>>>,
        stop: impl Fn() -> bool + Send + 'static,
    ) -> io::Result<std::thread::JoinHandle<()>> {
        let (tx, rx) = mpsc::sync_channel::<Task>(1);
        self.sender
            .set(tx)
            .map_err(|_| io::Error::other("dispatcher already started"))?;
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("nextfo-commands".into())
            .spawn(move || {
                while !stop() {
                    let mut task = match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(t) => t,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if !stop() && ctl.watching() && !ctl.interrupt.load(Ordering::Acquire) {
                                ctl.sample_if_due(&core, &stop)
                            }
                            continue;
                        }
                        Err(_) => break,
                    };
                    let request_id = task.request.id;
                    let admission = task.admission.take();
                    let execute = |owner: &mut ServiceCore<G, S>| {
                        if task.epoch != ctl.epoch.load(Ordering::Acquire)
                            || ctl.interrupt.load(Ordering::Acquire)
                        {
                            return busy(task.request.id);
                        }
                        ctl.invalidate();
                        let result = owner.handle(&mut task.conn, task.request);
                        ctl.invalidate();
                        result
                    };
                    let result = if let Some((deadline, claimed)) = admission {
                        loop {
                            if stop() {
                                break Err(io::ErrorKind::ConnectionAborted.into());
                            }
                            if Instant::now() >= deadline
                                || claimed.load(Ordering::Acquire)
                                || ctl.interrupt.load(Ordering::Acquire)
                            {
                                break Ok(busy(request_id));
                            }
                            match core.try_lock() {
                                Ok(mut owner) => {
                                    if stop()
                                        || Instant::now() >= deadline
                                        || claimed.swap(true, Ordering::AcqRel)
                                    {
                                        break Ok(busy(request_id));
                                    }
                                    break Ok(execute(&mut owner));
                                }
                                Err(std::sync::TryLockError::Poisoned(_)) => {
                                    break Ok(busy(request_id))
                                }
                                Err(std::sync::TryLockError::WouldBlock) => {
                                    std::thread::sleep(Duration::from_millis(5))
                                }
                            }
                        }
                    } else {
                        with_running_core(&core, &stop, execute)
                    };
                    ctl.active.store(false, Ordering::Release);
                    if let Ok(reply) = result {
                        let _ = task.answer.send(reply);
                    }
                }
            })
    }

    // Only sample while a UI is subscribed. Do not hold the publication
    // lock during WFP or process inspection, and never queue behind a command.
    fn sample_if_due<G: GuardBackend, S: SessionBackend>(
        &self,
        core: &Mutex<ServiceCore<G, S>>,
        stop: &impl Fn() -> bool,
    ) {
        if self
            .publication
            .lock()
            .unwrap()
            .captured
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < Duration::from_millis(800))
        {
            return;
        }
        let Ok(mut owner) = core.try_lock() else {
            return;
        };
        if stop() || self.active.load(Ordering::Acquire) || self.interrupt.load(Ordering::Acquire) {
            return;
        }
        let before = self.sequence();
        let data = owner.passive_snapshot();
        let mut p = self.publication.lock().unwrap();
        if stop() || p.sequence != before {
            return;
        }
        #[cfg(windows)]
        if let Some(channel) = &mut p.channel {
            channel.publish(Some(&data));
        }
        if p.captured.as_ref().is_none_or(|(_, prev)| *prev != data) {
            p.sequence = p.sequence.wrapping_add(1);
            self.changed.notify_all();
        }
        p.captured = Some((Instant::now(), data));
    }

    pub(super) fn dispatch<G: GuardBackend, S: SessionBackend, C: Fn() -> bool>(
        &self,
        d: &mut Dispatch<'_, G, S, C>,
        req: RequestLine,
        receipt: impl FnOnce(u64, u64) -> io::Result<()>,
    ) -> io::Result<Reply> {
        let id = req.id;
        let lane = d.lane;
        let conn = &mut *d.conn;
        let passive = matches!(
            req.request,
            Request::Status
                | Request::ReadSnapshot
                | Request::Diagnose
                | Request::SubscribeSnapshot
                | Request::WaitChange { .. }
        );
        let emergency = matches!(
            req.request,
            Request::Unlock { .. } | Request::ReleaseProtection { .. }
        );
        if (lane == Lane::Status && !passive) || (lane == Lane::Emergency && !emergency) {
            return Ok(reject(id, ErrorCode::BadRequest, "wrong pipe for request"));
        }
        if !conn.greeted() {
            return Ok(reject(id, ErrorCode::HelloRequired, "send hello first"));
        }
        if lane == Lane::Status {
            if !conn.permits_passive(&req) {
                return Ok(reject(
                    id,
                    ErrorCode::VersionMismatch,
                    "unsupported passive request",
                ));
            }
            if matches!(req.request, Request::SubscribeSnapshot) {
                #[cfg(windows)]
                {
                    let mut p = self.publication.lock().unwrap();
                    if p.channel.is_none() {
                        p.channel = crate::windows::shared_status::Writer::create().ok();
                    }
                    if let Some(channel) = &mut p.channel {
                        let id_channel = channel.subscribe();
                        return Ok(Reply {
                            line: ResponseLine::ok(
                                id,
                                Response::SnapshotChannel { id: id_channel },
                            ),
                            close: false,
                        });
                    }
                }
                return Ok(reject(
                    id,
                    ErrorCode::Failed,
                    "snapshot channel unavailable",
                ));
            }
            if let Request::WaitChange { after } = req.request {
                // Reserve at least one status listener for a direct query.
                if self.waiting.swap(true, Ordering::AcqRel) {
                    return Ok(busy(id));
                }
                let _waiting = Reset(&self.waiting);
                return Ok(Reply {
                    line: ResponseLine::ok(
                        id,
                        Response::Change {
                            sequence: self.wait_change(after),
                        },
                    ),
                    close: false,
                });
            }
            // Never let a busy owner or a previous operation certify protection.
            // Explicit Status and Diagnose always require a new observation.
            if (d.stopping)() {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            if matches!(req.request, Request::ReadSnapshot) {
                if let Some((time, data)) = &self.publication.lock().unwrap().captured {
                    if time.elapsed() < Duration::from_secs(1)
                        && matches!(data, Response::Snapshot { diagnostic, status }
                            if diagnostic.freshness == crate::diagnostics::Freshness::Current
                            && status.ui != crate::protocol::UiState::Protected)
                    {
                        return Ok(Reply {
                            line: ResponseLine::ok(id, data.clone()),
                            close: false,
                        });
                    }
                }
            }
            let Some(mut owner) = self.read_owner(d.core, d.stopping, 60, || {
                std::thread::sleep(Duration::from_millis(10))
            }) else {
                if (d.stopping)() {
                    return Err(io::ErrorKind::ConnectionAborted.into());
                }
                return Ok(busy(id));
            };
            if (d.stopping)() {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            let before = owner.revision();
            let reply = owner.handle(conn, req);
            if before != owner.revision() {
                self.invalidate()
            }
            let mut p = self.publication.lock().unwrap();
            #[cfg(windows)]
            {
                // A newer contradictory partial observation revokes the pair.
                // Matching partial reads never renew the shared timestamp.
                let matches_previous = match (&p.captured, &reply.line.result) {
                    (
                        Some((_, Response::Snapshot { diagnostic, .. })),
                        Some(Response::Diagnosed { report }),
                    ) => diagnostic == report,
                    (
                        Some((_, Response::Snapshot { status, .. })),
                        Some(Response::Status { status: latest }),
                    ) => status == latest,
                    _ => false,
                };
                if let Some(channel) = &mut p.channel {
                    if !matches_previous && !(d.stopping)() {
                        channel.publish(reply.line.result.as_ref());
                    }
                }
            }
            p.captured = match &reply.line.result {
                Some(data @ Response::Snapshot { .. }) => Some((Instant::now(), data.clone())),
                _ => None,
            };
            return Ok(reply);
        }
        if let Some(sender) = self.sender.get().filter(|_| {
            matches!(
                req.request,
                Request::Connect { .. } | Request::Disconnect | Request::Retry
            )
        }) {
            let epoch = self.epoch.load(Ordering::Acquire);
            if self
                .active
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_err()
            {
                return Ok(busy(id));
            }
            let (tx, rx) = mpsc::sync_channel(1);
            let admission = matches!(req.request, Request::Disconnect)
                .then(|| (Instant::now() + ADMISSION, Arc::new(AtomicBool::new(false))));
            let task_id = self.next.fetch_add(1, Ordering::Relaxed);
            if task_id == 0
                || self.interrupt.load(Ordering::Acquire)
                || sender
                    .try_send(Task {
                        admission: admission.clone(),
                        epoch,
                        conn: conn.clone(),
                        request: req,
                        answer: tx,
                    })
                    .is_err()
            {
                self.active.store(false, Ordering::Release);
                return Ok(busy(id));
            }
            receipt(id, task_id)?;
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(reply) => return Ok(reply),
                    Err(mpsc::RecvTimeoutError::Timeout) if !(d.stopping)() => {
                        if let Some((deadline, claimed)) = &admission {
                            if Instant::now() >= *deadline && !claimed.swap(true, Ordering::AcqRel)
                            {
                                return Ok(busy(id));
                            }
                        }
                    }
                    Err(_) => return Err(io::ErrorKind::ConnectionAborted.into()),
                }
            }
        }
        let interrupt_guard = if lane == Lane::Emergency && conn.can_interrupt(&req) {
            if self.interrupt.swap(true, Ordering::AcqRel) {
                return Ok(busy(id));
            }
            self.epoch.fetch_add(1, Ordering::AcqRel);
            Some(Reset(&self.interrupt))
        } else {
            None
        };
        if emergency {
            // Only an authorized emergency release can wait for cancellation.
            // Ordinary unlock must not queue behind a setup or race an already
            // admitted task, including clients using the original pipe.
            let may_wait = interrupt_guard.is_some();
            let epoch = self.epoch.load(Ordering::Acquire);
            let next = self.next.load(Ordering::Acquire);
            let interfered = || {
                self.active.load(Ordering::Acquire)
                    || self.interrupt.load(Ordering::Acquire)
                    || self.epoch.load(Ordering::Acquire) != epoch
                    || self.next.load(Ordering::Acquire) != next
            };
            // Bound waiting for a non-cooperative operation. Never remove filters
            // in parallel with restoration, or execute a timed-out queued release.
            let start = Instant::now();
            loop {
                if (d.stopping)() {
                    return Err(io::ErrorKind::ConnectionAborted.into());
                }
                if start.elapsed() >= Duration::from_secs(15)
                    || (!may_wait && (interfered() || start.elapsed() >= ADMISSION))
                {
                    return Ok(busy(id));
                }
                if let Ok(mut owner) = d.core.try_lock() {
                    if (d.stopping)() {
                        return Err(io::ErrorKind::ConnectionAborted.into());
                    }
                    if !may_wait && interfered() {
                        return Ok(busy(id));
                    }
                    self.invalidate();
                    let reply = owner.handle(conn, req);
                    self.invalidate();
                    return Ok(reply);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        with_running_core(d.core, d.stopping, |owner| {
            let change = crate::policy::policy(&req.request).mutates;
            if change {
                self.invalidate()
            }
            let before = owner.revision();
            let reply = owner.handle(conn, req);
            if change || owner.revision() != before {
                self.invalidate()
            }
            reply
        })
    }
}

#[test]
fn ordinary_unlock_cannot_overtake_admitted_work_even_with_free_core() {
    use crate::authz::fakes::elevated_admin;
    use crate::core::fakes::{FakeGuard, FakeSession};
    let ctl = Control::new();
    let core = Mutex::new(ServiceCore::new(
        FakeGuard {
            installed: true,
            ..Default::default()
        },
        FakeSession::default(),
    ));
    let mut conn = Connection::with_caller(Some(elevated_admin()));
    conn.fast_hello(&RequestLine::new(
        1,
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "test".into(),
        },
    ));
    let mut d = Dispatch {
        core: &core,
        conn: &mut conn,
        lane: Lane::Emergency,
        stopping: &|| false,
    };
    let unlock = |id| {
        RequestLine::new(
            id,
            Request::Unlock {
                confirm: crate::protocol::UNLOCK_CONFIRM.into(),
            },
        )
    };
    for flag in [&ctl.active, ctl.interrupt.as_ref()] {
        flag.store(true, Ordering::Release);
        let reply = ctl
            .dispatch(&mut d, unlock(2), |_, _| unreachable!())
            .unwrap();
        assert_eq!(reply.line.error.unwrap().message, BUSY);
        assert_eq!(core.lock().unwrap().guard().unlock_calls, 0);
        assert!(flag.load(Ordering::Acquire));
        flag.store(false, Ordering::Release);
    }
    let reply = ctl
        .dispatch(&mut d, unlock(3), |_, _| unreachable!())
        .unwrap();
    assert!(matches!(reply.line.result, Some(Response::Unlocked { .. })));
    assert_eq!(core.lock().unwrap().guard().unlock_calls, 1);
}

#[test]
fn snapshot_cache_requires_current_unexpired_non_protected_data() {
    use crate::core::fakes::{FakeGuard, FakeSession};
    use crate::diagnostics::Freshness;
    use crate::protocol::UiState;
    let ctl = Control::new();
    let core = Mutex::new(ServiceCore::new(
        FakeGuard::default(),
        FakeSession::default(),
    ));
    let mut conn = Connection::new();
    conn.fast_hello(&RequestLine::new(
        1,
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "test".into(),
        },
    ));
    let mut owner = core.lock().unwrap();
    let snapshot = owner.passive_snapshot();
    for (state, freshness, age, usable) in [
        (UiState::Unprotected, Freshness::Current, 0, true),
        (UiState::Unprotected, Freshness::Stale, 0, false),
        (UiState::Unprotected, Freshness::Current, 2, false),
        (UiState::Protected, Freshness::Current, 0, false),
    ] {
        let mut data = snapshot.clone();
        let Response::Snapshot { diagnostic, status } = &mut data else {
            panic!()
        };
        status.ui = state;
        diagnostic.freshness = freshness;
        ctl.publication.lock().unwrap().captured =
            Some((Instant::now() - Duration::from_secs(age), data));
        let mut dispatch = Dispatch {
            core: &core,
            conn: &mut conn,
            lane: Lane::Status,
            stopping: &|| false,
        };
        let reply = ctl
            .dispatch(
                &mut dispatch,
                RequestLine::new(2, Request::ReadSnapshot),
                |_, _| panic!(),
            )
            .unwrap();
        assert_eq!(reply.line.result.is_some(), usable);
    }
}

#[cfg(test)]
fn connect_fixture(
    core: &Mutex<ServiceCore<crate::core::fakes::FakeGuard, crate::core::fakes::FakeSession>>,
    conn: &mut Connection,
) {
    let connect = Request::Connect {
        params: crate::protocol::ConnectParams {
            exit_file: "synthetic.yaml".into(),
            sub_file: None,
            front_id: None,
            front_name: None,
            front_ref: None,
            unlock_on_exit: false,
            clash_bin: None,
            wintun_dll: None,
            imported_landing: false,
            stored_subscription: false,
        },
    };
    assert_eq!(
        core.lock()
            .unwrap()
            .handle(conn, RequestLine::new(2, connect))
            .line
            .result,
        Some(Response::Connected)
    );
}
#[test]
fn transient_reader_contention_allows_status_and_ordinary_unlock_refusal() {
    use crate::authz::fakes::elevated_admin;
    use crate::core::fakes::{FakeGuard, FakeSession};
    let ctl = Control::new();
    let core = Mutex::new(ServiceCore::new(
        FakeGuard {
            installed: true,
            ..Default::default()
        },
        FakeSession::default(),
    ));
    let mut conn = Connection::with_caller(Some(elevated_admin()));
    conn.fast_hello(&RequestLine::new(
        1,
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "test".into(),
        },
    ));
    connect_fixture(&core, &mut conn);
    for index in 0..=55 {
        let (lane, request) = if index < 55 {
            (Lane::Status, Request::Status)
        } else {
            (
                Lane::Emergency,
                Request::Unlock {
                    confirm: crate::protocol::UNLOCK_CONFIRM.into(),
                },
            )
        };
        std::thread::scope(|scope| {
            let (tx, rx) = mpsc::channel();
            let m = &core;
            if index < 34 || index == 55 {
                scope.spawn(move || {
                    let _held = m.lock().unwrap();
                    tx.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(120));
                });
                rx.recv().unwrap();
            }
            let reply = ctl
                .dispatch(
                    &mut Dispatch {
                        core: &core,
                        conn: &mut conn,
                        lane,
                        stopping: &|| false,
                    },
                    RequestLine::new(2, request),
                    |_, _| panic!(),
                )
                .unwrap();
            if lane == Lane::Status {
                assert!(matches!(reply.line.result, Some(Response::Status { .. })));
            } else {
                assert_eq!(reply.line.error.unwrap().code, ErrorCode::DisconnectFirst);
            }
        });
    }
    assert_eq!(core.lock().unwrap().guard().unlock_calls, 0);
}

#[test]
fn expired_disconnect_never_runs_after_owner_returns() {
    use crate::authz::fakes::elevated_admin;
    use crate::core::fakes::{FakeGuard, FakeSession};
    let ctl = Arc::new(Control::new());
    let core = Arc::new(Mutex::new(ServiceCore::new(
        FakeGuard::default(),
        FakeSession::default(),
    )));
    let end = Arc::new(AtomicBool::new(false));
    let stop = end.clone();
    let mut conn = Connection::with_caller(Some(elevated_admin()));
    conn.fast_hello(&RequestLine::new(
        1,
        Request::Hello {
            version: PROTOCOL_VERSION,
            client: "fixture".into(),
        },
    ));
    connect_fixture(&core, &mut conn);
    let worker = ctl
        .spawn(core.clone(), move || stop.load(Ordering::Acquire))
        .unwrap();
    let held = core.lock().unwrap();
    let mut d = Dispatch {
        core: &core,
        conn: &mut conn,
        lane: Lane::Normal,
        stopping: &|| false,
    };
    let reply = ctl
        .dispatch(&mut d, RequestLine::new(2, Request::Disconnect), |_, _| {
            Ok(())
        })
        .unwrap();
    drop(held);
    assert_eq!(reply.line.error.unwrap().message, BUSY);
    let until = Instant::now() + Duration::from_secs(2);
    while ctl.active.load(Ordering::Acquire) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!ctl.active.load(Ordering::Acquire));
    assert_eq!(core.lock().unwrap().session().disconnects, 0);
    let next = ctl
        .dispatch(&mut d, RequestLine::new(4, Request::Disconnect), |_, _| {
            Ok(())
        })
        .unwrap();
    end.store(true, Ordering::Release);
    worker.join().unwrap();
    assert_eq!(
        next.line.result,
        Some(Response::Disconnected { block_kept: true })
    );
    assert_eq!(core.lock().unwrap().session().disconnects, 1);
}
