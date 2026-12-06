# TUN session executable version probe

## Stage contract

Dependencies: main `f1d8121faa5cf6e52cdadeab0549ca41d233cd8e`, [verified DLL snapshots](release-r2-wintun-verified-byte-snapshot.md), and existing session ownership/ACL contracts. Scope is TUN session preparation order only. The existing banner parser, flag fallback, five-second probe budget, version policy and non-TUN path are unchanged. No binary digest or signature policy is introduced.

Previously the version probe executed the source path before a later TUN session copy. The copied executable could therefore differ from the probed source. TUN preparation now registers the fresh session directory with the existing owner, applies the existing directory-security branch, copies the executable once, and probes that final session path. Only a successful probe permits writing the secret-bearing configuration and staging the verified DLL. The returned executable path is passed directly to the existing startup command; it is not copied again or replaced with the source path.

A probe failure uses the existing work-directory rollback path. The directory and copied executable may already exist, but this preparation has not written the configuration or DLL. Cleanup failure still retains the original owner according to the existing contract.

## Validation and acceptance boundary

- `cargo fmt --all` and `cargo fmt --all -- --check`: exit 0.
- `cargo test --locked --offline -p nextfo-dataplane --lib tun_session_probe`: exit 0; 2 passed, 0 failed, 0 ignored.
- `cargo test --locked --offline -p nextfo-dataplane --lib verified`: exit 0; 6 passed, 0 failed, 0 ignored.
- `cargo clippy --locked --offline -p nextfo-dataplane --all-targets -- -D warnings`: exit 0.
- Relative report links and `git diff --check`: passed.

The new tests use synthetic files and an injected probe callback, never an executable probe. They assert the probe receives the final session copy before configuration/DLL output; changing the source during that callback leaves the final copy unchanged; the returned path equals the probed path; and a rejected probe rolls back the owned session without a child, configuration or DLL. Existing verified-snapshot regressions still pass. File tests use the protected-directory branch to avoid native ACL helper calls.

Acceptance is this source-order contract and bounded fake regression coverage, subject to required platform CI and Root review. It does not establish production ACL correctness, protect against later privileged mutation of the session directory, prove binary provenance, or alter adjacent probe process/output ownership. If those broader trust/lifecycle issues require changes, they need a separate stage. No real sidecar/DLL, network, service or installation operation was executed. No dependency or lock changes were made. [R2 selected-source/API and notice gates](release-r2-wintun-selected-api-map.md), official DLL evidence, R4 and release acceptance remain HOLD.
