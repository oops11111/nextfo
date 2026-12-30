# M5 Nextfo Guard service and control pipe

This is the product policy for M5 (the `nextfo-service` crate, `nextfo-cli
service …`, and the `--via-service` client mode). There is no separate
`nextfo-service.exe`: the service executable is `nextfo-cli.exe`, started by
the SCM as `nextfo-cli.exe service run`. It builds on
[`m4-wfp.md`](m4-wfp.md) and the offline recovery in
[`../m4-wfp-recovery.md`](../m4-wfp-recovery.md). Placeholders: `<EGRESS>`,
`<FIRST-HOP>`; fixtures use only `example.com`, `203.0.113.0/24`,
`2001:db8::/32`, and private LAN ranges.

Status:

- PR-a (#13): protocol, service-side core, Windows service skeleton, pipe
  server glue, SCM install / uninstall / status, CLI client.
- PR-b: per-request authorization tiers (elevated Administrators for
  anything that unlocks) and the audit log.
- PR-e1: protocol version 2: the remaining pipe commands for the M6 UI
  (`retry`, `import_landing`, `check`, `open_log_dir`), the four resident UI
  states with a `revision` counter (UIs poll), and the enforced separation
  of landing and front sources.
- PR-e2: `update_subscription` (WinHTTP via `windows-sys`, no new crate),
  a stored-subscription connect option and the live egress probe for
  `check --egress`; see "Subscription update and egress probe (PR-e2)".
- M6 PR-c: read-only `list_fronts` and `connect.params.front_ref`, both
  additive to v2; see "Front list (M6 PR-c)".
- Front quality: approved future specification (2026-12-01 pidan); see
  [Front quality](#front-quality-measure_fronts--front_quality). L2 / L2b dormant
  payload types and L3 pure policy are merged; active request decoding, task
  handling and UI remain unwired. L1 synchronizes the specification only.

**No service has been installed and no pipe server has been run on K93 or in
CI.** The real install test is `#[ignore]`.

## Crate layout (`crates/nextfo-service`)

| Module | Platform | Role |
| --- | --- | --- |
| `protocol` | all | Versioned JSON-lines codec |
| `core` | all | Service state machine; `GuardBackend` / `SessionBackend` traits |
| `server` / `client` | all | Line framing over any `Read` / `Write` (bounded lines) |
| `pipe_security` | all | Pipe SDDL, client access mask, constants |
| `authz` | all | `CallerIdentity`, `authorize(op, caller)` |
| `audit` | all | `AuditRecord`, `AuditSink` (+ `degraded()`), `RotatingFileSink` (refuses links), `DisabledSink`, `MemorySink`, log-dir SDDL |
| `logdir_policy` | all | Startup decision for an existing / missing log dir (create, reset ACL, or disable) |
| `fs_trust` | all | Which client-supplied config files the service may read, and which clash-rs binaries it may run (PR-d1) |
| `windows::fs_trust` | Windows | Owner / DACL / reparse facts through no-follow handles; read a client file from the handle it checked |
| `windows::service` | Windows | windows-service entry point; stop, power-resume and network-change handling |
| `windows::pipe` | Windows | `CreateNamedPipeW` server (DACL, remote clients rejected); caller token via impersonation |
| `windows::logdir` | Windows | `%ProgramData%\Nextfo\logs`: create protected, or reset owner / DACL through a no-follow handle |
| `windows::real` | Windows | Real guard backend (`nextfo_guard::status` / `cleanup`) |
| `windows::scm` | Windows | Install / uninstall / query via the SCM |

The connect session itself (two-phase guard apply around TUN / routes / DNS,
network re-apply, teardown) lives in `crates/nextfo-session`, shared by the
CLI and the service (PR-d2); see "Session core" below.

Everything above the `windows` module is unit-tested with fakes and runs in
the Ubuntu CI job (`-p nextfo-service`). LAN detection, debounce and the
re-apply state machine live in `crates/nextfo-netwatch` (also in the Ubuntu
job); see "Network change and sleep / wake" below.

The M1 placeholder crates `nextfo-svc` and `nextfo-ipc` (protocol v1)
were removed in the S-46 cleanup; `nextfo-service` is the only service
and protocol implementation.

Dependency: `windows-service` 0.8.1 (Mullvad, `MIT OR Apache-2.0`), used
only for the service entry point, the control handler and the SCM calls; it
pulls in the `windows-sys` 0.61 line already in the lockfile. No GPL code.

## Service

- Name `NextfoGuard`, display name `Nextfo Guard`, LocalSystem, own process,
  auto-start, depends on `BFE` (Base Filtering Engine).
- Executable: `nextfo-cli` itself, started by the SCM as
  `nextfo-cli service run` (hidden subcommand; outside the SCM it only
  prints an error).
- `nextfo-cli service install --i-understand` registers and starts it;
  `service uninstall --i-understand` stops and deletes it and, once the
  deletion succeeds, clears the WFP guard rules (uninstall restores
  public network access; a merely marked-for-deletion service keeps the
  block and the command exits non-zero, because uninstall did not clear
  the rules); `service status` is read-only. Without `--i-understand`,
  install / uninstall exit 2 before any SCM call. All three need
  Administrator for real changes.

## Fail-closed: stop and crash never unlock

| Event | Session | WFP block |
| --- | --- | --- |
| `disconnect` request | stopped, routes / DNS restored | **kept** (removed only if the session was started with `unlock_on_exit`) |
| Service stop / system shutdown | stopped by `ServiceCore::on_stop` | **kept**, even with `unlock_on_exit` |
| Service crash / kill | not cleaned up by the service | **kept** (persistent WFP filters survive the process) |
| `service uninstall` (deletion completed) | stopped | **cleared** (guard rules removed; public access restored) |
| `service uninstall` (only marked for deletion, or SCM call failed) | stopped | **kept**, command exits non-zero (clear it with `guard unlock --i-understand`) |
| `unlock` request with the exact `confirm` text, from an elevated Administrator | idle with no cleanup pending | removed, success requires clean WFP readback |
| `release_protection` with exact confirmation from an elevated Administrator | requires confirmed blocking, no outstanding cleanup and successful restoration of any active session | removal verified by clean WFP readback |
| `unlock` (or unlocking `disconnect`) from anyone else | unchanged | **kept** (`forbidden_not_elevated_admin`) |
| Network change / resume from sleep, re-detect / policy / apply fails | keeps running | previous policy **kept** (`KeptPrevious`), never unlocked |
| Network change / resume, plan validation fails | stopped, cleanup-pending, manual reconnect | **kept**, never unlocked |
| `nextfo-cli guard unlock --i-understand` (no service) | n/a | removed |

The stop handler only signals the service loop; the loop stops accepting
clients, joins the dispatcher and pipe workers, then finalizes the core owner and calls
`on_stop` (which never calls `GuardBackend::unlock`). A heartbeat keeps
`StopPending` observable while the worker and the cleanup finish, and
`Stopped` is reported only after both are done: an extra core owner or a
worker that never releases leaves `StopPending` at its last checkpoint
rather than reporting `Stopped` behind unfinished cleanup. Unit tests:
`stop_never_unlocks_even_with_unlock_on_exit`,
`stop_when_idle_touches_nothing`, `stop_with_failed_disconnect_still_keeps_block`.

Ordinary service `Unlock` never cancels an admitted task. It returns busy
if the core lock is held, a session task is admitted or an interruption is
in progress. It is not queued for later execution. An idle session can
still have pending cleanup after failed startup. Complete `service disconnect`
before requesting unlock in that case.

Only confirmed, authorized `ReleaseProtection` on the emergency pipe can
request setup cancellation. Its 15-second budget covers **lock acquisition**
only. A timeout returns busy without scheduling a later release. Neither
service command treats a failed readback as proof of WFP removal or retention.
Check state before taking further action.

Recovery when the service is gone or broken is unchanged: run
`nextfo-cli guard unlock --i-understand` as Administrator; it talks to WFP
directly and needs no service, pipe, UI, or state file. This separate
recovery command cannot confirm session cleanup or DNS and route recovery.

## Local control pipes

Each name has two instances (`pipe_security::MAX_INSTANCES = 2`).
All six listeners must be ready before the service reports Running.
Each instance serves one connection at a time.

| Pipe | Requests after hello |
| --- | --- |
| `\\.\pipe\NextfoGuard` | Normal commands and compatible requests from older clients |
| `\\.\pipe\NextfoGuard.Status` | `Status`, `Diagnose`, `ReadSnapshot` and `WaitChange` only |
| `\\.\pipe\NextfoGuard.Emergency` | `Unlock` and `ReleaseProtection` only |

The same authentication and command authorization apply across all names.
Hello does not wait for the core lock. Network state changes remain serialized.
For clients advertising `+tasks/1`, `TaskAccepted` acknowledges admission of
a connect, retry or disconnect. Only the final reply reports the outcome.
Do not replay an operation after an unknown outcome.

- Security descriptor (SDDL, protected DACL):
  `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0012008b;;;IU)`. SYSTEM and
  Administrators get full access; the interactive user (`IU`) gets
  `FILE_GENERIC_READ | FILE_WRITE_DATA` only (no `FILE_CREATE_PIPE_INSTANCE`,
  no `WRITE_DAC`). No other trustee. The client opens the pipe with exactly
  that mask.
- All instances use `PIPE_REJECT_REMOTE_CLIENTS` and byte mode. The first
  instance of **each name** uses `FILE_FLAG_FIRST_PIPE_INSTANCE`. A pre-existing
  endpoint prevents startup. The interactive user cannot add an instance.
- The client verifies the pipe server before sending anything: the
  process at the other end must run as LocalSystem (queried through
  `GetNamedPipeServerProcessId` and its token SID). Any other server,
  or a server whose identity cannot be established, is refused before
  hello. Whether a standard user can query a SYSTEM process token has
  not been confirmed on a live machine; if the query is denied, the
  client refuses the connection rather than connecting.
- A served connection has a sliding 300-second idle deadline, a 60-second limit
  for partial lines and a 900-second absolute connection lifetime. More
  than 100 consecutive blank lines also closes the connection.

## Protocol (version 2 since PR-e1; version 1 below is historical)

One JSON object per line (UTF-8, `\n`, at most 64 KiB). Every line has `v`
and `id`; replies echo `id` and carry exactly one of `result` / `error`.

```text
{"v":1,"id":1,"request":{"type":"hello","version":1,"client":"nextfo-cli 0.1.0"}}
{"v":1,"id":2,"request":{"type":"status"}}
{"v":1,"id":3,"request":{"type":"connect","params":{"exit_file":"C:\\nextfo\\exit.yaml","unlock_on_exit":false}}}
{"v":1,"id":4,"request":{"type":"disconnect"}}
{"v":1,"id":5,"request":{"type":"unlock","confirm":"我知道此时公网不再经 VPS，保护已关闭"}}
```

Rules:

- `hello` with the same version must come first on each connection
  (`hello_required` otherwise). A different `v` or `hello.version` gets
  `version_mismatch` and the connection is closed; an over-long line gets
  `line_too_long` and is closed.
- `unlock` must carry `confirm` equal to the guard's unlock acknowledgement
  text. Missing, empty, non-string, or different values are rejected with
  `confirm_required` by the decoder, and the core checks again. `unlock` is
  refused with `disconnect_first` while a session runs.
- Unknown fields and unknown request types are `bad_request`.
- `status` returns the session state and guard counts only (provider /
  sublayer present, permit / block filter counts), never addresses. Since
  M5 PR-c it may also carry `"audit_degraded":true` (see Audit log). The
  field is omitted when false, so a healthy reply is unchanged and older
  replies without it decode as `false`; protocol version stays 1.
- Error messages never contain secrets, addresses, or file contents.

### Version 2 (PR-e1): a deliberate bump

`PROTOCOL_VERSION` is now 2. The bump is intentional: every `status` reply
now carries two required fields (`ui`, `revision`), and `StatusReport`,
like every protocol type, rejects unknown fields, so a v1 client would fail
on a v2 reply instead of ignoring the new data. A v1 `hello` (or any line
with `"v":1`) gets `version_mismatch` and the connection is closed. The CLI
and the service are the same binary (`nextfo-cli service run`), so they are
always upgraded together; the M6 UI must speak v2.

```text
{"v":2,"id":1,"request":{"type":"hello","version":2,"client":"nextfo-ui 0.1.0"}}
{"v":2,"id":2,"request":{"type":"status"}}
{"v":2,"id":3,"request":{"type":"connect","params":{"imported_landing":true}}}
{"v":2,"id":4,"request":{"type":"retry"}}
{"v":2,"id":5,"request":{"type":"import_landing","path":"C:\\Users\\me\\exit.yaml"}}
{"v":2,"id":6,"request":{"type":"check"}}
{"v":2,"id":7,"request":{"type":"open_log_dir"}}
{"v":2,"id":8,"request":{"type":"update_subscription","url":"https://sub.example.com/x"}}
{"v":2,"id":9,"request":{"type":"update_subscription"}}
{"v":2,"id":10,"request":{"type":"check","egress":true}}
{"v":2,"id":11,"request":{"type":"connect","params":{"imported_landing":true,"stored_subscription":true}}}
{"v":2,"id":12,"request":{"type":"list_fronts"}}
{"v":2,"id":13,"request":{"type":"connect","params":{"imported_landing":true,"stored_subscription":true,"front_ref":"0a1b2c3d4e5f-3"}}}
{"v":2,"id":14,"request":{"type":"diagnose"}}
{"v":2,"id":15,"request":{"type":"read_snapshot"}}
```

New requests and replies:

| Request | Success reply | Notes |
| --- | --- | --- |
| `retry` | `connected` | Reconnects from `idle` with the parameters of the last authorized `connect` / `retry` attempt (successful or failed). Files are read again, as the retrying caller. `nothing_to_retry` before any connect, `already_connected` while a session runs. |
| `import_landing {path}` | `imported {landing:{protocol, connect_ready}}` | Reads the caller's exit file with the client-file rules (owner = caller or Administrators, no reparse point, at most 4 MiB), validates it as an exit file, and stores a copy in `%ProgramData%\Nextfo\config\<SID>\landing.yaml`. The reply names only the protocol family (`vless-reality`, `ss-aead`, `hysteria2`). |
| `check` | `check {report}` | Read-only; enums only (below). |
| `open_log_dir` | `log_dir {path}` | The audit log directory; the client opens it. `unsupported` when file logging is disabled. |
| `update_subscription {url?}` (PR-e2) | `subscription_updated {usable_fronts, skipped}` | Fetches the front subscription (given URL, else the caller's stored one) and stores it per caller. Counts only; see "Subscription update and egress probe (PR-e2)". |
| `check {egress?}` (PR-e2) | `check {report}` | `egress: true` runs the live egress probe; omitted / false keeps `check` free of network traffic. |
| `list_fronts` (M6 PR-c) | `fronts {fronts:[{id, name, protocol}], skipped, unlisted?}` | Read-only, local: the usable fronts of the caller's stored subscription copy. Display name, opaque id and protocol only; see "Front list (M6 PR-c)". |

`connect.params` gains `imported_landing` (default false). Exactly one of
`exit_file` (now optional on the wire) and `imported_landing: true` must be
given, otherwise `bad_request`. With `imported_landing` the landing comes
from the caller's own stored copy; another user's copy is never used.

`check` report (no addresses, names or paths):

| Field | Values |
| --- | --- |
| `service` | `ok`, `audit_degraded` |
| `guard` | `clean`, `blocking`, `partial` (Nextfo objects without block filters), `unreadable` |
| `session` | `idle`, `connected` |
| `first_hop` | `pinned` (session running), `cache_available`, `no_cache`, `unknown` |
| `egress` | `no_session`, `not_requested`, `not_protected`, `no_check_url`, `matches_landing`, `differs_from_landing`, `unverified`, `unrecognized`, `failed`, `not_available` |
| `egress_country` (PR-e2, optional) | two-letter country code from the probe answer, upper case; omitted when unknown |

### Resident UI states

`status.ui` is one of four states, derived by `core::derive_ui_state` from
the session, the guard counts, and the last recorded reason:

| `ui.state` | When |
| --- | --- |
| `protected` | A session runs and Nextfo block filters are installed. |
| `connecting` | A `connect` / `retry` is in progress. |
| `blocked` (`reason`) | Block filters are installed but no session runs, or the guard cannot be read. |
| `unprotected` | No Nextfo block filters (also when a session runs but the block was removed outside the service). |

`blocked.reason`: `kept_after_disconnect` (the last session ended without
`unlock_on_exit`), `connect_failed` (the last connect / retry failed and
the block stayed), `found_at_startup` (no record in this service process:
reboot, crash, service restart, or a CLI session), `guard_unreadable`
(fail-closed assumption; this also wins while a session runs). A successful
`unlock` or connect clears the recorded reason.

### State notifications and polling

The UI uses `WaitChange` as a hint to refresh and retains a three-second
poll interval. Only one waiter may hold a status instance, for up to 900 ms
per wait. A sequence number does not certify protection. `ReadSnapshot` can
reuse a current snapshot less than one second old only if its UI state is
not `Protected`. `Status` and `Diagnose` require fresh observations.
A contended status request can return busy. Changes outside the service
may not advance its revision.

### Landing and front sources never cross

Per PLAN, the landing comes only from files (an exit file, directly or as
the stored copy from `import_landing`) and the acceleration / front hop only
from a subscription. Enforced in `service_session.rs`:

- `landing_from_bytes`: content that parses as a subscription (Clash YAML
  with proxies, or share links) is refused as a landing ("the landing comes
  only from an exit file"), for `exit_file`, `import_landing` and the stored
  copy alike;
- `fronts_from_bytes`: content that parses as an exit file is refused as a
  front source ("fronts come only from a subscription");
- the per-caller store keeps them as separate items (`landing.yaml`,
  `subscription.url`, `subscription.yaml`) and never reads one in place of
  the other; `connect` refuses `sub_file` together with
  `stored_subscription` (at most one front source).

Tests: `service_session::tests::landing_and_front_sources_never_cross`
(both directions, connect and import, Clash YAML and share links).

### Per-caller protected config

`%ProgramData%\Nextfo\config` is created / reset to SYSTEM +
Administrators at service start with the same code as the run and log
directories (`windows::logdir::secure_config_store`); if that fails, import
and imported-landing connect are refused. Each caller gets
`config\<SID>\`, created with the same protected DACL; the SID comes from
the pipe client's token and must be well-formed (`S-1-` digits and dashes),
so no caller can reach another caller's directory or escape the base.
Reparse points are refused at every level; writes go to a temporary file
and are renamed over the item. Tests (`config_store::tests`) use a temp base
and never touch `%ProgramData%`.

## Authorization tiers

The pipe DACL decides who may connect at all (SYSTEM, Administrators, the
interactive user). Each request is then checked against the caller's token:

| Request | Allowed for |
| --- | --- |
| `hello`, `status` | every admitted client |
| `diagnose`, `read_snapshot` (v2) | every admitted client (read-only, not audited; see Diagnostics below) |
| `connect` with `unlock_on_exit: false` (keep the block on exit) | every admitted client |
| `connect` with `unlock_on_exit: true` | elevated member of BUILTIN\Administrators |
| `disconnect` of a session started without `unlock_on_exit` | every admitted client |
| `disconnect` of a session started with `unlock_on_exit` (it would unlock) | elevated member of BUILTIN\Administrators |
| `unlock` | elevated member of BUILTIN\Administrators |
| `retry` reusing `unlock_on_exit: false` (v2) | every admitted client |
| `retry` reusing `unlock_on_exit: true` (v2) | elevated member of BUILTIN\Administrators |
| `import_landing`, `check`, `open_log_dir` (v2) | every admitted client |
| `update_subscription` (v2, PR-e2) | every admitted client (own per-SID store only) |
| `list_fronts` (v2, M6 PR-c) | every admitted client (own per-SID store only) |

All four v2 requests are audited (op `retry` / `import_landing` / `check` /
`open_log_dir`; outcomes `connected`, `imported` with `connect_ready`,
`checked`, `log_dir_returned`, or the error code). Records hold enums and
the caller SID only, never the path, the landing, or the report.

A standard user can therefore only start sessions that keep the block when
they end; a session that would unlock on exit must be started (and, if it
unlocks, stopped) by an elevated Administrator. The connect check runs
before the session backend is touched.

A refused request gets `forbidden_not_elevated_admin` and changes nothing:
the session keeps running, the block stays. The decision is the
platform-independent `authz::authorize(op, caller)`, unit-tested with fake
callers (standard user, UAC-filtered admin, elevated admin, LocalSystem,
unknown).

How the service reads the caller (`windows::pipe::PipeServer::client_identity`),
once per connection, after the first line was read (a pipe client cannot be
impersonated before that):

1. `ImpersonateNamedPipeClient`.
2. `OpenThreadToken(TOKEN_QUERY, OpenAsSelf)`.
3. `RevertToSelf`, from a drop guard, so it runs on every path including
   errors. If `RevertToSelf` itself fails, the process aborts rather than keep
   running as the client. The WFP block is not touched (fail-closed).
4. The token is queried for the user SID (`TokenUser`), `TokenElevation`, and
   `CheckTokenMembership(BUILTIN\Administrators)`. In a UAC-filtered token the
   Administrators group is deny-only, so membership is false.

If any step fails, the connection is refused without serving any
request: an identity that cannot be established is never silently
treated as unprivileged. (An admitted client whose token genuinely
cannot be queried is therefore refused, not served.)

### Diagnostics (`diagnose`, `read_snapshot`)

Read-only, open to every admitted client, at the same tier as `status`:
neither is audited (auditing poll-frequency reads would flood the log).
`diagnose` returns the current diagnostic report; `read_snapshot` returns
the report together with a `status` reply. Both carry a `SnapshotStamp`
(`instance` + `generation`): `instance` is a per-process correlation
identifier — 16 bytes from the system RNG at service start, serialized as
32 hex chars — not a secret and never an authentication token (the
service never accepts one from a client as a credential; a forged stamp
can at most mislabel a read as stale or current). `generation` grows on
every session / block change; a stamp from an older generation (or a
missing instance) marks the read stale. A plain `status` reply reuses the
same passive dataplane observation, so a dead child process downgrades
the reported state from `protected` to `blocked` instead of claiming the
tunnel is up; the block itself is never touched by this observation.
The observation is not side-effect free (S-41): it latches
`cleanup_pending`, so after a `status` call observes a dead child,
`connect` is refused with "session cleanup is pending" until a
`disconnect` / cleanup retry completes. Polling `status` can therefore
move the session state machine; it never unlocks.

## Audit log

Every `connect`, `disconnect` and `unlock` request that reaches the service
is recorded, whatever the outcome. That includes requests refused by the
decoder (missing `confirm`, bad request), by authorization, or by the state
machine. Two exceptions: an over-long line (> 64 KiB) is recorded only
when its request type can be identified from the readable head of the
line — a line with no identifiable type leaves no record; and the
disconnect the service itself performs on stop (`on_stop`) is a lifecycle
transition, not a request, and is not recorded.

- Location: `%ProgramData%\Nextfo\logs\audit.log`. At startup the service
  checks `Nextfo`, then `logs` (`logdir_policy::secure_log_dirs`), without
  following links:

  | Found | Action |
  | --- | --- |
  | missing | create with `D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)` (SYSTEM and Administrators only, inherited by the files) |
  | plain directory | reset: owner Administrators, protected DACL `O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)` (inheritance from `%ProgramData%` removed) |
  | reparse point (junction / symlink / mount point) | **file logging disabled**, `audit_degraded` |
  | not a directory, or probe / create / reset fails | file logging disabled, `audit_degraded` |

  The reset opens the object with `FILE_FLAG_OPEN_REPARSE_POINT` (plus
  `FILE_FLAG_BACKUP_SEMANTICS` for directories), refuses it if the
  handle's attributes mark it a reparse point, and calls `SetSecurityInfo`
  on the handle, so a link swapped in after the check is never followed.
  Each level is probed again afterwards. Existing
  `audit.log*` files get the same owner / protected DACL (no inheritance
  flags), or disable file logging if one is a reparse point.
- Format: one JSON object per line:

  ```text
  {"ts":"2026-11-28T04:00:00.000Z","sid":"S-1-5-21-…-1001","op":"unlock","outcome":"error","code":"forbidden_not_elevated_admin"}
  {"ts":"…","sid":"S-1-5-21-…-500","op":"unlock","outcome":"unlocked","filters_deleted":5}
  {"ts":"…","sid":"S-1-5-21-…-1001","op":"disconnect","outcome":"disconnected","block_kept":true}
  ```

- Fields: UTC timestamp, caller SID (anything that does not look like a SID
  becomes `unknown`), op, outcome. For errors only the error code is kept.
  Request payloads (file paths, node names, front ids, hosts, addresses),
  error messages, keys and subscription data are never written; records are
  built only from enums and counts. Tests check that a request full of
  IP-like strings and domains leaves none of them in the log.
- Rotation: before a write would take `audit.log` past 1 MiB, the files shift
  (`audit.log` → `audit.log.1` … → `audit.log.4`) and the oldest is dropped.
  At most 5 files of 1 MiB each.
- Writes: before every write the sink checks (no-follow) that neither the
  directory nor `audit.log` is a link, and opens the file with
  `FILE_FLAG_OPEN_REPARSE_POINT`. A link is refused like a write error.
- If file logging is disabled, or a write fails, the request still
  completes, the failure is counted, and every later `status` reply carries
  `audit_degraded: true` (`nextfo-cli guard status --via-service` prints
  `audit: DEGRADED`). The audit log must never make `unlock` unreachable.
- Tests use `MemorySink` (which can be told to fail), fake `DirOps`, or a
  temp directory. No test writes to `%ProgramData%` or changes an ACL; the
  symlink refusal tests run on Unix (Ubuntu CI) because creating links on
  Windows needs a privilege.

## Network change and sleep / wake

LAN detection (`crates/nextfo-netwatch`, also used by `connect --tun
--guard` in the CLI): `GetAdaptersAddresses` lists the adapters; one counts as
the physical NIC only if

1. `OperStatus` is `IfOperStatusUp`;
2. `IfType` is Ethernet (6) or IEEE 802.11 (71), so software loopback (24),
   PPP (23), tunnel (131) and proprietary virtual (53, Wintun / most TUN and
   VPN drivers) are skipped;
3. `TunnelType` is `TUNNEL_TYPE_NONE`;
4. its friendly name is not the Nextfo TUN (`nextfo`, case-insensitive);
5. its description has no virtual-adapter marker (Wintun, WireGuard,
   TAP-Windows, Hyper-V / VMware / VirtualBox virtual, loopback, VPN,
   ZeroTier, Tailscale, Npcap);
6. when an interface index is given (the default-route NIC), it is that one.

Their unicast addresses with `OnLinkPrefixLength` become network prefixes,
which then go through the PR-b private-range whitelist and minimum prefix
(/16, /48). At initial prepare, if enumeration fails the preflight
snapshot is used as the LAN fallback. On a later refresh (network change
/ resume) there is no fallback to the preflight snapshot, and the two
failure classes differ (S-16): a LAN re-detect, policy-build or apply
failure keeps the previous policy and the session keeps running
(`KeptPrevious`, below), while a connection-plan validation failure
(the physical adapter identity, source revision or refreshed-LAN policy
no longer matches the plan) invalidates the plan — the session is
stopped into cleanup-pending, the block stays, and reconnecting is
manual. A smaller LAN exception is always the fail-closed direction.

Service events: `NotifyIpInterfaceChange` + `NotifyUnicastIpAddressChange`
(callbacks only post an event; registration changes nothing on the system)
and `SERVICE_CONTROL_POWEREVENT` with `PBT_APMRESUMEAUTOMATIC` /
`PBT_APMRESUMESUSPEND` (`ServiceControlAccept::POWER_EVENT`). A `Debouncer`
fires once the events are quiet for 2 s, or at most 10 s after the first one
of a burst. Then `ServiceCore::on_network_change` calls
`SessionBackend::refresh_lan`; the real host
(`windows::session_host::WindowsHost::refresh`) first re-validates the
connection plan, then calls `ActiveSession::refresh_checked`, which
re-detects and re-applies through `nextfo_netwatch::LanReapplier` with a
policy validator:

- re-detect the LAN; if unchanged, nothing is applied;
- otherwise rebuild the `GuardInput` with only `lan` replaced (first hop and
  TUN LUID copied unchanged) and apply the whole policy in **one**
  transaction (`nextfo_guard::apply`);
- on a re-detect, policy-build or apply failure the previous policy stays
  (`KeptPrevious`), the session keeps running, and nothing is unlocked:
  `PolicyApplier` has no cleanup method and `on_network_change` never calls
  `GuardBackend::unlock`, even for `unlock_on_exit` sessions;
- on a plan-validation failure (before or during the refresh) the plan is
  invalidated instead: the host stops the session, the backend enters
  cleanup-pending, the block stays, and reconnecting is manual. This is
  the only refresh path that stops the session.

Tests: debounce with a fake clock, re-apply with fake detector / applier,
core with a fake session; none registers real notifications.

## Session core (`crates/nextfo-session`, PR-d1)

The guarded connect flow that used to live in `nextfo-cli`'s
`connect_guard` is one implementation in `nextfo-session`, used by the CLI
and by the service's `SessionBackend` since PR-d2 (no copy):

| Item | Role |
| --- | --- |
| `start(guard, steps, first_hop, lan, debouncer, …)` | phase 1 (block all but the first hop) → TUN up → phase 2 (TUN LUID) → finish setup (DNS). Any failure restores TUN / routes / DNS and keeps the block. Returns `ActiveSession` or the failure `Outcome`. |
| `ActiveSession::refresh_checked` (service) / live-session `network_event` + `poll` (CLI) | PR-c `LanReapplier`: re-detect the LAN, re-apply the whole policy with only `lan` replaced (first hop, TUN LUID unchanged) in one transaction; re-detect / policy / apply failure keeps the previous policy and never unlocks, plan-validation failure invalidates (see above). The former unvalidated `poll_network` / `refresh_now` entry points were removed (S-14); only the validated refresh path remains. |
| `stop(session, guard, steps, unlock_on_exit, waited, …)` | restore TUN / routes / DNS; then unlock (guard cleanup) only if `unlock_on_exit` and the session ended normally. |
| `run_guarded(…)` | `start` → caller's wait (Ctrl+C, network events) → `stop`; what the CLI uses. |
| `GuardOps` / `TunSteps` / `LanDetector` | traits; fakes in the unit tests, `windows::{RealGuard, WindowsTunSteps, adapter_detector}` for real. |
| `first_hop_cache` | the PR-b first-hop cache (moved from the CLI). |

The CLI's `connect --tun --guard` now also listens for
`NotifyIpInterfaceChange` / `NotifyUnicastIpAddressChange` while it waits for
Ctrl+C, records events on the live session (`network_event`), debounces them
(2 s quiet / 10 s max) and re-applies the LAN through its `poll`
(resolves the PR-c deferral that the CLI session detected the
LAN at connect time only). The service debounces in its own loop and calls
`ActiveSession::refresh_checked` from `SessionBackend::refresh_lan`.
Service stop and crash never call `stop`
with unlock: on stop the service restores TUN / routes / DNS with
`unlock_on_exit = false`; a crash leaves the persistent block in place.

## Files the service opens for a client (PR-d1 policy, enforced since PR-d2)

Connect requests carry references (absolute paths to the exit file and an
optional front / subscription file), never the secrets themselves. Before
the service (LocalSystem) reads such a file for a pipe client
(`windows::fs_trust::read_client_file`):

- the path text must be `X:\…`: no UNC, `\\?\` or `\\.\` forms, no `.` /
  `..` components, no `:` stream suffix, no control characters;
- it is opened with `FILE_FLAG_OPEN_REPARSE_POINT`; the object must be a
  regular file and **not** a reparse point (symlink, junction, mount point);
- its owner must be the **caller's SID** (from the pipe impersonation token)
  or **BUILTIN\Administrators**; any other owner (another user, SYSTEM,
  Users) is refused; an unknown caller SID only accepts Administrators-owned
  files;
- at most 4 MiB; read from the same handle that was checked (no
  check-then-open race).

Refusals name the rule only, never the path or any content, and the service
never logs or returns node information (server, SNI, credentials) from the
files it reads.

## clash-rs binary for the service (`--clash-bin`, PR-d1 policy, enforced since PR-d2)

The service runs the clash-rs child as LocalSystem, so a standard user must
not be able to choose or replace that binary. `--clash-bin` sent to the
service (and `--wintun-dll`, which additionally must match the official
SHA-256) is accepted only if (`fs_trust::check_clash_bin`,
`fs_trust::pin_trusted_binary`, `windows::fs_trust::pin_verified_binary`):

1. it is under `%ProgramFiles%` / `%ProgramFiles(x86)%` (directory boundary,
   case-insensitive), **or** it is listed exactly in the admin-owned service
   config `%ProgramData%\Nextfo\service.json`:
   `{"clash_bin": ["D:\\Tools\\clash-rs.exe"]}`. The config file must be
   owned by SYSTEM / Administrators / TrustedInstaller, not a reparse point,
   and not writable by anyone else, or the service refuses it;
2. **and**, wherever it lives, every component from the drive root to the
   file is not a reparse point, is owned by SYSTEM / Administrators /
   TrustedInstaller, has a non-NULL DACL, and no effective allow ACE gives a
   non-admin trustee a dangerous right: `DELETE`, `WRITE_DAC`,
   `WRITE_OWNER`, `GENERIC_ALL` / `GENERIC_WRITE` anywhere, plus
   `FILE_DELETE_CHILD` on directories, add-file / add-subdirectory on the
   binary's own directory (DLL planting), and write / append data on the
   binary. Inherit-only ACEs are ignored; deny ACEs are ignored (that can
   only refuse more). Adding a subfolder to `C:\` (the Windows default for
   Authenticated Users) is allowed because it cannot replace an existing
   path.

So registering a user-writable directory does not help: the ACL check still
refuses it. The CLI's own in-process `connect --tun --guard` runs clash-rs
as the (elevated) user and is not affected.

Defaults when the request names no binary: `%ProgramFiles%\Nextfo\clash-rs.exe`
and `wintun.dll` next to the clash-rs binary.

**No check-then-swap (PR #16 review).** The binary is opened first, without
following links and with **read-only sharing** (`FILE_SHARE_READ`, no
`FILE_SHARE_WRITE` / `FILE_SHARE_DELETE`); its own owner / DACL / reparse
facts are then read from that handle, not from the path again, and the
directories are checked as above. The pins of clash-rs and wintun.dll are
held for the whole session, so while the service copies them into its
session directory and starts clash-rs, nobody can write, delete or rename
them. On any refusal the pin is released. The decision order is unit-tested
with fakes (`binary_is_pinned_before_any_fact_and_its_facts_come_from_the_pin`,
`refusal_releases_the_pin_and_untrusted_location_never_opens`) and the share
mode on Windows with a temp file
(`pinned_file_cannot_be_written_renamed_or_deleted_until_released`).

**Session directory.** For a TUN start, clash-rs copies the binary and
wintun.dll next to its profile and runs the copy. In the service that
directory is `%ProgramData%\Nextfo\run\<pid>-<nonce>`, below a directory the
service creates (or resets) at start with SYSTEM / Administrators-only
inheritable access, the same rule as the log directory. A reparse point
there refuses connect. `%TEMP%` is not used (for LocalSystem it can be
`C:\Windows\Temp`, where users may create files), so nobody else can plant a
DLL next to the running copy or read the profile. Leftover session
directories from a crash are removed when the service starts. The SYSTEM
first-hop cache is `%ProgramData%\Nextfo\run\first-hop-cache.txt`.

**Development builds are refused.** A clash-rs built or downloaded under a
user profile (for example `C:\Users\<you>\...\clash-rs.exe`) is not under
Program Files, and its directories are owned by that user, so the service
refuses it (`--clash-bin must be under Program Files or registered ...`).
For a live service test an administrator must first copy `clash-rs.exe`
and the official `wintun.dll` to `C:\Program Files\Nextfo\` from an
elevated prompt. That step is manual and is done by the operator (pidan),
or by an agent after the operator's explicit approval; never by a test.

## CLI client (`--via-service`)

| Command | Request |
| --- | --- |
| `guard status --via-service` | `status` |
| `guard release --i-understand --via-service` | `release_protection` with confirmation and setup cancellation on the emergency pipe |
| `guard unlock --i-understand --via-service` | `unlock` with `confirm` (ack checked locally first, exit 2 without it) |
| `connect --exit-file … --tun --guard --i-understand --via-service` | `connect` (absolute paths; `--clash-bin` / `--wintun-dll` passed as absolute paths and checked by the service; `--wintun-sha256` refused) |
| `service disconnect` | `disconnect` |
| `service retry` | `retry` |
| `service import-landing <path>` | `import_landing` (absolute path; prints only the protocol family) |
| `connect --imported-landing --tun --guard --i-understand --via-service` | `connect` with `imported_landing: true` (`--imported-landing` requires `--via-service` and conflicts with `--exit-file`) |
| `service check [--egress]` | `check` (`--egress` sets `egress: true`; prints the result enum and the country code, never an address) |
| `service update-subscription [--url-stdin]` | `update_subscription`; the URL is read from one stdin line with `--url-stdin` (never a command-line argument, so it stays out of shell history and process listings); without it the stored URL is refreshed |
| `connect --imported-landing --stored-subscription --front-name … --via-service` | `connect` with `stored_subscription: true` (requires `--via-service`, conflicts with `--sub-file`) |
| `service log-dir [--open]` | `open_log_dir`; prints the path, `--open` starts Explorer in the client process |
| `guard status --via-service` | `status`, now also printing `ui: … (revision N)` |

If the pipe cannot be opened the client exits 1 and points at
`nextfo-cli service status`. `guard unlock --via-service` from a
non-elevated prompt gets `forbidden_not_elevated_admin` from the service
(exit 1). Run it from an elevated prompt, or use the direct
`guard unlock --i-understand` (which needs Administrator anyway).

## Service sessions (PR-d2)

`DeferredSession` is no longer used by the service; `connect` runs
`ServiceSession<WindowsHost>` (`service_session.rs`,
`windows/session_host.rs`):

1. selector sanity (`sub_file` needs a front id / name and vice versa),
   before any file is opened;
2. the exit file and the subscription are read with `read_client_file` for
   the pipe caller's SID (owner = caller or Administrators, not a reparse
   point, at most 4 MiB, read from the checked handle);
3. the landing must be connect-ready; the front is picked with the shared
   `nextfo_session::front` rules (moved out of the CLI, no copy);
4. clash-rs and wintun.dll are pinned and verified (above);
5. `nextfo_session::windows::prepare` and `nextfo_session::start`:
   phase 1 → TUN / routes → phase 2 → DNS, the same code as the CLI.

`refresh_lan` (debounced network change / resume) calls
`ActiveSession::refresh_checked` after plan re-validation:
one-transaction LAN re-apply, previous policy kept on re-detect / policy /
apply failure, session stopped into cleanup-pending only when the plan is
invalidated. `disconnect` calls `nextfo_session::stop` with
`unlock_on_exit = false`: TUN, routes and DNS are restored. `ServiceCore`
then removes the block only if the session was started with
`unlock_on_exit` and the caller is authorized for that (elevated
Administrators member). Service stop runs the same `disconnect` and never
unlocks. A crash runs nothing, so the persistent block stays.

Responses carry no node information. Parse and front-selection errors are
fixed texts, and file / binary refusals name the rule only. Session errors
go through `service_session::redact`, which withholds any text that
mentions the landing / front name, server or id, or anything IP-like.
Status lines from the flow are not logged.

Fake tests: `service_session::tests` (caller-owned and Administrators-owned
files, refusal before any binary or start, pins held while running and
released after stop or a failed start, front selection, redaction,
refresh / disconnect semantics). Core: `connect_passes_the_pipe_caller_to_the_session`.

## Subscription update and egress probe (PR-e2)

PR-e2 adds an HTTP client built on WinHTTP through `windows-sys` (feature
`Win32_Networking_WinHttp`); no new crate. The protocol stays at version 2:
v2 (PR-e1) has not been released and no UI client exists yet, so the new
request, reply, error code and optional fields are additive (`egress` and
`url` are omitted when false / absent, so PR-e1 v2 messages decode
unchanged). A released v2 will not change incompatibly again.

### `update_subscription`

- Input: `url` (optional). With a URL, it must be `https://` (no userinfo,
  whitespace or control characters, at most 2048 bytes). Without one, the
  caller's stored `subscription.url` is used (`bad_request` if none).
- The body (at most 4 MiB) is parsed with `fronts_from_bytes` only, so an
  exit file is refused ("fronts come only from a subscription"), and the
  fronts are classified as for `--sub-file`. Zero usable fronts is an error.
- Only after a successful fetch with at least one usable front is the copy
  written to `%ProgramData%\Nextfo\config\<SID>\subscription.yaml` and a
  new URL to `subscription.url` (same SYSTEM / Administrators-only per-SID
  directory as `landing.yaml`). On any failure the previous copy and URL are
  kept.
- The reply and audit record carry counts only (`usable_fronts`,
  `skipped`). The URL never appears in a reply, error message, log line or
  audit record: `SecretUrl` has a masked `Debug`, errors are built from fixed
  texts (`FetchError`) and redacted for the URL and its host, a malformed
  `update_subscription` request gets a fixed decode error that does not echo
  the value, and the CLI prints only `https://***`.
- `connect` with `stored_subscription: true` takes the fronts from the
  caller's `subscription.yaml` (never another SID's).

