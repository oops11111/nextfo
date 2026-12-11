# P0-1 Phase-C v11 sidecar-readiness follow-up

## Result

The separately authorized 2026-12-11 Australia/Perth v11 attempt used source
`90aea6475fba486cb131a53b90b660aa0d3e1e64` and private failure-evidence schema
v5. It remains **NOT ACCEPTED**. Unlike v10, the fixture stopped *before*
WinHTTP: the top-level result was `sidecar_ready` / `fixture` and
`winhttp_trace` was null.

All three workers were reported failed with completion request counts of zero.
Their last stage before cleanup was the accept loop in every slot
(`socks_accept` for front and landing, `origin_accept` for origin), and
`first_error_stage` appeared only in the after-cleanup snapshot. This is
consistent with no inbound connection reaching any worker before the fixture
stopped. It does not by itself prove that no connection was ever offered.

The owner exited with code 3. Fixture cleanup reported child terminal, workers
joined, sockets shut down and config absent; independent checks observed four of
four listener ports rebindable, config absent and no matching candidate process.
Aggregate cleanup was not confirmed because worker success was false. The
one-shot release was consumed; there was no retry.

## Evidence limit

`sidecar_ready` covered three distinct exits: the sidecar had already exited,
the 3-second readiness window expired while it stayed alive, or readiness was
reached. The retained record does not distinguish them. The interval between
`release-consumed` and `failure-evidence.json` was about 126 ms, which is too
short to contain a 3-second readiness window; that is a timing inference from
retained timestamps, not a directly recorded fact.

`config_absent: true` does not show that the synthetic configuration was
successfully created. An owned configuration is removed unconditionally, so the
field reads true both when creation succeeded and when creation never happened.

The enabled system proxy is not implicated by this record and was not tested.
No part of this run attributes the failure to the sidecar binary, its
configuration, the loopback path or an external proxy.

## Follow-up

A future-only source candidate records the two sidecar-readiness exits as fixed
diagnostic enums, `sidecar_exited_early` and `sidecar_unready`, leaving budgets,
worker I/O, protocol bytes, counters, owner behavior and the release chain
unchanged. The consumed v11 record remains unchanged. No live result or
acceptance is implied by that source change, and any further run needs fresh
authorization.
