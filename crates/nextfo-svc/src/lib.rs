//! Nextfo Guard Windows service (placeholder in M1).
//!
//! A later milestone will implement a LocalSystem service (`Nextfo Guard`,
//! short name `NextfoGuard`) that:
//!
//! - owns packet-filter policy;
//! - launches the `nextfo-dataplane` process;
//! - serves the named-pipe IPC server at `\\.\pipe\NextfoGuard`.
//!
//! M1 does not include service or pipe implementation, so this crate stays
//! platform-independent.