**Which path the fetch takes.** WinHTTP is opened with
`WINHTTP_ACCESS_TYPE_NO_PROXY` (no system or user proxy, no auto-proxy),
with cookies and automatic authentication disabled and 10 / 10 / 10 / 15 s
timeouts. Redirects are never followed
(`WINHTTP_OPTION_REDIRECT_POLICY_NEVER`); a 3xx answer fails the fetch
instead of being followed to another host. Certificate revocation
checking is not explicitly configured; whether WinHTTP's default checks
it is unverified. The request is an ordinary socket in the service process, so the
routing table and the WFP filters decide where it goes:

| State | Fetch |
| --- | --- |
| Session connected (block installed) | Goes through the session tunnel: the default route points at the Wintun adapter, and the block drops anything else that is not the pinned first hop. |
| No Nextfo block installed (`guard: clean`), no session | Direct, over the normal default route. |
| Block installed (`blocking` / `partial`) or `guard: unreadable`, and no session | **Refused** with `blocked_no_session` before any network call. The service does not try a request that would leak if a filter were missing, and does not open a hole. |

The future quality probe sidecar is the only `WINHTTP_ACCESS_TYPE_NAMED_PROXY`
path: its proxy points only to the service's own randomly selected loopback
port, never a system/user proxy. Subscription fetching and the egress probe
remain `NO_PROXY`; this future probe-path exception awaits N2, not L1–L3.

