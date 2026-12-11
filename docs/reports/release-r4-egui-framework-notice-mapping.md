# R4: selected egui framework source and asset notice mapping

Date: 2026-12-12. Source base: `5b9fc3257fca01887ed45dd959b2c104dae4e5e3`.

**Status: PARTIAL.** Permission/notice evidence for the selected fragment shader remains unresolved.

**Scope:** the five egui framework crates in the current Windows x64 UI
normal/build graph, plus their selected source-included icon and shaders and
the Lyon flattening and cosmic-text glyph-binning attributions identified by
epaint. This is a bounded
current-source permission/notice mapping. R2/R4 and release remain HOLD.

## Current selected identity and source

The current lock identifies the five exact 0.37.0 registry archives below.
Each archive byte length and SHA-256 matched its Cargo.lock checksum. Each
normalized package manifest declares `MIT OR Apache-2.0`; this mapping selects
the MIT branch and reuses the existing [egui MIT text](../../licenses/egui-0.37.0-MIT.txt).
This applies the bounded evidence rules in the
[R4 license-evidence policy](../plans/release-r4-license-evidence-policy.md).
The package VCS metadata is retained as recorded inside each archive; a
separate byte comparison against an available upstream source tree is not a
replacement for that metadata.

| Package | Cargo.lock checksum / archive SHA-256 | Archived VCS revision | Selected feature |
| --- | --- | --- | --- |
| eframe 0.37.0 | `9c5642501a65ca657d05f00c643a5c14ff2346cb3818032bfe23d58e1f8e5f84` | `3c6eb8261c3293ad9c7ea1ed58487e038860ebef` | `glow` |
| egui 0.37.0 | `bec9144f49b7a28b5f395d3147e325b4fe3e77ba686eac11d1bdf0a7da3f375f` | `7c0b40402271e8d40cda69f87cf3c2617c2e4382` | `bytemuck` |
| egui-winit 0.37.0 | `e4e449f4c4a2a60c7ccb4ba7fa4078417bfe1f9ddc03b5e05ce75748e33a70de` | `7c0b40402271e8d40cda69f87cf3c2617c2e4382` | none |
| egui_glow 0.37.0 | `9275ca5cc35a6b7c94e0e8cedf22542f66cb0cf45ed8ab2657c78ff49fec7268` | `7c0b40402271e8d40cda69f87cf3c2617c2e4382` | none |
| epaint 0.37.0 | `97bac86ae3dde93fc3951e790951caea739ff39a6c89d909cdaf1d9278dbb1bd` | `7c0b40402271e8d40cda69f87cf3c2617c2e4382` | `bytemuck` |

