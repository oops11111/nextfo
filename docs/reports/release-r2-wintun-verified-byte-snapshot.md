# Verified Wintun byte snapshot

## Stage contract

Dependency: main `53eccc824b9d3148de781cc4e2786ff1a497e788`, the existing [M3 verification policy](../m3-wintun.md), and the dataplane startup/cleanup ownership contract. Scope is the DLL verification-to-staging boundary only; no dependency, pin, service, network, or installation policy changes.

Previously startup verified the caller-provided DLL path, then reopened that path with a later file copy. Replacing the source between those operations could stage different bytes. Startup now retains an opaque, crate-private verified byte snapshot and writes that snapshot to a new destination file with `create_new`. The public verification API and errors remain unchanged.

The existing work-directory owner, rollback and ACL branches remain in use. Creating a fresh DLL file inherits directory security instead of copying source attributes. This source-byte binding does not establish production ACL correctness, defend against a privileged actor changing the destination later, or prove load-time artifact identity.

## Synthetic verification

All commands used the unchanged lock with offline Cargo resolution:

- `cargo fmt --all` and `cargo fmt --all -- --check`: exit 0.
- `cargo test --locked --offline -p nextfo-dataplane --lib verified`: exit 0; 6 passed, 0 failed, 0 ignored.
- `cargo test --locked --offline -p nextfo-dataplane --lib wintun::tests`: exit 0; 5 passed, 0 failed, 0 ignored. Two tests overlap the previous filter; nine unique tests ran.
- `cargo clippy --locked --offline -p nextfo-dataplane --all-targets -- -D warnings`: exit 0.
- `git diff --check`: exit 0.

Tests use synthetic non-DLL bytes, an injected partial-write failure, and owned temporary files. They verify that source replacement cannot change staged bytes, checksum mismatch rejects before a child/work-directory/cleanup owner or output is created, an existing destination is never overwritten, and staging failure follows existing owner rollback. The Windows rejection test calls the real startup entry but returns at checksum verification, before DNS reservation, ACL changes, configuration generation or process creation. The staging tests bypass the native ACL helper and never execute their synthetic sidecar file.

Acceptance here is source-level byte binding plus these bounded regressions; required platform CI remains part of review. No official DLL or sidecar was downloaded, loaded or executed. No successful dataplane start, network, service or installation operation was performed. [R2 source/API and distribution material gates](release-r2-wintun-selected-api-map.md), official DLL evidence, R4 and release acceptance remain HOLD; this change provides no license clearance.
