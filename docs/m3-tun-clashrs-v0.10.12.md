# clash-rs v0.10.12 Windows TUN: fields that take effect

Checked against the pinned commit `2f62452678211746348b97e72fee0e78b8dc1b40`
(`clash-lib` `TunConfig`, convert path, TUN runner, and
`proxy/tun/routes/windows.rs`). Nextfo only emits fields that this release
actually honours on Windows.

## Fields Nextfo emits (they take effect)

| Field | Effect on Windows in v0.10.12 |
| --- | --- |
| `tun.enable` | Starts the TUN runner. |
| `tun.device-id` (aliases `device`, `device-url`) | `dev://<name>` or a bare name. Optional `?guid=` is supported; otherwise a deterministic UUID v5 is derived from the name so the same adapter is reused. |
| `tun.gateway` | IPv4 address/prefix of the adapter (Nextfo uses `198.18.0.1/24`). |
| `tun.route-all` | Adds `0.0.0.0/1` and `128.0.0.0/1` via the TUN adapter (`CreateIpForwardEntry2`, metric 0). This is the Windows equivalent of "send public IPv4 into TUN". It is **not** mihomo `auto-route`. |
| `tun.dns-hijack` | A bool, or a list which is treated as `true` (the list contents are ignored). UDP/53 packets that already entered TUN are answered by clash-rs DNS. When `route-all` is also set, the TUN adapter's DNS is set to `1.1.1.1` because Windows can only use a DNS server on port 53. |
| `tun.mtu` | Passed to tun-rs (Nextfo uses `1500`; the crate default on Windows is `65535`). |
| `tun.routes` | Used only when `route-all` is false. Nextfo uses `route-all` and does not emit `routes`. |
| `tun.gateway-v6` | Would add an IPv6 address and, with `route-all`, IPv6 `/1` defaults. Nextfo **omits** this so public IPv6 is not taken over by TUN. |

Related non-`tun.*` settings that also take effect and are emitted in TUN
mode: `dns.enable`, `dns.ipv6`, `dns.listen`, `dns.enhanced-mode`,
`dns.nameserver`, `dns.default-nameserver`, `dns.respect-rules`, `ipv6`,
and `rules`.

A loopback `socks-port` is still emitted in TUN mode as a **readiness
probe** only. Live TUN checks must not use that SOCKS port.

## Fields that are ignored or do not exist (do not emit)

- `stack` (for example `system` / `gvisor` / `lwip`): accepted as an
  unknown key and ignored. The Windows path is always the userspace
  netstack (`watfaq_netstack`). There is no "wintun system stack" switch.
- `auto-route`, `strict-route`, `endpoint-independent-nat`,
  `inet4-address`, `inet6-address`, `dns-hijack` as a list of listen
  addresses: not in `TunConfig`. They do not take effect.
- `so-mark`, `route-table`: parsed but Linux-only.
- A config path for `wintun.dll`: not a clash-rs field. The DLL must sit
  next to `clash-rs.exe` (see `docs/m3-wintun.md`).

## Things v0.10.12 TUN cannot do on Windows (Nextfo fills some of these)

- **No route or DNS restore.** `maybe_routes_clean_up` on Windows is a
  no-op. Nextfo snapshots and restores routes and DNS itself.
- **No automatic bypass of the VPS or front IP.** `route-all` does not
  exclude the landing or front. Without a more-specific physical-NIC
  route, the chain would loop into TUN. Nextfo installs `/32` (and `/128`)
  exceptions for those addresses *before* TUN is up.
- **No automatic LAN exception.** Existing more-specific NIC subnet
  routes usually remain; Nextfo still records the current physical NIC
  subnet in the exception list and does not change DHCP addressing.
- **No process-level fwmark / interface-bypass** like Linux `so-mark`.
  Sidecar DIRECT traffic can be captured by the split default. Nextfo
  sets `dns.respect-rules: true` and uses DoH nameservers so resolver
  traffic goes through the landing, not DIRECT.
- **No full port-53 block on the physical NIC.** DNS hijack only sees
  packets that already entered TUN. WFP in M4 is required to block
  leftover plaintext DNS.
