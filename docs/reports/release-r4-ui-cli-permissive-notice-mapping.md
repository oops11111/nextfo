# R4: bounded UI/CLI permissive source and notice mapping

Date: 2026-12-12 (Perth). Status: this report records bounded current-source
permission and attribution mappings for 142 selected UI/CLI package identities.
The crosswalk remains `PARTIAL` because `egui_glow` has an unresolved selected
shader permission. No package is bound to the candidate executables or final
recipient payload by this report.

## Scope and identity

The scope is the existing Windows x64 `nextfo-ui` and `nextfo-cli`
normal/build graph. It is the 142-row remainder of the current
[selected-material crosswalk](release-r4-ui-cli-selected-material-crosswalk.json),
after its earlier 33 bounded rows and one open `egui_glow` row. The current
graph revision is later than the unsigned candidate source revision; the
crosswalk records both and confirms the root/workspace manifests, lock,
`.cargo` configuration, and toolchain inputs match. This report does not
rebuild the candidate or infer that selected source members are present in
either executable.

For each of the 142 exact name/version/source/checksum identities, the
crosswalk retains the selected feature union, original Cargo license
expression, verified archive identity, root-named archive materials, the
selected license option, and this report reference. The original `license`
metadata is not rewritten. All 142 rows had matching full root license text
available by exact archive-member hash. That paired source package grant and
full text is the bounded package-level basis; identified additional source
notices are mapped below. This is a current-source permission/notice review,
not an exhaustive legal opinion or a claim that every source line was
individually audited.

## Selected license options

The row-level choice is recorded in `selected_license_option`; the existing
Cargo expression remains verbatim, including all OR alternatives. The 142
choices are:

| Selected option | Rows | Treatment |
| --- | ---: | --- |
| MIT | 131 | Select the MIT alternative where the exact package expression and retained full text allow it. |
| Apache-2.0 | 7 | Select Apache for Apache-only rows and the stated Apache alternative. |
| BSD-3-Clause | 2 | Select the matching BSD-3-Clause option for `moxcms` and `pxfm`; retain the complete source text. |
| ISC | 1 | `libloading`; its exact ISC text is retained. |
| Zlib | 1 | `foldhash`; its exact Zlib text is retained. |

The two `BSD-3-Clause OR Apache-2.0` packages retain both original choices and
select BSD-3-Clause for this bounded source map. Three-option declarations
retain every original term; a selected option does not remove alternatives
from the archived metadata. `egui_glow` remains `OPEN` and is not counted here.

## Additional source notices and selected-feature boundaries

