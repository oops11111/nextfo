//! Security settings of `\\.\pipe\NextfoGuard`, kept platform-independent
//! so they are unit-tested on every CI runner.
//!
//! - DACL (SDDL, protected, no inheritance): full access for SYSTEM (`SY`)
//!   and Administrators (`BA`); read + write-data only for the interactive
//!   user (`IU`). Nobody else (no Everyone, Authenticated Users, Network or
//!   Anonymous ACE), and `IU` cannot create pipe instances
//!   (`FILE_CREATE_PIPE_INSTANCE`, 0x4) or change the DACL.
//! - The pipe is created with `PIPE_REJECT_REMOTE_CLIENTS`, two instances
//!   and `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first handle, so it cannot be reached
//!   over SMB and cannot be squatted while the service runs.

/// SDDL of the pipe's security descriptor.
pub const PIPE_SDDL: &str = "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0012008b;;;IU)";

/// `FILE_GENERIC_READ` (0x120089) | `FILE_WRITE_DATA` (0x2): what the
/// interactive user is granted and what the client opens the pipe with.
pub const CLIENT_ACCESS_MASK: u32 = 0x0012_0089 | 0x0000_0002;

/// `FILE_CREATE_PIPE_INSTANCE` (same bit as `FILE_APPEND_DATA`).
pub const FILE_CREATE_PIPE_INSTANCE: u32 = 0x0000_0004;

/// `PIPE_REJECT_REMOTE_CLIENTS`.
pub const PIPE_REJECT_REMOTE_CLIENTS: u32 = 0x0000_0008;

/// Local status and emergency endpoints use the same SDDL as the command pipe.
#[cfg(any(windows, test))]
pub(crate) const STATUS_PIPE: &str = r"\\.\pipe\NextfoGuard.Status";
#[cfg(any(windows, test))]
pub(crate) const EMERGENCY_PIPE: &str = r"\\.\pipe\NextfoGuard.Emergency";

/// Maximum instances per pipe (one idle peer cannot monopolize the endpoint).
pub const MAX_INSTANCES: u32 = 2;

/// One parsed ACE: (type, rights, trustee).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ace {
    /// `A` (allow) or `D` (deny).
    pub kind: String,
    /// Rights field as written.
    pub rights: String,
    /// Trustee SID string.
    pub trustee: String,
}

/// Parses the ACEs of a `D:` SDDL string (enough for [`PIPE_SDDL`]).
pub fn parse_dacl(sddl: &str) -> Option<(String, Vec<Ace>)> {
    let rest = sddl.strip_prefix("D:")?;
    let first = rest.find('(')?;
    let flags = rest[..first].to_string();
    let mut aces = Vec::new();
    for part in rest[first..].split(')').filter(|p| !p.is_empty()) {
        let body = part.strip_prefix('(')?;
        let fields: Vec<&str> = body.split(';').collect();
        if fields.len() != 6 {
            return None;
        }
        aces.push(Ace {
            kind: fields[0].into(),
            rights: fields[2].into(),
            trustee: fields[5].into(),
        });
    }
    Some((flags, aces))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dacl_is_protected_and_lists_exactly_three_trustees() {
        let (flags, aces) = parse_dacl(PIPE_SDDL).unwrap();
        assert_eq!(flags, "P", "protected DACL, no inherited ACEs");
        let trustees: Vec<&str> = aces.iter().map(|a| a.trustee.as_str()).collect();
        assert_eq!(trustees, ["SY", "BA", "IU"]);
        assert!(aces.iter().all(|a| a.kind == "A"));
        for forbidden in ["WD", "AU", "NU", "AN", "BU", "S-1-1-0"] {
            assert!(!trustees.contains(&forbidden), "{forbidden}");
        }
    }

    #[test]
    fn interactive_user_gets_only_client_rights() {
        let (_, aces) = parse_dacl(PIPE_SDDL).unwrap();
        let iu = aces.iter().find(|a| a.trustee == "IU").unwrap();
        let mask = u32::from_str_radix(iu.rights.trim_start_matches("0x"), 16).unwrap();
        assert_eq!(mask, CLIENT_ACCESS_MASK);
        assert_eq!(mask & FILE_CREATE_PIPE_INSTANCE, 0);
        // No WRITE_DAC (0x40000) / WRITE_OWNER (0x80000) / DELETE (0x10000).
        assert_eq!(mask & 0x000D_0000, 0);
    }

    #[test]
    fn admins_and_system_get_full_access() {
        let (_, aces) = parse_dacl(PIPE_SDDL).unwrap();
        for t in ["SY", "BA"] {
            assert_eq!(aces.iter().find(|a| a.trustee == t).unwrap().rights, "GA");
        }
    }

    #[test]
    fn lanes_have_distinct_local_endpoints() {
        let names = [crate::protocol::PIPE_NAME, STATUS_PIPE, EMERGENCY_PIPE];
        for (i, name) in names.iter().enumerate() {
            assert!(name.starts_with(r"\\.\pipe\"));
            assert!(names[..i]
                .iter()
                .all(|other| !name.eq_ignore_ascii_case(other)));
        }
    }

    #[test]
    fn remote_clients_rejected_two_bounded_instances() {
        assert_eq!(PIPE_REJECT_REMOTE_CLIENTS, 8);
        assert_eq!(MAX_INSTANCES, 2);
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(parse_dacl("O:BA").is_none());
        assert!(parse_dacl("D:P(A;;GA)").is_none());
    }
}
