# D: one-shot native guard-status timing entry

This PR implements only the N offline collector from the reviewed Plan. It has not read native WFP. It does not instrument the installed service, implement S, choose a performance fix or change the [six-attempt](rust-hardening-d-client-phases-live.md) / [100-round](rust-hardening-d-real-overlap.md) availability failures. D remains pending; E/F and the public-distribution license gate remain unchanged.

## Reused algorithm and test-only boundary

The ignored Windows library test calls the existing private `wfp_windows::status()` exactly once. `cfg(test)` hooks around existing operations collect fixed timing/aggregate metadata in thread-local RAM. The fixed recorder is compiled only for tests; ordinary release code has no recorder, exported timing API, feature, dependency or policy change. Moving an existing native return value into a local before `check` preserves its handling and operation order. No copied engine/enumerator or alternate fast status implementation is introduced.

The original null-template full enumeration, batch size 256, projection, error propagation, native call count and cleanup order remain. `ObservedFilter::is_nextfo` remains provider==ours **OR** sublayer==ours **OR** filter-key-prefix. Missing provider/sublayer does not skip enumeration; provider-only filtering would miss other owned/prefix objects and is outside scope. Existing ownership/cleanup fixtures retain all three branches and reject foreign objects.

Ten fixed aggregate slots record:

| Stage | Scope |
| --- | --- |
| engine_open | Existing non-dynamic engine-open call |
| provider_lookup / sublayer_lookup | Existing getter call, before the existing buffer free |
| enum_create | Original null-template enum creation |
| enum_batches | Sum of original batch calls, call count and returned-object count |
| filter_projection | Sum of existing per-batch read_filter / Vec projection work, object count |
| memory_free | Aggregate of existing provider, sublayer and entries buffer frees |
| enum_destroy / engine_close | Original cleanup calls and available numeric return codes |
| status_total | Entire original status stack including engine Drop |

The nested total is not added to leaf durations. Allocation, selection, local hook work and other gaps can remain in total; leaf sums are not asserted to partition it exactly. Projection counts are observed objects, not owned-object/drop counters. No new native call, transaction, cancellation, retry or filtering restriction is added. All native cleanup semantics remain the original ones.

Each slot stores bounded scalar counters, aggregate QPC ticks, invalid-clock count, returned-object count, numeric rc sample count, last rc and first nonzero rc. Overflow saturates and rejects complete measurement. Missing clock / reversed sequence remains unconfirmed, not elapsed zero. Calls=0 has elapsed=null. Native error codes and ordinary not-found getter codes are retained numerically; nonzero does not universally mean the whole status failed.

`FwpmFreeMemory0` is void: its time/count are observed, rc remains null, and freeing is not independently confirmed. Previously ignored enum-destroy/engine-close return codes are observed without changing the original return value; nonzero cleanup codes remain visible and fail the manual test. The output always states `cleanup_confirmation=not_independently_confirmed`, including when available cleanup rc values are zero. No missing/ignored cleanup result is replaced with success.

## Fixed output and manual gate

Default cargo tests never invoke this native entry. The two gates are the ignored exact test and the exact environment value `NEXTFO_MANUAL_WFP_STATUS_TIMING=ONE_READ_ONLY_STATUS`. Wrong/missing value rejects before result-file creation or native work. After both gates, CreateNew `manual-native-status-timing.txt` must succeed before any native status call; an existing output file rejects without a read. Positive QPC frequency is required before the one call.

No formatting, file writes, stdout or IPC occur between the native stages. After the original status function and its cleanup stack return, the raw result is mapped to a fixed outcome and dropped; only then does the collector format and sync the fixed file. It has one summary and ten stage rows, with bounded scalar fields; no raw GuardStatus / Error Debug, operation string, filter name, GUID, provider identity, condition, address, node or URL is persisted. Clock failure before the call records calls=0. An access-denied/native failure is saved and the test fails without a retry or RunAs fallback.

Token provenance is deliberately `external_root_evidence`; thread impersonation is `unknown`. Root must record the actual source/lock/executable hash, build profile, process token and scenario outside the helper. The helper does not self-hash or claim System identity. A release-libtest reduces debug optimization differences but still is an instrumented test binary, not installed CLI/service bytes or identical service scheduling.

## Offline commands and Root-only invocation

Offline validation/compilation:

```text
cargo fmt --all -- --check
cargo test --locked -p nextfo-guard --lib
cargo clippy --locked -p nextfo-guard --lib --tests -- -D warnings
cargo test --locked -p nextfo-guard --release --lib --no-run
```

Pure tests use fake clocks/results and fixed fake cleanup scopes. They cover gate rejection, null/reversed clock, saturation/bounded output, first nonzero rc preservation, inactive/thread-local capture, cleanup-before-total/publish order, void-free rc unknown and private payload exclusion. Local checks passed: 58 guard library tests (including 7 new pure tests and the unchanged ownership regression), one native test ignored, fmt, targeted clippy with warnings denied, and optimized release-libtest no-run compilation. The before/after build feature trees match, and dependency manifests / Cargo.lock have no change. Listing the ignored test name executes no test body. The native ignored test is not run by validation. Default tests never call WFP or the installed pipe; the original ownership predicate regression runs unchanged.

Only after Root full review, both CI jobs and separate real-run approval, Root may use the pinned release test executable from a new result directory, with the exact environment gate above, once:

```text
<approved-release-libtest> --ignored --exact native_status_timing::manual_one_native_status_timing --test-threads=1
```

Root's proposed token is ordinary interactive Medium, without installing a CLI or invoking UAC. Permission is observed, not presumed: access denied is one recorded result and a stop. Any later Admin comparison requires a separately approved one-call observation with manual UAC; this entry never elevates, registers a System task or automatically retries. A successful Medium enumeration is not proof of System visibility. Root retains owned process handles until actual exit; synchronous native calls have no invented hard timeout. A stalled/unknown owner is reported for Root handling, never killed/detached or replaced with another run.

Root establishes a safe Idle/Clean baseline and separate postflight without starting UI/control/guard/session/subscription operations. This collector itself does not access pipe, SCM, tasks, network or configuration. There is no service install/restart or ProgramFiles copy. Source/result privacy, fixed stage completeness, actual exit and unchanged safe baseline are the finite observation gates; none accepts the historical availability failures.

## Permission and interpretation limits

[Microsoft FwpmEngineOpen0](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmengineopen0) documents calling-thread credentials for null auth identity and required engine-open access, with non-impersonated use. It does not establish that an ordinary user must be denied on this host. [FwpmFilterCreateEnumHandle0](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmfiltercreateenumhandle0) documents null-template enumeration and caller read/enum access; unreadable filters are not returned. Caller token/visibility can affect both observations and cost; no new transaction is added to change the original non-live enumeration semantics.

A long standalone native stage supports only that stage's cost under this token/build/environment. A fast result cannot exclude service-specific contention; a slow result cannot identify actual service receipt, queue residence, corresponding client request or server duration. S service correlation/instrumentation and any remediation remain separately reviewed work. Do not extend the original two-second deadline, cache status as Current, alter ownership/cleanup or repeat the earlier corpus to choose a better result.
