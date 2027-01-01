//! What each request needs, in one place.
//!
//! [`policy`] has no wildcard arm: a new [`Request`] variant does not compile
//! until its rules are stated here.
//!
//! Requests with [`Gate::Central`] are authorized, and any stated precondition
//! checked, before dispatch; a handler may still check further state.
//! [`Gate::Handler`] requests do all of it in their own handler; move them
//! here one at a time.

use crate::audit::AuditOp;
use crate::authz::Op;
use crate::protocol::Request;

/// State a request needs before its handler runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Precondition {
    None,
    /// No session may be running; the text is the refusal.
    IdleSession(&'static str),
    /// No session, and a clean guard with nothing left to clean up. Required
    /// before anything is downloaded directly.
    CleanIdle(&'static str),
}

/// Who checks authorization and state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gate {
    Handler,
    Central(Op, Precondition),
}

/// The rules of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestPolicy {
    /// Changes service, guard or session state.
    pub mutates: bool,
    /// Refused from a peer speaking a protocol older than the current one.
    pub refused_below_v2: bool,
    /// The client sends it only after negotiating the current version.
    pub needs_negotiated_v2: bool,
    /// Refused on a connection that said hello as an old peer.
    pub refused_after_legacy_hello: bool,
    pub audit: Option<AuditOp>,
    pub gate: Gate,
}

const fn read(audit: Option<AuditOp>) -> RequestPolicy {
    RequestPolicy {
        mutates: false,
        refused_below_v2: false,
        needs_negotiated_v2: false,
        refused_after_legacy_hello: false,
        audit,
        gate: Gate::Handler,
    }
}

const fn change(audit: AuditOp) -> RequestPolicy {
    RequestPolicy {
        mutates: true,
        refused_below_v2: true,
        ..read(Some(audit))
    }
}

/// `rules` plus a central authorization with no state precondition.
const fn gated(op: Op, rules: RequestPolicy) -> RequestPolicy {
    RequestPolicy {
        gate: Gate::Central(op, Precondition::None),
        ..rules
    }
}

