# P0-1 Phase C: test sidecar build binding

Date: 2026-12-10 (Perth). Baseline: main `717415f9658d425566e271354116970771e23b51`.

**Status: candidate hash-bound; sidecar NOT_RUN / NOT_INSTALLED; P0-1 NOT_ACCEPTED.**
This source-only update replaces the Phase-C test pin with one locally observed
sidecar candidate and makes the owner launcher and fixture share the same
constant. It does not change production request behavior or authorize the
ignored Phase-C entry. This update created or consumed no new preparation
approval or one-shot release.

## Candidate identity

| Item | Bound value |
| --- | --- |
| Sidecar | `clash-rs` v0.10.12, upstream commit `2f62452678211746348b97e72fee0e78b8dc1b40` |
| Candidate size / SHA-256 | 29,589,504 bytes / `bd90ec88d904dde98f9b9345cb6d8cc9ef56fcb3785e10e52fb9df28f0040772` |
| Patch 1 | `2f624526-no-process-rules.patch`; SHA-256 `3f4933e642c02dc2d0b73a01b0f40e1fa677b57f09d467ca5c053d74a0c4f18f` |
| Patch 2 | `2f624526-tun-rs-git.patch`; SHA-256 `8d301fab1d7678c8ea935a2120db638a2e43a8090950e29cb4b93ea553124bbb` |
| Locked tun-rs source | `8b9148b4891c4b4676c7467d1a265b29b2f42527` |
| Final root `Cargo.toml` / `Cargo.lock` SHA-256 | `d74e2dbbc4e8089a5c3adba76727243bae5eeffb105c9cef256e1b659fecd76c` / `6c07a019480ed4829e655b1adcf7c1b6a62e1ccefe0e153319207cf64c32c669` |
| Toolchain / target | Cargo 1.99.1, rustc 1.99.1; `x86_64-pc-windows-msvc` |
| Build result / command | Root-observed exit 0; `cargo +1.99.1 build --locked --offline -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun` |

The upstream commit hash above identifies the baseline source tree. The two
patch manifests explicitly cover five changed source files plus the final root
`Cargo.toml` and `Cargo.lock`; the hashes below bind those seven manifest-
covered inputs after UTF-8/LF normalization. This is not a claim that the
binary is derived only from these seven files: it also includes the identified
upstream baseline tree and its other build inputs.

| Source file | SHA-256 |
| --- | --- |
| `clash-bin/tests/nextfo_no_process_rules.rs` | `c958dd08401c5fbbf7bc6ccbd6e79444afdb2532f75de75a5d75e4e885c1cc7f` |
| `clash-lib/Cargo.toml` | `1c189e255036556befbe8578c32fca9c9b52313610d6c28043cf2c5152ce321f` |
| `clash-lib/src/app/router/mod.rs` | `38a57e7ce3eca0661f6632fbe4c50743bfe29da6fcf4dda6ff43b253be380337` |
| `clash-lib/src/app/router/rules/mod.rs` | `46c3f5ed2da2c21a6600b90ceb97e0294ddc0a6605bb0dd4d620450866699d31` |
| `clash-lib/src/config/internal/rule.rs` | `bbaa9462761013a7b03bee1ee5a59ec0bb9be1789d66b0c9dbe9d7b06c6d9b94` |

The build command and toolchain above are the root-observed candidate build
record; this update independently re-hashed the candidate file and all seven
final source inputs. A second isolated build from the same recorded
source/patch/lock inputs also produced a 29,589,504-byte executable, but with
SHA-256
`fcc1fd840a13c196530b5efedf653943c659771c84e1cc7cbef1dbc7af3ce7d7`. That is
a comparison build only; it is not the selected candidate and is not pinned.
The differing executable digests show that these builds are not claimed
reproducible; this pin identifies only the exact observed candidate above.

## Pin and tests

`nextfo-p01-owner-launcher::SIDECAR_SHA` is the single source of the fixed
candidate digest. The Phase-C fixture imports it. Both owner preparation
validation and fixture preparation/manifest validation reject any different
sidecar digest, including the historical `745eb080fbc211f66a3b43e7f1dca76ada64caecc5d8a8332da3f9c8c62e67d6` value. The prior
2026-12-08 runtime report remains unchanged as historical evidence; no old
preparation, review, release or receipt is migrated to this candidate.

Offline source checks on this branch:

The first `cargo +1.99.1 fmt --all -- --check` returned exit 1 because the
shared pin import needed rustfmt ordering. `cargo +1.99.1 fmt --all` then
returned exit 0; the formatting check below was rerun afterward.

| Command | Result |
| --- | --- |
| `cargo +1.99.1 fmt --all -- --check` | exit 0 |
| `cargo +1.99.1 test --locked --offline -p nextfo-p01-owner-launcher --lib` | exit 0; 16 passed, 0 failed |
| `cargo +1.99.1 test --locked --offline -p nextfo-service --lib phase_c::tests` | exit 0; 10 passed, 0 failed, 394 filtered |
| `cargo +1.99.1 clippy --locked --offline -p nextfo-p01-owner-launcher -p nextfo-service --all-targets -- -D warnings` | exit 0 |
| `cargo +1.99.1 build --locked --offline -p nextfo-p01-owner-launcher -p nextfo-service --lib` | exit 0 |
| `cargo +1.99.1 build --locked --offline -p nextfo-p01-owner-launcher --bin nextfo-p01-owner-launcher` | exit 0; binary compiled, not executed |
| `git diff --check` | exit 0 |

The 394 filtered tests include the ignored native Phase-C entry, which was not
selected or run. No sidecar, launcher, child process, socket, WinHTTP request,
certificate generation, service, WFP, or installation operation was executed.

## Limits and next gate

This pin update is only input binding for a possible fresh Phase-C preparation.
The candidate has not been run or installed. No prior preparation, review,
release or receipt was migrated to it. A new exact source/artifact/owner
review and separate authorization remain required before any native entry.

The earlier `745eb080…` digest remains in its historical report and is not
rewritten as this candidate. P0-1 remains **NOT ACCEPTED**. R2/R4 license,
source-material, payload and distribution gates remain **HOLD**; this report
makes no legal or release-clearance claim.

The PR still requires the repository's Windows, Ubuntu and R4 integrity checks.
Those CI results are pending for this branch; no merge is claimed.
