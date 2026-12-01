# Isolated subscription acceptance entry

This is test-only preparation for D, not native acceptance. Production HTTP behavior,
protocol, dependencies, subscriptions and default front selection are unchanged.

The Windows ignored entry is
`service_session::tests::subscription_native::subscription_isolation_native_fixed_https`.
Default tests use injected HTTP bytes through the same Core/framing/ServiceSession and
real ConfigStore journal in one unique ordinary temporary directory. They never set the
process acknowledgment environment or issue native HTTP. Ten runtime/config-file/DNS
host leaves are denied; no installed pipe, SCM, WFP, UI or real user store is accessed.

The fixed public corpus is pinned to commit `60b1bb190323ea6d1043855bba9e8c96af1c128a`:

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `fixtures/sub/clash-anytls-fronts.yaml` | 1533 | `FA77E590989DE0125060B5266B51F55808EA55C50EFD053744675337DD64E4F5` |
| `fixtures/sub/broken.yaml` | 51 | `6FC565F16CCCC4085E45DA1A769F5E7E3C56BC0B3EA0BB87646C3AEE0DF6B6C2` |

AnyTLS has nine entries, four usable and five parser skips (missing password/server/port,
mTLS, missing name). The seed adds one fixed comment locally; it is not network-fetched.
Exactly three transport calls are admitted: successful Some update, broken HTTP200 parse
rejection retaining copy/URL/list/ref, then None refresh of the saved URL with stable refs.
A separate synthetic local landing lets Core reach the old seed-ref rejection before any
binary selection, pin or session start. No node data or full response/error is printed.

The native bridge is confined to `winhttp::tests`, two fixed corpus variants, an exact ACK
and fixed body cap. It uses the production NO_PROXY worker/cleanup and a test-only
RequestReady hook setting `WINHTTP_OPTION_REDIRECT_POLICY_NEVER`; production's noop
hook stays unchanged. Per [Microsoft's option contract](https://learn.microsoft.com/en-us/windows/win32/winhttp/option-flags#winhttp_option_redirect_policy), redirects are not followed. A returned
Ok body means the existing worker observed HTTP200; output labels this inference and
records index/corpus/class/body length/hash/hash-match/monotonic elapsed time only.
The group shares one absolute setup OperationContext; actual close/drain may outlive its
logical deadline. Only each request's own callback token retirement is checked.

Offline checks (safe to run):

```text
cargo test --locked -p nextfo-service --lib subscription_isolation_offline
cargo test --locked -p nextfo-service --lib subscription_isolation_native_fixed_https --no-run
cargo clippy --locked -p nextfo-service --all-targets -- -D warnings
rustfmt --edition 2021 --check crates/nextfo-service/src/service_subscription_native_tests.rs
```

Native invocation is NOT authorized by this document. After separate Root source/CI,
onsite and recovery admission, the future owned test child alone must receive
`NEXTFO_SUBSCRIPTION_NATIVE_ACK=fixed-public-corpus-temp-only-v1` and the exact ignored
test filter plus `--ignored --exact --nocapture`. Missing/wrong ACK refuses before TEMP
or network I/O, and the bridge checks it again. Never put this ACK into default CI or
run a broad `--ignored` selection. Unexpected status, hash, transport, owner or cleanup
failure remains a failure; no retry/substitution to select a passing result.

Ordinary TEMP and synthetic caller framing do not prove protected ACL, SYSTEM identity,
actual pipe authentication, real transport-failure retention, tunnel/routing, UI reflection
or 150-node native HTTP behavior. Offline success is not WinHTTP evidence. D stays
pending; E/F remain dependent on D. Current endpoint reachability is unverified here.
