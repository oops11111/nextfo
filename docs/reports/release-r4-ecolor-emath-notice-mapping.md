# R4: bounded ecolor/emath current-source notice mapping

Date: 2026-12-12 (Perth). This report maps the currently selected ecolor and
emath sources in the Windows x64 UI dependency graph. It records a bounded
current-source permission and attribution basis under the [R4 license evidence
policy](../plans/release-r4-license-evidence-policy.md). It is not a final
payload inventory, recipient NOTICE, legal clearance, or overall R2/R4/release
acceptance.

## Current selected packages and source bytes

The selected root build uses `nextfo-ui` and `nextfo-cli`, default features
disabled and no explicit root features. The recorded dependency tree selects
`ecolor` 0.37.0 with `bytemuck`, and `emath` 0.37.0 with `bytemuck`; both occur
in the UI graph, not as direct CLI dependencies. The package archives contain
more source files than the selected feature set compiles; this mapping
conservatively covers all archived Rust source files and does not claim they
are all built for the selected target.

The workspace lock used for the candidate input build has SHA-256
`9ea966396944f8d7e4e1bd75e35d5b115070b4a1eaf8275c2cb6c8c692f12200`.
`Cargo.lock` binds ecolor 0.37.0 to checksum
`31bcbef0d4263a63eb32c4834e5d711613035ce1333468e107d928923e21e6e2` and
emath 0.37.0 to checksum
`e73ce90f54750be8672c02be0743fe47530e6f251e066f0ee2869b59eb297af5`. The
cached `.crate` archives are respectively 16,234 and 34,285 bytes; each
archive SHA-256 matches its lock checksum.

Each archive's `.cargo_vcs_info.json` records revision
`7c0b40402271e8d40cda69f87cf3c2617c2e4382`, at `crates/ecolor` and
`crates/emath` respectively. This archive metadata is retained as the package
source identity. The current `0.37.0` release commit cited below supplies the shared MIT text
and an independently compared source tree. The AHEasing revision is a current
referenced-source check. Neither replaces the package VCS identity or proves
the historical AHEasing revision used by emath.

Every archived `.rs` entry was hashed and compared byte-for-byte with its
registry source-cache counterpart. The table records those checked source
members. It does not assert source entry Git blob IDs for the unavailable
package VCS revision. Root independently matched the Git blob IDs of all 25
archived `.rs` entries to `crates/ecolor/src` and `crates/emath/src` in the
egui 0.37.0 release commit `841a328ba2dd8f6996beb7189ebb7fc00e668a2a`.
This binds the selected source-file set to that version-tag tree; it does not
replace the archive's `.cargo_vcs_info.json` value or claim the full archive
metadata is identical to that tree.

| Package | Source entry | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| ecolor | `src/cint_impl.rs` | 3,936 | `b6f89b6f4283c7bebcb49c05de5a0038f4ee861d575135b568fd9a4593f2726c` |
| ecolor | `src/color32.rs` | 17,079 | `d1e7315446cbd715927a84e729084c264f2c2adb391c594bb7fe02a4fcbc6fa1` |
| ecolor | `src/hex_color_macro.rs` | 2,341 | `5a4275ed16d28510720d975eb8169d016ded9f8811c144ebc11e2cdc479de187` |
| ecolor | `src/hex_color_runtime.rs` | 8,063 | `5eece8c59b37e73af89749340c3eeea02cd12fc11b77f881aeb19991dcb631f8` |
| ecolor | `src/hsva.rs` | 6,235 | `8bbc19afbe44fd0ea33e0523fdc20510b1f343e90c7b210c0849284406297177` |
| ecolor | `src/hsva_gamma.rs` | 1,424 | `af3764f1f47379d0fe351bf0d2334cd24a1d068c1dc7ba119541b62bebed818a` |
| ecolor | `src/lib.rs` | 5,955 | `0cbf266aac4153986c686cd9685b9ba2213dd94f50705d073a6d955d1b9def31` |
| ecolor | `src/rgba.rs` | 8,798 | `8242b5c342f5f539eac26a421cda876471e9a64036d8848ba023157861d3c4df` |
| emath | `src/align.rs` | 12,716 | `1780414fe32026a7c1d238cecde52f85191e2fcaf3ae2bcbaf3a9f12bba05a9c` |
| emath | `src/easing.rs` | 4,944 | `a571f0d30f1d73d3495f4479ea6e0da7f5d44f57e1a35ae48ab39c6f21d6210d` |
| emath | `src/gui_rounding.rs` | 6,875 | `ca9bc358706eb3b15147f23ad003361a76d14bd4ba788edcbb45898c4769a523` |
| emath | `src/history.rs` | 6,758 | `23ba1fc1e26a440705e8541e558c0ad90fbc9b9199e8c0693358cd88a2ccb41e` |
| emath | `src/lib.rs` | 13,456 | `54e83d23b50bce8a290afe25e7c9b17df92a7979ff7209421879cd3faea8fc4a` |
| emath | `src/numeric.rs` | 2,668 | `16121d8cb9831c6e02f199a3e17fe11927d9aa02aec66ffad9ee2c6e3e9672eb` |
| emath | `src/ordered_float.rs` | 3,864 | `da17c199073e2afc8116e5331e802728bb733aa101b22df7bb9efe523e1bd038` |
| emath | `src/pos2.rs` | 8,216 | `13d546378488f7f7b8f915dab6ced7658455c4fd6a1cb49f303b565366c9a0e6` |
| emath | `src/range.rs` | 7,481 | `6da3ec9910e6b9752e7bc46b0ca5ef6cb25f55800aeef65578e8fa601257e8ee` |
| emath | `src/rect.rs` | 26,566 | `a4d96875c30e3095d68ea8a946dd096df97d19fe3ee34e82467a398450c64df5` |
| emath | `src/rect_align.rs` | 9,780 | `0cb4d9985f7e801fb4c84abcee60a7a16b52ef9158e64f2cb2cbb0ec727442b6` |
| emath | `src/rect_transform.rs` | 2,280 | `c9c5f8ebef147ea01b948996ffdd81678d875d1a92cee1ff4dab23a555d8a540` |
| emath | `src/rot2.rs` | 5,141 | `911a0b5659ab19c4f5c1c2d0d9084c839fabf9150e7044e0e0e7ce6d3cbe60af` |
| emath | `src/smart_aim.rs` | 8,583 | `aba185cd3a8f60e8d9aa61e8f6cab63b0afa710ad7032f52e2352fc0fed3489d` |
| emath | `src/ts_transform.rs` | 4,196 | `a8623fb33070f3d2eab5e6327c974eea7ac7cc94198ca382bfb664cf9191c6b7` |
| emath | `src/vec2.rs` | 13,753 | `ad88745edb755b80e03347e4eeba3da96cb3e82d16d1b1c179d624ed1445c7ef` |
| emath | `src/vec2b.rs` | 2,257 | `ac22f8622e7cf840751d4808ce5edd3cd3b58c5742aaf4402ccc01b02cf61fdd` |

