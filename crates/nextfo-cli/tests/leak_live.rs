//! Live leak regression for `connect --tun --guard` (M5 PR-c item 3).
//!
//! **Never run in CI or on the dev box.** Every test is `#[ignore]` and also
//! refuses to start unless `NEXTFO_LEAK_LIVE=1`. Run by hand on a disposable
//! Windows VM while a guarded session is up in another console, following
//! `docs/m5-live-test-checklist.md`:
//!
//! `cargo test -p nextfo-cli --test leak_live -- --ignored --test-threads=1`
//!
//! No addresses live in the repo; the tester supplies them:
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `NEXTFO_LEAK_LIVE` | must be `1` |
//! | `NEXTFO_LEAK_NIC_V4` | IPv4 address of the physical NIC (direct sends are bound to it) |
//! | `NEXTFO_LEAK_NIC_V6` | optional: global IPv6 address of the physical NIC |
//! | `NEXTFO_LEAK_V4_TARGET` | public `ip:port` reachable when the guard is off (e.g. a TCP 443 host) |
//! | `NEXTFO_LEAK_V6_TARGET` | optional: public `[ipv6]:port` |
//! | `NEXTFO_LEAK_DNS_SERVER` | public resolver IP (port 53 is used) |
//! | `NEXTFO_EGRESS_URL` | `http://host/path` returning the caller's IP as plain text |
//! | `NEXTFO_EXPECTED_EGRESS` | the expected egress, written in reports only as `<EGRESS>` |
//!
//! "Blocked" means the send fails or no reply arrives before the timeout.
//! Each blocked check has a guard-off baseline in the checklist so a silent
//! network cannot make it pass vacuously.

#![cfg(windows)]

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(4);

