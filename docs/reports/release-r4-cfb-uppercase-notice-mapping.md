# R4: bounded cfb uppercase table source and Unicode notice mapping

Date: 2026-12-11 (Perth). This maps the current selected cfb source table to
its retained source-origin statement, cfb package license, and associated
Unicode-3.0 notice. It does not prove historical generator inputs or final
recipient-facing payload notices.

This bounded review follows the [R4 license evidence policy](../plans/release-r4-license-evidence-policy.md).
The exact historical generator lock, ICU patch/data release, and Rust Unicode
behavior remain unknown. Their absence alone does not block this current-source
permission/notice mapping; this report does not claim those historical facts.

## Current selected package and table

The [current active graph](../../tools/msi-source-audit/active-packages.json)
selects cfb 0.16.0 from
`registry+https://github.com/rust-lang/crates.io-index`, checksum
`fef29b910ef2b9dbecc60168d1568d643c633b0518af970c17e83bd5f6e2c94f`, with no
features selected. Its fixed published VCS source is
[`70992603`](https://github.com/mdsteele/rust-cfb/tree/70992603d1c8fe34098e078ae139f68e6b69d0e9).
At that revision, `src/internal/uppercase.txt` is 2,092 bytes, SHA-256
`80cf923668b40ea692322624619b47d778075cef526fa6904f0e347a5afbd9e8`, Git
blob `6f91c67c658cede3d2146f24ca5e7f93196e1380`. Its `src/internal/path.rs`
blob is `510f127056ba0047e40cedd44f7706d42de46ad8`. The existing
[archive/table binding report](release-r4-data-lineage-followup.md) preserves
the package archive and table evidence.

The source comment says the exceptional uppercase characters were extracted
from the `icu_casemap` library and the code includes `uppercase.txt`. This is
a current origin declaration, not a record of the exact generation run. The
earlier table-generation code compares ICU simple-uppercase behavior with
Rust `char::to_uppercase`; it was not executed in this stage. The Rust API
reference is not, by itself, evidence that Rust standard-library source was
copied into the table.

## Permission and notice material mapping

The current cfb package's root MIT material remains separately preserved at
[`licenses/msi-authoring/cfb-0.16.0/LICENSE`](../../licenses/msi-authoring/cfb-0.16.0/LICENSE)
(1,074 bytes; SHA-256
`ebaac853b53fec0ed475796f533ce676912a4df9ad9d8a621fa76d5060591e10`; Git
blob `ae6bf8d9fc384a69ea8a595b2b0854c180657b60`). It applies to the package's
own license scope and is not used to replace the generated table's upstream
notice.

The source identifies `icu_casemap` as the table origin. The initial table-
generation source manifest declared the range `icu_casemap = "1.5"`; this is
not a dependency claim about the current selected cfb 0.16.0 package. Fixed
1.5.0 and 1.5.1 material reviews recorded Unicode-3.0 licensing. The fixed
ICU4X [`LICENSE` at 1.5.0](https://github.com/unicode-org/icu4x/blob/599f3366f901eb0cc0af9de6c9de99998734bb8a/LICENSE)
and [`LICENSE` at 1.5.1](https://github.com/unicode-org/icu4x/blob/044c9659f217ad1e197fb778701829e4f597646c/LICENSE)
text objects have the same Git blob,
`c9be6012c53792604f970ffa54350c31fcbd4b3f`. This comparison supports the
notice text associated with the known 1.5 source family; it does not identify
which patch or data package was used for this table.

The exact full Unicode-3.0 text is preserved in
[`licenses/icu4x-Unicode-3.0.txt`](../../licenses/icu4x-Unicode-3.0.txt):
2,195 UTF-8 bytes, SHA-256
`f367c1b8e1aa262435251e442901da4607b4650e0e63a026f5044473ecfb90f2`, source
Git blob `c9be6012c53792604f970ffa54350c31fcbd4b3f` from the fixed ICU4X
[`LICENSE`](https://github.com/unicode-org/icu4x/blob/044c9659f217ad1e197fb778701829e4f597646c/LICENSE)
retrieval revision. It retains the Unicode Inc. 2020–2024 notice and the
final ICU4C/ICU4J IBM 1995–2016 attribution. This revision establishes the
retrieved notice text, not the historical generator or data input.

The narrow [source-attribution note](../../licenses/cfb-uppercase-SOURCE-ATTRIBUTION.txt)
preserves the current `icu_casemap` origin statement and associates the full
Unicode notice with this bounded table scope. It does not claim that either
candidate 1.5 patch was actually used. Notice placement in the final recipient
package remains unverified.

## Bounded result and remaining gates

The current selected package identity, table bytes, source path/comment, cfb
MIT material, and full Unicode-3.0 notice are bound above. Under the evidence
policy, this closes the bounded current-source permission/notice mapping,
subject to Root review, without requiring an exact historical generator lock.
No source or table bytes were regenerated or changed.

This mapping does not identify the actual ICU patch/data release, CLDR version,
or Rust toolchain used for generation; it does not establish payload inclusion
or recipient notice delivery. Other package materials and the R2/R4/release
gates remain independent.

## Acceptance and verification

| ID | Check | Result / evidence |
| --- | --- | --- |
| C1 | Selected cfb identity and table/source blobs | PASS: active package identity/features and fixed 0.16.0 table/source blobs are recorded. |
| C2 | Origin and material scopes | PASS: current ICU origin declaration, cfb MIT material, and Unicode-3.0 full text are separately linked. |
| C3 | Exact Unicode notice bytes | PASS: copied full fixed-source text; byte length, SHA-256, and Git blob are checked. |
| C4 | Historical limits | PASS: exact ICU patch/data/Rust generator inputs remain unknown; no regeneration or history claim is made. |
| C5 | Distribution scope | NOT_RUN: final payload membership and recipient-facing notice delivery remain open. |

Documentation/material checks cover file bytes and Git blob, package/source
identity, internal links, privacy, and authored-file whitespace. No Cargo,
package, product, MSI, generator, native, or runtime execution was performed.
