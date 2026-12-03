# Front quality P0-2: finite read-only current-state snapshot

Recorded 2026-12-03 (Perth), against source main `d202f89`.
**P0-2 is NOT ACCEPTED.** This is one sanitized snapshot supplied by Root,
not a controlled proxy/TUN-mode experiment or a reliable-detector acceptance.
The documentation agent did not repeat the OS queries. Exact capture timestamps
and raw command output are not included in this report.

## Observations supplied by Root

| Read-only source | Bounded observation |
| --- | --- |
| `netsh interface ipv4 show interfaces` | Interface 10: Ethernet label, connected; interface 20: WLAN label, disconnected; interface 24: Hyper-V Default Switch label, connected. These are reported labels/states, not independently verified physical-NIC identities. |
| `netsh interface ipv4 show route` | IPv4 default-route entries referenced interfaces 10 and 20. No gateway/address values or route metrics are published; this does not establish the selected route for a probe process. |
| HKCU Internet Settings, booleans only | `ProxyEnable=true`, `AutoDetect=false`, `ProxyServer` present=true. The proxy value was not read or printed. |
| `netsh winhttp show proxy` | Command succeeded and reported direct/no WinHTTP proxy. Raw output is not logged here. |
| `Get-NetRoute` | Access denied; no evidence from that API was obtained. No permission or setting was changed to bypass the denial. |

User Internet Settings and WinHTTP proxy settings are distinct observations.
Neither establishes the path taken by a future sidecar or proves interception.
The user-proxy boolean cannot be attributed to Clash Verge or any other product.
A connected virtual-adapter label is not evidence that a TUN proxy mode was
active, and the snapshot contains no such controlled sample.

## Current source boundary

At this source revision, `nextfo-netwatch`
[`windows.rs:23–61`](https://github.com/oops11111/nextfo/blob/d202f89847905a029874a3fd1dd3864d2fb39f56/crates/nextfo-netwatch/src/windows.rs#L23-L61)
enumerates adapters with GetAdaptersAddresses. Its
[`notification code`](https://github.com/oops11111/nextfo/blob/d202f89847905a029874a3fd1dd3864d2fb39f56/crates/nextfo-netwatch/src/windows.rs#L119-L205)
registers interface/address-change notifications. The
[`LAN classifier`](https://github.com/oops11111/nextfo/blob/d202f89847905a029874a3fd1dd3864d2fb39f56/crates/nextfo-netwatch/src/lan.rs#L54-L115)
filters the adapter inputs; an optional interface index is supplied by its
caller. This crate does not itself query/select the default route or detect
user-proxy/TUN interception modes. Enumeration and notifications alone are not
the future quality-path detector specified by the design. This finding is
scoped to netwatch, not a claim about every networking helper in Nextfo.

## Limits and next stop

There was no inspection of Clash Verge processes, configuration or ports,
no mode toggle, settings change, real-network probe, installation, service or
WFP action. Addresses, proxy values, SSIDs and other private configuration are
not published. This is not an independent full safety baseline.

One snapshot cannot establish false-positive/false-negative behavior across
proxy and TUN states, reliable physical-egress detection, or whether outbound
interface binding is necessary/sufficient. No such product decision is made.
The next step is a separately reviewed detector/validation plan with explicit
allowed observations and controlled-state evidence; no implementation or
additional live action is authorized by this report.

The [P0-1 parser subgate](front-quality-p0-1-parser.md) remains separate; its
HTTPS CONNECT data path is still not accepted. Both P0 prerequisites remain
open, and N1–N4 must not start based on these limited records.
