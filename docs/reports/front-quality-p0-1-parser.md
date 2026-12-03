# Front quality P0-1: configuration-parse subgate only

Date: 2026-12-03 (Perth). Source baseline: main `91cbf3c`.
**Configuration parsing accepted; complete P0-1 is NOT ACCEPTED.** Actual HTTPS
CONNECT through two hops remains untested. This is neither data-plane nor
live-network acceptance, and does not authorize P0-2 or N1–N4.

## Dependencies and pinned artifact

The main plan records D acceptance by pidan's decision, with its original
coverage limits preserved. L1–L3 and L2b are merged. Quality remains independent
of A–F; the remaining P0 prerequisites and separate native authorization still
apply.

The existing local sidecar was reused without a build, download or binary copy:
clash-rs v0.10.12, upstream `2f624526`, with the reviewed
[no-process-rules patch](../../patches/clash-rs/README.md) (`3f4933e642c0…`).
Actual features are `shadowsocks,aws-lc-rs,tun`, with defaults disabled.
Its SHA256 prefix `0b7aaec3c376…` and length 29,595,136 bytes matched the prior
local build record. Affected source hashes still matched the patch manifest.

## One bounded invocation

One fresh private configuration in the isolated patched source copy contained
HTTP and mixed inbounds bound only to loopback, two synthetic proxy hops with
`connect-via`, and a fixed final rule. It contained no real endpoint data,
credentials, TUN, DNS configuration, external controller or rule provider.
The configuration itself is not published here; its recorded SHA256 prefix is
`9a38a75fac5a…`, unchanged before/after execution.

Only the existing explicit parser entry was invoked:

```text
<PINNED_SIDECAR> -d <ISOLATED_CASE_DIR> -t --strict-config -c <SYNTHETIC_CONFIG>
```

Actual process start/end records: 11:40:15.2347035Z / 11:40:15.3904537Z.
The ordinary owner held the original Process/SafeHandle, waited for actual exit
and built-in redirected-stream completion, and observed exit **0**, HasExited
true and the fixed configuration-test success reply. The object was disposed
after its actual terminal state. No parser retry was performed.

The pinned [CLI source, lines 248–269](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/clash-bin/src/main.rs#L248-L269)
selects strict parsing and exits in the `-t` branch before service/data-plane
startup, Sentry setup or inbound listeners. The configuration already existed,
so the missing-file template-writing branch was not reached. No runtime proxy
or child data plane was started. No socket or remote request was opened by this
entry path; that conclusion is based on the inspected path, not packet capture
or a new system-wide socket survey.

## Accepted boundary and next stop

The binary accepts these inbound fields and the synthetic two-hop configuration
shape under strict parsing. It does **not** prove binding a listener, HTTP CONNECT
handling, WinHTTP named-proxy behavior, TLS, traversal of either hop, TTFB or
actual endpoint reachability. Source-level CONNECT handling is not execution
evidence. The earlier eight-profile SOCKS/TUN parser check is separate evidence,
not an HTTP data-path test.

No real nodes, installation directory, service, WFP, system networking settings
or user clash-rs checkout were touched. Only private synthetic input and local
nonsecret receipts were created. No product code changed.

The next step is a separately reviewed plan for the missing HTTPS CONNECT
data-path check, with explicit network scope and authorization. Do not start it
or clear P0-1 on the strength of this report. P0-2 and N1–N4 remain gated.