**No WFP permit is ever added for subscription fetching.** The permits are
unchanged from the M4 guard policy (pinned first hop, tunnel adapter and the
other documented M4 exceptions); this PR does not touch `nextfo-guard`. To refresh the subscription while blocked, connect
first (with the stored copy or a file) and update inside the tunnel.
Tests: `core::tests::subscription_fetch_never_opens_a_path_through_the_block`
(no backend call, no guard change while blocked without a session),
`subscription_update_is_audited_without_the_url`,
`service_session::tests` (per-caller store, failure keeps the old copy,
errors without the URL, connect from the stored copy),
`protocol::tests::subscription_urls_are_masked_everywhere`.

### Egress probe (`check` with `egress: true`)

- Runs only when a session is connected **and** the block filters are
  installed (`guard: blocking`). The block then drops all non-tunnel public
  traffic, so the probe can only leave through the session tunnel. A session
  without the block gets `not_protected` (probe not sent); no session gets
  `no_session`; `check` without `egress` gets `not_requested` and sends
  nothing.
- It GETs the exit file's `check_url` (`no_check_url` if absent) over
  WinHTTP as above (at most 64 KiB). The answer may be a plain address or
  JSON with `ip` / `query` / `origin` and `country_code` / `countryCode` /
  `country`.
- The address is compared in memory with the landing's addresses (the
  landing domain is resolved if it is not a literal): `matches_landing`,
  `differs_from_landing`, `unverified` (landing addresses unknown),
  `unrecognized` (no address in the answer), `failed` (network / TLS / HTTP
  status). Neither the egress nor the landing address is returned, logged or
  audited; only the enum and an optional two-letter country code.
