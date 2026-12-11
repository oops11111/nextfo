# P0-1 v13 front SOCKS target check

Date: 2026-12-11 Australia/Perth. This report records Root's retained v13 run
and source review; it is not a rerun or a wire capture. The run used source
commit `6d6baed6dd5c2de8d8d397a4695fb5a2bdf8d2a4` and failed, so P0-1 remains
NOT ACCEPTED.

## Retained runtime facts

Root reports that the fixture reached `win_http_get` and recorded a network
failure. The async trace recorded a first deadline failure at `send_api`, with
the send API returned and no completion queued in that snapshot; this does not
show that no earlier callback had arrived or identify a network cause. The
front worker's before- and after-cleanup snapshots both recorded
`socks_connect_check` as the last stage and first error stage, with completion
count zero. The landing and origin workers' before-cleanup snapshots recorded
`socks_accept` and `origin_accept` as their respective last and first error
stages; these markers do not establish whether the accept itself had succeeded.
Resource cleanup facts and worker success are separate: Root independently
checked the recorded resources closed, while worker success was false.

The sidecar was observed ready and later had exit code `1` recorded at
`CleanupAfterKillAttempt`, with `kill_attempted=true`. That ordering does not
establish that the kill caused exit. The
retained evidence does not include SOCKS host bytes, address type, or port, so
it does not identify which operand failed the fixture check. Zero completion
counts do not mean zero connection or request attempts.

## Source-derived mismatch

The fixture configuration declares a front SOCKS server at a loopback literal
and a landing SOCKS server at a loopback literal with `connect-via: front`.
The fixture's front worker accepts a SOCKS CONNECT request for the configured
landing endpoint and checks the host and port before dialing its fixed landing
listener.

In the candidate sidecar source, the SOCKS converter passes `connect_via` to
the handler. The outbound manager registers a `ProxyConnector` for that
connector. `ProxyConnector::connect_stream` creates its next-hop session with
`SocksAddr::Domain(address, port)`. The SOCKS outbound handler passes that
destination to the client handshake, and `SocksAddr::write_buf` encodes the
Domain variant with domain ATYP and the original string bytes. The seven
relevant files in the candidate source copy match the clean sidecar checkout
at `2f62452678211746348b97e72fee0e78b8dc1b40`.

The fixture previously expected the front destination as raw IPv4 octets.
That expected type conflicts with the connector's source-defined domain form.
This explains why the strict host check can fail at `socks_connect_check`; it
does not claim those bytes were captured during v13 or exclude a simultaneous
port mismatch.

## Source correction and verification boundary

The fixture now parses IPv4 and domain SOCKS targets into distinct types and
compares the exact expected host type, host bytes, and port. The front
expectation uses the configured loopback domain and the existing landing
listener port. The landing expectation remains its synthetic origin domain and
origin port. Unsupported address types and any host or port mismatch remain
rejected. The actual socket dial target remains the fixture's pre-bound
loopback listener.

Pure tests cover the expected front domain target, wrong host, wrong port,
address-type confusion, unsupported ATYP, and the landing domain target. The
implementation-stage verification results are recorded separately in the
handoff. No sidecar, native fixture, service, WFP, or network operation was run
for this correction. The change does not retroactively accept v13 and does not
establish runtime success.