/// The rules for `request`.
pub fn policy(request: &Request) -> RequestPolicy {
    match request {
        Request::Hello { .. } | Request::Status => read(None),
        Request::SubscribeSnapshot | Request::WaitChange { .. } => RequestPolicy {
            refused_below_v2: true,
            refused_after_legacy_hello: true,
            needs_negotiated_v2: true,
            ..gated(Op::Diagnose, read(None))
        },
        Request::Diagnose | Request::ReadSnapshot => gated(Op::Diagnose, read(None)),
        Request::Check { .. } => gated(Op::Check, read(Some(AuditOp::Check))),
        Request::OpenLogDir => gated(Op::OpenLogDir, read(Some(AuditOp::OpenLogDir))),
        Request::ListFronts => gated(Op::ListFronts, read(Some(AuditOp::ListFronts))),
        Request::FrontObservations => RequestPolicy {
            refused_below_v2: true,
            ..gated(Op::ListFronts, read(Some(AuditOp::ListFronts)))
        },
        Request::SavedLanding => RequestPolicy {
            refused_below_v2: true,
            needs_negotiated_v2: true,
            refused_after_legacy_hello: true,
            ..read(Some(AuditOp::SavedLanding))
        },
        Request::ListExits => RequestPolicy {
            refused_below_v2: true,
            needs_negotiated_v2: true,
            gate: Gate::Central(Op::ListExits, Precondition::None),
            ..read(Some(AuditOp::ListExits))
        },
        Request::TestRoute { .. } | Request::CheckFront { .. } => RequestPolicy {
            needs_negotiated_v2: true,
            refused_after_legacy_hello: true,
            ..gated(Op::Check, change(AuditOp::Check))
        },
        Request::SelectRoute { .. } | Request::SelectExit { .. } => RequestPolicy {
            needs_negotiated_v2: true,
            gate: Gate::Central(
                Op::SelectExit,
                Precondition::IdleSession("disconnect before changing the exit"),
            ),
            ..change(AuditOp::SelectExit)
        },
        Request::RemoveExit { .. } => RequestPolicy {
            needs_negotiated_v2: true,
            gate: Gate::Central(Op::RemoveExit, Precondition::None),
            ..change(AuditOp::RemoveExit)
        },
        Request::ImportExitContent { .. } => RequestPolicy {
            needs_negotiated_v2: true,
            gate: Gate::Central(
                Op::ImportExits,
                Precondition::CleanIdle("disconnect before importing exits"),
            ),
            ..change(AuditOp::ImportExits)
        },
        Request::ImportExits { url, .. } => {
            // A link is downloaded directly; a file is only read.
            let need = if url.is_some() {
                Precondition::CleanIdle("disconnect before importing exits")
            } else {
                Precondition::IdleSession("disconnect before importing exits")
            };
            RequestPolicy {
                needs_negotiated_v2: true,
                gate: Gate::Central(Op::ImportExits, need),
                ..change(AuditOp::ImportExits)
            }
        }
        Request::Connect { .. } => change(AuditOp::Connect),
        Request::PrepareUninstall { .. } => change(AuditOp::PrepareUninstall),
        Request::Disconnect => change(AuditOp::Disconnect),
        Request::Unlock { .. } | Request::ReleaseProtection { .. } => change(AuditOp::Unlock),
        Request::Retry => change(AuditOp::Retry),
        // S-42: importing activates the new landing (or replaces the
        // front source), so a running session's Retry would silently
        // switch exits. Same idle precondition as SelectExit/ImportExits.
        Request::ImportLanding { .. } => RequestPolicy {
            gate: Gate::Central(
                Op::ImportLanding,
                Precondition::IdleSession("disconnect before importing a landing"),
            ),
            ..change(AuditOp::ImportLanding)
        },
        Request::ImportRoutes { .. } | Request::ImportSubscription { .. } => RequestPolicy {
            gate: Gate::Central(
                Op::UpdateSubscription,
                Precondition::IdleSession("disconnect before importing a subscription"),
            ),
            ..change(AuditOp::ImportSubscription)
        },
        // Its session and guard conditions are still in the handler.
        Request::UpdateSubscription { .. } => {
            gated(Op::UpdateSubscription, change(AuditOp::UpdateSubscription))
        }
        Request::WatchGroup { .. } | Request::WatchFront { .. } => change(AuditOp::WatchFront),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::SecretUrl;

    fn gate(request: Request) -> Gate {
        policy(&request).gate
    }

    #[test]
    fn a_state_change_is_never_accepted_from_an_old_peer() {
        for request in [
            Request::Disconnect,
            Request::Retry,
            Request::SelectExit { exit: "e1".into() },
            Request::RemoveExit { exit: "e1".into() },
        ] {
            let rules = policy(&request);
            assert!(rules.mutates && rules.refused_below_v2, "{request:?}");
            assert!(rules.audit.is_some(), "{request:?}");
        }
    }

    #[test]
    fn only_a_link_import_needs_a_clean_guard() {
        let file = Request::ImportExits {
            path: Some("x".into()),
            url: None,
        };
        let link = Request::ImportExits {
            path: None,
            url: Some(SecretUrl("https://example.invalid/sub".into())),
        };
        let busy = "disconnect before importing exits";
        assert_eq!(
            gate(file),
            Gate::Central(Op::ImportExits, Precondition::IdleSession(busy))
        );
        assert_eq!(
            gate(link),
            Gate::Central(Op::ImportExits, Precondition::CleanIdle(busy))
        );
    }

    #[test]
    fn imports_need_an_idle_session() {
        // S-42: an import must not change the exit or front source
        // under a running session.
        assert_eq!(
            gate(Request::ImportLanding { path: "x".into() }),
            Gate::Central(
                Op::ImportLanding,
                Precondition::IdleSession("disconnect before importing a landing")
            )
        );
        assert_eq!(
            gate(Request::ImportSubscription { path: "x".into() }),
            Gate::Central(
                Op::UpdateSubscription,
                Precondition::IdleSession("disconnect before importing a subscription")
            )
        );
    }

    #[test]
    fn plain_reads_need_nothing() {
        assert_eq!(policy(&Request::Status), read(None));
    }

    #[test]
    fn migrated_requests_keep_their_authorization() {
        for (request, op) in [
            (Request::Diagnose, Op::Diagnose),
            (Request::ReadSnapshot, Op::Diagnose),
            (Request::OpenLogDir, Op::OpenLogDir),
            (Request::ListFronts, Op::ListFronts),
            (Request::FrontObservations, Op::ListFronts),
        ] {
            let expected = Gate::Central(op, Precondition::None);
            assert_eq!(gate(request), expected, "{op:?}");
        }
    }
}
