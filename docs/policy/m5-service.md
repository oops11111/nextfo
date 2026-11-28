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
| `audit` | all | `AuditRecord`, `AuditSink`, `RotatingFileSink`, `MemorySink`, log-dir SDDL |
| `windows::service` | Windows | windows-service entry point + stop handler |
| `windows::pipe` | Windows | `CreateNamedPipeW` server (DACL, remote clients rejected); caller token via impersonation |
| `windows::logdir` | Windows | `%ProgramData%\Nextfo\logs` with a protected DACL |
| `windows::real` | Windows | Real guard backend (`nextfo_guard::status` / `cleanup`) |
| `windows::scm` | Windows | Install / uninstall / query via the SCM |

Everything above the `windows` module is unit-tested with fakes and runs in
the Ubuntu CI job (`-p nextfo-service`).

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
  sublayer present, permit / block filter counts), never addresses.
- Error messages never contain secrets, addresses, or file contents.

## Authorization tiers

The pipe DACL decides who may connect at all (SYSTEM, Administrators, the
interactive user). Each request is then checked against the caller's token:

| Request | Allowed for |
| --- | --- |
| `hello`, `status` | every admitted client |
| `connect` | every admitted client (also with `unlock_on_exit`) |
| `disconnect` of a session started without `unlock_on_exit` | every admitted client |
| `disconnect` of a session started with `unlock_on_exit` (it would unlock) | elevated member of BUILTIN\Administrators |
| `unlock` | elevated member of BUILTIN\Administrators |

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

- Location: `%ProgramData%\Nextfo\logs\audit.log`. The service creates
  `Nextfo` and `logs` with the DACL `D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)`
  (SYSTEM and Administrators only, inherited by the files). A directory that
  already exists is left as it is.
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
- If the directory cannot be created, or a write fails, the request still
  completes and the failure is counted. The audit log must never make
  `unlock` unreachable.
- Tests use `MemorySink` or a temp directory. No test writes to
  `%ProgramData%`.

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

## Deferred to a later M5 PR

- Moving the real connect-session management (sidecar, TUN, routes, DNS,
  two-phase guard apply from `connect_guard`) into a `SessionBackend` in the
  service. In PR-a the service uses `DeferredSession`, which answers
  `connect` with `unsupported`; `connect --tun --guard` in the CLI process
  is unchanged and remains the way to run a guarded session.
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
DACL, and, from the CLI, try to open a pipe that does not exist. `service install` / `uninstall` are exercised only off Windows
(where they print "only supported on Windows") and by the ignored admin test.