## Positive license declarations and retained text

Both selected package archives declare `MIT OR Apache-2.0` in their normalized
Cargo manifests and show MIT/Apache license badges in their README files. The
bounded source mapping selects the MIT option for the current ecolor/emath
source scope. The full MIT text is retained in
[`licenses/egui-0.37.0-MIT.txt`](../../licenses/egui-0.37.0-MIT.txt), from the
egui 0.37.0 release commit
[`841a328`](https://github.com/emilk/egui/blob/841a328ba2dd8f6996beb7189ebb7fc00e668a2a/LICENSE-MIT).
The text is 1,092 bytes, Git blob
`673ea5f0505d6fa65c6a2b6a753c93b8e19d11b9`, SHA-256
`95ca92f5f8ea5231f1580b3a2a799e8260af3114b900e1def5355a7f44bcf60c`.
Its copyright line is preserved exactly; package authors in Cargo metadata are
recorded separately and are not converted into copyright claims.

The emath `src/easing.rs` source comment says it is derived from
[`warrenm/AHEasing` `easing.c`](https://github.com/warrenm/AHEasing/blob/82d85f7183e207bf4405d427a723a8a85406ddf4/AHEasing/easing.c).
The current referenced AHEasing source at commit
`82d85f7183e207bf4405d427a723a8a85406ddf4` has file Git blob
`9e36758646106ddbb8592035aa0daf6fc13ee260` and contains a public-domain
dedication/Unlicense disclaimer. Its complete root text is retained separately
in [`licenses/AHEasing-UNLICENSE.txt`](../../licenses/AHEasing-UNLICENSE.txt)
from [that revision's `UNLICENSE`](https://github.com/warrenm/AHEasing/blob/82d85f7183e207bf4405d427a723a8a85406ddf4/UNLICENSE); it is 1,210 bytes, Git blob
`3c577b03e4bdf5bb5419c424394cb9b502a8ed62`, SHA-256
`f0510d3b9d1223c45e8fdd2b49270ec8734fff491c7f7d1b948ee70162e1ceff`.
The source attribution and this current-reference boundary are recorded in
[`licenses/egui-ecolor-emath-SOURCE-ATTRIBUTION.txt`](../../licenses/egui-ecolor-emath-SOURCE-ATTRIBUTION.txt).

The current Rust and C sources have structural overlap in easing function
families, but this comparison does not establish which AHEasing revision was
historically used or that individual formulas are identical. The current
reference is included to preserve the explicit source statement and its
available permission text, not to replace the archive VCS identity.

## Verification and limits

The lock checksums, registry archive bytes, package VCS metadata and all 25
archived source entries were checked together; every source entry matched the
local registry cache byte-for-byte. The two full license texts were fetched at
their stated fixed revisions, retained without editing, and checked by byte
length, SHA-256 and Git blob. No standalone LICENSE/NOTICE/COPYRIGHT file is
present in either selected package archive. The active source coverage entry
is additive; no existing 83-material MSI index or package file was changed.

This closes only the bounded current-source permission/attribution mapping for
ecolor and emath, subject to Root review. It does not claim the exact
historical AHEasing import revision, all dependencies in the UI graph, final
binary/installer membership, a complete recipient NOTICE, or overall R2/R4 or
release acceptance. Remaining package and payload notice work remains open.
