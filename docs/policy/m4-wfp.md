# M4 WFP guard policy (user mode)

This is the product policy for M4 (`nextfo-guard`, `nextfo-cli guard …`, and
since M4 PR-c `nextfo-cli connect --tun --guard`).
It complements `docs/policy/m3-dns-ipv6-udp.md`. Placeholders: `<EGRESS>`,
`<VPS>`, `<FRONT>`, `<ss-port>`; fixtures use only `example.com`,
`203.0.113.0/24`, and `2001:db8::/32`.

Status of this PR: library + CLI + unit tests. **No live `guard apply` has
been run on K93.** The M3 leftover holes are not claimed closed until a
permitted live run fills the table in the PR.

Offline recovery: [`docs/m4-wfp-recovery.md`](../m4-wfp-recovery.md).

## Order of implementation

Emergency unlock and cleanup were built and unit-tested **first**, before
rule generation and apply, so that a later permitted run cannot leave the
machine permanently offline.

## Fixed identities

All Nextfo objects sit under fixed, documented keys (`crates/nextfo-guard/src/ids.rs`):

| Object | Key | Display name |
| --- | --- | --- |
| Provider | `{14e3bb9a-857b-4c2e-b892-ead698f86c08}` | `Nextfo Guard` |
| Sublayer | `{9cc6b19d-e14d-45d0-83df-446e33387fd3}` | `Nextfo Guard sublayer` |
| Filters | `{7f30e8bf-c7ab-49b8-8566-9a4100b4XXXX}` (`XXXX` = rule index, hex) | `Nextfo: <action> <kind> <label> (<v4/v6>)` |

Cleanup / unlock delete a filter only if it names the Nextfo provider, sits
in the Nextfo sublayer, or uses a Nextfo filter key; then the Nextfo
sublayer and provider. Nothing else is ever deleted. Filter names never
contain addresses.

The provider has **no** `serviceName`. BFE loads persistent objects at
start only if their provider has no service name or that service is
auto-start; with no service name the guard is always reloaded after a
reboot (fail-closed) **once BFE has started and loaded the persistent
objects**. There is no boot-time filter (`FWPM_FILTER_FLAG_BOOTTIME`
is not used): the window between boot and BFE loading the objects is
**not** covered, and no claim in this document covers it. Until a
boot-time set lands, "reboot stays fail-closed" means "after BFE
start", not "from the first packet". M5 must keep this in mind before
attaching a service.

Boot-time design constraints, verified against Microsoft's WFP
documentation (P1-9 / G-8, 2026-12-13, reaffirmed 2026-12-25; not yet
verified on a live machine). Acceptance for closing G-8, in order:
(1) a permitted live run answering the open questions below;
(2) a duplicate boot-time set with its own keys, installed and
removed atomically with the persistent set (unlock/cleanup delete
both, status accounts for both); (3) a reboot test proving no
uncovered window and no bricked apply if a boot-time add is
rejected. Until (1) exists, no boot-time code lands:

- `FWPM_FILTER_FLAG_BOOTTIME` and `FWPM_FILTER_FLAG_PERSISTENT`
  cannot be set on the same filter. A boot-time set is therefore a
  **second, duplicate filter set** with its own keys, not a flag
  change on the existing set.
- Boot-time filters are enforced from TCP/IP stack start and disabled
  when BFE starts; the handoff to persistent filters is documented as
  atomic when a provider has both, so there is no uncovered window
  between the two sets.
- Open questions that only a live machine can settle, and that block
  implementation: whether `FwpmFilterAdd0` accepts BOOTTIME filters
  at `FWPM_LAYER_ALE_AUTH_CONNECT_V4/V6` with every condition kind
  this policy uses (remote prefix/port, local port, protocol, and
  especially `FWPM_CONDITION_IP_LOCAL_INTERFACE` — a TUN LUID captured
  before reboot may not name the same adapter after it, so the TUN
  permit probably must be excluded from the boot-time set); whether
  boot-time filters may sit in the persistent Nextfo sublayer under
  the persistent provider; how cleanup/status must account for the
  second set; and whether a rejected boot-time add inside the apply
  transaction would abort the whole apply (it must not be able to
  take the persistent set down with it). Blindly adding the flag
  risks exactly that, so no boot-time code lands before a permitted
  live run answers these.
