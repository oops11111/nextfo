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

## Follow-up: fixed Zig declaration and source binding

2026-12-06; dependency/base main `015da36ae935cb020b46e9f6d1d20c9ee10754cb`, this producer map and
[exact stub-target graph evidence](release-r4-cli-actions-graph.md).
Scope/deliverable: a static Zig declaration/patch/source matrix only. Fixed embala remains
`a9da33563504e8b9848b8159d95e817aa5cb18d5`; no Nix evaluation, archive/tool download,
package Cargo/build/test, generator, stub or installer execution was performed. Ordinary
required repository CI is a separate gate, not a Zig/stub build observation.
Validation is fixed Git object/path and text inspection plus link/privacy/whitespace checks.
Unknown actual source/material applicability stays HOLD; no distribution permission is inferred.

Embala's `devenv.nix` / `devenv.lock` blobs are already fixed above.
The lock binds `cachix/devenv-nixpkgs@958ba64a6f8820ccb96a433a2e28bfd5f5e91fd7` and its `nixpkgs-src` input to
`NixOS/nixpkgs@5d2b81a7a3be3e2f832879028e4d60abbf58e9a0`.
The wrapper's own `flake.lock` independently contains that same nixpkgs revision and
`narHash=sha256-3GnIGIy15bMduoS9RnWqKTmsJLWThla42UFtm0S7+us=`.
Both its compatibility import and flake package-set construction apply the declared patch
collection and import the declared overlays. The wrapper recursive tree and the targeted
nixpkgs directory-tree reads were not truncated.