| Package and source member | Current-source finding and mapped material |
| --- | --- |
| `cursor-icon` 1.2.0 `src/lib.rs` | The source identifies CSS Basic User Interface Module Level 3 cursor names/documentation and Copyright © 2018 W3C. The new [source attribution note](../../licenses/ui-cli-current-source-attributions.txt) preserves the full W3C license and the source-provided 2023 short notice. The package route selects MIT; the W3C terms remain separate. |
| `winit` 0.30.13 `src/keyboard.rs` | The source identifies UI Events key/code values and Copyright © 2017 W3C. The attribution note preserves the full W3C license and the distinct source-provided 2021 short notice. The package route is Apache-2.0; the W3C terms remain separate. |
| `read-fonts` 0.41.0 `data/glyphlist.txt` | The archive member identifies Adobe Glyph List 2.0 and carries Copyright 2002–2019 Adobe plus BSD-3-Clause-style redistribution conditions and disclaimer. Those terms are reproduced in the attribution note. This maps the source data notice; it does not assert the data is embedded in a candidate executable. |
| `unicode-general-category` 1.1.0 `src/tables.rs` | The source declares generated Unicode 16.0.0 category tables and names the UCD 16 generator input. The package selects Apache-2.0. Its associated full Unicode V3 text is retained at [`licenses/ui-cli-selected/e7a93b…-LICENSE-UNICODE`](../../licenses/ui-cli-selected/e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96-LICENSE-UNICODE) (1,995 bytes; SHA-256 `e7a93b009565cfce55919a381437ac4db883e9da2126fa28b91d12732bc53d96`). Unicode’s official [Unicode 16 UCD ReadMe](https://www.unicode.org/Public/16.0.0/ucd/ReadMe.txt) records the data version and copyright, and the official [Unicode License](https://www.unicode.org/license.txt) states the applicable current data/software terms. |
| `harfrust` 0.12.0 `src/hb/ucd_table.rs` and `src/hb/unicode_emoji_table.rs` | The first source header identifies Unicode 17.0.0; the second identifies emoji-data dated 2025-07-25 and Copyright © 2025 Unicode. The associated full Unicode V3 text above is retained separately from the package MIT text. The official [Unicode 17 UCD ReadMe](https://www.unicode.org/Public/17.0.0/ucd/ReadMe.txt) and Unicode License support the current data-scope mapping. No table-generation run is claimed. |
| `unicode-segmentation` 1.13.3 `src/tables.rs` | The generated Unicode 17 table retains Copyright 2012–2018 The Rust Project Developers and the source’s MIT OR Apache-2.0 notice. The selected MIT text, Rust `COPYRIGHT`, and Unicode V3 data text remain distinct materials. |
| `clap_builder` 4.6.10 `src/parser/matches/arg_matches.rs` | The selected MIT route is accompanied by the source’s vec_map adaptation statement and Copyright 2015 The Rust Project Developers. The full MIT text and Rust `COPYRIGHT` are retained. |
| `clap_derive` 4.6.9 `src/item.rs` | The selected MIT route preserves the source’s StructOpt-derived statement and Copyright 2018 Guillaume Pinot, Kevin Knapp, and Ana Hobden. The source states the same MIT/Apache choice as the package. |
| `image` 0.25.10 `src/traits.rs` | The selected `png` feature profile has a source comment identifying a deprecated standard-library trait copied under MIT. The JPEG module and its IJG-derived transform source are gated by the unselected `jpeg` feature. The exact selected feature union is kept in the crosswalk. |
| `png` 0.18.1 `src/filter/paeth.rs` | The source identifies an stb-derived Paeth function and describes its source as public domain, with a fixed source URL. The package selects MIT. Its separate portable SIMD source is gated by `unstable`, which is absent from the selected feature union. |
| `serde_json` 1.0.154 `src/lib.rs` | The `lexical` module is gated by `float_roundtrip`; the selected feature union is `default,std`, so the lexical implementation is not part of this profile. No lexical source material is added for this unselected branch. |
| `utf8_iter` 1.1.0 `src/basic.rs` | The source retains Copyright Mozilla Foundation and an Apache-2.0 OR MIT notice. This mapping selects MIT and preserves the source attribution. |
| `muda` 0.22.0 `src/icon.rs`, `src/platform_impl/windows/icon.rs`, and `src/platform_impl/windows/util.rs` | The selected Windows paths retain Tauri copyright and Apache-2.0 OR MIT SPDX lines, plus explicit winit/windows-core source references. This mapping selects Apache-2.0, supported by the exact winit pinned license text (same Git blob as the retained winit license) and the retained windows-core Apache text. The package's original dual-license metadata is unchanged; non-Windows modules are excluded. |
| `vello_cpu` 0.2.0 `src/fine/common/rounded_blurred_rect.rs` and `src/fine/highp/blend.rs` | The blurrr adaptation comment is mapped to the current upstream Raph Levien project declaration and its complete 2020 MIT text. The tiny-skia adaptation comment is mapped to tiny-skia's complete BSD-3-Clause license text, including both upstream copyright lines. Vello's own file-level Apache-2.0 OR MIT headers remain separately preserved. The Sourcehut target was not readable during this review; the current creator-owned project declaration is used without claiming the exact historical imported revision or byte identity. These comments do not add either project as a selected dependency or claim binary membership. |

For the two Vello supplemental source licenses, the exact current texts are
retained at [`licenses/blurrr-MIT.txt`](../../licenses/blurrr-MIT.txt) and
[`licenses/tiny-skia-BSD-3-Clause.txt`](../../licenses/tiny-skia-BSD-3-Clause.txt).
The tiny-skia text was read from its official project license (Git blob
`d7982d2f083cc77d5380082bac99b9f0e1e87f15`, 1,564 bytes, SHA-256
`6d41e05f1d54fe726997cb0334ec539f1dff50600b1d5d90462ec2b392770ced`). The
blurrr README/Cargo declarations and MIT text are from its current official
project; this source mapping does not claim the exact revision used by Vello.

The 20 source members listed in the crosswalk’s
`license_attribution_member_checks` were read from their exact `.crate`
archives and matched the local cached source bytes by length and SHA-256. The
additional feature-gate observations above are limited to the selected graph;
unselected JPEG and portable SIMD branches are not treated as selected
materials.

Other current package scopes use their exact archived package grant and
matching full root text. This includes the Rust Project source headers whose
associated `COPYRIGHT` is in the retained materials, and explicit BSD-3-Clause
source headers in the two selected image-processing crates. Source comments
mentioning specifications, test-only examples, benchmarks, non-selected
platform files, or unrelated input types were not treated as copied selected
assets without a source indication of copied material.

## Result and limits

The crosswalk now records 175 `BOUNDED_REVIEWED`, zero `PARTIAL`, one `OPEN`,
and zero `NOT_REVIEWED` rows. This report accounts only for the 142 previously
unreviewed identities. The existing egui framework mapping remains partial
because the selected `egui_glow` fragment shader’s permission is unresolved;
that status does not flow to the other package rows.

All 176 `recipient_payload_status` values remain `NOT_BOUND`. This work does
not determine which source members are in either unsigned executable, create a
final recipient NOTICE, bind licenses to the complete installer payload,
clear the shader, validate signatures, install the product, or pass overall
R2/R4 release gates. The out-of-tree sidecar/TUN graph, font materials, and
MSI-authoring graph retain their separate scopes.

## Verification record

The JSON was parsed and checked for 176 unchanged package identities, exact
selected feature and Cargo expression preservation, 142 selected license
options with matching archived full-text paths, status counts, and `NOT_BOUND`
recipient values. Twenty-one specifically cited source members were verified
against their archive bytes, including one separately inspected but
feature-excluded PNG SIMD source; 20 applicable attribution members are
recorded in the crosswalk. The W3C and Adobe attribution note was compared
with the corresponding archive notice text. Markdown links, privacy checks,
and authored-file whitespace checks were performed after the final edit.
No Cargo tests, product build, executable, installer, or native/system
operation was run for this documentation/material-only stage.