- Related unverified point: Microsoft's `FWPM_FILTER0` page says a
  provider's filters are disabled when BFE starts if the provider has
  no associated service name, which reads against the reload claim
  above. Which behaviour the installed policy actually gets must be
  read back from BFE (`guard status` flags) on a live machine after
  a reboot; until then the reboot claim stays as written and
  unproven either way.

## Dynamic vs persistent sessions

| Kind | Behaviour | Use in Nextfo |
| --- | --- | --- |
| Dynamic session (`FWPM_SESSION_FLAG_DYNAMIC`) | Objects added in the session are removed when the session handle is closed (process exit or crash of the process that opened it). | **Aid only.** Not used in this PR. A dynamic-only guard would fail *open* on crash, which violates the product promise. |
| Non-dynamic session + persistent objects (`FWPM_PROVIDER_FLAG_PERSISTENT`, `FWPM_SUBLAYER_FLAG_PERSISTENT`, `FWPM_FILTER_FLAG_PERSISTENT`) | Objects survive process exit, BFE restart, and reboot. | **Production path.** Crash, `connect` exit, service-not-yet-existing, and reboot (once BFE has loaded the persistent objects; the pre-BFE boot window is uncovered, see above) stay fail-closed until an explicit emergency unlock or cleanup. |

`FwpmEngineOpen0` is called without an `FWPM_SESSION0` (default,
non-dynamic) for apply, unlock, cleanup, and status.

Trade-off: persistent filters are the only way to keep the fail-closed
promise across crashes and reboots, and they are also how a bug can
outlive the process. That is why unlock, cleanup, and the offline
recovery document exist and were built first.

## Transactions and rollback

- `apply` opens one transaction (`FwpmTransactionBegin0`), deletes any
  previous Nextfo objects, adds provider, sublayer, and every filter, then
  `FwpmTransactionCommit0`. Re-running `apply` therefore replaces the policy
  atomically (this is also how a TUN LUID is added later).
- Any error after `FwpmTransactionBegin0`, **including a failed
  `FwpmTransactionCommit0`**, calls `FwpmTransactionAbort0` (nothing
  becomes visible).
- **Re-apply never fails open.** If a Nextfo policy was already installed
  before the attempt, a failed re-apply only aborts: the previous policy
  stays installed and enforced, and the error says so
  (`GuardError::KeptPrevious`). No cleanup runs in that case.
- Only a failed **first** install (no Nextfo object present before) runs
  `cleanup` in a fresh transaction (`GuardError::RolledBack`), so no
  partial Nextfo state is left behind. If that cleanup also fails, the
  error says so and points at `guard cleanup` and the recovery doc.
- The flow lives in a platform-independent module (`txn_flow`) and is
  unit-tested with an in-memory fake engine on every platform: failures at
  begin, cleanup, provider, filter N, before commit, and commit, for both
  first install and re-apply.
- `cleanup` runs in its own transaction and is idempotent: a second run
  reports "nothing to delete".

## Fail-closed rule set

Layers: `FWPM_LAYER_ALE_AUTH_CONNECT_V4` and `_V6`. Weights are `FWP_UINT8`
tiers (higher first). Every rule in a tier has the same action, so the
result never depends on BFE ordering inside a tier.

| Tier (weight) | Action | Rules |
| --- | --- | --- |
| 15 | permit | loopback `127.0.0.0/8`, `::1`; TUN adapter by LUID (v4+v6); first hop: host `/32` or `/128` + port + protocol; DHCP (UDP local 68 → remote 67); DHCPv6 (UDP 546 → 547) |
| 12 | block | remote port 53 (TCP/UDP), 5353 (mDNS), 5355 (LLMNR), 137–139 (NetBIOS), v4 and v6 |
| 8 | permit | current physical NIC subnet(s) (`--lan`); IPv6 link-local `fe80::/10` |
| 2 | block | public IPv6 `2000::/3` |
| 1 | block | everything else, v4 and v6 |

Consequences:

