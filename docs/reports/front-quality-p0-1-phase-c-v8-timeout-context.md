# Phase-C v8 timeout context

Date: 2026-12-11 (Australia/Perth)

Source commit: `6cf036466719cec491d33048450224001dd28aca`

Attribution: Root's review of the separately authorized v8 attempt and its
private retained evidence.

## Observed result

The one-shot v8 attempt failed and remains **NOT ACCEPTED**. The owner exited
with code 3. Its schema-v2 trace reported `latest_stage=deadline`, first
failure `deadline/timeout`, `close_error=timeout`, and no secure-failure facts.
All three workers failed with completion request counts of zero. Those counts
do not establish zero attempts or accepts. Root's independent post-run checks
observed zero matching candidate processes, zero matching watcher processes,
four of four listener ports rebindable, and config absence. Worker success was
false, so aggregate cleanup was not accepted. The release was consumed; this
record authorizes no retry.

## What the trace establishes

In the sealed P01 path, `get` propagates `Native::open_policy` before entering
`machine::execute`. Initialization errors return before that call, and the
source's only actual synthetic runtime-path trace-close recording occurs in
`execute` after its bounded close/drain step. Therefore the v8 non-null
`close_error` is evidence that `open_policy` returned successfully and
`execute` reached close bookkeeping. It does not measure initialization
duration or remaining budget, prove that a request API was issued, identify
which API ran, or establish a native WinHTTP cause. In schema v2, `close_error`
combined drain timeout with context expiry observed after close, so it does not
distinguish those cases.

The source change associated with this follow-up records the phase immediately
before the first failure and separates close-drain completion from post-close
context expiry in future private failure-evidence schema v3. The consumed v8
schema-v2 record remains unchanged. No failure is attributed to DNS, proxy
selection, TLS validation, response handling, or TLS close exchange.

These source changes and synthetic tests do not rerun or accept v8, establish
native WinHTTP timing, or change P0-1/R2/R4 release gates. A further live group
requires its own authorization and exact candidate review.
