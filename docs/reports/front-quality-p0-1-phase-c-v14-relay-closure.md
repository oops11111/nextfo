# Phase C v14 relay and socket cleanup

Date: 2026-12-11 (Australia/Perth)
Source: `fa69cfb78c8930c56d9dcfab3cbdaaee4606161f`
Evidence: Root-retained v14 record; this source stage did not rerun it.

## Recorded result

The retained v14 run did not pass. The WinHTTP transport subgate completed with an exact synthetic response match, no recorded first failure, and a drained close. The front and landing workers each recorded zero completion count; the origin worker recorded one completion. Cleanup recorded `workers_success=false` and `sockets_shutdown=false`. The sidecar was observed with a nonzero exit code after a kill attempt; timing does not prove the attempt caused that exit. Root's separate post-run checks reported no matching candidate processes, the four reserved loopback ports rebound, and the temporary config absent. These independent observations do not override the failed worker and shutdown evidence.

The v14 record remains schema v6 and unchanged. It captured no packet target bytes, peer-EOF direction, or socket shutdown error code. The source findings below are code facts; their relevance to the observed v14 failure remains a hypothesis.

## Source findings and correction

The origin worker sends TLS `close_notify`, flushes it, then reads for peer close. It did not explicitly shut down the TCP write half. Its accepted `TcpStream` is also cloned into the fixture registry, so dropping the worker's original stream alone does not release the registry-owned handle. This source path could delay relay EOF, but the retained v14 record does not prove that happened.

Cleanup used short-circuiting `Iterator::all` for registered socket shutdown. A failure on an earlier socket prevented later shutdown calls. A pure regression reproduced this: `[Err, Ok, Err]` only invoked the first closure before the fix. The corrected traversal attempts all entries and preserves all outcomes; it does not let a later success erase an earlier failure.

The origin worker now calls TCP `Shutdown::Write` after TLS close-notify flush and before waiting for peer close. An error still fails the worker, and the origin completion count remains after the full close path. Relay pump shutdown handling is unchanged.

Cleanup now keeps the original strict `sockets_shutdown` fact: it is true only if every actual shutdown call returned success. A separate terminal summary counts actual calls across both cleanup passes, including repeated calls, as succeeded, exactly `WSAENOTCONN`, or other failure. Only success and the documented raw Windows `WSAENOTCONN` are treated as known terminal states. A rawless `NotConnected`, reset, lock poison, or other unknown failure does not count as terminal. Windows documents `WSAENOTCONN` as already disconnected; that status alone does not release the registry clone, which is why handle release is recorded separately ([Microsoft `shutdown` reference](https://learn.microsoft.com/en-us/windows/win32/api/winsock2/nf-winsock2-shutdown)).

After a successful worker join, cleanup makes a final exhaustive pass over the registry, clears it, and records handles released only if the registry is observed empty. If workers did not join or the registry lock is poisoned, release and terminal facts remain false. The fixture success gate requires joined and successful workers, a consistent all-terminal summary, released handles, child/config/port cleanup, and every original request count exactly one. This is an explicit fixture resource-contract correction; it does not change product policy.

The new evidence schema v7 is future-only. It adds fixed counters and booleans without raw OS errors, socket addresses, request contents, or logs. The v14 schema-v6 evidence remains failed and is not rewritten. The source stage made no native run, so it does not establish the new FIN behavior or runtime acceptance.
