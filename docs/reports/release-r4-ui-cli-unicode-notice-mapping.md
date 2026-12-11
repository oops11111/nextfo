# R4: bounded current Unicode source and notice mapping

Date: 2026-12-12 (Perth). Status: this report maps the bounded current source,
data, permission, and notice scope for 20 selected UI/CLI package identities.
It is not a final recipient NOTICE, executable membership record, complete
third-party permission determination for the 176-package graph, or overall
R2/R4/release acceptance.

## Inputs and identity boundary

The scope is the Windows x64 `nextfo-ui` + `nextfo-cli` normal/build graph,
with default features disabled and no explicit root features. The recorded
graph is a later observation than the candidate source build; the root/workspace
manifests, lock, `.cargo` configuration, and toolchain inputs match between
those source revisions. This stage did not rebuild the candidate. The current
crosswalk binds each package name/version/source/checksum and selected feature
set to Cargo.lock and the matching `.crate` archive. A separate archive review
verified the 20 archives against the lock and compared 703 regular archive
members byte-for-byte with their local source-cache counterparts. This is
source identity evidence, not a historical generator receipt.

This review covers only the 20 rows listed below. It does not cover the
out-of-tree sidecar/TUN graph, MSI authoring graph, unselected features,
recipient payload, final NOTICE placement, or whether a specific source byte
is present in the candidate executable. Every package's
`recipient_payload_status` remains `NOT_BOUND`.

## Current source, grant, and notice matrix

The authoritative package identity, exact Cargo license expression, selected
features, archive checksum, root materials, and checked source member lengths
and hashes are in the [176-row crosswalk](release-r4-ui-cli-selected-material-crosswalk.json).
Each package row now records the evidence report and the current source members
reviewed. The exact source archive identities are unchanged.

| Package | Selected features | Bounded source/data scope and notice basis |
| --- | --- | --- |
| `icu_collections` 2.4.0 | none | Collection source; exact Unicode-3.0 text. README describes CodePointTrie as a view of ICU4C-exported data, not copied ICU4C implementation. |
| `icu_locale_core` 2.4.0 | `zerovec` | Locale identifier APIs; exact Unicode-3.0 text. |
| `icu_normalizer_data` 2.4.0 | none | Archive README/source identify generated CLDR 49.0.0 / Unicode 18.0.0 data; exact Unicode-3.0 text. No generation rerun. |
| `icu_normalizer` 2.4.0 | `compiled_data` | Normalization API with the separately selected normalizer-data package; exact Unicode-3.0 text. |
| `icu_properties_data` 2.4.0 | none | Archive README/source identify generated CLDR 49.0.0 / Unicode 18.0.0 data; exact Unicode-3.0 text. No generation rerun. |
| `icu_properties` 2.4.0 | `compiled_data` | Property API/data scope; `data/prop_numbers.txt` has an additional 2026-and-later Unicode header, retained separately from the package Unicode text. |
| `icu_provider` 2.4.0 | `baked` | Unicode-3.0 package text plus selected `fxhash_32` segment adapted from rustc-hash; retain the 2015 Rust Project Developers header and select its Apache-2.0 option with the existing full Apache text. |
| `litemap` 0.8.3 | none | Unicode data-structure support source; exact Unicode-3.0 text. |
| `potential_utf` 0.1.6 | `zerovec` | Unicode string representation source; exact Unicode-3.0 text. |
| `tinystr` 0.8.5 | `zerovec` | Selected string source; exact Unicode-3.0 text. Test/benchmark-only adaptation comments are outside this normal/build source scope. |
| `writeable` 0.6.4 | none | Formatting support source; exact Unicode-3.0 text. |
| `yoke-derive` 0.8.4 | none | Selected derive source; exact Unicode-3.0 text. |
| `yoke` 0.8.4 | `derive`, `zerofrom` | Selected borrowed-data source and features; exact Unicode-3.0 text. |
| `zerofrom-derive` 0.1.8 | none | Selected derive source; exact Unicode-3.0 text. |
| `zerofrom` 0.1.8 | `derive` | Selected borrowed-data source and feature; exact Unicode-3.0 text. |
| `zerotrie` 0.2.5 | `yoke`, `zerofrom` | Selected trie source and features; exact Unicode-3.0 text. |
| `zerovec-derive` 0.11.7 | none | Selected derive source; exact Unicode-3.0 text. |
| `zerovec` 0.11.9 | `derive`, `yoke` | Selected zero-copy collection source and features; exact Unicode-3.0 text. |
| `unicode-ident` 1.0.27 | none | README identifies UCD 18.0.0 generated tables. Select MIT for code plus the separate Unicode-3.0 condition; preserve this archive's 1991–2023 Unicode notice. Historical generation is not claimed. |
| `unicode-properties` 0.1.5 | `emoji` | Selected emoji tables. Select MIT for code plus the separate Unicode-3.0 condition; preserve package COPYRIGHT and its distinct 1991–2026 Unicode notice. |

