# R4: UI/CLI selected package identity and material crosswalk

Date: 2026-12-12 (Perth)

**Status: PARTIAL.** This crosswalk binds the selected Windows x64 UI/CLI normal and build dependency graph to the current lock and exact cached crate archives. It inventories root-named archive materials and records permission-review status separately. It is not a recipient-facing NOTICE, final payload inventory, legal clearance, or R2/R4/release acceptance.

## Scope and inputs

The selected roots are nextfo-ui and nextfo-cli for x86_64-pc-windows-msvc, with default features disabled and no explicit root features. The graph covers normal and build dependencies. It does not include dev/test or unselected feature branches, the out-of-tree clash-rs/TUN dependency graph, Wintun, or the 41-package MSI authoring graph.

The unsigned candidate input record binds the candidate build to source 5f6ed160484869fc8ed36511e72e2d9b74ecc7dc, Cargo.lock SHA-256 9ea966396944f8d7e4e1bd75e35d5b115070b4a1eaf8275c2cb6c8c692f12200, target x86_64-pc-windows-msvc, Cargo 1.99.1, and a successful locked offline release build with default features disabled. The executables were not run, installed, or distributed in that stage.

The normal/build feature tree was observed later at source 5b9fc3257fca01887ed45dd959b2c104dae4e5e3. Its SHA-256 is 15ebb5a24d6196f3c77e843005c19169b50a3d61a37ded40e8a702f05196a13e. The candidate and graph source revisions are ordered as stated; root/workspace manifests, Cargo.lock, .cargo configuration, and toolchain files match between them. The no-dedupe tree output has 186 distinct package labels: 10 local workspace packages and 176 external registry package identities. This is a distinct-label count, not the number of dependency occurrences. The local packages are excluded from the crosswalk rows.

## Identity and material method

For each external row, the graph name/version was joined to one registry source and checksum in the current lock. The corresponding cached .crate SHA-256 was recomputed and matched to that checksum. The normalized Cargo.toml member in each archive also matched the recorded manifest digest (176/176). All 176 identities passed this join. For every package with root-named materials, each named member was read from its matching archive and its byte length and SHA-256 were checked against the package-facts record: 314 of 314 archive-member references matched.

The JSON index contains one row per identity, the union of selected graph features, exact source/checksum, archive size/digest, Cargo license metadata, and each root-named material with its archive member, length, SHA-256, and exact-hash repository paths. A repository path establishes byte availability only. It does not establish applicability, source attribution, license choice, permission, or recipient delivery.

The selected graph has 314 root-material references, 119 unique hashes, and 442,370 bytes summed once per unique hash. Before this crosswalk, 38 of those exact hashes were already present under licenses/. This stage added 80 missing unique materials (275,787 bytes) to licenses/ui-cli-selected/, using their exact archive bytes. The pool contains 118 unique root-material hashes after collection. The sole root-material hash intentionally not copied is self_cell 1.3.0 LICENSE-GPLv2: the bounded mapping selects its explicit Apache-2.0 option and does not select the alternative GPL branch. Raw materials are preserved byte-for-byte; the directory-scoped .gitattributes disables text normalization for the pool. The 81-hash initial scan was an availability estimate, not a required-copy list or permission conclusion.

Eleven selected packages have no root-named material in the archive facts. That observation does not establish that no source header, nested attribution, generated data, or other notice applies. Default-font, development, test, and other unselected inputs are not represented as selected material.

## Permission review remains separate

The package metadata string is reproduced exactly in each row, including compound AND/OR expressions. These strings are evidence inputs, not an automatic branch selection. The permission_review_status field has four values in this index: BOUNDED_REVIEWED, PARTIAL, OPEN, and NOT_REVIEWED.

One hundred seventy-five rows now have bounded current-source permission/notice mappings. The previous 33 mapped rows remain unchanged. The additional 142 rows are covered in the [UI/CLI permissive source/notice report](release-r4-ui-cli-permissive-notice-mapping.md), which records the selected license route per exact identity and identified source-level notices. Exact-scope reports are linked in corresponding crosswalk rows. For self_cell 1.3.0, the locked archive README (7,713 bytes; SHA-256 0ea57214d1eeb576539fbb2f4542e605d79e6e61f9e6eee7709391466b4ac5cb) states Apache-2.0 OR GPL-2.0-only. License/attribution statements in both archived Rust source files were checked: src/lib.rs (32,300 bytes; SHA-256 2336cb23738c82abf7630ef1fa7ea6c51baba699ad6b3bfd6436d97fa5c37817) and src/unsafe_self_cell.rs (12,685 bytes; SHA-256 ac720dc37da3ecdf8dd3d07f7f194bf4e047ca915ee2a53c9e43a9dbc53b9124). This bounded mapping selects Apache-2.0; its exact archive text is available, and the GPL alternative is not selected. For dpi 0.1.2, the README (1,064 bytes; SHA-256 0b83337b6da62eb54dc956d3deb4071b07b16365dba27fe795f9d22efaa05698) applies Apache-2.0 to the selected std profile; src/lib.rs (41,440 bytes; SHA-256 5e77cba0f5f3286af0987e36a19452bd16cbfa5469c4ded3c4242d431c794dfc) gates libm behind not(feature = std). The package metadata expression remains Apache-2.0 AND MIT, and both root-named texts remain indexed. This bounded current default,std source mapping does not cover no_std or every package distribution form. The four egui package rows map their own current source/grant/notice scope; they do not clear egui_glow or imply recipient notice delivery.

