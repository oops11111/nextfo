# R4: fixed CLI/setup graph-resolution preflight

Date: 2026-12-06 (Perth). Nextfo base `fec4533fa6eed941903a99d21c3b93703ab8d2df`.
**Graph not resolved; R2/R4 HOLD. No stub, payload or release acceptance.**

## Stage plan and boundary

Dependencies: [R4a surface report](release-r4a-msi-tool-surface.md), [release R4](../plans/release-and-installer.md) and fixed upstream `hurricanehrndz/embala@a9da33563504e8b9848b8159d95e817aa5cb18d5` (workspace 0.17.1). Scope/deliverable: resolve CLI `embala`, authoring `embala-setup` and `embala-setup-runtime` graphs separately for `x86_64-pc-windows-msvc`, with their unchanged default features (no extra features), using the upstream workspace lock. This is not the library-only 41-package audit root.

For each package the intended read-only commands are:

~~~text
cargo tree --locked --offline --target x86_64-pc-windows-msvc -p PACKAGE -e normal,build --no-dedupe --prefix depth --format '{p}|{f}'
cargo tree --locked --offline --target x86_64-pc-windows-msvc -p PACKAGE -e normal,build,dev --no-dedupe --prefix depth --format '{p}|{f}'
~~~

The second view includes dev edges; it is not an independently buildable dev-only closure. Acceptance requires exact source/lock identity, successful outputs with package/source/features and hashes, and unchanged lock. Missing toolchain/source/cache or a required pin/lock substitution stops the attempt. No build scripts, generators, builds/tests, stub/MSI creation, binary downloads, installer or system actions are authorized. Full material/notice mapping, generated stub/payload identity and release acceptance remain separate HOLDs even if graph parsing later succeeds.

## Source and attempted command

The existing Cargo-managed Git checkout reports the exact full commit above; tracked files are clean (only Cargo's untracked `.cargo-ok` marker). A new isolated source directory was populated by `git archive` of that commit, excluding that marker. No source/path override or manifest edit was introduced. The existing private R4b Cargo cache was selected through `CARGO_HOME`, with `CARGO_NET_OFFLINE=true` and a separate target directory. No credentials or global cache were changed.

The fixed [toolchain declaration](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/rust-toolchain.toml) pins `1.100.0`. The [CLI](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala/Cargo.toml), [setup](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup/Cargo.toml) and [runtime](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/Cargo.toml) manifests define the three intended selections; no CLI subcommand-based dependency pruning is assumed.

Only the first command, with `PACKAGE=embala` and `-e normal,build`, was attempted. **Exit 1 before Cargo graph resolution:** rustup reported syncing `1.100.0-x86_64-pc-windows-msvc`, then failed creating its temporary file with Windows access denied (OS error 5). Cargo offline mode does not prevent rustup's separate toolchain synchronization attempt. No successful toolchain download is claimed. Outside that source directory, version queries returned Cargo 1.98.0 / rustc 1.98.0; installed toolchain listing contained stable, 1.99.0 and 1.99.1, not the required 1.100.0. These are environment observations, not the versions used for a successful graph query.

Upstream `Cargo.lock` SHA-256 before and after: `bbe084eeea018f82c9006f48248bdeee344a35c94bab47807c23ed49066e2ed1`. Private error-output SHA-256: `9babcb408c893ca76c61fd69ae72773c92c3acbf3782b7cf2cbde084a17cf428`. Raw local paths/logs are not published. The remaining five graph queries were not run; no package count, feature closure, dev/build coverage or license compatibility is inferred from this failure.

Static parsing of the [committed upstream lock](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/Cargo.lock) finds 262 package records, including all seven embala workspace packages. That is an exact all-workspace locked inventory, not a resolved MSI-only or Windows target-specific normal/build/dev selection. It provides fixed candidate identities for a future successful resolver run; lock presence alone cannot determine activated optional edges, feature unification or host/target build selection. No 262-package source/material coverage is claimed.

## Next gate and checks

The exact pinned toolchain must be available through a separately authorized preparation step before repeating these locked/offline queries. This stage did not substitute another installed Cargo, change pins/locks, fetch packages or generate missing stubs. The prior library graph and R4a historical failures are unchanged. Source identity is available, but CLI/setup graph identity remains unproven; materials, notices and actual generated assets still require separate review.

Document validation covers relative links, fixed-source references, privacy and whitespace only. Required CI and Root review govern merging this evidence record, not toolchain availability, installer safety or legal clearance.
