# P0-1 Phase C v15 acceptance

Date: 2026-12-11 (Australia/Perth)
Source: `63db407a46752983311421791bc22e459eee0622`
Sidecar: SHA-256 `bd90ec88d904dde98f9b9345cb6d8cc9ef56fcb3785e10e52fb9df28f0040772`

## Result

The exact reviewed v15 synthetic Phase-C case passed. Its source, test and
owner executable identities, sidecar digest, prepared inputs and one-use release
chain matched the reviewed candidate. This accepts only that test-owned
loopback case; it is not a claim about real nodes, a VPS, arbitrary user
configuration, P0-2, or release readiness.

The retained schema-v7 evidence records a completed WinHTTP trace with no first
failure, a drained close and no post-close expiry. Each of the front, landing
and origin workers completed exactly one request, with no recorded worker error
before or after cleanup. The test path queries the server certificate context
and compares its DER with the prepared synthetic leaf before accepting status
or reading the response body. It then requires the exact fixed response bytes.
The only test TLS flag is `SECURITY_FLAG_IGNORE_UNKNOWN_CA`; hostname and date
checks remain enabled. The trace reaches `complete` only after this request
path and the fixed-response check return successfully.

The owner reported success. In the pinned launcher, its normal success path
requires the child process to be terminal and the Job active-process count to
be zero; only then does it return the verified status.
The sidecar child was observed terminal after a kill attempt with nonzero exit
code. That timing does not show the kill attempt caused the exit. The observer
reported one unmatched direct child outside the exact candidate identity; it
was not adopted. Root's
independent check found zero matching candidate actors. These checks are not a
global process census.

Cleanup recorded all workers joined and successful; all socket shutdown
attempts were accounted for, with 6 successful calls, 4 exact
`WSAENOTCONN` results, and 0 other failures across 10 calls. The strict
`sockets_shutdown` fact remains `false`: not-connected is not reported as a
successful shutdown call. The separate terminal-state and owned-handle-release
facts were `true`. The synthetic config was absent, and Root independently
verified all four reserved loopback ports were exclusively rebindable. The
release chain was consumed once. Historical records and the raw private
receipts remain unchanged.

## Acceptance boundary

| Requirement | Result | Evidence boundary |
| --- | --- | --- |
| Production WinHTTP request, exact synthetic TLS leaf pin and fixed body | PASS | The retained trace and fixed success path on the exact pinned test candidate; no real certificate or public endpoint tested. |
| Front, landing and origin worker completion | PASS | All three fixed completion counts are exactly one, with complete progress markers. |
| Owner child terminal and Job empty | PASS | Pinned launcher success semantics plus owner result; not inferred from the exit code alone. |
| Fixture cleanup and independent resource closure | PASS | Worker/socket/config evidence plus independent candidate-actor and port checks; `sockets_shutdown` remains strictly false. |
| P0-1 exact synthetic Phase-C case | ACCEPTED | This v15 case only, on the reviewed source and artifact chain. |
| P0-2 and release acceptance | NOT ACCEPTED | P0-2 path-interference detection, the remaining release gates, and real-node behavior are not established by this run. |
