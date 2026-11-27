# M2 clash-rs trial report

This is the last M2 document. It records the live trial of the pinned clash-rs sidecar on K93, the diagnosis history that led here, and the default that follows: **single-hop direct to the VPS**. Two-hop stays experimental and off by default.

Live numbers were taken on **2026-11-27, 18:57–19:02 (Australia/Perth)**. Node addresses, passwords, and subscription URLs are omitted. Landing and front endpoints are written as `<VPS>` and `<FRONT>`. The old SS landing port is written `<ss-port>`. Ports 23625 and 8443 may be named because the briefing named them. Egress is reported only as a match or non-match against `154.64.228.17`.

## Environment

| Item | Value |
| --- | --- |
| Host | K93 (Windows) |
| OS | Microsoft Windows 10 Enterprise, 64-bit, version 10.0.19045 (build 19045, 22H2) |
| Dataplane | pinned clash-rs **v0.10.12** (`clash-rs 0.10.12` from the binary; commit `2f62452678211746348b97e72fee0e78b8dc1b40`) |
| Client | `nextfo-cli smoke` from `main` `a285861` (M2 PR-e already merged) |
| SOCKS | `127.0.0.1:17890` only (`bind-address: 127.0.0.1`) |
| Ready wait | 5 seconds after the SOCKS port was listening |
| Check URL | `https://ifconfig.me/ip` via `curl.exe -sS --max-time 30 --socks5-hostname 127.0.0.1:17890`, with `time_total` from `curl -w` |
| Expected egress | `154.64.228.17` (match / not a match only) |
| Landings | Reality on port 8443 (`exit-vless.yaml` → `<VPS>:8443`); SS AEAD on port 23625 (`exit-ss-23625.yaml` → `<VPS>:23625`) |
| Two-hop front | 「日本 Anytls 03」 from `subscription-anytls2.yaml` (display name may include a region-flag prefix and has no space between 日本 and `Anytls`) → SS 23625 |

The sidecar was stopped between path setups. It was not left running at the end. The user's Clash Verge instance on `127.0.0.1:7897` was not touched.

Percentiles below use the nearest-rank 90th percentile (the 9th of 10 sorted `time_total` values). Median is the average of the 5th and 6th values when n is even.

## Results

### 1. Single-hop Reality 8443

Exact-egress match: **10/10**. Failed rc values: none.

| # | egress match | rc | time_total (s) |
| --- | --- | --- | --- |
| 1 | yes | 0 | 1.185 |
| 2 | yes | 0 | 1.036 |
| 3 | yes | 0 | 1.058 |
| 4 | yes | 0 | 1.004 |
| 5 | yes | 0 | 1.046 |
| 6 | yes | 0 | 1.019 |
| 7 | yes | 0 | 1.054 |
| 8 | yes | 0 | 1.012 |
| 9 | yes | 0 | 1.104 |
| 10 | yes | 0 | 1.092 |

Median **1.050 s**. p90 **1.104 s**.

Site fetch (once, SOCKS, `-L`, no login, no cookies):

| Site | HTTP status | Final URL (path only) | Geo-block / region-unavailable page |
| --- | --- | --- | --- |
| https://claude.ai | 403 | `https://claude.ai/login` | no |
| https://gemini.google.com | 200 | `https://gemini.google.com/` | no |

The Claude 403 to `/login` appeared on both single-hop paths. No geo-block wording was found. This is treated as an unauthenticated or bot-check response, not a region block.

### 2. Single-hop SS 23625

Exact-egress match: **10/10**. Failed rc values: none.

| # | egress match | rc | time_total (s) |
| --- | --- | --- | --- |
| 1 | yes | 0 | 0.865 |
| 2 | yes | 0 | 0.794 |
| 3 | yes | 0 | 0.887 |
| 4 | yes | 0 | 0.850 |
| 5 | yes | 0 | 0.838 |
| 6 | yes | 0 | 0.866 |
| 7 | yes | 0 | 0.858 |
| 8 | yes | 0 | 0.834 |
| 9 | yes | 0 | 0.810 |
| 10 | yes | 0 | 0.945 |

Median **0.854 s**. p90 **0.887 s**.

Site fetch:

| Site | HTTP status | Final URL (path only) | Geo-block / region-unavailable page |
| --- | --- | --- | --- |
| https://claude.ai | 403 | `https://claude.ai/login` | no |
| https://gemini.google.com | 200 | `https://gemini.google.com/` | no |

Same Claude 403 / Gemini 200 pattern as Reality single-hop.

### 3. Two-hop 「日本 Anytls 03」 (`<FRONT>`) → SS 23625 (`<VPS>:23625`)

Exact-egress match: **5/10**. This path is flaky. Timeouts and handshake failures are **not** kernel stop-loss.

