# P0-1 Phase-C v6 diagnostic follow-up

**Status: NOT ACCEPTED.** This note records a sanitized failure and the
resulting source evidence gap. It does not authorize another run or reclassify
the consumed one-shot attempt.

Root's retained runtime review dated 2026-12-10 records one executed attempt
against source base `f863e05`; that attempt consumed its release and failed.
This is the attribution for the observed facts below; the private run identity
and receipts are omitted.

## Sanitized observed result

- The owner exited with fixed status `failed` (exit code 3).
- The one-shot release was consumed. Consumption proves the authorization
  chain was used; it does not prove that the sidecar started or that WinHTTP
  was invoked.
- The fixture cleanup record reported `child_terminal=true`, workers joined,
  sockets shut down, config absent, and four successful listener rebinds. The
  `child_terminal` field alone does not prove that a sidecar was launched. Its
  aggregate `workers_success` was false, so `Cleanup::confirmed()` was false.
- Independent post-run checks found no matching process and confirmed all four
  listener rebinds and config absence.
- The primary failure stage and individual worker outcomes were not recorded.
  The exact cause is unknown; these results do not establish a WinHTTP failure.

No retry was performed. This record omits run identifiers, local paths,
addresses, ports, configuration, hashes, and raw error text.

## Source evidence update

The Phase-C test fixture now writes a private CreateNew `failure-evidence.json`
beside its cleanup record. It contains fixed stage/category enums, named
front/landing/origin worker outcomes and request counts, and cleanup facts as
separate fields. HTTP status values and raw errors are omitted. A failed
evidence write keeps the fixture failed. Owner stdout/stderr handling, Job
ownership, production WinHTTP/async code, and all runtime budgets remain
unchanged.

At this diagnostics source revision, the ignored native Phase-C entry remains
NOT_RUN. The earlier attempt against `f863e05` was executed and failed as
recorded above; it remains NOT_ACCEPTED. Only pure source/fake checks and
compile-only checks apply to this source change. A later runtime attempt
requires separate authorization and fresh review.
