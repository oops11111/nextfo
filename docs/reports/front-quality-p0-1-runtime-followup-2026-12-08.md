# Front quality P0-1: private synthetic runtime follow-up

Recorded 2026-12-08 (Perth). This supplements, and does not replace, the
historical [runtime failure](front-quality-p0-1-runtime-failure.md) or the
[R3 offline diagnostic record](front-quality-p0-1-offline-diagnostics.md).

## Result

One bounded, private loopback synthetic run completed through the pinned
sidecar's HTTP ingress, two synthetic SOCKS hops, TLS origin and fixed request.
The supervisor accepted the result; both owned child processes were observed
terminal, all expected listeners rebound, the owned configuration was absent,
and the bounded worker/socket cleanup receipts reported no failures. No
external endpoint, installed service, WFP state, user proxy, or third-party
application was used.

The exact synthetic run receipt digests are retained in the private evidence
set. The reviewed R3 assembly digest is
`33d37fcdaeee79a75e2a0a80b763472ab9bddee0e483ed47e938276fddcaa4e0`; the
R3 source SHA-256 mapping digest is
`720adfdc0e98a9954367bf0ff17390407a33343d2134f1c8d88a67c7c36f1fb1`; the
offline review receipt digest is
`fe26c2c8dda6e5d39e32afb4548305ba7fe1a28f37dd7616ef2a2961bb09fff0`; the
sidecar binary digest is
`745eb080fbc211f66a3b43e7f1dca76ada64caecc5d8a8332da3f9c8c62e67d6`.
The run's worker route and cleanup facts were independently projected to
fixed enums, booleans, and bounded counts; raw receipts and private harness
sources are not part of this report.

## Scope and limits

The executable under test was a private synthetic `p0-loopback-check` harness,
not the product `nextfo-service` binary or its production WinHTTP module. The
candidate changes repaired the harness's accepted-socket blocking mode,
bounded SOCKS address handling, TLS close exchange, socket completion
accounting, and join-before-fallback-shutdown order. They do not establish that
the production egress probe selects the sidecar, nor do they validate its
production request path.

Accordingly this is a **synthetic sidecar interoperability and harness-cleanup
subgate pass only**. The original failed run remains a historical failure and
is not rewritten. **P0-1 remains NOT ACCEPTED** until an independently reviewed
test exercises the production path or the product integration contract is
otherwise demonstrated under the adopted plan. P0-2, N1–N4, native acceptance,
R2/R4, and release status are unchanged.
