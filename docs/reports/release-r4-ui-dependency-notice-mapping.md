# R4: bounded AccessKit and profiling source notice mapping

Date: 2026-12-12 (Perth). This report maps two packages selected by the current
Windows x64 UI/CLI normal and build dependency graph. It records source and
license material evidence for bounded current-source review. It is not a final
payload inventory, recipient notice, legal clearance, or R4/release acceptance.
This review applies the [R4 license evidence policy](../plans/release-r4-license-evidence-policy.md).
The candidate build record is tied to source commit
`5f6ed160484869fc8ed36511e72e2d9b74ecc7dc`; its workspace lock digest is
`9ea966396944f8d7e4e1bd75e35d5b115070b4a1eaf8275c2cb6c8c692f12200`.

## Current selected package identities

The current workspace lock selects `accesskit` 0.25.2 from the crates.io
registry with checksum
`4e883d1d28c5fd5568c79ed2d2bd48d9f2fd3945c8974ed0f53690ceddb051be` and
`profiling` 1.0.18 with checksum
`3d595e54a326bc53c1c197b32d295e14b169e3cfeaa8dc82b529f947fba6bcf5`.
Their cached `.crate` bytes match those lock checksums (AccessKit: 41,312
bytes; profiling: 11,931 bytes). The archived `.cargo_vcs_info.json` records
AccessKit revision
[`f3026222559c7f5f46d8f25cb7404de68eb149f0`](https://github.com/AccessKit/accesskit/tree/f3026222559c7f5f46d8f25cb7404de68eb149f0)
and profiling revision
[`8271551172eb6fa4cba47369aedd93790c623df9`](https://github.com/aclysma/profiling/tree/8271551172eb6fa4cba47369aedd93790c623df9).
These revisions identify the selected package archives, not every historical
import or generator event.

The selected roots are `nextfo-ui` and `nextfo-cli`, with default features
disabled and no explicit root features in the candidate build record. The
recorded dependency feature tree shows both packages with no enabled features.
Both are reached through the UI graph: AccessKit via eframe/egui and profiling
via eframe/egui, egui-winit, egui_glow and epaint. Neither appears as a CLI
dependency. The archives contain two AccessKit Rust files and eight profiling
Rust files. The following archived entry digests were recomputed and byte-
compared with the registry source cache; this binds the reviewed headers to the
locked archives. It does not claim all archived files are compiled for the
selected target.

| Package source entry | Bytes | SHA-256 |
| --- | ---: | --- |
| AccessKit `src/geometry.rs` | 22,258 | `2f2c37da6a856f1463c593bd2c01d07f237951556c3f72594cb05a2561afa7ed` |
| AccessKit `src/lib.rs` | 129,395 | `3014e8b9d23833a52dfb9ef8a69b8f4aebeb8ae431d7571b351e682aa73080ea` |
| profiling `src/empty_impl.rs` | 1,781 | `4d6ee3bb4add86d8b01a7ae5f319dce7b463d89e724dfcb031c3239fb1229eec` |
| profiling `src/lib.rs` | 3,964 | `2eb645fff043b95ac6e37b5304f0d1b0fe6d7935c68a644f21c4d6dd83aa1907` |
| profiling `src/optick_impl.rs` | 1,136 | `92430474c21bc49c3e54d8073b215772850d2498abf600d7c54cfd8acd92e5c6` |
| profiling `src/puffin_impl.rs` | 794 | `8d859ef3ca3f1deda8981ba9b9e7b9d3f2ea3c4417526d9ec4d188bc3806c167` |
| profiling `src/superluminal_impl.rs` | 2,224 | `061fe63327a9f4dbb5632f26482e44212aa08f8e26e60170076785fd279f2e5c` |
| profiling `src/tracing_impl.rs` | 1,494 | `94b74d71928478402863d85dcbb66e96da2268745ca5434106d1374b89b54261` |
| profiling `src/tracy_impl.rs` | 3,113 | `1b632448ed75bd698d3ed9067afdf05f60caec7a55ebf0258e2519afb951f890` |
| profiling `src/type_check_impl.rs` | 552 | `230d91cabf46a63f46e4a0e2764537634e6b10bdb879d44e21dd4ed02a12ad54` |

## AccessKit source attributions and associated terms

The selected AccessKit archive contains two source files. `src/lib.rs` records
AccessKit Authors copyright 2021 and identifies Chromium's accessibility
abstraction, Chromium Authors copyright 2018, and a BSD-style license in
`LICENSE.chromium`. `src/geometry.rs` records AccessKit Authors copyright
2023, identifies kurbo, and retains kurbo Authors copyright 2018; both headers
identify Apache-2.0 or MIT terms. The source-entry byte digests match the
corresponding files in the selected archive.

This bounded mapping selects the MIT option for the AccessKit and kurbo
portions and retains the complete MIT text in
[`licenses/accesskit-MIT.txt`](../../licenses/accesskit-MIT.txt), fetched from
the `LICENSE-MIT` file at [the pinned source revision](https://github.com/AccessKit/accesskit/blob/f3026222559c7f5f46d8f25cb7404de68eb149f0/LICENSE-MIT).
Its 1,023 bytes have SHA-256
`23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3` and
upstream Git blob `31aa79387f27e730e33d871925e152e35e428031`. The complete
Chromium BSD-style text is
retained separately from the MIT option in
[`licenses/accesskit-LICENSE.chromium`](../../licenses/accesskit-LICENSE.chromium).
It matches upstream [`LICENSE.chromium`](https://github.com/AccessKit/accesskit/blob/f3026222559c7f5f46d8f25cb7404de68eb149f0/LICENSE.chromium).
That 1,559-byte file has SHA-256
`845022e0c1db1abb41a6ba4cd3c4b674ec290f3359d9d3c78ae558d4c0ed9308` and
upstream Git blob `a32e00ce6be3620adca152e53734f7de8fda38cf` at the same
source revision.
The observed source attributions are preserved in
[`licenses/accesskit-derived-NOTICE.txt`](../../licenses/accesskit-derived-NOTICE.txt).
The notice keeps the AccessKit, Chromium and kurbo attributions distinct; it
does not replace the source headers or assert exclusive authorship.

## Profiling source and associated terms

The selected profiling archive has eight Rust source files and no standalone
license-text file. The archive VCS metadata binds it to the revision above. The
source files were checked against the selected archive; the bounded source
scope is the package's archived Rust source set. Its manifest declares
`MIT OR Apache-2.0`; this mapping selects the MIT option and retains the full
MIT text, including its 2020 Philip Degarmo and contributors copyright notice,
in [`licenses/profiling-MIT.txt`](../../licenses/profiling-MIT.txt). The text
comes from the pinned [profiling source revision](https://github.com/aclysma/profiling/blob/8271551172eb6fa4cba47369aedd93790c623df9/LICENSE-MIT).
It is 1,093 bytes, SHA-256
`c8167fdeeed46d3f244d3f85c5bf998ce889343691c32be2c61a8bc4b5c08333`,
upstream Git blob `6a84e059ad8b43e03c2b06bc2af4dc1d8442808d`. No additional source
copyright or third-party notice was found in the eight inspected Rust files;
this is a bounded source-file observation, not a statement about all possible
package or downstream materials.

## Verification and limits

For both packages, the lock checksum, cached archive digest, archive VCS
revision and source-entry bytes were checked together. The full retained
license texts are associated with their source revision and checked by byte
length, SHA-256 and Git blob ID. AccessKit's Chromium license remains separate
from its MIT option. Existing package materials and the 41-package MSI
authoring material index are unchanged. Root independently matched all ten
source-entry Git blob IDs to the two pinned upstream source trees.

This closes only the bounded current-source permission and attribution mapping
for these two selected packages, subject to repository review. It does not
claim the exact historical import revision, establish every transitive
package's notice coverage, determine final binary membership, or create a
recipient-facing notice. The selected UI/CLI payload, final package layout,
remaining dependency materials, and broader R2/R4 and release gates remain
open.
