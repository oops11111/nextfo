//! Nextfo Guard: user-mode Windows Filtering Platform (WFP) integration.
//!
//! This crate is a placeholder in M1. A later milestone will install and
//! maintain **non-dynamic-session** WFP filters that:
//!
//! - block public IPv4/IPv6 on physical interfaces by default;
//! - allow the dataplane process to the current first-hop IP and port;
//! - allow the TUN interface, loopback, DHCP, and the current physical NIC
//!   subnet (TCP/UDP port 53 must not leave via the LAN exception).
//!
//! Dynamic sessions may be used only as an aid; they must not be the sole
//! crash-protection mechanism. M1 does not include Windows APIs or a WFP
//! implementation, so this crate stays platform-independent.