- Tests: `core::tests::egress_probe_runs_only_inside_a_protected_session`,
  `service_session::tests` (probe enums, domain landing resolution),
  `http::tests` (answer parsing, classification),
  `protocol::tests::country_codes_are_two_letters_only`.

### Fake HTTP layer and live tests

`SessionHost::http_get` / `resolve_host` are the only network entry points;
unit tests use `FakeHost` (canned bodies, recorded URLs, fake DNS), so CI
reaches no network. `windows::winhttp` has one `#[ignore]` live test that
needs `NEXTFO_LIVE_HTTP_URL` and is run by hand only.

## Front list (M6 PR-c)

Additive to v2 like PR-e2 (the UI and the service ship together; a PR-e2
v2 message still decodes unchanged because `front_ref` and `unlisted` are
omitted when absent / zero).

- **Request** `list_fronts` (no fields). Open to the interactive user and
  allowed in every state, including blocked without a session: it reads the
  caller's own `subscription.yaml` locally and makes no network call and no
  WFP change. No stored copy (or an unreadable one) is `failed` with a fixed
  text ("no stored subscription for this user; update it first").
- **Reply** `fronts`: per usable front (subscription order, after the same
  `classify_fronts` as `connect`) only `name` (cut to 48 characters),
  `protocol` (`ss`, `vmess`, `vless`, `trojan`, `hysteria2`, `anytls`) and an
  opaque `id`; plus `skipped` and `unlisted`. **No server, port, key, UUID,
  SNI, node id or URL**, and no `check_url` or its host. At most 150 entries
  are listed (`unlisted` counts the rest) so the reply stays far below the
  64 KiB line limit.
