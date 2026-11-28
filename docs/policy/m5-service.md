# M5 Nextfo Guard service and control pipe

This is the product policy for M5 (`nextfo-service`, `nextfo-cli service …`,
and the `--via-service` client mode). It builds on
[`m4-wfp.md`](m4-wfp.md) and the offline recovery in
[`../m4-wfp-recovery.md`](../m4-wfp-recovery.md). Placeholders: `<EGRESS>`,
`<FIRST-HOP>`; fixtures use only `example.com`, `203.0.113.0/24`,
`2001:db8::/32`, and private LAN ranges.

Status of PR-a: protocol, service-side core, Windows service skeleton, pipe
server glue, SCM install / uninstall / status, CLI client. **No service has
been installed and no pipe server has been run on K93 or in CI.** The real
install test is `#[ignore]`.

## Crate layout (`crates/nextfo-service`)

| Module | Platform | Role |
| --- | --- | --- |
| `protocol` | all | Versioned JSON-lines codec |
| `core` | all | Service state machine; `GuardBackend` / `SessionBackend` traits |
| `server` / `client` | all | Line framing over any `Read` / `Write` (bounded lines) |
| `pipe_security` | all | Pipe SDDL, client access mask, constants |
| `windows::service` | Windows | windows-service entry point + stop handler |
| `windows::pipe` | Windows | `CreateNamedPipeW` server (DACL, remote clients rejected) |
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
| `unlock` request with the exact `confirm` text | must be idle | removed |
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

## CLI client (`--via-service`)

| Command | Request |
| --- | --- |
| `guard status --via-service` | `status` |
| `guard unlock --i-understand --via-service` | `unlock` with `confirm` (ack checked locally first, exit 2 without it) |
| `connect --exit-file … --tun --guard --i-understand --via-service` | `connect` (absolute paths; `--clash-bin` / `--wintun-*` refused for now) |
| `service disconnect` | `disconnect` |

If the pipe cannot be opened the client exits 1 and points at
`nextfo-cli service status`.

## Split: what is deferred to M5 PR-b

- Moving the real connect-session management (sidecar, TUN, routes, DNS,
  two-phase guard apply from `connect_guard`) into a `SessionBackend` in the
  service. In PR-a the service uses `DeferredSession`, which answers
  `connect` with `unsupported`; `connect --tun --guard` in the CLI process
  is unchanged and remains the way to run a guarded session.
- A permitted live install / pipe run on a disposable machine (ignored test
  `crates/nextfo-cli/tests/service_admin.rs`).
- Session-change handling (logoff / user switch) and multiple concurrent
  pipe clients.

## Test safety

Windows CI runners are elevated, so no default test installs a service,
starts the dispatcher, or creates the pipe server. Default Windows tests only
parse the SDDL with `ConvertStringSecurityDescriptorToSecurityDescriptorW`,
build a `ServiceInfo` struct, and, from the CLI, try to open a pipe that does
not exist. `service install` / `uninstall` are exercised only off Windows
(where they print "only supported on Windows") and by the ignored admin test.
