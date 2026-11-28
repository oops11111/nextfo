# M5 live test checklist: leak regression

Manual checklist for a guarded session (`connect --tun --guard`). It is
**never run in CI or on the dev box**: it needs a real node, a TUN, WFP
filters and Administrator rights. Use a disposable Windows VM.

The automated part is `crates/nextfo-cli/tests/leak_live.rs`. Every test
there is `#[ignore]` and refuses to start unless `NEXTFO_LEAK_LIVE=1`.

Reports write the expected exit address only as `<EGRESS>`. Never paste real
addresses, node names, keys or subscription data into an issue or PR.

## Variables

| Variable | Value |
| --- | --- |
| `NEXTFO_LEAK_LIVE` | `1` |
| `NEXTFO_LEAK_NIC_V4` | IPv4 address of the VM's physical NIC |
| `NEXTFO_LEAK_NIC_V6` | optional: global IPv6 address of the NIC (leave unset if none) |
| `NEXTFO_LEAK_V4_TARGET` | public `ip:port` that accepts TCP when the guard is off |
| `NEXTFO_LEAK_V6_TARGET` | optional: public `[ipv6]:port` |
| `NEXTFO_LEAK_DNS_SERVER` | a public resolver IP |
| `NEXTFO_EGRESS_URL` | `http://…` endpoint that returns the caller IP as plain text |
| `NEXTFO_EXPECTED_EGRESS` | `<EGRESS>` (the VPS / landing exit) |

## 0. Baseline (guard off)

Without a baseline, "no reply" could just mean a silent network.

- [ ] `nextfo-cli guard status` shows no Nextfo WFP objects.
- [ ] TCP to `NEXTFO_LEAK_V4_TARGET` connects; to `NEXTFO_LEAK_V6_TARGET` too
      if IPv6 is present.
- [ ] `nslookup example.com <NEXTFO_LEAK_DNS_SERVER>` answers.
- [ ] An mDNS query on the LAN gets an answer (some printer / phone /
      Apple device present), e.g. `Resolve-DnsName -Name <host>.local`.
- [ ] LLMNR enabled (default) and another LAN host answers by name.
- [ ] `NEXTFO_EGRESS_URL` returns the VM's own public address (not `<EGRESS>`).

## 1. Start a guarded session (elevated console 1)

```text
nextfo-cli connect --exit-file <exit.yaml> --tun --guard --i-understand
```

- [ ] Phase 1 / phase 2 complete; `guard status` shows permit + block filters.
- [ ] The LAN exception line lists only private prefixes of the physical NIC
      (no TUN, VPN or Hyper-V prefixes).

## 2. Leak checks (console 2)

```text
set NEXTFO_LEAK_LIVE=1
cargo test -p nextfo-cli --test leak_live -- --ignored --test-threads=1
```

| Test | Expectation |
| --- | --- |
| `direct_public_ipv4_is_blocked` | TCP / UDP bound to the NIC address towards a public IPv4 target fail |
| `direct_public_ipv6_is_blocked` | the same for IPv6, and unbound IPv6 TCP fails too (N/A if no IPv6) |
| `direct_dns_53_is_blocked` | UDP and TCP 53 from the NIC to a public resolver get no answer |
| `implicit_mdns_and_llmnr_are_blocked` | 224.0.0.251:5353 and 224.0.0.252:5355 queries get no answer |
| `requests_through_the_tun_work_and_exit_at_egress` | plain HTTP through the TUN works and the reply is `<EGRESS>` |

- [ ] All five pass.
- [ ] Browser check: an IP-echo page shows `<EGRESS>`; a DNS leak test page
      shows only resolvers on the VPS side.

## 3. Network change and sleep / wake

- [ ] Toggle Wi-Fi off/on, or move between two LANs: after a few seconds the
      session is still up, `guard status` still shows the block, and the
      step 2 checks still pass.
- [ ] Sleep the VM and resume: the same.
- [ ] Neither event ever leaves the machine without the block (re-run
      step 2 immediately after resume).

## 4. Stop paths

- [ ] Ctrl+C in console 1 without `--unlock-on-exit`: routes / DNS restored,
      block **kept**; step 2's blocked checks still pass, the TUN check fails.
- [ ] `nextfo-cli guard unlock --i-understand` (elevated): block removed,
      baseline behaviour back.

## 5. Service-managed session (M5 PR-d2)

