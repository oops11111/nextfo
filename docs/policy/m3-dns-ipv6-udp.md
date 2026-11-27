# M3 DNS, IPv6, and UDP policy (Windows TUN)

This is the product policy for M3 PR-a. It applies when the clash-rs sidecar
is started with a TUN inbound (`nextfo-cli connect --tun`). The default
path remains **single-hop to the VPS**. Two-hop is still opt-in and only
starts when `--front-id` or `--front-name` is given with `--sub-file`.

Placeholders used in this document and in related reports:

- `<EGRESS>` — the expected public IPv4 seen through the tunnel (exact-match
  target). The real address is never written in the repo, PRs, or fixtures.
- `<VPS>` — the landing host (never a real node address in the repo).
- `<FRONT>` — an optional front hop (never a real node address in the repo).
- `<ss-port>` — the historical SS port placeholder.

## DNS

All application DNS must go through the tunnel.

- The generated sidecar profile enables clash-rs `dns` with `ipv6: false`,
  `enhanced-mode: redir-host`, and `respect-rules: true`, so upstream
  resolvers are queried through the landing instead of DIRECT.
- Nameservers are DoH to well-known anycast addresses, so default-nameserver
  (DIRECT) is not needed to resolve resolver hostnames.
- `tun.dns-hijack: true` is set. On Windows, clash-rs v0.10.12 also sets
  the TUN adapter's DNS to `1.1.1.1` so that queries can be hijacked (Windows
  only accepts a DNS server on port 53; it cannot point the adapter at a
  non-53 clash listener).
- After TUN is up, nextfo points the **physical NIC** DNS at `1.1.1.1` as
  well, so `Resolve-DnsName` follows the split default route into the TUN
  and is hijacked. The original NIC DNS servers (DHCP or static) are
  snapshotted and restored on stop.
- Landing and front hostnames are resolved **before** TUN is up, using the
  system resolver. After TUN is up, nextfo never falls back to system DNS
  for those hosts.

Leftover hole until M4 (WFP): plaintext UDP/TCP port 53 can still leave the
physical NIC (for example if an app or the OS talks to a LAN resolver, or
if DHCP/LLMNR/mDNS/NetBIOS name services fire). M3 does not install WFP
filters. Full blocking of port 53 on the physical NIC is M4 work.

## IPv6

Public IPv6 is unreachable by default.

- The generated profile sets `ipv6: false` at the root and in `dns`, and
  does **not** set `tun.gateway-v6`. clash-rs v0.10.12 therefore does not
  add IPv6 default routes via TUN.
- nextfo installs temporary IPv6 unreachability routes for the global
  unicast range `2000::/3` (via the loopback interface) so that an existing
  physical default IPv6 route is not used. These routes are removed on stop.

Leftover holes until M4:

- Link-local, ULA, and other non-`2000::/3` ranges are not blocked.
- Teredo, 6to4, ISATAP, or a later-installed IPv6 default may reappear.
- Without WFP, a process can still try to use IPv6 if a route exists.

## UDP

Ordinary public UDP, including QUIC on UDP 443, is **dropped by default**.

Generated clash-rs rules (TUN mode only):

1. `AND,((NETWORK,UDP),(DST-PORT,53)),nextfo-landing` — DNS UDP through the
   landing, so hijacked queries can be resolved through the tunnel if needed.
2. `NETWORK,UDP,REJECT` — every other UDP packet that entered TUN is dropped.
3. `MATCH,nextfo-landing` — TCP and the rest go through the landing.

DHCP (UDP 67/68) is excepted because it is on the physical NIC subnet and
uses the existing, more-specific LAN routes, so it never enters TUN. nextfo
does not change the NIC's DHCP address assignment.

The landing and front proxy objects still have `udp: false`. Whether the SS
landing *could* carry UDP is a live trial question; the default remains
drop regardless of the trial result. Enabling public UDP is a later, explicit
policy change, not the M3 default.

## Restore

On Ctrl+C or a normal stop, nextfo must restore TUN, routes, and DNS
completely: delete split default routes left by clash-rs if they linger,
remove bypass and IPv6-block routes nextfo added, restore the physical NIC
DNS, and delete the temporary sidecar profile. The machine must be able to
use the internet without nextfo afterwards.

clash-rs v0.10.12's Windows `maybe_routes_clean_up` is a no-op, so nextfo
cannot rely on the sidecar to restore routes or DNS.