- **DNS only through the tunnel.** The TUN permit (tier 15) beats the
  name-resolution block (tier 12), which beats the LAN permit (tier 8). So
  port 53 is permitted on the TUN adapter and blocked on every other
  interface, including to a LAN resolver or a link-local resolver.
  LLMNR / mDNS / NetBIOS name service are blocked the same way. LAN access
  by IP still works.
- **First hop:** landing when single-hop; front only when two-hop was
  explicitly selected. Only that IP, port, and protocol (Hysteria2 → UDP,
  others → TCP). The landing is never permitted directly in two-hop mode.
  Domains require pre-resolved IPs (`--first-hop-ip`); an unresolved domain
  is an error and nothing is applied. The guard never resolves names.
  The first-hop address must be public unicast: private, CGNAT,
  link-local, and ULA addresses are rejected (G-23), so a rebound
  resolution cannot turn the first-hop permit into a LAN permit. A
  landing/front reachable only at a LAN address is therefore not
  supported by the guard.
- **LAN exception** is only the current NIC subnet (IPv4 `/16` or longer,
  IPv6 `/48` or longer), not all RFC1918. Each `--lan` prefix must also lie
  inside IPv4 private `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`,
  CGNAT `100.64.0.0/10`, link-local `169.254.0.0/16`, or IPv6 ULA
  `fc00::/7` / link-local `fe80::/10`; anything else (public, documentation,
  loopback, multicast) is rejected with `LanNotPrivate` and nothing is
  applied. `extra_lan` exists in the data model and must be empty.
  Accepting a NIC subnet outside these ranges after reading it from the
  adapter is a possible follow-up (needs adapter enumeration, M5).
- **DHCP permit** (UDP 68 → 67) is restricted to remote
  `255.255.255.255/32` plus the IPv4 `--lan` prefix(es) (unicast renewals);
  DHCPv6 (546 → 547) to `ff02::1:2/128`, `fe80::/10`, plus the IPv6 `--lan`
  prefix(es). Several remote-address conditions on one filter are OR'ed by
  WFP (same field key) and AND'ed with the port / protocol conditions; the
  pure evaluator models the same semantics.
- **Public IPv6** is a WFP block (`2000::/3`), not only the M3 routes.
  Link-local stays permitted for NDP / DHCPv6.
- **No application-wide hole.** The first-hop permit is not tied to a whole
  application; `FWPM_CONDITION_ALE_APP_ID` tightening is a possible
  follow-up and would only further narrow the first-hop permit.
- Other sublayers (e.g. Windows Defender Firewall) still apply; a block
  there still wins. The guard only adds blocks and narrow permits.

### TUN adapter not up yet

`apply` without `--tun-luid` installs everything except the TUN permit
(audit shows `tun: pending`). Public traffic stays blocked; the first hop,
loopback, DHCP, and LAN still work, so the sidecar can dial out and bring
up TUN. Re-running `apply` with `--tun-luid` atomically replaces the policy
with one that includes the TUN permit. There is no window in which a
policy without the default block is installed.

## CLI

```text
nextfo-cli guard unlock --i-understand            # alias: emergency-unlock
nextfo-cli guard emergency-unlock --i-understand
nextfo-cli guard cleanup --i-understand
nextfo-cli guard status
nextfo-cli guard plan  (--exit-file <path> [--sub-file <path> --front-id <hex>] |
                        --first-hop-host <host> --first-hop-port <port>)
                       [--first-hop-ip <ip>]... [--lan <cidr>]... [--tun-luid <luid>]
nextfo-cli guard apply --i-understand <same as plan>  # Administrator; not run on K93 yet
```

- Without `--i-understand`, `unlock` / `emergency-unlock` / `cleanup` print
  「我知道此时公网不再经 VPS，保护已关闭」, exit 2, and change nothing. The
  check happens before any WFP call on every platform.
- Unlock / cleanup work with no state file, no running dataplane, no
  service (M5), and no UI (M6): only the fixed keys are needed.
- `status` prints counts and Nextfo filter names. Installed filters are a
  fail-closed block, never shown as "protected".