The current Cargo expressions remain unchanged. In particular, both table
packages retain `(MIT OR Apache-2.0) AND Unicode-3.0` in the crosswalk; the
bounded mapping selects the MIT branch for code and retains the separate
Unicode-3.0 requirement. The two package Unicode texts are distinct and are
not replaced by generic ICU4X text. The 18 direct Unicode-3.0 package rows
retain their exact archive `LICENSE` text at
[`licenses/icu4x-Unicode-3.0.txt`](../../licenses/icu4x-Unicode-3.0.txt),
2,195 bytes, SHA-256
`f367c1b8e1aa262435251e442901da4607b4650e0e63a026f5044473ecfb90f2`. Its
2020–2024 wording is kept as-is; the `icu_properties` data file's 2026-and-later
header remains a separate attribution in
[`licenses/unicode-current-source-attributions.txt`](../../licenses/unicode-current-source-attributions.txt).

The `icu_provider` source header states that `fxhash_32` is adapted from
`rustc-hash`, attributes Copyright 2015 The Rust Project Developers, and gives
an Apache-2.0 OR MIT choice. This mapping selects Apache-2.0 for that bounded
segment and associates the existing full
[Apache-2.0 text](../../licenses/msi-authoring/unicode-ident-1.0.27/LICENSE-APACHE)
(9,723 bytes, SHA-256
`62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a`). The
source attribution and its license choice are preserved in the narrow note
above. The header's reference to a Rust `COPYRIGHT` file is not treated as a
claim about unrelated Rust components; no exact historical rustc-hash revision
is inferred.

## Source/data review details

`icu_normalizer_data` and `icu_properties_data` identify CLDR 49.0.0 and Unicode
18.0.0 in both README and `src/lib.rs`. This report binds those current archive
statements to their two separate package identities and shared Unicode-3.0
text, but does not assert generator inputs beyond those statements or claim a
generation run. `icu_normalizer` and `icu_properties` select `compiled_data`,
while the data crates are distinct selected graph identities. `icu_provider`
selects `baked`. These feature selections remain separate in the crosswalk.

The two Unicode table archives were reviewed with their README, source tables,
source headers, and exact package materials. `unicode-ident` documents the UCD
18.0.0 table scope and its code/data license distinction. `unicode-properties`
selects `emoji` and retains its Rust Project Developers 2012–2015 COPYRIGHT,
its own MIT text, and its own Unicode-3.0 text. The raw hashes/lengths are in
the crosswalk; no text was normalized or replaced.

The narrow attribution note records only source notices, not code. The full
archive/source scope comparison found no additional current package-specific
third-party notice requirement among these 20 identities beyond the source
attributions recorded above and the exact package Unicode texts. That finding
is bounded to this current archive review; it is not a universal source or
license guarantee.

## Crosswalk status and verification

All 20 rows now have `BOUNDED_REVIEWED` current-source permission/notice status:
31 bounded, 2 partial (`gl_generator`, `khronos_api`), 1 open (`egui_glow`),
and 142 not reviewed. These counts leave the unrelated shader and OpenGL rows
unchanged. All 176 recipient payload fields remain `NOT_BOUND`; a complete
recipient-facing NOTICE, binary membership, signing, installation, and overall
R2/R4/release acceptance remain unestablished.

The bounded review used the exact source/feature rows in the crosswalk, current
archive README/manifest/source/data statements, and the associated exact
license/attribution materials. Package identities, lock checksums, selected
features, material bytes, and the original AND/OR expressions were preserved.
The crosswalk JSON was parsed and checked for 176 identities, exactly 20 U-stage
rows, status totals and unchanged `NOT_BOUND` recipients. The 20 archives and
703 archive members had a separate byte-for-byte archive/cache verification.
No Cargo command, build, test, data generation, product executable, network
operation, native API, MSI, or installer operation was run for this stage.

This bounded mapping does not establish historical import/generator revisions,
final executable membership, recipient notice destinations, or rights for
unreviewed packages and other dependency graphs. The overall R4/UI-CLI graph
and final payload remain incomplete.
