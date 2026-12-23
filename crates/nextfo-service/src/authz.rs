//! Pipe authorization tiers (platform-independent).
//!
//! The pipe DACL already limits who can open `\\.\pipe\NextfoGuard`
//! (SYSTEM, Administrators, the interactive user). On top of that, each
//! request is checked against the caller's token, read by the Windows glue
//! (`ImpersonateNamedPipeClient` → `OpenThreadToken` → `RevertToSelf`):
//!
//! | Operation | Who |
//! | --- | --- |
//! | `hello`, `status`, `connect` keeping the block on exit, `disconnect` without unlock effect | any client the DACL admits |
//! | `retry` of a session that keeps the block, `import_landing`, `check`, `open_log_dir`, `update_subscription` (v2) | any client the DACL admits (the interactive user) |
//! | `unlock`, `connect` with `unlock_on_exit`, `disconnect` that would unlock, `retry` reusing `unlock_on_exit = true` | member of BUILTIN\Administrators **and** elevated |
//!
//! A standard user can therefore only start sessions that keep the block
//! when they end (M5 PR-c item 4).
//!
//! A caller whose identity could not be read is treated as unprivileged.

use serde::{Deserialize, Serialize};

use crate::protocol::{ErrorCode, ProtocolError};

/// The caller as read from its token. Only non-secret fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallerIdentity {
    /// User SID string (`S-1-5-21-…`).
    pub sid: String,
    /// `CheckTokenMembership(BUILTIN\Administrators)` is true. For a UAC
    /// filtered token the group is deny-only, so this is false.
    pub is_admin_member: bool,
    /// `TokenElevation.TokenIsElevated` is non-zero.
    pub is_elevated: bool,
    /// Enabled INTERACTIVE group on the pipe client's token. Never supplied on the wire.
    #[serde(skip)]
    pub is_interactive: bool,
}

impl CallerIdentity {
    /// True for an elevated Administrators member.
    pub fn is_elevated_admin(&self) -> bool {
        self.is_admin_member && self.is_elevated
    }
}

/// Operations as far as authorization is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// `hello`.
    Hello,
    /// `status`.
    Status,
    /// Passive diagnostics, same tier as status.
    Diagnose,
    /// `connect`; `unlock_on_exit` when the session would remove the block
    /// when it ends.
    Connect {
        /// `ConnectParams::unlock_on_exit`.
        unlock_on_exit: bool,
    },
    /// `disconnect`; `unlock_effect` when it would also remove the block.
    Disconnect {
        /// The session was started with `unlock_on_exit`.
        unlock_effect: bool,
    },
    /// `unlock`.
    Unlock,
    /// `retry` (v2); `unlock_on_exit` of the parameters being reused.
    Retry {
        /// The reused `ConnectParams::unlock_on_exit`.
        unlock_on_exit: bool,
    },
    /// `import_landing` (v2).
    ImportLanding,
    /// `check` (v2).
    Check,
    /// `open_log_dir` (v2).
    OpenLogDir,
    /// `update_subscription` (PR-e2).
    UpdateSubscription,
    /// `list_fronts` (M6 PR-c, read-only).
    ListFronts,
    /// `list_exits` (read-only).
    ListExits,
    /// `select_exit`; changes only the caller's own stored exit.
    SelectExit,
    /// `remove_exit`; deletes only from the caller's own store.
    RemoveExit,
    /// `import_exits`; reads only as `import_subscription` does.
    ImportExits,
}

impl Op {
    /// Whether the operation removes fail-closed protection.
    pub fn is_privileged(self) -> bool {
        matches!(
            self,
            Op::Unlock
                | Op::Connect {
                    unlock_on_exit: true
                }
                | Op::Disconnect {
                    unlock_effect: true
                }
                | Op::Retry {
                    unlock_on_exit: true
                }
        )
    }
}

/// Message for [`ErrorCode::ForbiddenNotElevatedAdmin`].
pub const FORBIDDEN_MSG: &str = "this request removes the fail-closed block and is only allowed from an elevated Administrator (Run as administrator)";

/// The authorization decision.
pub fn authorize(op: Op, caller: Option<&CallerIdentity>) -> Result<(), ProtocolError> {
    if !op.is_privileged() {
        return Ok(());
    }
    match caller {
        Some(c) if c.is_elevated_admin() => Ok(()),
        _ => Err(ProtocolError::new(
            ErrorCode::ForbiddenNotElevatedAdmin,
            FORBIDDEN_MSG,
        )),
    }
}

/// Keeps a SID only if it looks like one (`S-1-` + digits and dashes);
/// anything else becomes `unknown`. Used for the audit log.
pub fn sanitize_sid(sid: &str) -> String {
    let ok = sid.len() <= 184
        && sid.starts_with("S-1-")
        && sid[4..].chars().all(|c| c.is_ascii_digit() || c == '-')
        && !sid.ends_with('-');
    if ok {
        sid.to_string()
    } else {
        "unknown".to_string()
    }
}

#[cfg(test)]
pub(crate) mod fakes {
    use super::CallerIdentity;

    pub fn elevated_admin() -> CallerIdentity {
        CallerIdentity {
            sid: "S-1-5-21-1000000001-1000000002-1000000003-500".into(),
            is_admin_member: true,
            is_elevated: true,
            is_interactive: true,
        }
    }

