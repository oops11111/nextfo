# M4 WFP guard policy (user mode)

This is the product policy for M4 PR-a (`nextfo-guard`, `nextfo-cli guard …`).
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
reboot (fail-closed). M5 must keep this in mind before attaching a service.

## Dynamic vs persistent sessions

| Kind | Behaviour | Use in Nextfo |
| --- | --- | --- |
| Dynamic session (`FWPM_SESSION_FLAG_DYNAMIC`) | Objects added in the session are removed when the session handle is closed (process exit or crash of the process that opened it). | **Aid only.** Not used in this PR. A dynamic-only guard would fail *open* on crash, which violates the product promise. |
| Non-dynamic session + persistent objects (`FWPM_PROVIDER_FLAG_PERSISTENT`, `FWPM_SUBLAYER_FLAG_PERSISTENT`, `FWPM_FILTER_FLAG_PERSISTENT`) | Objects survive process exit, BFE restart, and reboot. | **Production path.** Crash, `connect` exit, service-not-yet-existing, and reboot stay fail-closed until an explicit emergency unlock or cleanup. |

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
- Any error aborts the transaction (`FwpmTransactionAbort0`, nothing becomes
  visible) and then runs `cleanup` in a fresh transaction, so no Nextfo
  filter is left behind. If that cleanup also fails, the error says so and
  points at `guard cleanup` and the recovery doc.
- A process crash in the middle of a transaction leaves nothing: BFE
  discards uncommitted transactions when the session closes.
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
- **LAN exception** is only the current NIC subnet (IPv4 `/16` or longer,
  IPv6 `/48` or longer), not all RFC1918. `extra_lan` exists in the data
  model and must be empty. ULA is not permitted unless it is the NIC subnet.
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
nextfo-cli guard apply <same as plan>             # Administrator; not run on K93 yet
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
- On non-Windows, `status` / `unlock` / `cleanup` / `apply` exit 1 with a
  "Windows only" error. `plan` works everywhere.
- `apply` is not wired into `connect --tun` in this PR.

## Tests

- Unit tests (Ubuntu and Windows CI): rule generation for single-hop and
  two-hop, weights, DNS/mDNS/LLMNR/NetBIOS not covered by the LAN permit,
  public IPv6 block, link-local, DHCP, loopback, pending TUN, unresolved
  domain, broad LAN rejection, audit text, cleanup planner (only Nextfo
  keys), acknowledgement, CLI help and rejections.
- `crates/nextfo-guard/tests/wfp_admin.rs`: real install → status →
  cleanup, re-apply, deliberate half-apply failure, abort before commit,
  unlock after install. All `#[ignore]` (GitHub `windows-latest` is
  elevated) and use only `203.0.113.0/24` rules. Run only with permission:

  ```text
  cargo test -p nextfo-guard --test wfp_admin -- --ignored --test-threads=1
  ```

## Not in this PR

Windows service / named pipe (M5), UI (M6), wiring into `connect --tun`,
sleep/wake and NIC-change live coverage, any live apply on K93.
