# R4: MSI authoring current source and notice mapping

Date: 2026-12-12 (Perth). Status: bounded current-source/material mapping for the exact Windows x64 MSI-authoring normal/build graph. This is not final recipient clearance, payload membership, or release acceptance.

The evidence approach follows the [R4 license evidence policy](../plans/release-r4-license-evidence-policy.md). The active graph is [`active-packages.json`](../../tools/msi-source-audit/active-packages.json) (SHA-256 `41c5d3323f21bb884c7bd63afba9e6ad17440c09ab2fefd9f82a995ba5469490`); the authoring lock is [`Cargo.lock`](../../tools/msi-source-audit/Cargo.lock) (SHA-256 `df31fc78179a726a3bd49d8fad327f8e66aea4ebf4ab08de41c729a1dc3df1c5`); and the retained 41-package materials index contains 83 entries totaling 403,566 bytes. The JSON crosswalk contains every row, exact identity, feature union, declared expression, selected route, materials and source-specific evidence.

## Current bounded mapping

| Package | Version | Selected features | Declared expression | Current mapped route | Status |
| --- | --- | --- | --- | --- | --- |
| `adler2` | `2.0.1` | — | `0BSD OR MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `block-buffer` | `0.10.4` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `byteorder` | `1.5.1` | default, std | `Unlicense OR MIT` | MIT | BOUNDED_REVIEWED |
| `cab` | `0.6.0` | — | `MIT` | MIT | BOUNDED_REVIEWED |
| `cfb` | `0.16.0` | — | `MIT` | MIT | BOUNDED_REVIEWED |
| `cfg-if` | `1.0.5` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `core_detect` | `1.0.0` | default | `MIT/Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `cpufeatures` | `0.2.17` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `crc32fast` | `1.5.6` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `crypto-common` | `0.1.7` | std | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `deranged` | `0.5.9` | default | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `digest` | `0.10.7` | alloc, block-buffer, core-api, default, std | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `embala-msi` | `0.17.1` | — | `MIT` | MIT | BOUNDED_REVIEWED |
| `encoding_rs` | `0.8.44` | alloc, default | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | MIT AND BSD-3-Clause | BOUNDED_REVIEWED |
| `flate2` | `1.1.11` | any_impl, miniz_oxide, rust_backend | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `fnv` | `1.0.7` | default, std | `Apache-2.0 / MIT` | MIT | BOUNDED_REVIEWED |
| `generic-array` | `0.14.7` | more_lengths | `MIT` | MIT | BOUNDED_REVIEWED |
| `lzxd` | `0.2.7` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `miniz_oxide` | `0.9.1` | default, simd, simd-adler32, with-alloc | `MIT OR Zlib OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `msi` | `0.11.1` | — | `MIT` | MIT | BOUNDED_REVIEWED |
| `multiversion_no_op` | `1.0.0` | — | `Apache-2.0 OR MIT` | MIT | BOUNDED_REVIEWED |
| `num-conv` | `0.2.2` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `powerfmt` | `0.2.1` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `proc-macro2` | `1.0.107` | default, proc-macro | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `quote` | `1.0.47` | default, proc-macro | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `rustversion` | `1.0.23` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `scopeguard` | `1.2.0` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `sha1_smol` | `1.0.1` | — | `BSD-3-Clause` | BSD-3-Clause | BOUNDED_REVIEWED |
| `sha2` | `0.10.9` | std | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `simd-adler32` | `0.3.10` | — | `MIT` | MIT | BOUNDED_REVIEWED |
| `simdutf8` | `0.1.5` | aarch64_neon, public_imp | `MIT OR Apache-2.0` | Apache-2.0 | BOUNDED_REVIEWED |
| `syn` | `3.0.10` | clone-impls, default, derive, parsing, printing, proc-macro | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `thiserror` | `2.0.21` | default, std | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `thiserror-impl` | `2.0.21` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `time` | `0.3.55` | alloc, default, std | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `time-core` | `0.1.9` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `typenum` | `1.20.1` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `unicode-ident` | `1.0.27` | — | `(MIT OR Apache-2.0) AND Unicode-3.0` | MIT AND Unicode-3.0 | BOUNDED_REVIEWED |
| `uuid` | `1.29.3` | default, sha1, std, v5 | `Apache-2.0 OR MIT` | MIT | BOUNDED_REVIEWED |
| `version_check` | `0.9.5` | — | `MIT/Apache-2.0` | MIT | BOUNDED_REVIEWED |
| `web-time` | `1.1.0` | — | `MIT OR Apache-2.0` | MIT | BOUNDED_REVIEWED |

All 41 current rows are `BOUNDED_REVIEWED` for the stated source/material scope; all 41 recipient payload and recipient notice states remain `NOT_BOUND`. Selected package OR alternatives are MIT (39), Apache-2.0 (1), and BSD-3-Clause (1); these counts do not absorb separate AND obligations. Source-level grants and conjunctive conditions remain distinct from the unchanged package metadata expressions.

## Source-specific grants and retained notices

- **simdutf8 0.1.5:** the current pinned README and `src/lib.rs` identify the simdjson/simd-json.rs origin and dual MIT/Apache terms. This mapping selects Apache-2.0 for that current-source scope and points to the exact retained [`LICENSE-Apache`](../../licenses/msi-authoring/simdutf8-0.1.5/LICENSE-Apache) text (10,173 bytes; SHA-256 `0cec06e0e55fbc3dc5cee4fca9b607f66cb8f4e4dbcf3b3c013594dd156732e9`). The existing attribution note remains linked; no historical import revision is claimed. See the [bounded source report](release-r4-simdutf8-notice-mapping.md).
- **embala-msi 0.17.1:** six current Deno-ported files retain Deno author/copyright/MIT headers. The Deno MIT source-level grant and complete [`deno-MIT.txt`](../../licenses/deno-MIT.txt) terms are mapped separately from embala’s own package MIT text. Historical import revision remains unknown; this mapping does not claim archive-byte identity for unavailable local cache. See the [Deno report](release-r4-deno-notice-mapping.md).
- **cfb 0.16.0:** the current uppercase table source statement names `icu_casemap`; the table bytes/source are mapped with the retained Unicode-3.0 source/data terms. The cfb package MIT grant remains separate. The required [`cfb-uppercase-SOURCE-ATTRIBUTION.txt`](../../licenses/cfb-uppercase-SOURCE-ATTRIBUTION.txt) preserves the table source/data attribution. Exact historical generator patch/run is unknown and is not claimed. See the [table mapping](release-r4-cfb-uppercase-notice-mapping.md).
- **flate2 1.1.11:** the selected `src/bufreader.rs` header refers to Rust `COPYRIGHT` and offers Apache-2.0 OR MIT. The Rust Project MIT file-level route and complete [`rust-project-MIT.txt`](../../licenses/rust-project-MIT.txt) body are linked independently from flate2’s package-level license materials. The separate [`flate2-Rust-BufReader-NOTICE.txt`](../../licenses/flate2-Rust-BufReader-NOTICE.txt) retains the 2013 source attribution; it is not substituted by the 2016 Rust MIT text copyright. See the [BufReader report](release-r4-flate2-notice-mapping.md).
- **sha1_smol 1.0.1:** the package expression remains BSD-3-Clause; the exact same-package [`LICENSE`](../../licenses/msi-authoring/sha1_smol-1.0.1/LICENSE) contains the BSD terms and separate complete MIT block referenced by `src/simd.rs`. The two names in `AUTHORS` and source copyright headers are preserved in [`current-source-attributions.txt`](../../licenses/msi-authoring/current-source-attributions.txt).
- **encoding_rs 0.8.44:** preserve `(Apache-2.0 OR MIT) AND BSD-3-Clause`; select MIT and retain the BSD-3-Clause/WHATWG conjunct plus package `COPYRIGHT`.
- **unicode-ident 1.0.27:** preserve `(MIT OR Apache-2.0) AND Unicode-3.0`; select MIT and retain the Unicode-3.0 conjunct.
- **core_detect:** its current README attribution to stdarch is preserved alongside package-root terms; no separate implementation authorship is inferred.

## Reuse, archive evidence, and scope limits

Exact package identity/feature comparisons found 23 UI crosswalk overlaps (17 with identical features; 6 feature deltas) and 17 sidecar crosswalk overlaps (13 identical; 4 feature deltas). Material bodies may be reused by exact hash; previous row-level permission review is reused only when the full identity and selected feature set match. The comparison details and per-row decisions are in the JSON record.

In this checkout, the graph contains 40 registry packages and one fixed Git package. Of the registry archives, 35 were locally available and matched their lock checksums; 5 were not cached. Separately, embala-msi is mapped to its fixed Git source report and is not counted as a registry archive. Of the 83 indexed root material files, 75 were directly rechecked against local package source material; 8 were unavailable from local cache. Existing fixed-source reports and archive evidence are referenced for those cases. No missing cache entry is represented as a failed checksum.

This stage did not run Cargo, build or execute third-party code, invoke an MSI authoring tool, create an installer, or perform native/system/network operations. It does not establish compiler-generated or embedded stubs, final MSI payload membership, recipient-facing NOTICE placement, exact linked runtime set, CRT deployment, signing, clean-VM behavior, P0/I2 acceptance, or overall R2/R4/release acceptance. All recipient states remain `NOT_BOUND`.

## Verification status

Verification: the existing `pwsh -NoProfile -File tools/msi-source-audit/check-material-integrity.ps1` baseline passed (exit 0; it does not validate this new crosswalk). Focused checks passed for JSON parsing, 41 identity/feature/expression joins, 140 material path/hash/length references, evidence and Markdown links, append-only prefixes, authored UTF-8/LF and whitespace; `git diff --check` passed for tracked append changes. No Cargo, product, MSI authoring, native, network, or system operation was run. The current identity and material paths are recorded in [`release-r4-msi-authoring-current-notice-mapping.json`](release-r4-msi-authoring-current-notice-mapping.json).
