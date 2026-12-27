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
  `enhanced-mode: fake-ip`, and `respect-rules: true`. The synthetic range
  `198.19.0.1/16` is separate from the TUN gateway subnet. This lets the
  sidecar answer eligible queries without waiting for upstream DoH.
  There is no fake-ip filter for `*.lan`/`*.local` (G-21): filtered
  names would resolve for real through the landing DoH, leaking LAN
  names. LAN access by literal IP still uses the LAN permit.
- Nameservers are DoH to well-known anycast IP literals and no
  default-nameserver is emitted (G-21): a plaintext default resolver
  could re-resolve the landing hostname on the physical interface.
- `tun.dns-hijack: true` is set. On Windows, clash-rs v0.10.12 also sets
  the TUN adapter's DNS to `1.1.1.1` so that queries can be hijacked (Windows
  only accepts a DNS server on port 53; it cannot point the adapter at a
  non-53 clash listener).
- After TUN is up, nextfo points the **physical NIC** DNS at `1.1.1.1` as
  well, so `Resolve-DnsName` follows the split default route into the TUN
  and is hijacked. The original NIC DNS servers (DHCP or static) are
  snapshotted and restored on stop.
- Every physical NIC holding an IPv4 default route gets the same
  treatment: the DNS hijack/restore covers all of them, snapshotted
  before any DNS change (a snapshot failure refuses the connection
  instead of starting with a DNS leak on one NIC). IPv6 DNS is
  hijacked too, to a public anycast address inside `2000::/3`
  (`2606:4700:4700::1111`), so IPv6 queries hit the unreachability
  route instead of a LAN resolver and resolution falls back to the
  hijacked IPv4 path; both families are snapshotted and restored.
  Bypass routes still use the primary (lowest-metric) NIC only: host
  bypass needs the one egress gateway, and every NIC's LAN prefixes
  already have interface routes (the WFP LAN permit is policy-side).
  A NIC that appears mid-session is picked up when the DNS apply is
  re-invoked (the session refresh path is the intended caller; until
  it calls it, coverage starts at the next apply). Unverified on a
  live machine: whether `Set-DnsClientServerAddress` scopes a static
  write to the address family of the given servers, and whether
  `-ResetServerAddresses` resets both families (restore assumes it
  does and writes static families back after a reset).
- Landing and front hostnames are resolved **before** TUN is up, using the
  system resolver. After TUN is up, nextfo never falls back to system DNS
  for those hosts.

Leftover hole in M3 alone: plaintext UDP/TCP port 53 can still leave the
physical NIC (for example if an app or the OS talks to a LAN resolver, or
if DHCP/LLMNR/mDNS/NetBIOS name services fire). M3 does not install WFP
filters. M4 PR-a adds the WFP guard (`docs/policy/m4-wfp.md`) whose rule
set blocks port 53, 5353, 5355, and 137–139 on every non-TUN interface
(not covered by the LAN permit). Live closure is **pending a permitted K93
run**; until then this hole is not claimed closed.

## IPv6

Public IPv6 is unreachable by default.

- The generated profile sets `ipv6: false` at the root and in `dns`, and
  does **not** set `tun.gateway-v6`. clash-rs v0.10.12 therefore does not
  add IPv6 default routes via TUN.
- nextfo installs temporary IPv6 unreachability routes for the global
  unicast range `2000::/3` (via the loopback interface) so that an existing
  physical default IPv6 route is not used. These routes are removed on stop.
  Unverified: the exact-key receipt compares the route's NextHop against
  `::`; what live `Get-NetRoute` reports for a loopback route has not
  been confirmed, so a mismatch would surface as a duplicate-route
  setup failure rather than silent reuse.

Leftover holes in M3 alone:

- Link-local, ULA, and other non-`2000::/3` ranges are not blocked.
- Teredo, 6to4, ISATAP, or a later-installed IPv6 default may reappear.
- Without WFP, a process can still try to use IPv6 if a route exists.

M4 PR-a adds a WFP block for public IPv6 (`2000::/3`) and a default block
for all other non-tunnel IPv6 except loopback, link-local, DHCPv6, and the
current NIC subnet (`docs/policy/m4-wfp.md`). Live closure is **pending a
permitted K93 run**.

## UDP

Ordinary public UDP, including QUIC on UDP 443, **relays through the
landing** (policy change 2026-12-15, user decision: DNS-only dropped QUIC
and made web browsing visibly slower than single-hop clients).

Generated clash-rs rules (TUN mode only): a single
`MATCH,nextfo-landing` — TCP and UDP both go through the landing. DNS
hijack still intercepts port 53 before rules, so application DNS keeps
resolving through the tunnel DoH path above.

DHCP (UDP 67/68) is excepted because it is on the physical NIC subnet and
uses the existing, more-specific LAN routes, so it never enters TUN. nextfo
does not change the NIC's DHCP address assignment.

The landing proxy object has `udp: true`; the front proxy object keeps
`udp: false` (the front never relays UDP itself; landing UDP rides the
front TCP connection in two-hop mode, which is unverified live). Whether
clash-rs v0.10.12 UDP relay actually performs on a live machine is a
real-machine check: if QUIC blackholes instead of relaying, browsers fall
back to TCP after a timeout and this policy must be revisited.

## Restore

On Ctrl+C or a normal stop, nextfo must restore TUN, routes, and DNS
completely: delete split default routes left by clash-rs if they linger
(only a row matching the exact key — split destination, the Nextfo TUN
adapter's interface index, and the TUN gateway as next hop — is
deleted; duplicates or foreign rows are left alone and the cleanup
reports an error instead of deleting), remove bypass and IPv6-block
routes nextfo added, restore the physical NIC DNS, and delete the
temporary sidecar profile. The machine must be able to use the
internet without nextfo afterwards.

clash-rs v0.10.12's Windows `maybe_routes_clean_up` is a no-op, so nextfo
cannot rely on the sidecar to restore routes or DNS.

If restore is refused because the physical adapter's identity could not
be confirmed (adapter replaced, down, or the probe failed), the DNS
hijack and bypass routes are retained on purpose and the block stays.
Recovery: retry stopping with the same adapter present; do not run
`guard unlock` expecting DNS/routes to be restored, because unlock only
removes WFP filters. The flow layer exposes an independent
`retry_restore` entry for a caller that still holds the steps owner
after a failed stop; a CLI/service retry command is the intended
wiring and does not exist yet.

If the process died and no owner or ledger survives, the dataplane
orphan recovery (`recover_orphaned_tun_state`, wired as
`nextfo-cli guard recover-orphaned --i-understand` and run by the
service after a pending journal replay) cleans only exact-match leftovers: DNS reset to DHCP on
interfaces whose IPv4 and IPv6 servers are exactly the hijack pair,
the verified split-default cleanup, and the IPv6 block route on its
exact key. Landing/front bypass host routes are deliberately not
touched — without the ledger their ownership cannot be proven. If the
adapter is gone for good, reset the DNS servers on the affected
interface(s) by hand (`Set-DnsClientServerAddress
-ResetServerAddresses`, or the previously snapshotted static servers)
and remove the host bypass routes that point at the old gateway.
