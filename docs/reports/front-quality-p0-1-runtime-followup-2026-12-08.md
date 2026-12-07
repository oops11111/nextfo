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

The four private receipt content digests, independently recomputed from the
retained run files, are: supervisor result
`f8dcd2322faa1a7fc0a2350be0b3701cbe0944494b7d78ae71b74742f2c72888`; route
facts `205187d75272ceee6a14ac8b47095fd352f67bc81ea74b34349cfe10bf0b31c7`;
cleanup facts
`2cd65b18e7e93cd1a2fc70dd09b18623e11ce4e2228ef1ea4bb8f4bf316d007d`; and
worker final `d03fd4891640db335610f88b252858ce48c6b828b99a1dd9ef91b038d5bd6a8f`.
These are digests only; the underlying receipts remain private.

## Scope and limits

The executable under test was a private synthetic `p0-loopback-check` harness.
It exercised the actual Windows WinHTTP APIs and pinned sidecar, but its client
implementation did not reuse the product `nextfo-service` `Native`/async state
machine. The candidate changes repaired the harness's accepted-socket blocking
mode, bounded SOCKS address handling, TLS close exchange, socket completion
accounting, and join-before-fallback-shutdown order.

The run's `prepared` marker SHA-256 was
`1716ddaca7062637444f93e24def43a0226ea0f6ca18b522361bb597d2256910`. No matching
value was found in the retained candidate manifest, root review, or one-shot
release. The retained attempt-33 authorization binds to a different fresh run
root. This pin/authorization-chain mismatch means the run is diagnostic evidence
only.

Accordingly this is **diagnostic evidence only**, not an accepted P0-1 result.
The original failed run remains a historical failure and is not rewritten.
**P0-1 remains NOT ACCEPTED** because this run's prepared pin/authorization
chain did not match and production-engine binding remains to be completed under
[phases B/C of the production binding plan](../plans/front-quality-p0-1-production-binding.md#phases).
P0-2, N1–N4, native acceptance, R2/R4, and release status are unchanged.
