//! Manually requested port check. Never accept the destination from IPC.
//! This is a TCP handshake only. The sole resolved endpoint is pinned by
//! value, and the probe never authenticates, writes data or retries.
use super::*;
use crate::core::PortTarget;
use crate::protocol::FrontCheckResult as Outcome;
use nextfo_core::capability::{front_wire_transport, WireTransport};
use std::net::SocketAddr;
use std::time::Duration;

const MAX_DIAL: Duration = Duration::from_millis(1500);

// Conservative public unicast subset. This also excludes IPv4-mapped,
// scoped, translation, documentation, benchmark and transition ranges.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !matches!(
            v4.octets(),
            [0 | 10 | 127 | 224..=255, ..]
                | [100, 64..=127, ..]
                | [169, 254, ..]
                | [172, 16..=31, ..]
                | [192, 0, 0 | 2, _]
                | [192, 31, 196, _]
                | [192, 52, 193, _]
                | [192, 88, 99, _]
                | [192, 168, ..]
                | [192, 175, 48, _]
                | [198, 18 | 19, ..]
                | [198, 51, 100, _]
                | [203, 0, 113, _]
        ),
        IpAddr::V6(v6) => {
            let [a, b, c, ..] = v6.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b, c),
                    (0x2001, 0..=0x1ff | 0xdb8, _)
                        | (0x2002, _, _)
                        | (0x2620, 0x4f, 0x8000)
                        | (0x3fff, 0..=0xfff, _)
                )
        }
    }
}

// Absolute DNS name only. Avoid search suffixes and local-name/numeric
// shortcuts. Every answer must also pass the numeric public address gate.
fn absolute_name(host: &str) -> Option<String> {
    let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    let (_, tld) = name.rsplit_once('.')?;
    if name.len() > 252
        || !tld.bytes().any(|b| b.is_ascii_alphabetic())
        || matches!(
            tld,
            "local"
                | "localhost"
                | "localdomain"
                | "lan"
                | "home"
                | "internal"
                | "arpa"
                | "test"
                | "invalid"
                | "example"
                | "onion"
                | "alt"
        )
        || !name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return None;
    }
    Some(format!("{name}."))
}

impl<H: SessionHost> ServiceSession<H> {
    fn route_copy(&mut self, sid: &str, id: &PortTarget) -> Option<SecretBytes> {
        if let PortTarget::Exit(exit) = id {
            return self.host.listed_exit_bytes(sid, *exit);
        }
        self.host
            .store_read(sid, StoreItem::SubscriptionCopy)
            .ok()?
            .map(SecretBytes::from)
    }

    pub(super) fn probe_front_port(
        &mut self,
        caller: &CallerIdentity,
        id: &PortTarget,
        clean: &mut dyn FnMut() -> bool,
        ms: &mut Option<u32>,
    ) -> Option<Outcome> {
        let sid = caller_store(Some(caller)).ok()?;
        if !caller.is_interactive || self.running.is_some() || self.cleanup_pending {
            return None;
        }
        let context = self.host.front_port_context()?;
        if context.is_cleanup() {
            return None;
        }
        context.remaining().ok()?;
        let (revision, host, port) = {
            let bytes = self.route_copy(sid, id)?;
            let (server, port) = match id {
                PortTarget::Front(key) => {
                    let node = resolve_front_ref(&bytes, key.as_str()).ok()?;
                    if front_wire_transport(&node.kind) != WireTransport::Tcp {
                        return Some(Outcome::Unsupported);
                    }
                    (node.server, node.port)
                }
                PortTarget::Exit(_) => {
                    let landing = nextfo_exitfile::parse_bytes(&bytes).ok()?.landing;
                    if !landing.enabled_for_connect()
                        || matches!(landing.params, nextfo_core::LandingParams::Hysteria2 { .. })
                    {
                        return Some(Outcome::Unsupported);
                    }
                    (landing.server, landing.port)
                }
            };
            if matches!(port, 0 | 7897) {
                return None;
            }
            (source_revision(&bytes), server, port)
        };
        let addr = match host.parse::<IpAddr>() {
            Ok(ip) => ip,
            Err(_) => {
                let dns = absolute_name(&host)?;
                if !clean() {
                    return None;
                }
                context.remaining().ok()?;
                let answers = self.host.front_port_lookup(&dns, &context)?;
                if answers.iter().any(|ip| !public(*ip)) {
                    return None;
                }
                *answers.first()?
            }
        };
        if !public(addr) {
            return None;
        }
        let mut current = |s: &mut Self| {
            context.remaining().is_ok()
                && s.route_copy(sid, id)
                    .is_some_and(|bytes| source_revision(&bytes) == revision)
                && clean()
        };
        if !current(self) {
            return None;
        }
        let budget = context.remaining().ok()?.min(MAX_DIAL);
        let started = std::time::Instant::now();
        let reached = self
            .host
            .front_port_dial(SocketAddr::new(addr, port), budget)?;
        let elapsed = started.elapsed();
        if !current(self) || context.remaining().is_err() {
            return None;
        }
        Some(if reached {
            *ms = Some(elapsed.as_millis().clamp(1, u32::MAX as u128) as u32);
            Outcome::Reachable
        } else {
            Outcome::Unreachable
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_gate_refuses_special_and_transition_addresses() {
        for ip in [
            "0.0.0.0",
            "100.64.0.1",
            "169.254.1.1",
            "172.31.0.2",
            "192.168.1.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.2",
            "203.0.113.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "64:ff9b::1",
            "2001:db8::1",
            "2001::1",
            "2002::1",
            "3fff::1",
            "fc00::1",
            "fe80::1",
            "ff02::1",
        ] {
            assert!(!public(ip.parse().unwrap()));
        }
        assert!(public("2606:4700:4700::1111".parse().unwrap()));
    }
}
