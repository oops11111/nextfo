# P0-1 Phase-C v10 worker-progress follow-up

## Result

The separately authorized 2026-12-11 Australia/Perth v10 attempt used source
`759c18d3aaabb91b10e506896fc07cd7e563c2b5` and private failure-evidence schema
v4. It remains **NOT ACCEPTED**. The fixture's top-level result was
`win_http_get` / `network`. Within the WinHTTP trace, the first failure was
`deadline` / `timeout`, with prior phase `send_api`; the captured progress was
Send, returned, not in the API, and had no queued completion at that snapshot.
The trace also recorded close drained, no close error, context expired after
close, and no secure-callback facts. The owner exited with code 3. The observer
reported no forced owner termination; that fact does not establish whether the
child or sidecar was terminated by another path.

All three workers were reported failed and their completion request counts
were zero. Those counters do not establish that no requests were attempted or
accepted. Fixture cleanup reported child terminal, workers joined, sockets shut
down, and config absent. Root's separate post-run checks observed no matching
candidate actors, four of four listener ports rebindable, and config absent.
Aggregate cleanup was not confirmed because worker success was false. The
one-shot release was consumed; there was no retry.

## Evidence limit

The deadline snapshot is a point-in-time view: there was no queued completion in
the captured Send progress. It does not show whether a callback arrived at some
other time, measure the Send API duration, or identify a network/TLS cause. The
source ordering supports only that, on this sealed path, the native Send call
returned successfully before the later deadline check won. The worker counters
increase only after each SOCKS relay or the origin TLS/HTTP and close exchange
completes, so zero counters do not identify the last reached worker stage.

A future-only source candidate adds fixed worker stage snapshots to private
failure-evidence schema v5. Each worker's pre-cleanup and post-cleanup values
are separate copies; they are not a shared atomic snapshot across workers.
`first_error_stage` will identify the last recorded marker when the existing
worker body returns `Err`. It will not identify the lower-level error cause.
The consumed v10 schema-v4 result remains unchanged. No live result or
acceptance is implied by this source change.