- **No built-in "public IPv6 off".** Omitting `gateway-v6` only means
  clash-rs will not route IPv6 via TUN; an existing physical IPv6 default
  still works unless Nextfo adds unreachability routes.
- **No UDP policy of its own.** UDP that entered TUN is otherwise
  forwarded. Nextfo drops public UDP with `NETWORK,UDP,REJECT` (DNS/53
  excepted in-rules; DHCP excepted because it stays on the NIC).
- **First-time wintun driver install** requires Administrator. Nextfo
  refuses to start if the process is not elevated, and refuses if another
  TUN/VPN adapter already owns the default route (for example Clash Verge
  TUN). It will not modify or restart Clash Verge.


## Runtime selection and child exit recovery (2026-11-28)

Nextfo selects an IPv4 default route on an adapter reporting
`HardwareInterface=true`, with the lowest combined route/interface metric.
Virtual switches (including Hyper-V Default Switch) cannot be selected.
The selected adapter alias is written to the effective forwarding rules as
`interface=<alias>` before starting the sidecar (see below). The top-level
`interface` field is retained for clarity but is parsed-only in this pinned
release. The alias is not hardcoded to one machine.

The sidecar reserves an available high loopback port for both TCP and UDP
and writes it to `dns.listen`. It releases those sockets immediately before
spawn, so a small release/spawn bind race remains. The loopback DNS listener
is separate from TUN interception: pinned v0.10.12's UDP/53 hijack calls its
in-process resolver directly (`proxy/tun/datagram.rs`), rather than forwarding
to `dns.listen`. Keep `tun.dns-hijack: true` and the physical adapter's DNS
hijack target on standard DNS port 53. No process occupying port 53 is changed.

The CLI checks actual child liveness at most every 250 ms while connected,
alongside its Ctrl+C and network-change handling. Unexpected child exit or
inspection failure ends the wait and runs route/DNS restoration immediately.
For guarded sessions the WFP block stays installed on this failure, including
when `--unlock-on-exit` was requested. The error does not print child logs,
configuration, or an exit address. Startup failures use the same cleanup path.


### Readiness before physical DNS mutation

A loopback SOCKS listener or an adapter LUID alone does not prove TUN startup
succeeded: clash-rs v0.10.12 can keep running after its separate TUN task fails.
The shared sidecar start path now waits for the exact `nextfo` adapter to report
operational Up, its configured IPv4 gateway/prefix in Preferred state, and both
IPv4 split default routes on that adapter. It checks the child before each probe
and once more after a successful snapshot. This gate applies to unguarded CLI,
guarded CLI, and service sessions before their physical DNS setup is reachable.
Readiness failures stop the child and return a fixed error without helper output;
guarded callers restore bypass routes and retain their phase-1 WFP block.

No adapter-description substring is required: tun-rs can use the configured name
as the adapter's tunnel description. The sidecar no longer requests a raw log
file (`-l`); stdout/stderr remain discarded. Upstream log output may contain
addresses, and its file appender does not create a missing log file.


### Effective outbound binding in v0.10.12

Source inspection found that top-level `interface` is converted into
`General.interface` (`config/internal/convert/general.rs`) but is not read by
runtime initialization. `lib.rs::create_components` calls `init_net_config`
with only the TUN mark; `app/net/mod.rs` still selects its default interface
heuristically. On a machine with virtual switches, emitting the top-level field
alone therefore does not pin physical egress.

The pinned release does apply per-rule options: `interface=<alias>` is parsed
by `config/internal/rule.rs`, used by `app/dispatcher/dispatcher_impl.rs` for
TCP/UDP sessions, and by `app/dns/runtime.rs::pick_outbound` when DNS respects
rules. Nextfo appends this option to both forwarding rules: the UDP/53 composite
and `MATCH,nextfo-landing`. The `NETWORK,UDP,REJECT` rule stays unchanged. TUN
DNS interception still uses its internal resolver; its DoH upstream dials match
the pinned `MATCH` rule and use the same physical interface.

Aliases with commas, parentheses, control characters, or boundary whitespace
are refused with a fixed error rather than changing the selected interface or
rule grammar. Chinese aliases and ordinary internal spaces are preserved.
No WFP exception, direct fallback, dependency, or upstream patch is introduced.