- `plan` / `apply` output redacts the first-hop address and port
  (`<FIRST-HOP>`, `<FIRST-HOP-PORT>`).
- `apply` cuts public traffic except the first hop, so it also requires
  `--i-understand`. Without it, it prints
  「我知道应用后公网将被阻断，只放行第一跳、局域网和隧道」, exits 2, and
  changes nothing; the check runs before inputs are read and before any WFP
  call, on every platform.
- On non-Windows, `status` / `unlock --i-understand` / `cleanup
  --i-understand` / `apply --i-understand` exit 1 with a "Windows only"
  error. `plan` works everywhere.
- `guard apply` stays a standalone command; a TUN session uses
  `connect --tun --guard` (next section).

## connect --tun --guard (M4 PR-c)

```text
nextfo-cli connect --exit-file <path> --tun --guard --i-understand [--unlock-on-exit]
                   [--sub-file <path> --front-id <hex>] [other connect options]
```

Default **off**. `--guard` needs `--i-understand`; without it connect prints
「我知道开启后公网只能经隧道；退出后默认保持阻断，需要手动解锁」, exits 2, and
changes nothing. The check runs before the landing file is read and before
any TUN / route / DNS / WFP action, on every platform. `--i-understand` or
`--unlock-on-exit` without `--guard` is also exit 2.

### Order

1. Administrator / foreign-TUN preflight (M3) and physical NIC snapshot.
2. The first hop's host is resolved **once** with the system resolver (a
   literal is used as-is and is not cached). A successful domain resolve is
   written to `%USERPROFILE%\.nextfo\first-hop-cache.txt`, keyed by
   hostname (a different landing or front cannot reuse the wrong IP). The
   file lives only on the machine, never in the repository, and the
   addresses are never printed. If resolution fails **and** a previously
   kept Nextfo block is present **and** a cache entry exists for this
   hostname, that cached address is used and the CLI says so, with the
   address redacted as `<FIRST-HOP>`. If there is no cache, or no kept
   block, the existing error is kept: nothing starts, exit 1. Literal IPs
   are not affected.
3. LAN auto-detect: the physical NIC's subnets (behind a `LanSource` trait)
   are filtered with the PR-b `--lan` checks (private / CGNAT / link-local
   IPv4, ULA / link-local IPv6, at least /16 or /48). Public or too-broad
   subnets are skipped, never widened. Only counts are printed.
4. **Phase 1 (before any TUN / route / DNS change):** policy = first hop's
   exact IPs / port / protocol + accepted LAN prefixes + DHCP, **no TUN
   permit**. Single-hop permits the landing; two-hop permits **only the
   front**, never the landing. Applied in one WFP transaction. Public
   traffic is blocked from here on.
5. M3 bypass routes, clash-rs TUN start, then the TUN adapter LUID is read
   (`Get-NetAdapter -Name nextfo`, up to 15 s).
6. **Phase 2:** the same policy plus the TUN permit (by LUID), one
   transaction that atomically replaces phase 1.
7. Physical NIC DNS → hijack target; wait for Ctrl+C.
8. Stop clash-rs, restore routes and DNS (M3).
9. Exit behaviour (below).

With the guard on, the clash-rs profile uses the pre-resolved address for
a domain landing / front (first IPv4, else first address) so clash-rs never
needs system DNS for the hops (DNS off the tunnel is blocked). TLS names
keep the original domain: an empty VLESS `server-name`, VLESS ws `Host`
header, or Hysteria2 / AnyTLS `sni` is set to the domain. Without `--guard`
the profile is unchanged.

### Failure semantics (always fail-closed, always exit 1)

