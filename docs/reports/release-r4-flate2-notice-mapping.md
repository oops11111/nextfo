# R4: bounded flate2 `BufReader` source notice mapping

Date: 2026-12-11 (Perth). This records the current source file's attribution and
license evidence under the release evidence policy. It does not establish the
historical import revision or final MSI/payload notice delivery.

This bounded mapping applies the evidence approach in the [R4 license evidence
policy](../plans/release-r4-license-evidence-policy.md); it does not replace
the separate final-payload and recipient-notice gates.

## Fixed source scope

The reviewed file is [`src/bufreader.rs`](https://github.com/rust-lang/flate2-rs/blob/cd06529164c5447958f309e649ffe6c9d6329865/src/bufreader.rs)
at flate2-rs revision `cd06529164c5447958f309e649ffe6c9d6329865`, Git blob
`bf2c2dea6be22aaad4991c6f164d712143fd7b91` (2,873 bytes, 107 lines). The whole
file was inspected. Its header identifies Copyright 2013 The Rust Project
Developers, refers to Rust's `COPYRIGHT`, and states Apache-2.0 OR MIT terms.
No additional copyright, license, NOTICE, SPDX, or third-party attribution
markers were found elsewhere in this file.

This is the source file in the current selected [flate2 1.1.11 package](release-r4-source-audit-batch-2.md),
source `registry+https://github.com/rust-lang/crates.io-index`, checksum
`626d4928326b646e70f65ed36fc7cf9f206bdb68a0019ee7c6b4709da4e084c4`, and
features `any_impl`, `miniz_oxide`, and `rust_backend` from the [current active
graph](../../tools/msi-source-audit/active-packages.json). The existing archive
review records the same file SHA-256
`20ffc9cb16f0b01ae50be49aaf33f3592e2805b7d6bd76b7ea04da72c428d281` and
`.cargo_vcs_info.json` revision `cd06529164c5447958f309e649ffe6c9d6329865`.
The flate2 package's own MIT material is retained separately at
[`licenses/msi-authoring/flate2-1.1.11/LICENSE-MIT`](../../licenses/msi-authoring/flate2-1.1.11/LICENSE-MIT);
its package attribution does not replace this file's Rust attribution.

The exact full Rust MIT text is preserved in
[`licenses/rust-project-MIT.txt`](../../licenses/rust-project-MIT.txt). Its
retrieval source is Rust revision
[`cb343c33`](https://github.com/rust-lang/rust/tree/cb343c33acf0f9833d8d6eb637234acf4321976b),
`LICENSE-MIT`, Git blob `40b8817a47beba464cd86e3f81260cd41b5e70dd` (1,071 bytes,
SHA-256 `c9a75f18b9ab2927829a208fc6aa2cf4e63b8420887ba29cdb265d6619ae82d5`).
That revision binds the retrieved license text; it is not claimed to be the
historical source-import revision.

[`licenses/flate2-Rust-BufReader-NOTICE.txt`](../../licenses/flate2-Rust-BufReader-NOTICE.txt)
preserves the file's 2013 attribution and dual-license statement and associates
the adjacent exact MIT text with this bounded source scope. For this bounded
current-file mapping, the MIT option declared by the source header is the
permission basis; the Apache alternative remains recorded in the header and
notice, but no product-wide OR-license choice is made. Rust's top-level
[`COPYRIGHT`](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/COPYRIGHT)
is referenced by the source header (Git blob
`c7ea3d39c5c19b1c5e60f9278bdae499336964d0`) but is a broader project document;
its unrelated third-party entries are not assigned to this file here. The
2016 copyright line in the retrieved Rust MIT text is preserved as written and
does not replace the file's 2013 attribution. flate2's own package/root MIT
material remains a separate scope.

## Bounded result and limits

This maps the current whole `BufReader` source file to its retained source
attribution and its declared MIT permission option, with the exact MIT text
available as associated material. The historical Rust import revision remains
unknown; under the current evidence policy, that fact alone does not block this
bounded current-source mapping. This is not a blanket legal clearance, a
product-wide license choice, proof of an exact historical import, or a mapping
of generated payload bytes or recipient-facing MSI notices. Other lineages
and R2/R4/release gates remain independent.

## Acceptance record

| ID | Check | Result and evidence |
| --- | --- | --- |
| F1 | Retrieved MIT text bytes and Git blob | PASS: 1,071 bytes; SHA-256 and Git blob match the fixed Rust source file. |
| F2 | Current package/source identity and complete file review | PASS: flate2 1.1.11 graph identity, archive file digest, VCS revision, current Git blob, and the entire 107-line file are bound above. |
| F3 | Attribution scopes | PASS: the 2013 file attribution, 2016 MIT-text copyright, broader Rust `COPYRIGHT`, and flate2 root materials remain distinguished. |
| F4 | Claims | PASS for this bounded current-file MIT permission/notice mapping; historical import and final payload/recipient notice remain NOT_RUN / unproven. |

Verification for this documentation-only change: the license file measured
1,071 bytes with SHA-256 `c9a75f18b9ab2927829a208fc6aa2cf4e63b8420887ba29cdb265d6619ae82d5`;
`git hash-object --no-filters` returned `40b8817a47beba464cd86e3f81260cd41b5e70dd`.
The source package/file identities were cross-checked against the active graph
and existing archive report. Internal links and authored-file whitespace checks
passed. No Cargo, product, package, MSI, or native execution was performed.
