//! `connect --tun --guard`: the CLI side of the M4 WFP guard.
//!
//! This module only holds the flag / acknowledgement gate. The session
//! itself (two-phase guard, TUN / routes / DNS, LAN re-apply on network
//! change, restore and unlock) lives in the shared `nextfo-session` crate
//! since M5 PR-d1, so the CLI and the NextfoGuard service run the same code.
//!
//! Order (see `docs/policy/m4-wfp.md`, "connect --tun --guard"):
//!
//! 1. Before any TUN / route / DNS change: build a policy from the first
//!    hop's exact IPs / port / protocol plus the physical NIC's private LAN
//!    prefix(es), **without** a TUN permit, and apply it. Public traffic is
//!    blocked from here on.
//! 2. Start routes + the clash-rs TUN and read the TUN LUID.
//! 3. Re-apply the same policy **with** the TUN permit (one WFP transaction;
//!    a failure keeps the phase-1 block, `GuardError::KeptPrevious`).
//! 4. Point DNS at the hijack target and wait for Ctrl+C.
//! 5. Restore routes / DNS. By default the block is **kept** (fail-closed)
//!    and the unlock command is printed; with `--unlock-on-exit` cleanup runs
//!    only after routes and DNS were restored successfully.
//!
//! Every failure is fail-closed: once phase 1 succeeded, no failure path
//! removes the Nextfo filters; it restores routes / DNS, prints the unlock
//! command, and exits non-zero.

pub(crate) use nextfo_session::{front_transport, landing_transport};

/// The line a user must acknowledge for `connect --tun --guard`.
pub(crate) const CONNECT_GUARD_ACK_LINE: &str =
    "我知道开启后公网只能经隧道；退出后默认保持阻断，需要手动解锁";

/// English hint printed next to [`CONNECT_GUARD_ACK_LINE`].
pub(crate) const CONNECT_GUARD_ACK_HINT: &str = "connect --tun --guard installs persistent fail-closed WFP filters before TUN starts. Public traffic is blocked except the first hop, the current LAN subnet, and (once up) the TUN adapter. On exit the block is KEPT unless --unlock-on-exit is given. Re-run with --guard --i-understand to continue.";

/// Flags of `connect` that belong to the guard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct GuardFlags {
    pub guard: bool,
    pub i_understand: bool,
    pub unlock_on_exit: bool,
}

/// Result of the flag / confirmation gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Gate {
    /// No guard: the plain M3 path.
    Off,
    /// Guard requested and acknowledged.
    On { unlock_on_exit: bool },
    /// Refuse with exit code 2 and this message. Nothing was changed.
    Refuse(String),
}

/// Checks the guard flags. Runs before any TUN / route / DNS / WFP action
/// (and before input files are read) on every platform.
pub(crate) fn gate(flags: GuardFlags) -> Gate {
    if !flags.guard {
        if flags.i_understand || flags.unlock_on_exit {
            return Gate::Refuse(
                "--i-understand / --unlock-on-exit only apply with --guard. Nothing was changed."
                    .into(),
            );
        }
        return Gate::Off;
    }
    if !flags.i_understand {
        return Gate::Refuse(format!(
            "{CONNECT_GUARD_ACK_LINE}\n{CONNECT_GUARD_ACK_HINT}\nNothing was changed."
        ));
    }
    Gate::On {
        unlock_on_exit: flags.unlock_on_exit,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- gate ----------

    #[test]
    fn gate_requires_ack_and_guard() {
        assert_eq!(gate(GuardFlags::default()), Gate::Off);
        let no_ack = gate(GuardFlags {
            guard: true,
            ..Default::default()
        });
        match no_ack {
            Gate::Refuse(msg) => {
                assert!(msg.contains(CONNECT_GUARD_ACK_LINE));
                assert!(msg.contains("--i-understand"));
                assert!(msg.contains("Nothing was changed"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            gate(GuardFlags {
                guard: true,
                i_understand: true,
                unlock_on_exit: false
            }),
            Gate::On {
                unlock_on_exit: false
            }
        );
        assert_eq!(
            gate(GuardFlags {
                guard: true,
                i_understand: true,
                unlock_on_exit: true
            }),
            Gate::On {
                unlock_on_exit: true
            }
        );
        for stray in [
            GuardFlags {
                i_understand: true,
                ..Default::default()
            },
            GuardFlags {
                unlock_on_exit: true,
                ..Default::default()
            },
        ] {
            assert!(matches!(gate(stray), Gate::Refuse(_)));
        }
    }
}