| # | egress match | rc | time_total (s) | notes |
| --- | --- | --- | --- | --- |
| 1 | no | 35 | 10.034 | schannel: failed to receive handshake |
| 2 | yes | 0 | 28.441 | |
| 3 | yes | 0 | 5.805 | |
| 4 | yes | 0 | 12.197 | |
| 5 | no | 28 | 30.002 | timed out, 0 bytes |
| 6 | yes | 0 | 8.485 | |
| 7 | no | 28 | 30.002 | timed out, 0 bytes |
| 8 | no | 28 | 30.001 | connection timed out |
| 9 | yes | 0 | 5.156 | |
| 10 | no | 28 | 30.001 | connection timed out |

All 10 attempts (including failures): median **20.319 s**, p90 **30.002 s**.

The five exact-egress successes only: 5.156, 5.805, 8.485, 12.197, 28.441 s. Median **8.485 s**, p90 **28.441 s**. Fastest success **5.156 s**.

Failed rc values: curl1 rc=35; curl5, curl7, curl8, curl10 rc=28.

Site fetch (same SOCKS; the chain remained flaky):

| Site | HTTP status | Final URL (path only) | Geo-block / region-unavailable page | notes |
| --- | --- | --- | --- | --- |
| https://claude.ai | 000 | `https://claude.ai/` | no (not observed; request failed) | curl rc 35, TLS handshake failed |
| https://gemini.google.com | 200 | `https://gemini.google.com/` | no | curl rc 28 after 57 281 bytes; timed out mid-body, no geo-block wording in the partial response |

### Latency versus the two-hop budget

The SS single-hop median is 0.854 s (p90 0.887 s). A future budget to turn two-hop on is extra RTT ≤ 120 ms and ≤ 1.5× single-hop (1.5 × 0.854 s ≈ 1.28 s; 1.5 × 0.887 s ≈ 1.33 s).

Two-hop does not meet that budget in this trial. The fastest exact-egress success was 5.156 s (about 4.3 s slower than the SS single-hop median). The success-only median was 8.485 s. All-attempt median/p90 are dominated by 30 s timeouts. Egress, when it succeeds, is the same address as single-hop, so the extra time is added RTT and airport traffic, not a different exit.

## Diagnosis history

Earlier two-hop attempts used fronts from the first airport subscription (VLESS and Hysteria2), chained to the VPS SS landing.

- Those VLESS / HY2 fronts were cut by the airport. A VLESS `early eof` was the consistent clash-rs failure when the front tried to connect through to the landing.
- During the **15:40:24–15:40:26 (Australia/Perth)** capture, the VPS side saw **0 packets** on the SS landing. The airport accepted a front-only session but closed the inner hop before traffic reached the VPS.
- clash-rs v0.10.12 cannot use Hysteria2 as a TCP-relay / `connect-via` front (`tcp relay not supported for Hysteria2`).
- An AnyTLS front does work as a `connect-via` dialer on this pinned clash-rs, on both the mihomo control and clash-rs. The pair 「日本 Anytls 03」 → SS 23625 is usable but unstable: a previous post-PR-e smoke was **3/5** exact egress; this trial is **5/10**. Occasional timeouts are expected and are not kernel stop-loss.

Single-hop to the VPS (Reality 8443 and SS 23625) stayed solid throughout: 10/10 in this trial, and 3/3 in earlier controls.

## Stop-loss verdict

**Adopt the clash-rs sidecar. Do not trigger kernel stop-loss.**

The sidecar already supports the default path (single-hop direct to the VPS) with stable exact-egress checks. Two-hop instability is a property of the airport front, not a reason to replace the dataplane with a kernel / WFP path.

## Decision

- **Default: single-hop direct to the VPS** (Reality 8443 or SS 23625). This is the supported smoke and the product default.
- **Two-hop is experimental, off by default, and never auto-enabled.** It runs only when an operator passes an explicit front selector (today: `nextfo-cli smoke --front-id` / `--front-name` together with `--sub-file`). The CLI does not pick a front just because a subscription file is present; a subscription without a front flag is refused rather than silently chained or silently downgraded.
- When two-hop is enabled, it is **TCP-only** and **must reject UDP**.
- **Fallback:** turn two-hop off and return to single-hop.

Reasons:

- In this product, disconnect means blocked. An unstable front would take down the whole machine if it were the default path.
- Egress IP is the same on single-hop and on a successful two-hop, so two-hop only adds RTT and airport traffic.
- **Future budget to turn two-hop on:** extra RTT ≤ 120 ms and ≤ 1.5× the single-hop check. This trial does not meet that budget.

## Code note

No CLI change is included in this PR. As of `a285861` (M2 PR-e), `nextfo-cli smoke` already requires an explicit `--front-id` or `--front-name` (and `--sub-file`) to start a two-hop chain. It never auto-selects a front. `--exit-file` alone starts single-hop.
