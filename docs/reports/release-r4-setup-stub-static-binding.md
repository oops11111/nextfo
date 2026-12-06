# R4 setup-stub static input and producer binding

Date: 2026-12-06. Nextfo review baseline: `eae6b20dcab4ef06d125c65e9609e40b479ec4be`.
Status: static source mapping only; asset permission, actual stub artifacts, NOTICE/payload applicability and R2/R4 release acceptance remain **HOLD**.

## Stage contract

Dependencies: the [R4a tool-surface audit](release-r4a-msi-tool-surface.md), the [CLI source/material facts](release-r4-cli-source-material-facts.md), the [Lua54 mapping](release-r4-lua54-static-inputs.json), and the [release plan](../plans/release-and-installer.md).
Scope: fixed embala `a9da33563504e8b9848b8159d95e817aa5cb18d5` resource inputs, declared producers/tools and expected stub consumers. Deliverable: this static map, not generated output or a packaging decision.
Validation: fixed commit/root-tree identity, complete recursive tree, text-source/API inspection, link/privacy/whitespace checks. No build, generator, stub execution, binary download or installer/system action.
Acceptance is limited to reproducible source/object relationships. Unknown asset ownership or output identity stays HOLD; incompatible or unverified permission stops that asset's clearance assessment. No maintainer contact or private session access was performed.

## Fixed object coverage