| Failing step | What happens |
| --- | --- |
| Gate (no `--i-understand`) | exit 2, nothing changed. |
| Preflight / resolution | exit 1, nothing changed. |
| Phase 1, no earlier Nextfo policy | PR-b `RolledBack`: aborted + cleanup, no Nextfo filter left; TUN / routes / DNS never touched. |
| Phase 1, earlier Nextfo policy present | PR-b `KeptPrevious`: the earlier block stays enforced; TUN never started; unlock command printed. |
| Routes / clash-rs start / LUID lookup | routes / DNS restored, clash-rs stopped; **phase-1 block kept**; unlock command printed. |
| Phase 2 | `KeptPrevious`: phase-1 block (no TUN permit) stays; routes / DNS restored; unlock command printed. |
| DNS hijack target | routes / DNS restored; block kept. |
| Wait (Ctrl+C handler) fails, no `--unlock-on-exit` | routes / DNS restored; **block kept**; exit 1. |
| Wait fails, `--unlock-on-exit` cleanup succeeds | routes / DNS restored, block unlocked, message says protection is OFF; exit 1 (`WaitFailedUnlocked`). |
| Restore after Ctrl+C fails | block kept, even with `--unlock-on-exit`. |
| `--unlock-on-exit` cleanup fails (including after a wait error) | exit 1, error names `guard unlock`; the block may still be installed. |

No failure path removes the Nextfo filters once phase 1 succeeded;
`--unlock-on-exit` only applies to a fully successful normal exit.

### Exit: keep the block (default) vs `--unlock-on-exit`

- **Default — keep.** On Ctrl+C, TUN / routes / DNS are restored but the
  WFP block stays: public traffic remains blocked (first hop, LAN, DHCP
  still allowed) until `nextfo-cli guard unlock --i-understand` is run
  (printed on exit). Trade-off: nothing leaks after the session, at the cost
  of no Internet until an explicit unlock (or the next `connect --guard`,
  which replaces it). This matches the M4 rule that a crash, an exit, or a
  reboot stays fail-closed.
- **`--unlock-on-exit` — remove.** Cleanup runs only after routes and DNS
  were restored successfully; the PC is back to normal networking. Trade-off:
  convenient, but the moment the session ends traffic goes direct again, so
  anything still running (or started right after) is no longer protected.
  A crash or a kill (no normal exit) still leaves the block in place.

## Tests

- Unit tests (Ubuntu and Windows CI): rule generation for single-hop and
  two-hop, weights, DNS/mDNS/LLMNR/NetBIOS not covered by the LAN permit,
  public IPv6 block, link-local, DHCP, loopback, pending TUN, unresolved
  domain, broad and non-private LAN rejection, DHCP restricted to
  broadcast / LAN, audit text, cleanup planner (only Nextfo keys),
  acknowledgement (unlock / cleanup / apply), CLI help and rejections, and
  the transaction flow against an in-memory fake engine (keep previous
  policy on failed re-apply, cleanup only after failed first install,
  abort after failed commit).
- `crates/nextfo-guard/tests/wfp_admin.rs`: real install → status →
  cleanup, re-apply, unlock after install, and (with the `fault-injection`
  feature) half-apply failure, abort before commit, and failed re-apply
  keeping the previous policy. All `#[ignore]` (GitHub `windows-latest` is
  elevated) and use only `203.0.113.0/24` rules. They **remove any local
  Nextfo policy** (see the recovery doc). Run only with permission:

  ```text
  cargo test -p nextfo-guard --features fault-injection --test wfp_admin -- --ignored --test-threads=1
  ```
- `connect --tun --guard` (CLI unit tests, fake guard / LAN / TUN steps,
  never real WFP): flag and confirmation gate, LAN auto-detect filtering,
  single-hop and two-hop policy assembly (two-hop permits only the front),
  host pinning with TLS name kept, the two-phase order, every failure path
  above, exit with and without `--unlock-on-exit`, and wait-error outcomes
  (unlocked vs block kept). First-hop cache tests (fake I/O and a temp
  directory, never the real home dir or WFP): write on a successful
  resolve, keyed by hostname, fallback only when a kept block is present,
  redacted `<FIRST-HOP>` notice, and the no-cache error path. CLI help tests cover
  the gate (exit 2 before the landing file is read) and the new flags. No
  test passes `--guard --i-understand` to `connect` on Windows (elevated
  runners).
- `engine::apply_rules_with_fault` exists only with the `fault-injection`
  cargo feature (off by default, never in release builds).

## Not in this PR

Windows service / named pipe (M5), UI (M6), sleep/wake and NIC-change live
coverage (re-detecting the LAN and re-applying), any live apply or live
`connect --tun --guard` on K93.