    /// Admin account with a UAC-filtered (non-elevated) token.
    pub fn filtered_admin() -> CallerIdentity {
        CallerIdentity {
            sid: "S-1-5-21-1000000001-1000000002-1000000003-1001".into(),
            is_admin_member: false,
            is_elevated: false,
            is_interactive: true,
        }
    }

    pub fn standard_user() -> CallerIdentity {
        CallerIdentity {
            sid: "S-1-5-21-1000000001-1000000002-1000000003-1002".into(),
            is_admin_member: false,
            is_elevated: false,
            is_interactive: true,
        }
    }

    pub fn local_system() -> CallerIdentity {
        CallerIdentity {
            sid: "S-1-5-18".into(),
            is_admin_member: true,
            is_elevated: true,
            is_interactive: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fakes::*;
    use super::*;

    const ALL: [Op; 15] = [
        Op::Hello,
        Op::Status,
        Op::Diagnose,
        Op::Connect {
            unlock_on_exit: false,
        },
        Op::Connect {
            unlock_on_exit: true,
        },
        Op::Disconnect {
            unlock_effect: false,
        },
        Op::Disconnect {
            unlock_effect: true,
        },
        Op::Unlock,
        Op::Retry {
            unlock_on_exit: false,
        },
        Op::Retry {
            unlock_on_exit: true,
        },
        Op::ImportLanding,
        Op::Check,
        Op::OpenLogDir,
        Op::UpdateSubscription,
        Op::ListFronts,
    ];

    #[test]
    fn v2_commands_are_open_to_the_interactive_user_except_unlocking_retry() {
        for op in [
            Op::Retry {
                unlock_on_exit: false,
            },
            Op::ImportLanding,
            Op::Check,
            Op::OpenLogDir,
            Op::UpdateSubscription,
            Op::ListFronts,
            Op::ListExits,
            Op::SelectExit,
            Op::RemoveExit,
            Op::ImportExits,
        ] {
            assert!(!op.is_privileged(), "{op:?}");
            assert!(authorize(op, Some(&standard_user())).is_ok(), "{op:?}");
        }
        let op = Op::Retry {
            unlock_on_exit: true,
        };
        assert!(op.is_privileged());
        for c in [None, Some(standard_user()), Some(filtered_admin())] {
            assert_eq!(
                authorize(op, c.as_ref()).unwrap_err().code,
                ErrorCode::ForbiddenNotElevatedAdmin
            );
        }
        assert!(authorize(op, Some(&elevated_admin())).is_ok());
    }

    #[test]
    fn unprivileged_ops_are_open_to_every_admitted_caller() {
        for op in ALL.into_iter().filter(|o| !o.is_privileged()) {
            for c in [
                None,
                Some(standard_user()),
                Some(filtered_admin()),
                Some(elevated_admin()),
            ] {
                assert!(authorize(op, c.as_ref()).is_ok(), "{op:?} {c:?}");
            }
        }
    }

    #[test]
    fn privileged_ops_need_elevated_admin() {
        for op in [
            Op::Unlock,
            Op::Connect {
                unlock_on_exit: true,
            },
            Op::Disconnect {
                unlock_effect: true,
            },
        ] {
            assert!(authorize(op, Some(&elevated_admin())).is_ok());
            assert!(authorize(op, Some(&local_system())).is_ok());
            for c in [None, Some(standard_user()), Some(filtered_admin())] {
                let e = authorize(op, c.as_ref()).unwrap_err();
                assert_eq!(e.code, ErrorCode::ForbiddenNotElevatedAdmin, "{op:?} {c:?}");
            }
        }
    }

    #[test]
    fn membership_and_elevation_are_both_required() {
        for (member, elevated, ok) in [
            (true, true, true),
            (true, false, false),
            (false, true, false),
            (false, false, false),
        ] {
            let c = CallerIdentity {
                sid: "S-1-5-21-1-2-3-1000".into(),
                is_admin_member: member,
                is_elevated: elevated,
                is_interactive: true,
            };
            assert_eq!(authorize(Op::Unlock, Some(&c)).is_ok(), ok);
        }
    }

    #[test]
    fn privileged_set_is_exactly_the_unlocking_ops() {
        let privileged: Vec<Op> = ALL.into_iter().filter(|o| o.is_privileged()).collect();
        assert_eq!(
            privileged,
            vec![
                Op::Connect {
                    unlock_on_exit: true
                },
                Op::Disconnect {
                    unlock_effect: true
                },
                Op::Unlock,
                Op::Retry {
                    unlock_on_exit: true
                },
            ]
        );
    }

    #[test]
    fn forbidden_code_is_stable_on_the_wire() {
        let v = serde_json::to_value(ErrorCode::ForbiddenNotElevatedAdmin).unwrap();
        assert_eq!(v, "forbidden_not_elevated_admin");
    }

    #[test]
    fn sid_sanitizer() {
        assert_eq!(sanitize_sid("S-1-5-18"), "S-1-5-18");
        assert_eq!(sanitize_sid(&elevated_admin().sid), elevated_admin().sid);
        for bad in [
            "",
            "S-1-",
            "S-1-5-",
            "203.0.113.7",
            "S-1-5-18\n",
            "S-1-5-x",
            "s-1-5-18",
        ] {
            assert_eq!(sanitize_sid(bad), "unknown", "{bad:?}");
        }
    }
}