- **Opaque id scheme** `<revision>-<index>`: `<revision>` is the first 12
  hex digits (48 bits) of SHA-256 over the stored `subscription.yaml` bytes;
  `<index>` is the position in the usable list. It is stable for a given
  stored copy and changes for every front when the copy changes (a new
  `update_subscription` answer). It is not computed from any node's address,
  port or secret, so it reveals none of them; the existing `NodeId` (a hash
  over the node's identity fields) is never sent to the UI.
- **Connect by id**: `connect.params.front_ref` (only with
  `stored_subscription: true`, and not together with `front_id` /
  `front_name`, else `bad_request`). The service re-reads the stored copy,
  recomputes the revision and takes the front at `<index>`. A reference from
  an older copy, a malformed one or an index out of range is refused with a
  fixed text ("the front list changed or the front reference is unknown;
  list the fronts and choose again") that echoes nothing.
- **Audit**: op `list_fronts`, outcome `fronts_listed {count}` or the error
  code. Names and ids are not written (enums and counts only, as for every
  other record). `connect` with `front_ref` is audited as before (`connect`
  outcome only; the reference is not logged).
- Two-hop stays experimental and off by default in the UI: with no front
  chosen the UI sends `connect` without `stored_subscription` (straight to
  the VPS).
- Tests: `core::tests::list_fronts_is_open_to_the_user_in_any_state_and_audited_by_count`,
  `core::tests::front_ref_needs_the_stored_subscription_and_no_other_selector`,
  `service_session::tests::list_fronts_returns_names_protocols_and_opaque_ids_only`
  (no server / node id in the entries, stable ids, stale and malformed
  references refused), `service_session::tests::long_front_names_are_cut`,
  `protocol::tests::fronts_reply_round_trips_and_refuses_extra_fields`.

The future `front_quality` response uses these same opaque ids. A changed
subscription revision invalidates all quality results; `list_fronts` request,
reply, ordering, read-only availability in every state and id semantics stay unchanged.

## Front quality (measure_fronts / front_quality)

**Approved future specification, not current behavior.** On 2026-12-01 pidan
approved the [front-quality design](../design/front-quality-ranking.md).
This L1 changes documentation only. L2 / L2b strict v2 types and L3 crate-private
pure scoring/gating are merged, without I/O, clock reads or processes. They do
not connect the new requests to decoding/Core: `measure_fronts` and `front_quality`
still receive `bad_request` until later integration. N1–N4 need D acceptance, both P0 validations
and separate authorization. This feature is independent of A–F and does not
add a prerequisite to completing the original D gates.

### Meaning, target and state gates

Quality measures the complete front → own VPS landing → exit-file `check_url`
path: success rate (HTTP 2xx/3xx plus first byte), TTFB and jitter. Direct VPS
uses the same target. Only the exit file's `check_url` is permitted; absent
means disabled / `no_check_url`, never a third-party fallback. Raw timings and
samples stay internal; read at most 4 KiB of response body, with no egress-address
classification by this feature. Existing subscription/egress semantics do not change.

| Guard / session | Future measurement admission |
| --- | --- |
| Clean, no session (unprotected) | All candidates plus direct VPS, within the round budget, over the physical path. |
| Connected and blocking (protected) | Current path only, through the existing tunnel, under the egress gate; other results are historical/stale. |
| Blocking/partial without session, or guard unreadable | `blocked_no_session`, no measurement or WFP exception. |
| Connecting | No measurement; cancel an existing task before connection preparation. |

Only a user's explicit acceleration-panel action starts a round. No periodic,
startup, first-run, post-subscription-update or post-connect auto measurement;
the existing automatic egress check does not collect quality samples.

### Mutual exclusion, probe process and path

Before `connect` / `retry` calls `nextfo_session::windows::prepare`, cancel the
quality task, terminate and wait for every owned probe sidecar to exit.
Bounded-wait failure rejects connection before installing WFP; established
probe TCP flows must not survive a later guard installation. `disconnect`,
`unlock` and service stop also cancel first. Stop must not delay fail-closed
handling: cancellation is best-effort plus owned-process termination and never
unlocks the guard. Before each sample, recheck guard status; blocking without
a session aborts the round. Unknown/unreadable state cannot admit measurement.

For clean-path candidates, future N2 uses the pinned clash-rs v0.10.12 protected
copy, one temporary probe sidecar per chain, loopback-only HTTP/mixed input,
no TUN, DNS section, DNS hijack or external controller. Hop names are resolved
before the guard using existing pinning rules. WinHTTP NAMED_PROXY targets only
this owned listener; it does not read system/user proxy settings. Protected
current-path samples use the existing tunnel/NO_PROXY path. No new WFP permit,
NIC DNS change or port 53 listener is introduced.

Choose a service-owned random loopback port in 49152–65535, excluding 7890–7899,
17890 and current session ports; do not reuse known ports or touch Clash Verge.
P0 must validate v0.10.12 HTTP/mixed/HTTPS CONNECT support and read-only physical
path/interception detection. No Clash Verge configuration, process, port or
proxy-setting access is permitted. A nonphysical default route gives
`path_not_direct`, no tier. P0 fallback/metric limits remain as specified in
the frozen design; they are not evidence of HTTP/TLS support or permission to
start N2 now. Probe configs use a separate protected SYSTEM/Administrators
directory and are deleted; stdout/stderr are not persisted or logged.

### Round budget and tiers

| Item | Approved initial budget |
| --- | --- |
| Candidates | At most 24 fronts, plus direct VPS and the current selection; rotate never-measured before oldest. |
| Probe concurrency | 4 sidecars. |
| Samples | 3 per node, 300 ms apart. |
| Ready / sample | Ready 3 s; sample connect 3 s / aggregate 6 s. |
| Round / manual cooldown | 90 s aggregate ceiling; 60 s cooldown. |
| Retention | Latest 3 rounds of one revision; after 30 min or network change / wake, mark stale. |

These are future feature budgets, not changes to existing connect/pipe budgets.
Internal scoring follows design §3: success rate, successful-sample median,
max−min jitter (p90−p50 with at least 5 samples), then
`score = p50 * (1 + 2 * (1 - ok_rate)) + 0.5 * jitter`.
Tiers are `good` (100% success and score ≤ 250 ms), `fair` (≥ 67% and score ≤ 600 ms),
`poor` (other successful window), `failed` (zero successes), `unmeasured`, `stale`.
The rounded 67% label means at least two successes per three samples, including
the equivalent fraction in the pooled window. A stale result retains its previous
measured tier and round count, but has no score eligible for current ranking.
No millisecond field or sample is serialized, shown in UI/CLI or audited.
Within one tier, score difference < 20% or fewer than 2 rounds keeps subscription
order (20% is relative to the slower score; exactly 20% permits moving ahead).
Recompute only at round completion; the UI freezes order during a round
and applies new ordering only on explicit user action. Failed entries remain
selectable and sort last; two consecutive failed rounds lower rotation priority.
Direct VPS is always first, outside positional sorting, never automatically selected
or switched to. Two-hop remains experimental and off by default.

### Future v2 interface, memory and audit

Both new operations are open to the interactive caller, without a privilege
exemption for any other command. Types use `deny_unknown_fields`; absent optional
fields are omitted. `list_fronts` is unchanged.

- `measure_fronts`: register a background task and immediately return
  `measure_started {revision, planned}`; no network work while holding Core's
  lock. Fixed rejections: `blocked_no_session`, future `measure_busy`,
  `no_check_url` (representation to align with existing NoCheckUrl), or existing
  `failed` for no stored subscription. Protected state plans one current path.
- `front_quality`: read-only polling returns `revision`, `job`
  (`idle/running/done/aborted`), `path` (`direct/through_session/path_not_direct`),
  done/planned counts, direct tier/age/rounds and at most 150 fronts with existing
  opaque id, tier, optional rank/age/rounds and failure reason. Both direct and
  front rows require `previous_tier` exactly when `tier=stale`; its only values
  are `good/fair/poor/failed`. Missing/null prior tier for stale rows, or a non-null
  prior tier for other rows, is rejected. Non-stale serialization omits it;
  stale age is `stale` and the UI retains that prior badge in gray. Rank begins at 1;
  ties share rank; rounds 0–3, age fresh/stale. Optional `why` appears only
  for failed entries. Failure reasons are fixed
  `start_failed/timeout/connect_failed/http_status/aborted/path_not_direct`.
- Revision mismatch discards all results and refreshes `list_fronts`. Results
  and raw computation data remain per-SID service memory only; restart clears
  them. No result persistence, node names, addresses, hosts, ports, check target,
  raw timing, arbitrary error or sample output.
- Audit `measure_fronts` start/error and one
  `measure_finished {measured, failed, aborted}` count record; do not audit
  `front_quality` polling. No ids, nodes, tiers or timings in audit/service logs.
  Existing fixed-error and redaction protections apply.

The panel displays only badges/ranks/counts, manual measurement and a default-off
sort switch. Direct stays first; no automatic choice/switch/reconnect. Neither
the main window nor first-run flow gains quality information. See design §5
for copy/layout and future N3 checks; L1 is not UI implementation or acceptance.

## Deferred after PR-e2

- The CLI has no `list_fronts` command yet; it still takes `--front-name` /
  `--front-id` with `--sub-file`. The UI uses `list_fronts` (M6 PR-c).
- Live subscription / egress tests are manual (checklist section 7).

## Deferred after PR-d2

- Live service-session tests (`#[ignore]`, see the checklist). They need an
  installed service and clash-rs in `C:\Program Files\Nextfo\`.
- Verifying the clash-rs process image path after launch. It is not needed
  while the source is pinned and the copy lives in the protected session
  directory.
- A permitted live install / pipe run on a disposable machine (ignored test
  `crates/nextfo-cli/tests/service_admin.rs`).
- Session-change handling (logoff / user switch) and multiple concurrent
  pipe clients.
- Windows Event Log output for the audit records (file only for now).

## Test safety

Windows CI runners are elevated, so no default test installs a service,
starts the dispatcher, or creates the pipe server. Default Windows tests only
parse the SDDL with `ConvertStringSecurityDescriptorToSecurityDescriptorW`,
build a `ServiceInfo` struct, read the test process's own token (duplicated
as an identification token) through the same identity code the pipe uses,
create and delete a directory under the user's temp dir with the log-dir
DACL, probe (read-only) files in the temp dir, and, from the CLI, try to open a pipe that does not exist. `service install` / `uninstall` are exercised only off Windows
(where they print "only supported on Windows") and by the ignored admin test.
No default test registers network-change notifications, resets an ACL, or
touches `%ProgramData%`. The live leak checks are in
`crates/nextfo-cli/tests/leak_live.rs` (ignored, never run in CI) and
`docs/m5-live-test-checklist.md`.
