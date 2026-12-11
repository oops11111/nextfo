# P0-1 Phase-C v12 sidecar exit observation

## Retained outcome

The WorkBuddy-reported v12 record from 2026-12-11 Australia/Perth, using source
`4a78ce1c75edff552f25b00216646df6754dcbf8`, remains **NOT ACCEPTED**. Root
reviewed the retained raw receipts; this report does not claim a Root rerun.
The recorded primary stage was `sidecar_exited_early` with category `fixture`;
the WinHTTP trace was null. The readiness poll observed a terminal child, but
the evidence did not retain the child's numeric exit status. The prior
operator's authorization does not grant authority for any new runtime group.

The front and landing workers were reported failed at `socks_accept`; the
origin worker was reported failed at `origin_accept`. Each had no pre-cleanup
error marker, recorded the accept-stage error after cleanup, and had a zero
completion counter. Zero completion counters do not establish whether an
operation was attempted or accepted. The owner process exited with status 3.
Individual resource receipts were present, but aggregate cleanup was false.

This differs from the v10 attempt, whose primary result was `win_http_get` /
`network` with a WinHTTP deadline trace at the Send phase. The v12 readiness
observation does not establish why the child terminated or identify a sidecar,
configuration, operating-system, or network cause.

## Source follow-up boundary

The existing fixture launches the sidecar with a cleared environment plus
`SystemRoot`, the same `-d/-f` option structure with per-run paths, and null
stdin, stdout, and stderr. The command does not set `current_dir`, so it inherits
the launcher's current directory; the v12 record did not retain that directory.
The readiness `try_wait` recognized termination but discarded its `ExitStatus`;
cleanup retained only a terminal boolean. A future-only source
candidate adds fixed spawn/poll/termination observations and the optional exit
code to private failure-evidence schema v6. It preserves all three null standard
streams; it does not capture stderr or change child launch behavior.

The first termination stored by the new recorder means the first termination
returned by its instrumented existing call sites, not a global or necessarily
earliest observation. `try_wait -> Ok(None)` means only that poll returned no
terminal status; a readiness window ending after such a poll does not prove the
child remained alive at the deadline, and a window ending before any poll is a
separate state. A null `first_recorded_termination` means this recorder did
not retain a terminal observation; a null `exit_code` inside a non-null
termination means a terminal status was observed but its numeric code was
unavailable. A code observed after a kill attempt does not show that the
attempt caused termination. The v12 evidence remains the
previous schema version and is not rewritten. Source checks and fake recorder
tests do not establish native behavior or runtime acceptance.