Prerequisite, done from an elevated prompt by the operator, or by an agent
after the operator's explicit approval (never by a test): copy
`clash-rs.exe` and the official `wintun.dll` to `C:\Program Files\Nextfo\`,
and install / start the service (`nextfo-cli service install --i-understand`).
The service executable is `nextfo-cli.exe` itself, registered as
`nextfo-cli.exe service run`; there is no separate `nextfo-service.exe`. A development clash-rs under
a user profile is refused by the service by design.

```text
nextfo-cli connect --exit-file <exit.yaml> --tun --guard --i-understand --via-service
nextfo-cli guard status --via-service
nextfo-cli service disconnect
```

- [ ] `connect --via-service` from a standard (non-admin) console with an
      exit file owned by that user: connected; steps 2 and 3 pass.
- [ ] Same with an exit file owned by another user: refused, nothing changed,
      no path or node info in the reply.
- [ ] `--clash-bin` pointing under the user profile: refused before anything
      changes.
- [ ] Network change while connected: the LAN is re-applied (`status` stays
      connected; the step 2 checks still pass).
- [ ] `service disconnect`: routes / DNS restored, block **kept**.
- [ ] Session with `--unlock-on-exit` from a non-elevated console: refused
      (`forbidden_not_elevated_admin`).
- [ ] `sc stop NextfoGuard` during a session: routes / DNS restored, block
      **kept** even for an `--unlock-on-exit` session.
- [ ] `%ProgramData%\Nextfo\run` is SYSTEM / Administrators only, and no
      session directory remains after disconnect.

## 6. Pipe commands for the UI (M5 PR-e1, protocol v2)

Same prerequisites as section 5. Use a test exit file outside the repository.

```text
nextfo-cli service import-landing <exit.yaml>
nextfo-cli connect --imported-landing --tun --guard --i-understand --via-service
nextfo-cli guard status --via-service
nextfo-cli service check
nextfo-cli service disconnect
nextfo-cli service retry
nextfo-cli service log-dir
```

- [ ] `import-landing` from a standard console: prints only the protocol
      family; `%ProgramData%\Nextfo\config\<SID>\landing.yaml` exists and
      the directory is SYSTEM / Administrators only.
- [ ] `import-landing` of a subscription file: refused ("the landing comes
      only from an exit file"), nothing stored.
- [ ] `connect --via-service --sub-file <exit.yaml> --front-name x`: refused
      ("fronts come only from a subscription").
- [ ] `connect --imported-landing` as another user who imported nothing:
      refused ("import one first").
- [ ] `guard status --via-service` walks through `ui: blocked (found at
      startup)` → `protected` → `blocked (kept after disconnect)` →
      `unprotected` (after an elevated unlock), and `revision` grows at each
      step but not between polls.
- [ ] `service check`: enums only (no addresses); `first hop: pinned` while
      connected; `egress probe: not requested (use --egress)`.
- [ ] `service retry` after a disconnect reconnects; after a session with
      `--unlock-on-exit`, retry from a non-elevated console is refused
      (`forbidden_not_elevated_admin`).
- [ ] `service log-dir` prints `%ProgramData%\Nextfo\logs`; the audit log
      has `retry` / `import_landing` / `check` / `open_log_dir` records with
      enums only (no path, no landing details).

## 7. Subscription update and egress probe (M5 PR-e2)

Same prerequisites as section 5. Never paste the subscription URL into a
command line, a report or a log; type it into stdin.

```text
nextfo-cli service update-subscription --url-stdin
nextfo-cli connect --imported-landing --stored-subscription --front-name <name> --tun --guard --i-understand --via-service
nextfo-cli service check --egress
nextfo-cli service update-subscription
nextfo-cli service disconnect
nextfo-cli service update-subscription
```

- [ ] With `guard: clean`, `update-subscription --url-stdin` prints only
      counts and `https://***`; `config\<SID>\subscription.url` and
      `subscription.yaml` exist, SYSTEM / Administrators only.
- [ ] A URL returning an exit file or an empty body: refused, previous copy
      unchanged.
- [ ] Connect with `--stored-subscription` works; with both
      `--stored-subscription` and `--sub-file`: usage error.
- [ ] `check --egress` while connected: `egress is the landing` (and a
      country code); no address in the output or the audit log.
- [ ] `update-subscription` while connected: succeeds through the tunnel
      (no traffic outside Wintun in the capture).
- [ ] After a disconnect that keeps the block: `update-subscription` is
      refused with `blocked_no_session`; `netsh wfp show filters` shows no
      new permit.
- [ ] Audit log: `update_subscription` records with counts only, no URL.

## Report template

```text
VM: <OS build>, NIC: <Ethernet|Wi-Fi>, IPv6: <yes|no>
baseline: ok
leak_live: 5/5 passed (IPv6 N/A: <yes|no>)
egress: <EGRESS>
network change: ok, sleep/wake: ok
stop: block kept, unlock: ok
```