No rows are currently PARTIAL. The selected egui framework report maps eframe, egui, egui-winit, and epaint within their bounded current scopes; the framework cohort remains partial because the selected egui_glow 0.37.0 fragment shader is OPEN. The OpenGL report records bounded source/notice mappings only; it does not establish generated output, final payload membership, or recipient notice delivery.

For unicode-ident 1.0.27 and unicode-properties 0.1.5, the metadata expression remains (MIT OR Apache-2.0) AND Unicode-3.0. The bounded current-source report selects MIT for code, preserves the separate Unicode-3.0 condition, and associates each archive’s distinct Unicode notice and source attribution. This does not claim historical table generation.

One package is OPEN (egui_glow); no identity is currently NOT_REVIEWED. An OPEN status remains unresolved, and mapping the other rows does not establish complete third-party permission or notice coverage for all 176 packages.

## M1-M6 acceptance record

| ID | Result | Evidence and limit |
| --- | --- | --- |
| M1: selected graph and lock | PASS | 176 external identities joined by name/version/source/checksum; 10 local workspace labels excluded. Feature union is retained per row. |
| M2: archive and root-material bytes | PASS | 176/176 cached archive checksums match Cargo.lock and 176/176 archived Cargo.toml digests match; 314/314 named root-material archive members match recorded length and SHA-256. |
| M3: reuse of existing scoped reviews | PASS with remaining rows open | Only exact selected identities reference existing source reports. Name/version overlap alone is not used as permission evidence. |
| M4: permission and notice mapping | PARTIAL | Bounded statuses are recorded separately; 175 bounded, 0 partial, 1 open, and 0 not reviewed. Complete graph coverage is not established. |
| M5: material pool and JSON | PASS | 80 exact-byte missing hashes added; schema, row counts, statuses, hash-to-path mapping, and archive joins were validated. |
| M6: release boundaries | PASS as a constraint | All rows remain NOT_BOUND to final recipient payload. No final NOTICE, signature, installation, or overall R2/R4/release claim is made. |

## Related evidence and limits

The crosswalk links the exact-scope reports for flate2, AccessKit/profiling, ecolor/emath, the egui framework, Unicode data, OpenGL inputs, and the newly mapped UI/CLI source scopes. The separate [unsigned candidate input record](release-r4-unsigned-candidate-inputs.json) binds candidate executable and external inputs, but does not establish complete third-party notice coverage or final payload membership. The [R4 license evidence policy](../plans/release-r4-license-evidence-policy.md) distinguishes exact current identity and applicable permissions/notices from historical identifiers.

This crosswalk does not clear the egui_glow shader or bind any package to the final executable/installer. The out-of-tree sidecar/TUN dependencies, Wintun, Nextfo font materials, and MSI authoring graph have separate evidence. A package's Cargo license field or a matching text digest is not itself permission or an applicability decision.

No product rebuild, test, executable, package, MSI, installer, native API, system query, network probe, or service change was performed for this crosswalk. It does not verify binary signature/trust, actual executable membership of third-party bytes, recipient-facing NOTICE placement, final package contents, installation, or release readiness. R2/R4 and release remain HOLD.

### Verification record

The local read-only archive pass validated 176 selected identities and 314 root-material archive members against the current lock/facts. The generated JSON was parsed and checked for 176 rows, 314 verified materials, typed statuses, and NOT_BOUND recipient status. The Unicode stage adds 20 bounded rows while preserving all identity, feature, checksum, material, and license-expression fields. All 80 added files were rehashed after writing and matched the index paths and archive digests. Authored Markdown/JSON and the inventory append passed the local whitespace checks; the tracked inventory append passed git diff --check. The raw pool preserves 237 CRLF sequences, 10 files without a terminal LF, and one source trailing-space line in peniko 0.6.1 LICENSE-APACHE (SHA-256 f9946796a8a5bd5981565142fa42e3b0cc36aef6f80e86beaf5905b3c0fef1b5, line 203). These are source bytes retained unchanged under the collection-scoped attributes, not normalized to make a whitespace check appear clean. No Cargo or product tests were run for this documentation/material-only change.

The subsequent 142-row mapping preserves the 176 identities, selected feature
unions, archive hashes, root-material references, original Cargo license
expressions, and all `NOT_BOUND` recipient values. It adds one explicit
license-option choice and report reference for each of the 142 rows. The new
source-attribution note covers identified W3C and Adobe source notices; the
other source-specific findings are recorded by archive member and digest in
the crosswalk. This updated status does not clear the open shader or establish
complete third-party notice coverage for the graph.
