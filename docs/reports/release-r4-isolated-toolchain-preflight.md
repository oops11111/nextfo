# R4: isolated pinned-toolchain preparation

Date: 2026-12-06 (Perth). Nextfo base `8847caf9eb15488feaaa509f79bd111424273025`.
**Preparation failed; CLI/setup graphs remain unresolved. R2/R4 HOLD.**

## Plan, dependencies and acceptance

Dependencies: [R4a](release-r4a-msi-tool-surface.md), the [prior graph attempt](release-r4-cli-setup-graph-attempt.md), and fixed embala source `a9da33563504e8b9848b8159d95e817aa5cb18d5` with its unchanged committed lock/toolchain declaration. Scope/deliverable: prepare only the exact Windows MSVC host toolchain needed for read-only Cargo graph queries in task-owned storage. No product dependency, source pin or lock change; no external/global toolchain modification, mirror, stub target, binary payload, build, script, generator, test or installer execution.

Acceptance requires successful official toolchain preparation followed by six locked/offline tree outputs: `embala`, `embala-setup`, `embala-setup-runtime`, each with `normal,build` and `normal,build,dev`, target `x86_64-pc-windows-msvc`, unchanged default features/lock. Missing official download, writable storage or cache stops the sequence without source/version substitution. Successful graphs would still not accept material notices, generated assets or release readiness. Root fixed-head review and required CI govern this documentation PR only.

## Isolation and exact attempt

A fresh task-specific directory under the authorized workspace's ignored target area held separate `rustup-home`, `cargo-home` and `temp` children. The command process set `RUSTUP_HOME`, `CARGO_HOME`, `TEMP` and `TMP` to those children; TEMP and TMP were equal. A write/read location was created successfully and its temporary probe removed. The existing source, caches and prior evidence were not overwritten; no global rustup/Cargo state was selected for installation. Raw paths/logs remain private.

~~~text
rustup toolchain install 1.100.0-x86_64-pc-windows-msvc --profile minimal --no-self-update
~~~

Minimal requests the host Cargo/rustc/standard-library toolchain, not clippy/rustfmt/rust-src or the upstream GNU/gnullvm stub targets. No alternative Rust version was selected. **Exit 1:** rustup attempted the official `https://static.rust-lang.org/dist/channel-rust-1.100.0.toml.sha256` request, then reported a connection/tunnel failure with OS error **10061** (connection refused). This does not establish that the official server rejected the request or that the version does not exist; no successful download/installation is claimed. No mirror or credential workaround was attempted.

The private combined command log SHA-256 is `81eeb4f2c7b09f86e3d347145761b2b8f7f7edd990527316cf0f58268e69034b`. Task-owned failed-preparation directories/logs are preserved, not silently cleaned or reused. No graph query followed the failed installation, and no lock was changed. The fixed source lock identity remains the prior verified `bbe084eeea018f82c9006f48248bdeee344a35c94bab47807c23ed49066e2ed1`; this attempt did not invoke Cargo against it.

## Distinct failure stages and next gate

The earlier attempt failed creating a rustup temp file with **OS error 5** before graph resolution; that was a storage/permission failure, not an upstream/network refusal. This retry demonstrates writable task-local storage and reaches a distinct official-download connection failure. Neither attempt resolves a package/feature/edge graph. The committed 262-package workspace lock remains an inventory, not a selected target-specific graph.

Next evidence is successful access to the exact official toolchain through an authorized environment, then the already specified locked/offline queries with the fixed source and cache. This stage stops here rather than changing routes or loosening locks/offline graph constraints. Source/material/NOTICE, generated stub/payload and R2/R4 release gates remain HOLD. Document checks cover relative links, privacy and whitespace; CI cannot substitute for these missing graph outputs.
