# P0-1 Phase-C v9 deadline-state follow-up

## Result

The separately authorized 2026-12-11 Australia/Perth v9 attempt used source
`b02220bbeb9b0e0ff573528c556c05a82c5d7218` and private failure-evidence schema
v3. It remains **NOT ACCEPTED**.
Its trace recorded `win_http_get` / `network`, with first failure `deadline` /
`timeout`, phase at first failure `send_api`, `close_drained=true`,
`post_close_context_expired=true`, and no secure-callback facts. The owner exited
with code 3. All worker outcomes were failed and their completion request counts
were zero; those counters do not establish that no requests were attempted or
accepted.

Fixture evidence reported child termination, worker joins, socket shutdown and
config absence. Root's separate post-run checks observed no matching candidate
process, four of four listener ports rebindable, and config absence. Resource
closure observations do not make the aggregate fixture cleanup successful or
this run accepted. The one-shot release was consumed; there was no retry.

## Source-derived limit

In the shared async machine, a deadline failure at `send_api` can only be
recorded after the Send operation was admitted and `Engine::issue(Send)` returned
`Ok`: an API error is recorded and returned before the later deadline check.
This source ordering does not measure how long that native call took. At each
wait-loop iteration the deadline check precedes completion consumption, so a
completion could be queued but not consumed when the deadline wins. The v3
record had no snapshot of that pending state, so the run does not identify
whether a Send completion was queued at that point or establish a network/TLS
root cause. This inference is limited to the sealed runtime path where the first
failure was `deadline` and its prior phase was `send_api`; the observed
`close_error` was null. Microsoft documents that an asynchronous `TRUE` return
still requires waiting for `SENDREQUEST_COMPLETE`
([WinHttpSendRequest](https://learn.microsoft.com/en-us/windows/win32/api/winhttp/nf-winhttp-winhttpsendrequest)).

A future-only source candidate adds fixed-enum/boolean first-deadline state to
private failure-evidence schema v4. The consumed v9 schema-v3 record remains
unchanged. This source change is diagnostic only and does not establish a new
runtime result or acceptance.
