# R4: bounded simdutf8 current-source notice mapping

Date: 2026-12-11 (Perth). This maps the currently selected simdutf8 source
scope and its direct license/origin statements. It does not assert a historical
simd-json or simdjson import revision, final payload membership, recipient
notice delivery, or complete R4/release clearance.

This bounded review applies the [R4 license evidence policy](../plans/release-r4-license-evidence-policy.md).
The absence of a historical import SHA is not the basis for a HOLD where the
current source makes positive license and origin statements; this report does
not infer unobserved historical facts from candidate upstream commits.

## Current selected package and source scope

The current active graph selects registry package `simdutf8` 0.1.5 from
`registry+https://github.com/rust-lang/crates.io-index`, checksum
`e3a9fe34e3e7a50316060351f37187a3f546bce95496156754b601a5fa71b76e`, features
`aarch64_neon` and `public_imp` (not `std`). The package archive review binds
its VCS revision to
[`87ee8d9d`](https://github.com/rusticstuff/simdutf8/tree/87ee8d9d20b849eae1974a82b248ee6fe7491bcc).
The README Git blob is `f8ccf828274cf0798489b1efcb2997c258268b75`; the
[manifest](https://github.com/rusticstuff/simdutf8/blob/87ee8d9d20b849eae1974a82b248ee6fe7491bcc/Cargo.toml)
Git blob is `dcf51728ca2f186dcb970d9641a1d8de8a0d3881`. The archive README
digest and selected package evidence remain in the [fourth source audit
batch](release-r4-source-audit-batch-4.md).

The source inventory below covers all 13 Rust source files in the pinned
package, conservatively including architecture-gated implementations. It does
not claim that all architectures are built or run by the Windows x64 product.
No per-file copyright, license, NOTICE, or third-party attribution markers
were found in these 13 files. `basic.rs` and `compat.rs` refer to Rust string
APIs; the fallback uses `core::str::from_utf8`. These are API/use references,
not an explicit statement that Rust standard-library source was copied.

| Current source path | Git blob |
| --- | --- |
| `src/lib.rs` | `77fbc4fda6fd0ce3b937581450956be741f00fd7` |
| `src/basic.rs` | `5df42a5088d2bed8d86199a5f2cfae930d269c99` |
| `src/compat.rs` | `1a42190a57445be6fd91eeea0e76a155497ae6e2` |
| `src/implementation/mod.rs` | `242b46b30d0cf73b62dcb21d1638c477868924e2` |
| `src/implementation/algorithm.rs` | `cced24722f8606b5dcf08e8562fe1b16380c6e1e` |
| `src/implementation/helpers.rs` | `f29ed789f4853a5ae2d44c7f1891c13b39d3ff3e` |
| `src/implementation/x86/mod.rs` | `199549567e4352e82b4045fadcc9020c81489952` |
| `src/implementation/x86/avx2.rs` | `14483efdac891794477f9f9f269ce03e8315a79a` |
| `src/implementation/x86/sse42.rs` | `90ee3733605a3af5f775a5f7e2992afd2c3ad4b1` |
| `src/implementation/aarch64/mod.rs` | `b8a1d724557ccb6a19f2a56138a4471c577d260a` |
| `src/implementation/aarch64/neon.rs` | `c13a9600f8bee16842bce39e1ea316b7c7de4c46` |
| `src/implementation/wasm32/mod.rs` | `5462173d7f8f23172acb4d406cc2daa63bb8688e` |
| `src/implementation/wasm32/simd128.rs` | `fcc3b645c662239245c010861c99d82b6521c3f7` |

`src/implementation/utf8check.rs` is not a source path at this pinned
revision. The pinned `src/lib.rs` and its module declarations were used to
establish the inventory above.

## Positive current-source statements and retained materials

The pinned README states that the current code is dual-licensed under MIT and
Apache-2.0; says it is based on code distributed with simd-json.rs and that
Rust port is dual-licensed under the same terms; and says simdjson itself is
Apache-2.0. The pinned `src/lib.rs` repeats the simdjson and simd-json.rs
origin statement. The README also thanks the simdjson authors, names Daniel
Lemire, and thanks the Rust-port authors collectively. These statements are
preserved verbatim in
[`licenses/simdutf8-SOURCE-ATTRIBUTION.txt`](../../licenses/simdutf8-SOURCE-ATTRIBUTION.txt).

For this bounded current-source mapping, the Apache-2.0 option declared by the
current README is the permission basis, consistent with the README's explicit
simdjson Apache-2.0 origin statement. The README's dual grant is retained
verbatim; this does not choose a license route for the whole product or erase
the MIT option. `Cargo.toml` lists Hans Kratz as package author and declares
`MIT OR Apache-2.0`; this is recorded as package metadata, not converted into
an invented copyright holder or year.

The exact Apache-2.0 text from the pinned
[`LICENSE-Apache`](https://github.com/rusticstuff/simdutf8/blob/87ee8d9d20b849eae1974a82b248ee6fe7491bcc/LICENSE-Apache)
is already retained at
[`licenses/msi-authoring/simdutf8-0.1.5/LICENSE-Apache`](../../licenses/msi-authoring/simdutf8-0.1.5/LICENSE-Apache)
has SHA-256 `0cec06e0e55fbc3dc5cee4fca9b607f66cb8f4e4dbcf3b3c013594dd156732e9`
and source Git blob `4947287f7b5ccb5d1e8b7b2d3aa5d89f322c160d`. The existing
MIT text from the pinned
[`LICENSE-MIT`](https://github.com/rusticstuff/simdutf8/blob/87ee8d9d20b849eae1974a82b248ee6fe7491bcc/LICENSE-MIT)
remains preserved separately at
[`licenses/msi-authoring/simdutf8-0.1.5/LICENSE-MIT`](../../licenses/msi-authoring/simdutf8-0.1.5/LICENSE-MIT)
(SHA-256 `1847e0e0698142ed4347c1441a9fa81c8fbddd44b1d8bbcd5e3647f991759d7f`,
source Git blob `6802bc4b80c0f8df1413d55b16267c0969e352c9`). The MIT text has
no copyright-holder line; that observed fact is not treated as incompatibility
or as permission to invent a holder. The pinned package has no root
`AUTHORS`, `COPYRIGHT`, or `NOTICE` file. This observation does not assert
that no notice existed in an unknown historical upstream revision.

## Bounded result and remaining gates

The current package's README and library source directly declare the license
and origin scope for the current code. Together with the complete 13-file
source inventory, retained verbatim acknowledgments, package metadata, and
the exact existing Apache-2.0 text, this closes the bounded current-source
permission/attribution subgate under the evidence policy, subject to Root
review. The historical import revision remains unknown and nonblocking for
this subgate; candidate simd-json/simdjson commits are not treated as the
actual import.

This mapping does not prove a historical source path, decide notice placement
in a recipient-facing installer, bind generated or packaged payload bytes,
or clear other dependencies. The cfb/ICU lineage, final payload and recipient
notices, and broader R2/R4/release gates remain open.

## Acceptance and verification

| ID | Check | Result / evidence |
| --- | --- | --- |
| S1 | Selected package identity and source scope | PASS: package checksum/features are bound to the active graph; 13 pinned source-file blobs are listed. |
| S2 | Current permission/origin statements | PASS: README and `src/lib.rs` declarations are retained and attributed to the current source revision. |
| S3 | License and attribution materials | PASS: exact existing Apache text is linked; existing MIT text remains separate; README acknowledgments are preserved without invented copyright. |
| S4 | Scope limits | PASS: no historical import, whole-product license choice, final payload, or recipient notice is claimed. |

Documentation/material checks: package and source identities were cross-checked
against the active graph and existing batch report; all 13 source paths were
read at the fixed revision; links, privacy, and authored-file whitespace were
checked. No Cargo, package, product, MSI, native, or runtime execution was
performed.