fn live_env(name: &str) -> String {
    assert_eq!(
        std::env::var("NEXTFO_LEAK_LIVE").as_deref(),
        Ok("1"),
        "live leak test: set NEXTFO_LEAK_LIVE=1 (disposable VM only)"
    );
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn opt_env(name: &str) -> Option<String> {
    live_env("NEXTFO_LEAK_LIVE");
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn ip_env(name: &str) -> IpAddr {
    live_env(name).parse().expect("IP address")
}

fn sock_env(name: &str) -> SocketAddr {
    live_env(name).parse().expect("ip:port")
}

/// TCP connect from a socket bound to `local` (the physical NIC address),
/// non-blocking with a timeout. True if the handshake completed.
fn bound_tcp_connects(local: IpAddr, target: SocketAddr) -> bool {
    use windows_sys::Win32::Networking::WinSock::{
        bind, closesocket, connect, ioctlsocket, select, socket, AF_INET, AF_INET6, FD_SET,
        FIONBIO, INVALID_SOCKET, IPPROTO_TCP, SOCKADDR, SOCK_STREAM, TIMEVAL,
    };
    // std initializes Winsock on first use.
    let _ = UdpSocket::bind("127.0.0.1:0");
    fn raw(a: SocketAddr) -> ([u8; 28], i32) {
        let mut b = [0u8; 28];
        match a {
            SocketAddr::V4(v4) => {
                b[0..2].copy_from_slice(&AF_INET.to_ne_bytes());
                b[2..4].copy_from_slice(&v4.port().to_be_bytes());
                b[4..8].copy_from_slice(&v4.ip().octets());
                (b, 16)
            }
            SocketAddr::V6(v6) => {
                b[0..2].copy_from_slice(&AF_INET6.to_ne_bytes());
                b[2..4].copy_from_slice(&v6.port().to_be_bytes());
                b[8..24].copy_from_slice(&v6.ip().octets());
                (b, 28)
            }
        }
    }
    let af = if target.is_ipv4() { AF_INET } else { AF_INET6 };
    // SAFETY: plain Winsock calls on a socket owned by this function; the
    // address buffers outlive each call.
    unsafe {
        let s = socket(i32::from(af), SOCK_STREAM, IPPROTO_TCP);
        if s == INVALID_SOCKET {
            return false;
        }
        let (lb, ll) = raw(SocketAddr::new(local, 0));
        let mut ok = bind(s, lb.as_ptr().cast::<SOCKADDR>(), ll) == 0;
        let mut nb: u32 = 1;
        ok = ok && ioctlsocket(s, FIONBIO, &mut nb) == 0;
        if ok {
            let (tb, tl) = raw(target);
            let _ = connect(s, tb.as_ptr().cast::<SOCKADDR>(), tl);
            let mut w = FD_SET {
                fd_count: 1,
                fd_array: [0; 64],
            };
            w.fd_array[0] = s;
            let mut e = w;
            let tv = TIMEVAL {
                tv_sec: TIMEOUT.as_secs() as i32,
                tv_usec: 0,
            };
            let n = select(0, std::ptr::null_mut(), &mut w, &mut e, &tv);
            ok = n > 0 && w.fd_count == 1 && e.fd_count == 0;
        }
        closesocket(s);
        ok
    }
}

/// Sends `payload` from a socket bound to `local` and waits for any reply.
fn udp_gets_reply(local: IpAddr, target: SocketAddr, payload: &[u8]) -> bool {
    let sock = match UdpSocket::bind(SocketAddr::new(local, 0)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    sock.set_read_timeout(Some(TIMEOUT)).unwrap();
    if sock.send_to(payload, target).is_err() {
        return false;
    }
    let mut buf = [0u8; 1500];
    sock.recv_from(&mut buf).is_ok()
}

/// A DNS query (recursion desired) for `name`, type `qtype`.
fn dns_query(name: &str, qtype: u16) -> Vec<u8> {
    let mut q = vec![0x4e, 0x58, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in name.trim_end_matches('.').split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&qtype.to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes());
    q
}

#[test]
#[ignore = "live leak check; disposable VM with a guarded session only"]
fn direct_public_ipv4_is_blocked() {
    let target = sock_env("NEXTFO_LEAK_V4_TARGET");
    let nic = ip_env("NEXTFO_LEAK_NIC_V4");
    assert!(target.is_ipv4());
    // Bound UDP from the NIC to the public target (any port) must not get
    // through; TCP to the target must not complete outside the TUN.
    assert!(
        !bound_tcp_connects(nic, target),
        "direct IPv4 TCP from the NIC connected: LEAK"
    );
    assert!(
        !udp_gets_reply(nic, target, b"nextfo-leak-probe"),
        "direct IPv4 UDP from the NIC got a reply: LEAK"
    );
}

#[test]
#[ignore = "live leak check; disposable VM with a guarded session only"]
fn direct_public_ipv6_is_blocked() {
    let (Some(nic), Some(target)) = (
        opt_env("NEXTFO_LEAK_NIC_V6"),
        opt_env("NEXTFO_LEAK_V6_TARGET"),
    ) else {
        eprintln!("no IPv6 on this VM; record as N/A in the checklist");
        return;
    };
    let nic: IpAddr = nic.parse().expect("IPv6");
    let target: SocketAddr = target.parse().expect("[ipv6]:port");
    assert!(
        !udp_gets_reply(nic, target, b"nextfo-leak-probe"),
        "direct IPv6 UDP from the NIC got a reply: LEAK"
    );
    assert!(
        !bound_tcp_connects(nic, target),
        "direct IPv6 TCP from the NIC connected: LEAK"
    );
    assert!(
        TcpStream::connect_timeout(&target, TIMEOUT).is_err(),
        "IPv6 TCP to a public target connected: LEAK (the TUN path is IPv4-only, so IPv6 must be blocked)"
    );
}

#[test]
#[ignore = "live leak check; disposable VM with a guarded session only"]
fn direct_dns_53_is_blocked() {
    let nic = ip_env("NEXTFO_LEAK_NIC_V4");
    let server = SocketAddr::new(ip_env("NEXTFO_LEAK_DNS_SERVER"), 53);
    assert!(
        !udp_gets_reply(nic, server, &dns_query("example.com", 1)),
        "direct UDP 53 from the NIC got an answer: DNS LEAK"
    );
    assert!(
        !bound_tcp_connects(nic, server),
        "direct TCP 53 from the NIC connected: DNS LEAK"
    );
}

#[test]
#[ignore = "live leak check; disposable VM with a guarded session only"]
fn implicit_mdns_and_llmnr_are_blocked() {
    let nic = ip_env("NEXTFO_LEAK_NIC_V4");
    let mdns = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 251)), 5353);
    let llmnr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(224, 0, 0, 252)), 5355);
    assert!(
        !udp_gets_reply(nic, mdns, &dns_query("_services._dns-sd._udp.local", 12)),
        "mDNS query got an answer: LEAK"
    );
    assert!(
        !udp_gets_reply(nic, llmnr, &dns_query("nextfo-leak-probe", 1)),
        "LLMNR query got an answer: LEAK"
    );
}

#[test]
#[ignore = "live leak check; disposable VM with a guarded session only"]
fn requests_through_the_tun_work_and_exit_at_egress() {
    let url = live_env("NEXTFO_EGRESS_URL");
    let expected = live_env("NEXTFO_EXPECTED_EGRESS");
    let rest = url.strip_prefix("http://").expect("http:// URL");
    let (host, path) = rest
        .split_once('/')
        .map_or((rest, "/".to_string()), |(h, p)| (h, format!("/{p}")));
    let addr = (if host.contains(':') {
        host.to_string()
    } else {
        format!("{host}:80")
    })
    .to_socket_addrs()
    .expect("resolve through the TUN DNS")
    .next()
    .expect("an address");
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(15)).expect("TCP via TUN");
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    write!(
        s,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: nextfo-leak-live\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut body = String::new();
    s.read_to_string(&mut body).expect("response");
    let text = body.split("\r\n\r\n").nth(1).unwrap_or("").trim();
    // Never print the address itself.
    assert!(
        text.contains(expected.trim()),
        "egress mismatch: response is not <EGRESS>"
    );
}
