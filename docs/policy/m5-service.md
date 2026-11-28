# M5 Nextfo Guard service and control pipe

This is the product policy for M5 (`nextfo-service`, `nextfo-cli service …`,
and the `--via-service` client mode). It builds on
[`m4-wfp.md`](m4-wfp.md) and the offline recovery in
[`../m4-wfp-recovery.md`](../m4-wfp-recovery.md). Placeholders: `<EGRESS>`,
`<FIRST-HOP>`; fixtures use only `example.com`, `203.0.113.0/24`,
`2001:db8::/32`, and private LAN ranges.

Status:

- PR-a (#13): protocol, service-side core, Windows service skeleton, pipe
  server glue, SCM install / uninstall / status, CLI client.
- PR-b: per-request authorization tiers (elevated Administrators for
  anything that unlocks) and the audit log.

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
CLI and (from PR-d2) the service; see "Session core" below.

Everything above the `windows` module is unit-tested with fakes and runs in
the Ubuntu CI job (`-p nextfo-service`). LAN detection, debounce and the
re-apply state machine live in `crates/nextfo-netwatch` (also in the Ubuntu
job); see "Network change and sleep / wake" below.

The older placeholder crate `nextfo-svc` is left unchanged; `nextfo-service`
supersedes it and the placeholder can be removed in a later cleanup PR.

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
  `service uninstall --i-understand` stops and deletes it; `service status`
  is read-only. Without `--i-understand`, install / uninstall exit 2 before
  any SCM call. All three need Administrator for real changes.

## Fail-closed: stop and crash never unlock

| Event | Session | WFP block |
| --- | --- | --- |
| `disconnect` request | stopped, routes / DNS restored | **kept** (removed only if the session was started with `unlock_on_exit`) |
| Service stop / system shutdown | stopped by `ServiceCore::on_stop` | **kept**, even with `unlock_on_exit` |
| Service crash / kill | not cleaned up by the service | **kept** (persistent WFP filters survive the process) |
| `service uninstall` | stopped | **kept** |
| `unlock` request with the exact `confirm` text, from an elevated Administrator | must be idle | removed |
| `unlock` (or unlocking `disconnect`) from anyone else | unchanged | **kept** (`forbidden_not_elevated_admin`) |
| Network change / resume from sleep, re-apply fails | keeps running | previous policy **kept** (`KeptPrevious`), never unlocked |
| `nextfo-cli guard unlock --i-understand` (no service) | n/a | removed |

The stop handler only signals the service loop; the loop stops accepting
clients, calls `on_stop` (which never calls `GuardBackend::unlock`), and
reports `Stopped`. Unit tests: `stop_never_unlocks_even_with_unlock_on_exit`,
`stop_when_idle_touches_nothing`, `stop_with_failed_disconnect_still_keeps_block`.

Recovery when the service is gone or broken is unchanged: run
`nextfo-cli guard unlock --i-understand` as Administrator; it talks to WFP
directly and needs no service, pipe, UI, or state file.

## Pipe `\\.\pipe\NextfoGuard`

- Security descriptor (SDDL, protected DACL):
  `D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x0012008b;;;IU)`. SYSTEM and
  Administrators get full access; the interactive user (`IU`) gets
  `FILE_GENERIC_READ | FILE_WRITE_DATA` only (no `FILE_CREATE_PIPE_INSTANCE`,
  no `WRITE_DAC`). No other trustee. The client opens the pipe with exactly
  that mask.
- `PIPE_REJECT_REMOTE_CLIENTS`, byte mode, one instance,
  `FILE_FLAG_FIRST_PIPE_INSTANCE` (a squatter cannot pre-create or add an
  instance while the service runs).
- One client at a time; the core lock is held only while a request is
  handled.

## Protocol (version 1)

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

## Authorization tiers

The pipe DACL decides who may connect at all (SYSTEM, Administrators, the
interactive user). Each request is then checked against the caller's token:

| Request | Allowed for |
| --- | --- |
| `hello`, `status` | every admitted client |
| `connect` with `unlock_on_exit: false` (keep the block on exit) | every admitted client |
| `connect` with `unlock_on_exit: true` | elevated member of BUILTIN\Administrators |
| `disconnect` of a session started without `unlock_on_exit` | every admitted client |
| `disconnect` of a session started with `unlock_on_exit` (it would unlock) | elevated member of BUILTIN\Administrators |
| `unlock` | elevated member of BUILTIN\Administrators |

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

If any step fails (for example an anonymous client), the caller is unknown
and treated as unprivileged.

## Audit log

Every `connect`, `disconnect` and `unlock` that reaches the service is
recorded, whatever the outcome. That includes requests refused by the
decoder (missing `confirm`, bad request), by authorization, or by the state
machine.

- Location: `%ProgramData%\Nextfo\logs\audit.log`. At startup the service
  checks `Nextfo`, then `logs` (`logdir_policy::secure_log_dirs`), without
  following links:

  | Found | Action |
  | --- | --- |
  | missing | create with `D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)` (SYSTEM and Administrators only, inherited by the files) |
  | plain directory | reset: owner Administrators, protected DACL `O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)` (inheritance from `%ProgramData%` removed) |
  | reparse point (junction / symlink / mount point) | **file logging disabled**, `audit_degraded` |
  | not a directory, or probe / create / reset fails | file logging disabled, `audit_degraded` |

  The reset opens the object with `FILE_FLAG_OPEN_REPARSE_POINT |
  FILE_FLAG_BACKUP_SEMANTICS`, refuses it if that handle is a reparse point,
  and calls `SetSecurityInfo` on the handle, so a link swapped in after the
  check is never followed. Each level is probed again afterwards. Existing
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
(/16, /48). If enumeration fails the CLI falls back to the preflight
snapshot; a smaller LAN exception is always the fail-closed direction.

Service events: `NotifyIpInterfaceChange` + `NotifyUnicastIpAddressChange`
(callbacks only post an event; registration changes nothing on the system)
and `SERVICE_CONTROL_POWEREVENT` with `PBT_APMRESUMEAUTOMATIC` /
`PBT_APMRESUMESUSPEND` (`ServiceControlAccept::POWER_EVENT`). A `Debouncer`
fires once the events are quiet for 2 s, or at most 10 s after the first one
of a burst. Then `ServiceCore::on_network_change` calls
`SessionBackend::refresh_lan`, whose real implementation is
`nextfo_netwatch::LanReapplier`:

- re-detect the LAN; if unchanged, nothing is applied;
- otherwise rebuild the `GuardInput` with only `lan` replaced (first hop and
  TUN LUID copied unchanged) and apply the whole policy in **one**
  transaction (`nextfo_guard::apply`);
- on any failure (detect, policy, apply) the previous policy stays
  (`KeptPrevious`), the session keeps running, and nothing is unlocked:
  `PolicyApplier` has no cleanup method and `on_network_change` never calls
  `GuardBackend::unlock`, even for `unlock_on_exit` sessions.

Tests: debounce with a fake clock, re-apply with fake detector / applier,
core with a fake session; none registers real notifications.

## Session core (`crates/nextfo-session`, PR-d1)

The guarded connect flow that used to live in `nextfo-cli`'s
`connect_guard` is one implementation in `nextfo-session`, used by the CLI
now and by the service's `SessionBackend` in PR-d2 (no copy):

| Item | Role |
| --- | --- |
| `start(guard, steps, first_hop, lan, debouncer, …)` | phase 1 (block all but the first hop) → TUN up → phase 2 (TUN LUID) → finish setup (DNS). Any failure restores TUN / routes / DNS and keeps the block. Returns `ActiveSession` or the failure `Outcome`. |
| `ActiveSession::poll_network` / `refresh_now` | PR-c `LanReapplier`: re-detect the LAN, re-apply the whole policy with only `lan` replaced (first hop, TUN LUID unchanged) in one transaction; failure keeps the previous policy and never unlocks. |
| `stop(session, guard, steps, unlock_on_exit, waited, …)` | restore TUN / routes / DNS; then unlock (guard cleanup) only if `unlock_on_exit` and the session ended normally. |
| `run_guarded(…)` | `start` → caller's wait (Ctrl+C, network events) → `stop`; what the CLI uses. |
| `GuardOps` / `TunSteps` / `LanDetector` | traits; fakes in the unit tests, `windows::{RealGuard, WindowsTunSteps, adapter_detector}` for real. |
| `first_hop_cache` | the PR-b first-hop cache (moved from the CLI). |

The CLI's `connect --tun --guard` now also listens for
`NotifyIpInterfaceChange` / `NotifyUnicastIpAddressChange` while it waits for
Ctrl+C, debounces them (2 s quiet / 10 s max) and re-applies the LAN through
`ActiveSession` (resolves the PR-c deferral that the CLI session detected the
LAN at connect time only). The service will call the same `refresh_now` from
`SessionBackend::refresh_lan`. Service stop and crash never call `stop`
with unlock: on stop the service restores TUN / routes / DNS with
`unlock_on_exit = false`; a crash leaves the persistent block in place.

## Files the service opens for a client (PR-d1 policy, used by PR-d2)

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

## clash-rs binary for the service (`--clash-bin`, PR-d1 policy)

The service runs the clash-rs child as LocalSystem, so a standard user must
not be able to choose or replace that binary. `--clash-bin` sent to the
service is accepted only if (`fs_trust::check_clash_bin`,
`windows::fs_trust::verify_clash_bin`):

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
refuses it. Install clash-rs (and `wintun.dll`) into
`C:\Program Files\Nextfo\` from an elevated prompt, or register an
admin-only directory in the config. The CLI's own in-process
`connect --tun --guard` runs clash-rs as the (elevated) user and is not
affected.

## CLI client (`--via-service`)

| Command | Request |
| --- | --- |
| `guard status --via-service` | `status` |
| `guard unlock --i-understand --via-service` | `unlock` with `confirm` (ack checked locally first, exit 2 without it) |
| `connect --exit-file … --tun --guard --i-understand --via-service` | `connect` (absolute paths; `--clash-bin` / `--wintun-*` refused for now) |
| `service disconnect` | `disconnect` |

If the pipe cannot be opened the client exits 1 and points at
`nextfo-cli service status`. `guard unlock --via-service` from a
non-elevated prompt gets `forbidden_not_elevated_admin` from the service
(exit 1). Run it from an elevated prompt, or use the direct
`guard unlock --i-understand` (which needs Administrator anyway).

## Deferred to M5 PR-d2

M5 PR-d was split. PR-d1 (shared session core, CLI network re-apply, file
and clash-bin trust policies) is merged first; PR-d2 adds:

- the service's real `SessionBackend` (replacing `DeferredSession`, which
  still answers `connect` with `unsupported`): read the exit / front files
  with `read_client_file` for the caller SID, verify `--clash-bin` with
  `verify_clash_bin`, then `nextfo_session::windows::prepare` / `start`;
  `refresh_lan` → `ActiveSession::refresh_now`; `disconnect` → `stop` with
  `unlock_on_exit` and the caller's authorization; service stop → `stop`
  with `unlock_on_exit = false`;
- the `connect` protocol fields for `--clash-bin` / `--wintun-*` and the CLI
  `--via-service` side;
- a first-hop cache location for the SYSTEM account;
- ignored live tests for a service session.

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