| Fixed declaration/source path | Git blob |
| --- | --- |
| [devenv-nixpkgs `default.nix`](https://github.com/cachix/devenv-nixpkgs/blob/958ba64a6f8820ccb96a433a2e28bfd5f5e91fd7/default.nix) | `3528cc996ebbd50d8e756b4ffd3c5687dbabf201` |
| [devenv-nixpkgs `flake.nix`](https://github.com/cachix/devenv-nixpkgs/blob/958ba64a6f8820ccb96a433a2e28bfd5f5e91fd7/flake.nix) | `762947434ebeff303d07df94dce3b1b18939cd99` |
| [devenv-nixpkgs `flake.lock`](https://github.com/cachix/devenv-nixpkgs/blob/958ba64a6f8820ccb96a433a2e28bfd5f5e91fd7/flake.lock) | `8c8fa588463028b6d567efe7afd886547fef0dcc` |
| [devenv-nixpkgs `overlays/default.nix`](https://github.com/cachix/devenv-nixpkgs/blob/958ba64a6f8820ccb96a433a2e28bfd5f5e91fd7/overlays/default.nix) | `7a3e9a63f6b23bdc95078c58382a6679cd25400b` |
| [devenv-nixpkgs `patches/default.nix`](https://github.com/cachix/devenv-nixpkgs/blob/958ba64a6f8820ccb96a433a2e28bfd5f5e91fd7/patches/default.nix) | `1a37c8074a716a7d9b27864b4503dc7443271247` |
| [nixpkgs `pkgs/top-level/all-packages.nix`](https://github.com/NixOS/nixpkgs/blob/5d2b81a7a3be3e2f832879028e4d60abbf58e9a0/pkgs/top-level/all-packages.nix) | `a74534c82e4afb218af1c3fc7d7038a7c9e1ac54` |
| [nixpkgs `pkgs/top-level/default.nix`](https://github.com/NixOS/nixpkgs/blob/5d2b81a7a3be3e2f832879028e4d60abbf58e9a0/pkgs/top-level/default.nix) | `c00efe313abde3a2f79aab713d61d3210d7fe91d` |
| [nixpkgs `pkgs/top-level/impure-overlays.nix`](https://github.com/NixOS/nixpkgs/blob/5d2b81a7a3be3e2f832879028e4d60abbf58e9a0/pkgs/top-level/impure-overlays.nix) | `3d0c6831b919b21163728335c2b77483a2ed468a` |
| [nixpkgs `pkgs/top-level/impure.nix`](https://github.com/NixOS/nixpkgs/blob/5d2b81a7a3be3e2f832879028e4d60abbf58e9a0/pkgs/top-level/impure.nix) | `b1371e5fef8e9c8b95b7d13ec632bd47058d65e1` |
| [nixpkgs `pkgs/development/compilers/zig/default.nix`](https://github.com/NixOS/nixpkgs/blob/5d2b81a7a3be3e2f832879028e4d60abbf58e9a0/pkgs/development/compilers/zig/default.nix) | `a2e3764cc857aea724a552fc371d3dbc4000b4d4` |
| [nixpkgs `pkgs/development/compilers/zig/generic.nix`](https://github.com/NixOS/nixpkgs/blob/5d2b81a7a3be3e2f832879028e4d60abbf58e9a0/pkgs/development/compilers/zig/generic.nix) | `a377293128fbe78ef35702e30f963bcd4c4fe089` |

### Default selection and modifications

- The fixed all-packages entry aliases `zig = zig_0_17`; `zig_0_17` selects
  `zigPackages."0.17"`. The version table defines **0.17.1**, LLVM 22 and source SRI
  `sha256-oC6L2B6kpxqLMZTOA7iScA3UrYF+T7t09ryfPeSwY5M=`, then calls generic.nix.
  This is the default selection established by these declarations, not observed evaluation.
- The wrapper overlay list is empty. Its seven unconditional patches target grpcio, httplib2,
  Gradle, PHP, Deno, GitPython and pylint; its two Darwin-only patches target CherryPy and
  pytest-services. All nine fixed patch texts were read: none targets the Zig entry/default/
  generic paths or introduces a Zig reference. No wrapper patch/overlay changing this selection
  was found within that complete declared collection.
- Within nixpkgs's Zig declaration, `zigVersions` defaults to an empty override set; the
  all-packages call supplies no explicit overrides. generic.nix takes `patches` from its
  arguments or an empty list, and the selected version entry supplies no patch list.
  **That is not an unmodified-source claim:** generic.nix's unconditional postPatch rewrites
  the env executable reference in `lib/std/zig/system.zig`. Its separate Darwin substitution
  applies only to versions older than 0.14, therefore not this 0.17.1 default. None of these
  declaration branches changes the version selection recorded above.
- The pure top-level import defaults to empty config/overlays, but impure.nix and
  impure-overlays.nix permit environment/user-provided configuration and overlays. This review
  read those source declarations, not anyone's actual configuration. Caller overrides,
  generated development-shell configuration and evaluated derivation/environment identity
  are not proven absent. The conclusion is restricted to the fixed default declaration chain.

### Declared upstream source and material boundary

generic.nix declares `fetchFromCodeberg` with owner `ziglang`, repository `zig`,
revision equal to the selected version string **0.17.1**, and the SRI above.
That is a Nix fetch-source hash declaration, **not a separately verified raw archive SHA-256
or a resolved upstream Git commit**. No Codeberg content or archive was retrieved.
The recipe declares `meta.license = lib.licenses.mit`; this is metadata, not an observed
upstream LICENSE/COPYRIGHT inventory or a license determination for bundled components.

The same recipe declares LLVM/Clang/lld, libxml2/zlib and build-tool inputs, static LLVM linking,
and host-conditional SDK tooling. Their full source/material closure, Zig's vendored CRT/
libunwind components and what any future GNU x64 / ARM64 gnullvm stub incorporates remain
unreviewed here. Rust 1.100.0 and cargo-zigbuild 0.24.1 declarations in the earlier section
remain separate tool inputs, not covered by Zig's MIT metadata.

This adds a fixed default-version/source/modification binding without identifying an actual
built compiler or stub byte, signature, final payload or complete attribution/NOTICE set.
The icon and mlua-sys material gaps are unchanged. **R2/R4 and release HOLD remain**.

## Follow-up: cargo-zigbuild 0.24.1 source/material boundaries

2026-12-06; dependency/base main `1f39a9241e5aa2e8e06c1e266f3150b4bbf15c87`, the fixed embala producer/tool
declarations above and [exact target graphs](release-r4-cli-actions-graph.md).
Scope/deliverable: only this static tool-source/material and target-call mapping; no full
tool-dependency audit. Validation: fixed tag/commit/tree/blob, four bounded file histories,
source call conditions, links/privacy/whitespace and Root/current-head CI review.
Accept only reproducible facts, not compatible redistribution: unknown origin/material
applicability stays HOLD; a confirmed incompatible selected component stops that route.

Embala declares cargo-zigbuild **0.24.1**, source SRI
`sha256-8kwrI0pPCfFoA9tEsle5X/BBtrHFcfw8cMvStHTYaz4=` and vendor SRI
`sha256-pq09R4V0o99HvcnddaAkY4/0PUtMXL+BRg/nWvO+/GU=`.
At review, [annotated tag](https://api.github.com/repos/rust-cross/cargo-zigbuild/git/tags/8a83b5fbf4dc1025ba4209f6ac40d9b819db8be1)
`8a83b5fbf4dc1025ba4209f6ac40d9b819db8be1` resolves to commit
`f6fbb8d78a2f770e1625c0723280c01902b983c2`, whose manifest says version 0.24.1.
Its commit object binds tree `6464131815c5270c783906d985f89c3b8b31fc71`; recursive tree has 105 entries,
`truncated=false`. These Git objects bind the inspected text. Neither Nix SRI/vendor hash
was recomputed against downloaded content; current tag resolution does not independently
prove that the Nix fetch result or any built tool has those exact bytes.

| Fixed tool source/material | Git blob | Bytes |
| --- | --- | ---: |
| [`Cargo.toml`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/Cargo.toml) | `bb83892a8f02436207d237520020039c9152c68f` | 1545 |
| [`LICENSE`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/LICENSE) | `13914f55e3751ee596617e0997c48308682f296b` | 1065 |
| [`src/lib.rs`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/lib.rs) | `3b2f59ac0b7043cf10bc566136da8adcc9d10559` | 327 |
| [`src/linux/mod.rs`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/linux/mod.rs) | `df95c39cc709faaeacc1e32d81e6bb9180823379` | 2716 |
| [`src/linux/arm-features.h`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/linux/arm-features.h) | `80a1e2272b5b4ee0976a410317341b5ee601b794` | 2542 |
| [`src/linux/LICENSES`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/linux/LICENSES) | `530893b1dc9ea00755603c68fb36bd4fc38a7be8` | 18943 |
| [`src/macos/mod.rs`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/macos/mod.rs) | `ab483404ba2574aec2d6009e6894eaced15bcf2f` | 245 |
| [`src/macos/libcharset.1.tbd`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/macos/libcharset.1.tbd) | `a1d1f3547163822c06d554d5ea19474909cc6dd5` | 1076 |
| [`src/macos/libiconv.tbd`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/macos/libiconv.tbd) | `da13ea3808ff87b4f8c896e8ee7473f51377cc0b` | 1403 |
| [`src/zig/cargo_env.rs`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/zig/cargo_env.rs) | `889c1d3d39594bc58eb37d19ed605de6db239368` | 33355 |
| [`src/zig/wrapper.rs`](https://github.com/rust-cross/cargo-zigbuild/blob/f6fbb8d78a2f770e1625c0723280c01902b983c2/src/zig/wrapper.rs) | `2c4531d3868a5ec5318fd6d6424e072f5d9a8829` | 37267 |

The manifest declares MIT and root LICENSE identifies messense (2022) under MIT.
**That root material must not be extended over the third-party files below.**
No source or license body is reproduced in this report.

| Fixed asset history | Bounded observation / remaining provenance limit |
| --- | --- |
| `arm-features.h` and Linux `LICENSES` | Both added by [ddbbd4c41cca1d1096016ce667021b32d9a01237](https://github.com/rust-cross/cargo-zigbuild/commit/ddbbd4c41cca1d1096016ce667021b32d9a01237), for 32-bit ARM support; introduction blobs equal the reviewed release blobs. Header identifies GNU C Library / FSF 2012–2022 and **LGPL-2.1-or-later**, not root MIT. Actual glibc import revision is not identified by this commit/message/header. |
| Linux `LICENSES` content | An aggregate GNU C Library third-party permission-notice document, not a blanket license for every header or proof that all referenced code is bundled. Its presence does not replace checking the header's own LGPL notice or complete applicable license/notice delivery. |
| `libiconv.tbd` | Added by [5d02b340bffea0d41718baac4feeeb32cea35066](https://github.com/rust-cross/cargo-zigbuild/commit/5d02b340bffea0d41718baac4feeeb32cea35066), to support macOS cross-compilation; same blob at release. |
| `libcharset.1.tbd` | Added by [02d58bcc472def0af07a6641e6817f1ff4cdf42b](https://github.com/rust-cross/cargo-zigbuild/commit/02d58bcc472def0af07a6641e6817f1ff4cdf42b), for Apple targets; same blob at release. |
| Both tbd files | Text-based library/linker descriptions, not dylib binaries. The inspected files and introduction messages do not identify an exact SDK/extraction revision or asset-specific copyright/license grant. Their origin/notice applicability remains Unknown/HOLD; root MIT alone is insufficient evidence. |

For each of those four fixed file paths, commit history at the reviewed release returned one
entry on page 1 (`per_page=100`) and zero on page 2. Introduction status was added; no later
change was returned for those paths. This is bounded repository-path history, not proof of
original authorship or a complete history of the external glibc/SDK source.

### Target emission versus the tool's own source/material surface

- `src/lib.rs` declares the linux and macos modules without a target cfg; their static
  constants use `include_str!` for the ARM header and two tbd files. These texts are Rust
  tool compilation inputs even when a requested target does not emit them. Actual optimized
  tool executable bytes were not built or inspected. Linux LICENSES is a repository material;
  this review does not claim that it is embedded or automatically delivered with a binary.
- In `cargo_env.rs`, the audited `setup_os_deps` branch writes tbd files for a requested
  target containing `apple`; `write_tbd_files` writes libiconv and two libcharset filenames.
  The other branch needs target substrings `arm` and `linux`, successful Zig lib-directory
  discovery, and an absent destination header before writing ARM_FEATURES_H.
- The fixed `x86_64-pc-windows-gnu` and `aarch64-pc-windows-gnullvm` targets satisfy neither
  branch. That is a static call-condition result, independent of whether the build host is
  macOS; it does not prove the tool package/executable excludes these included texts.
  Windows-specific wrapper/linker/dlltool handling is a separate path, not an authorization
  to use an unreviewed host tool or a proof of actual generated output.

The LGPL header therefore remains a **tool-source/packaging/notice review boundary**,
not a declaration of Apache-compatible distribution and not evidence that GPL-only code
entered either Windows stub. tbd source permission is separately unknown. No actual
tool archive/package contents, optimized binary, transitive tool-material closure, compiler/
CRT/unwind inclusion or final notice set was verified. No maintainer contact, archive download,
Nix evaluation, Cargo/build/test, generator or stub/installer action was performed by this
source audit; ordinary repository CI is separate. **Global R2/R4 and release HOLD remain.**

## Follow-up: Rust 1.100.0 target link declarations

2026-12-06; dependency/base main `b104433a167e039e22bb9a441ab04cec3ce6356e`, fixed embala
`a9da33563504e8b9848b8159d95e817aa5cb18d5` and its two stub targets above.
Scope: at most eight planned files (two target specs, two bases, std unwind selector/build
path and two root license materials). Deliverable: this GNU/gnullvm link-condition distinction,
not a toolchain/payload bill of materials. Validation: fixed tag/commit/blob and source
conditions, relative links/privacy/whitespace, Root exact-head review and required CI.
Acceptance is only reproducible static facts; unknown library identity/bytes/full closure
stays HOLD. Missing source is recorded without substituting another path or expanding scope.

The official [1.100.0 annotated tag](https://api.github.com/repos/rust-lang/rust/git/tags/6b503e798d0cc01ca1052eeefaccee43893b0ff6)
`6b503e798d0cc01ca1052eeefaccee43893b0ff6` resolves to Rust commit
`0ef1bc386059596dada8fb65b50425aab2ea637a`, root tree `5fee22616e7678555f875adf96f8534d29917e6b`.
This agrees with the commit prefix reported by the earlier graph job's rustc version,
not an independent hash/identity check of its executable or installed target std.

| Fixed Rust source/material | Git blob | Bytes |
| --- | --- | ---: |
| [`compiler/rustc_target/src/spec/targets/x86_64_pc_windows_gnu.rs`](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/compiler/rustc_target/src/spec/targets/x86_64_pc_windows_gnu.rs) | `995bfd07071e4c30c9effcaacd596ee30ba2cc05` | 1144 |
| [`compiler/rustc_target/src/spec/targets/aarch64_pc_windows_gnullvm.rs`](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/compiler/rustc_target/src/spec/targets/aarch64_pc_windows_gnullvm.rs) | `ce17280b153d602c3b3fa8c9c0cc07834f665f14` | 1342 |
| [`compiler/rustc_target/src/spec/base/windows_gnu.rs`](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/compiler/rustc_target/src/spec/base/windows_gnu.rs) | `1a343c737ad45749ab9f108899d4efd6f1f394f5` | 4621 |
| [`compiler/rustc_target/src/spec/base/windows_gnullvm.rs`](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/compiler/rustc_target/src/spec/base/windows_gnullvm.rs) | `751927fcac0a742b571e8c5e1a40a45f4bb07142` | 2408 |
| [`library/unwind/src/lib.rs`](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/library/unwind/src/lib.rs) | `fb0acdab835a904a177b20059f82fa2a6c65a53c` | 7296 |
| [`LICENSE-MIT`](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/LICENSE-MIT) | `a2070c4be7acd5316f8d0357ca3c12419a2f3c62` | 1068 |
| [`LICENSE-APACHE`](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/LICENSE-APACHE) | `1b5ec8b78e237b5c3b3d812a7c0a6589d0f7161d` | 9723 |

| Selected target / source condition | Static declaration | What remains unknown |
| --- | --- | --- |
| `x86_64-pc-windows-gnu` target | Inherits windows_gnu; default named linker is `x86_64-w64-mingw32-gcc`. | The actual cargo-zigbuild wrapper/driver and arguments used in a future build are not attested by this default. |
| windows_gnu base | Ordered MinGW/MSVCRT/libgcc and Windows-library late arguments; dynamic-Rust-link branch names `gcc_s`, static-Rust-link branch names `gcc_eh` and `libpthread.a`. | No actual static/dynamic link choice, archive member, CRT, runtime DLL, library source or license scope was measured. Names alone do not prove included code or incompatibility. |
| `aarch64-pc-windows-gnullvm` target | Inherits windows_gnullvm, sets LLVM ABI and default `aarch64-w64-mingw32-clang`; LLVM target spelling remains `aarch64-pc-windows-gnu`. | Rust target name/ABI and LLVM target spelling must not be treated as interchangeable artifact identity. |
| windows_gnullvm base, C-driver flavor | Declares `-nolibc`, `--unwindlib=libunwind`, `-static-libgcc` and MinGW/MSVCRT/Windows-library arguments. | Driver interpretation and wrapper rewriting remain separate; a flag is not a verified library. |
| windows_gnullvm base, non-C-driver flavor | Adds explicit `-l:libunwind.a` alongside the MinGW library arguments. | This is another declared linker-flavor branch, not proof that it is the branch used by the stub recipe. |
| std `library/unwind/src/lib.rs` | Non-MSVC Windows enters its libunwind Rust-module branch; MSVC is separately handled. | The Rust module name does not identify a native LLVM/libgcc implementation, selected panic strategy or linked bytes. |

Both bases refer to self-contained MinGW CRT-object selection outside this bounded source
set. That object mapping and other inherited/compiler/linker behavior were not followed.
The planned `library/unwind/build.rs` returned 404; the fixed directory metadata lists only
Cargo.toml and src. No substitute build script/Cargo file or native implementation was read.
Seven existing files plus that explicit missing-path observation exhaust this stage.

### Relationship to embala and material boundary

Embala's ARM64 `-lunwind` configuration and its explanatory comment are already bound above.
The Rust sources show **explicit unwinder link declarations**, so the comment must not be
generalized into a claim that Rust 1.100.0 has no unwind link requirements. Conversely these
declarations do not establish why a particular Zig invocation needs that extra flag, whether
it repairs a link, or which libunwind/CRT implementation it selects. No build or linker trace
was run, and no claim is made that the upstream comment is false for its observed tool setup.

Rust's two root license files were observed as separate MIT/Apache materials, not copied.
They do not establish permission/notice completeness for external MinGW, libgcc, LLVM,
libunwind, libc or a built target std/toolchain payload. Source versions and flags alone do
not bind their source revisions, exceptions, actual object inclusion or final notices.
Those material/byte/closure gaps, the earlier tool/asset gaps and **R2/R4/release HOLD remain**.
No product support-policy change, archive/tool download, Cargo/build/test, Nix evaluation,
generator, stub/installer or live action was performed by this static audit; ordinary
repository CI is separate. No additional provenance conclusion is inferred from the 404.