The freshly generated current feature tree is bound to this source base and
lock by SHA-256
`15ebb5a24d6196f3c77e843005c19169b50a3d61a37ded40e8a702f05196a13e`.
It was produced for `x86_64-pc-windows-msvc`, roots `nextfo-ui` and
`nextfo-cli`, `--no-default-features`, and normal/build dependencies. It
shows eframe's `glow` backend, egui and epaint `bytemuck`, and no selected
`epaint/default_fonts` edge. The four archives recorded at
`7c0b40402271e8d40cda69f87cf3c2617c2e4382` were separately compared by
source/asset bytes against egui release tree
[`841a328ba2dd8f6996beb7189ebb7fc00e668a2a`](https://github.com/emilk/egui/tree/841a328ba2dd8f6996beb7189ebb7fc00e668a2a);
eframe's 31 Rust/source-asset members matched its recorded
[`3c6eb8261c3293ad9c7ea1ed58487e038860ebef`](https://github.com/emilk/egui/tree/3c6eb8261c3293ad9c7ea1ed58487e038860ebef)
tree. Across the five archives, all 227 Rust source members and three
selected asset members matched their cached archive bytes and the corresponding
source-tree blobs. These are source comparisons, not compiled-file or final
binary membership evidence.

## Selected source-included assets

| Archive path | Source reference | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| `eframe-0.37.0/data/icon.png` | `src/native/epi_integration.rs` uses `include_bytes!` | 12,052 | `9e076c34e32a0b0ef35c62ebf6be8b5594a4601e7bcd478b681e9eff1f327973` |
| `egui_glow-0.37.0/src/shader/vertex.glsl` | `src/painter.rs` uses `include_str!` | 917 | `3cb1b2595e55858acf4aca1179ab20c192d571c46a1498e3206c73887dc9b0c7` |
| `egui_glow-0.37.0/src/shader/fragment.glsl` | `src/painter.rs` uses `include_str!` | 1,956 | `3251956e1f1510d7f4131e95f7741dafb6cd0d31ac3332020fc654e04b56ac97` |

These are archive inputs referenced by the selected source. Their presence
does not prove that a particular optimized executable contains or uses each
byte. The unselected default-font feature is outside this mapping; Nextfo's
own font materials are tracked separately. eframe's `native::file_storage`
module is gated by `#[cfg(feature = "persistence")]`, absent from the current
feature tree. Its Windows path adaptation is therefore outside this mapping.

The selected fragment shader contains interleaved-gradient-noise code
attributed to [Shadertoy shader `llVGzG`](https://www.shadertoy.com/view/llVGzG),
with an additional “via Rerun” source reference. The pinned Rerun source
contains the same function and attribution (source blob
`6c7f74198c645f0197a51ef9d6e24a8bd48110c5`), and Rerun's MIT text is
available (blob `79a5d00638fcea84dd7c039c283838dee7707e77`). In the selected
fragment file, `dither_interleaved` calls the function and the shader main uses
that path under `#if DITHERING`. This is not a claim of runtime execution. This source observation
does not establish the Shadertoy author or applicable permission. The
[official Shadertoy page](https://www.shadertoy.com/view/llVGzG) and
[terms](https://www.shadertoy.com/terms) were not retrievable in this review.
A neutral [upstream provenance question](https://github.com/rerun-io/rerun/issues/13071) was submitted with AI-assistance disclosure; no permission answer is claimed at this source checkpoint.
Permission/notice mapping for this selected shader remains unresolved; the
egui package grant does not resolve it.

## epaint Lyon attribution

The archived [egui 0.37.0 README](https://github.com/emilk/egui/blob/841a328ba2dd8f6996beb7189ebb7fc00e668a2a/crates/egui/README.md#L360)
states that the cubic and quadratic Bézier flattening algorithms come from
`lyon_geom`. In
[`src/shapes/bezier_shape.rs`](https://github.com/emilk/egui/blob/841a328ba2dd8f6996beb7189ebb7fc00e668a2a/crates/epaint/src/shapes/bezier_shape.rs),
comments identify portions copied from `cubic_bezier.rs`, `flatten_cubic.rs`,
and `quadratic_bezier.rs`. The file is 38,202 bytes with SHA-256
`92b4fce6d8b37778476eb0f4e07f7d019cde5153d579d1fa74aa3ec2300a6ee3` in the
locked archive. The README's docs.rs links use `latest` and do not establish
the historical Lyon import revision.

For a positive current-source permission and notice basis, the official
[`lyon_geom` manifest at Lyon commit `2b484f04b017caaba7a3a6c00f523bc5237330a2`](https://github.com/nical/lyon/blob/2b484f04b017caaba7a3a6c00f523bc5237330a2/crates/geom/Cargo.toml)
identifies version 1.0.20 and declares `MIT OR Apache-2.0` (Git blob
`f87d00b64cc73714f8830172de70ce7afa65c739`). Its pinned
[`LICENSE-MIT`](https://github.com/nical/lyon/blob/2b484f04b017caaba7a3a6c00f523bc5237330a2/LICENSE-MIT)
is retained byte-for-byte as [lyon-geom-MIT.txt](../../licenses/lyon-geom-MIT.txt)
(1,080 bytes; SHA-256 `80f275e90d799911ed3830a7f242a2ef5a4ade2092fe0aa07bfb2d2cf2f2b95e`;
Git blob `e6d4b179949c58d7a4143d661ccdfecabcebcf54`). The license names
Copyright (c) 2013 Nicolas Silva. The scoped
[source attribution](../../licenses/egui-framework-SOURCE-ATTRIBUTION.txt)
preserves the epaint attribution alongside this text. This does not assert
that Lyon 1.0.20 or commit `2b484f0` was the historical import source.

## epaint cosmic-text attribution

In the locked epaint archive, `src/text/glyph_atlas.rs` states that its
subpixel binning is taken from cosmic-text's `src/glyph_cache.rs`, linking to
commit `974ddaed96b334f560b606ebe5d2ca2d2f9f23ef`. The pinned
[cosmic-text manifest](https://github.com/pop-os/cosmic-text/blob/974ddaed96b334f560b606ebe5d2ca2d2f9f23ef/Cargo.toml)
declares `MIT OR Apache-2.0`. Its [MIT text](https://github.com/pop-os/cosmic-text/blob/974ddaed96b334f560b606ebe5d2ca2d2f9f23ef/LICENSE-MIT)
is retained byte-for-byte in [cosmic-text-MIT.txt](../../licenses/cosmic-text-MIT.txt)
(1,075 bytes; SHA-256
`95557bafe728379e206f3b6d4aceeaa054d271c71d722411a6222e2dec01138c`). The
shared [source attribution](../../licenses/egui-framework-SOURCE-ATTRIBUTION.txt)
records this bounded attribution and keeps the wider cosmic-text dependency
graph out of scope. This does not assert that the pinned revision is the
historical import revision.

The selected fragment shader's Shadertoy-derived noise function remains a
separate unresolved permission/notice item. The pinned [Rerun shader source](https://github.com/rerun-io/rerun/blob/cdb1fd658f405a5bc5e2515a6f35cf78319b94fe/crates/ui_tools/re_renderer/shader/generic_skybox.wgsl)
has the same Shadertoy attribution; Rerun's [MIT text](https://github.com/rerun-io/rerun/blob/cdb1fd658f405a5bc5e2515a6f35cf78319b94fe/LICENSE-MIT)
does not by itself resolve the upstream Shadertoy permission for this material.

## Acceptance and limits

| ID | Result | Evidence |
| --- | --- | --- |
| EGui1: current package identities and selected graph | PASS | Five lock checksums match archive SHA-256; current feature-tree digest and options recorded above. |
| EGui2: archived source identity and declared package grants | PASS | Archive bytes match lock; source/asset comparisons remain separate from archive VCS metadata; each package declares `MIT OR Apache-2.0`; existing egui MIT text reused. |
| EGui3: selected embedded inputs | BLOCKED | Three referenced source assets identified and hashed; default fonts unselected. The fragment shader's Shadertoy-derived function still lacks a verified upstream permission/notice basis. |
| EGui4: copied source permission and attribution | BLOCKED | Lyon flattening and cosmic-text binning have positive current-source permission/notice bases; Lyon historical import is not established; the cosmic-text source reference is pinned but no historical import event is asserted. The selected shader's Shadertoy source remains unresolved. |
| EGui5: bounded mapping | PASS (record only) | Only the five selected crates, selected assets and identified Lyon/cosmic-text sources are mapped. The fragment shader's unresolved source is retained explicitly. |
| EGui6: required CI | NOT_RUN at this source checkpoint | Authored links, privacy and whitespace checks passed. Required CI and integration evidence are recorded in the PR/handoff; no source audit result substitutes for runtime, recipient NOTICE, installation or signing acceptance. |

This mapping does not establish historical Lyon or cosmic-text import events,
the Shadertoy shader's applicable permission/notice, final executable
membership, a complete recipient-facing NOTICE, or overall
permission, payload, R2, R4, installer, signing, or release acceptance.
The current-source mapping is not a legal-clearance statement.

Verification in this stage was limited to archive/source/asset byte and digest
checks, feature graph/source inspection, pinned license-text byte/Git-blob
checks, links, privacy and whitespace. No Cargo build/test, GUI, native API,
product or installation was run.