The [commit object](https://api.github.com/repos/hurricanehrndz/embala/git/commits/a9da33563504e8b9848b8159d95e817aa5cb18d5) binds root tree `00f05a24b538844faf9b173f56c13450effdc0d5`.
Its [recursive tree](https://api.github.com/repos/hurricanehrndz/embala/git/trees/00f05a24b538844faf9b173f56c13450effdc0d5?recursive=1) returned 154 entries and `truncated=false`.
Git blob IDs below identify repository objects; they are not SHA-256 artifact attestations.

| Fixed input / consumer | Git blob | Bytes |
| --- | --- | ---: |
| [`crates/embala-setup-runtime/assets/setup.rc`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/assets/setup.rc) | `98a187d9e632a01f1f1fd0b2bcafc5883b628c14` | 245 |
| [`crates/embala-setup-runtime/assets/setup.ico`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/assets/setup.ico) | `e4e4a5c3fcdd5e42ef7760bc331a6b5fb3cdc06b` | 284334 |
| [`crates/embala-setup-runtime/assets/setup.manifest`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/assets/setup.manifest) | `172633d92d9ab30d4b7adb729bf2fd3869a34146` | 1245 |
| [`crates/embala-setup-runtime/build.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/build.rs) | `6c6d296ded6440abba05c992b9e55d7484686245` | 1708 |
| [`crates/embala-setup-runtime/Cargo.toml`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/Cargo.toml) | `918715a8e8104dacf29f6fa59e8b3623c339ad05` | 2785 |
| [`justfile`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/justfile) | `31e32b1b291da270a2aff422b41f9fbd2caad1fb` | 5791 |
| [`crates/embala-setup/build.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup/build.rs) | `d5d2ac36b1121ffddf923bac30a114dcb7f1f903` | 576 |
| [`crates/embala-setup/src/lib.rs`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup/src/lib.rs) | `05aed16b6ead1226ebbac8e5318953e8a519190a` | 12694 |
| [`rust-toolchain.toml`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/rust-toolchain.toml) | `790076cccd239b1cc411affd46bfa67296cccc3a` | 470 |
| [`devenv.nix`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/devenv.nix) | `9a7bba832b15c5bd02f7d4a392f79d43a594a2ea` | 3054 |
| [`devenv.lock`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/devenv.lock) | `381adc0f82b6437a1fe17b1cd141e64d58eb3171` | 3685 |
| [`.cargo/config.toml`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/.cargo/config.toml) | `b883971e2c8f9e450a9e49b1c446f388ab5b1d4d` | 289 |
| [`LICENSE`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/LICENSE) | `8dde1c3eba41e2d4e0537bff1944d763620e70f7` | 1073 |

## Source → producer → expected output

| Input | Declared producer / consumer | Static conclusion and limit |
| --- | --- | --- |
| `assets/setup.rc`, `setup.ico`, `setup.manifest` | Runtime `build.rs` Windows branch runs `zig rc -- setup.rc <OUT_DIR>/setup.res` with the assets directory as working directory; success is required, and the resulting resource is passed through `cargo:rustc-link-arg`. | The RC names the icon and resource type 24 / ID 1 manifest. This proves the declared resource relationship, not successful compilation or embedded bytes. |
| `setup.manifest` | Resource compiler / linker | Declares `asInvoker`, common-controls v6 and DPI settings. No UAC, GUI, loader or runtime behavior was observed. |
| Runtime manifest `[[bin]] setup-stub`, `src/main.rs` and its dependency closure | `just stubs` calls `cargo zigbuild -p embala-setup-runtime --release --target` for `x86_64-pc-windows-gnu` and `aarch64-pc-windows-gnullvm`. | Expected outputs are the two target-specific release `setup-stub.exe` files. This review does not bind an actual EXE or complete compiled source closure. |
| Each target-specific release EXE | Recipe copies it into `crates/embala-setup/stubs/<target>/setup-stub.exe`. | Declared staging only; neither generated nor copied in this review. |
| The two staged files | Setup `build.rs` requires both to exist; setup `src/lib.rs` has one `include_bytes!` per architecture and selects by `SetupArch`. | The complete fixed tree contains no entries under `crates/embala-setup/stubs/`. Build-script wording correctly calls them generated; library/recipe comments describing committed stubs do not establish artifact availability. |
| Runtime `mlua` with `lua54,vendored`, shared overlay and other normal/Windows dependencies | Runtime Cargo manifest and locked dependency graph | These are build inputs to the expected stub, not just an icon/resource product. Existing graph/material and Lua54 reports cover their stated scopes; full stub attribution, toolchain/native inputs and final notice applicability remain HOLD. |

## Declared tools and route boundary

The fixed Rust toolchain declaration selects Rust 1.100.0 and both GNU/gnullvm targets. The development environment declares Zig and overrides cargo-zigbuild to 0.24.1 with source/vendor hashes; `devenv.lock` binds its Nix inputs. The ARM64 Cargo configuration adds `-lunwind`. These declarations do not identify the actual Zig, linker, CRT/unwind or toolchain output bytes, nor attest any producer execution.

The MSI **library-only** surface in R4a writes MSI/CAB tables and is distinct from the setup-stub/overlay route. A setup dependency of the CLI must not be treated as evidence that the MSI-only library ships either stub. This map does not change the adopted conditional MSI planning priority or select a new product route.

## Independent asset and output holds

The icon was added in [commit `0a5334cdfb137f32e9ae4aa3e43ed74515ae7327`](https://github.com/hurricanehrndz/embala/commit/0a5334cdfb137f32e9ae4aa3e43ed74515ae7327).
The fixed-path history query returned that one entry; this is bounded path evidence, not an exhaustive asset-origin search.
The introduction and current tree bind the same icon blob/size above. Its binary bytes were not downloaded or inspected.
The reviewed introduction message supplies no icon author/source/asset-specific permission. Root LICENSE is MIT project context; it does not independently establish this binary asset's third-party ownership.
Icon authorization assessment therefore stops at **Unknown/HOLD**, without an incompatibility or infringement conclusion.

No stub EXE was generated, downloaded or executed. Actual x64/ARM64 output hashes, signatures, embedded resources, compiled-input attribution and distribution notices remain unverified.
The source chain is not proof of build reproducibility, installability, service/guard behavior or release permission. R2/R4 and all live acceptance gates remain unchanged.
