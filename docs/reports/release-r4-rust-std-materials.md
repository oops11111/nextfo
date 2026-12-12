# Rust standard-library current source and notice materials

Status: **bounded source/material inventory recorded**. This is not a final
recipient NOTICE, exact executable link map, licensing clearance, or release
acceptance.

## Observed identity and installed component

The installed compiler identifies as rustc 1.99.1 (source commit
[`58cf8f9c35b355199727627d07ae34a4e2846d67`](https://github.com/rust-lang/rust/commit/58cf8f9c35b355199727627d07ae34a4e2846d67),
tree `b07b71aa0397b82d3e501541c6d1eb2b18efd16f`). The selected target is
`x86_64-pc-windows-msvc`. The [JSON record](release-r4-rust-std-current-materials.json)
contains the local channel-manifest digest, the selected component-manifest
digest, and each manifest-listed file's toolchain-relative path, byte length,
and SHA-256.

The installed `manifest-rust-std-x86_64-pc-windows-msvc` is 3,666 bytes with
SHA-256 `05d2056a86bdaa2cf64527ef18415b67ff58b858343d33ab9934a23ee989e79c`.
Its 45 `file:` entries exactly match the observed 45 rows; all listed paths
resolved under the toolchain root without reparse points, and all 45 files
matched their observed lengths and hashes (123,116,800 bytes total). This is
an installed component inventory, not the whole toolchain or the exact set
linked into a Nextfo executable.

The local rustup channel manifest is dated 2026-10-15, 1,086,673 bytes, SHA-256
`48419307eb32e389a25ac360b6bccd4d196f3c4f35ce9d67a223319eff017c6c`. It
declares the x64 MSVC rust-std archive SHA-256
`4fe09430ded40b8b3092b49f0a651178eb1f8154ef4d1f1a73f2a3595b2d956f`;
that archive was absent locally and its remote hash was not independently
verified. No archive was downloaded or installed.

The separate installed
[`COPYRIGHT-library.html`](../../licenses/rust-std-current/5647be074c8edf7339fd863055923a8fc80bc5610a8d4661ec3b767b9d392c27-COPYRIGHT-library.html)
is 1,499,465 bytes, SHA-256
`5647be074c8edf7339fd863055923a8fc80bc5610a8d4661ec3b767b9d392c27`. It is a
broad standard-library source/dependency inventory, not one of the 45
component-manifest files, not the whole toolchain, and not a selected linker
set. A pre-retention scan found no script, frame, object, embed, form,
`javascript:` URL, `src`, link/image element, CSS URL/import, event-handler, or
data-URL marker. It contains 527 literal HTTP(S) strings and 148 `href`
attributes; those hyperlinks remain in the retained source inventory. The HTML raw bytes are preserved, including 845 lines with trailing whitespace.

## Current source terms and notices

The source-material JSON records 13 pinned GitHub text responses with source
URL, revision, path, Git blob SHA-1, raw byte length, and SHA-256. All 13 body
Git blob IDs were independently recomputed and matched. Six unique raw files (1,525,430 bytes total)
were added under [`licenses/rust-std-current`](../../licenses/rust-std-current/):
Rust's MIT text, its `COPYRIGHT`, `REUSE.toml`, the complete compiler-builtins
combined license/notice text, Rust's Unicode-3.0 terms, and the installed
`COPYRIGHT-library.html`. The new raw files are:

- [Rust MIT](../../licenses/rust-std-current/b71bd43a069ca0641a9ecfe585ca7b3c53b5cc1608f8b68321168698e28b5ea1-LICENSE-MIT.txt)
- [Rust COPYRIGHT](../../licenses/rust-std-current/172020dbfd5b53a226dfde77616190a48dcff519b0bc0e6deb91a8450782c4af-COPYRIGHT.txt)
- [REUSE.toml](../../licenses/rust-std-current/9b4c672ff5029c0e075d1ff32e1d4d1e45af4164beaee0018c122961613599e0-REUSE.toml)
- [compiler-builtins combined terms](../../licenses/rust-std-current/ab6eec6caf0fa5775e411c7a8bc6a45c4ef2956b0980b157ab74fc5cd62a928b-compiler-builtins-LICENSE.txt)
- [Rust Unicode-3.0](../../licenses/rust-std-current/f5062c9a188d81dfe66b56db4182dcf9e4b17c0d9b0d311a8e20b3a1b075c443-LICENSES-Unicode-3.0.txt)
- [Installed COPYRIGHT-library inventory](../../licenses/rust-std-current/5647be074c8edf7339fd863055923a8fc80bc5610a8d4661ec3b767b9d392c27-COPYRIGHT-library.html)

The remaining complete terms are reused only where the full bytes matched:

- Rust's root Apache-2.0 text reuses
  [`LICENSE-APACHE`](../../licenses/msi-authoring/syn-3.0.10/LICENSE-APACHE).
- The complete libm combined text and its Jorge Aparicio, musl/math, and
  CORE-MATH notices reuse the exact body at
  [`libm LICENSE`](../../licenses/sidecar-selected/3823dda7cf046602f4b4e77ec8e227863dc4736037cc85bb33d9f19febe16bb7-LICENSE.txt).
- Backtrace's complete MIT and Apache-2.0 texts reuse the exact bodies at
  [`MIT`](../../licenses/msi-authoring/cfg-if-1.0.5/LICENSE-MIT) and
  [`Apache-2.0`](../../licenses/msi-authoring/fnv-1.0.7/LICENSE-APACHE).

Rust's exact Unicode-3.0 body is a newly retained source file at
[LICENSES/Unicode-3.0.txt](../../licenses/rust-std-current/f5062c9a188d81dfe66b56db4182dcf9e4b17c0d9b0d311a8e20b3a1b075c443-LICENSES-Unicode-3.0.txt),
bound to the pinned Rust source revision. The pre-existing ICU4X Unicode-3.0
text remains unchanged and valid for its own mapped scope; its ICU-specific
notice is not applied to Rust.

The source mappings keep their scopes and expressions distinct:

| Scope | Preserved current mapping |
| --- | --- |
| Rust standard-library root | `MIT OR Apache-2.0`; both complete terms and the pinned `COPYRIGHT` / `REUSE.toml` are available. No recipient-side choice or delivery is claimed. |
| compiler-builtins | `MIT AND Apache-2.0 WITH LLVM-exception AND (MIT OR Apache-2.0)`; retain the full combined text and nested notices. The exact 0.1.160 manifest at [`library/compiler-builtins/compiler-builtins/Cargo.toml`](https://github.com/rust-lang/rust/blob/58cf8f9c35b355199727627d07ae34a4e2846d67/library/compiler-builtins/compiler-builtins/Cargo.toml) is hash-referenced in the JSON. The root's optional license does not waive these conjuncts. |
| compiler-builtins libm | Retain the complete current combined text and all named attributions; do not flatten or discard its notices. |
| Backtrace | Separate `rust-lang/backtrace-rs` submodule at `d902726a1dcdc1e1c66f73d1162181b5423c645b`, with `MIT OR Apache-2.0` terms and the `REUSE.toml` Alex Crichton attribution. |
| Core Unicode | The pinned `REUSE.toml` associates `library/core/src/unicode/unicode_data.rs` with Unicode-3.0 and Copyright 1991-2024 Unicode, Inc.; the exact Rust `LICENSES/Unicode-3.0.txt` body is retained. No table generation or executable membership is asserted. |
| `std` mpmc | The pinned `REUSE.toml` records the 2019 Crossbeam Project Developers and Rust Project Developers, under `MIT OR Apache-2.0`; both complete root terms are available. No implementation source is copied. |
| Internal `windows-link` | The source-tree package is version `0.0.0`, distinct from registry `windows-link 0.2.1`. The pinned Rust `REUSE.toml` `library/**` annotation maps `MIT OR Apache-2.0`, with both full root terms retained. Its manifest and source are hash-referenced; source code is not copied. |

The broad `REUSE.toml` and `COPYRIGHT-library.html` can mention other
cross-platform or conditional source scopes. Their presence here does not
select those branches for Windows MSVC, nor does their absence prove an
executable link set. The exact selected prebuilt archive was not available for
inspection, and the observed component files do not establish their producer
provenance or selection by a particular Nextfo binary.

The new raw-material directory uses a local `.gitattributes` rule to preserve
original bytes. Existing identical bodies were referenced rather than
rewritten; source URL/revision/blob identity remains recorded for each
upstream mapping. Four pinned manifest/source bodies are hash-referenced only
because they are source-identity evidence, not notice bodies or files needed
in the material pool.

## Acceptance and limits

| ID | Result | Evidence / boundary |
| --- | --- | --- |
| ST1 — Exact source material | PASS | 13/13 upstream text bodies match their pinned Git blob IDs; new and reused body hashes/lengths are recorded. |
| ST2 — Scoped terms and notices | PASS for this bounded mapping | Root options, compiler-builtins conjunction, libm/backtrace notices, Unicode and Crossbeam source attribution are retained or byte-verified by reference. This is not legal clearance or final recipient delivery. |
| ST3 — Installed component inventory | PASS | Exact manifest member set and all 45 contained file hashes match the recorded observation; the inventory is not a link map. |
| ST4 — Existing evidence and privacy | PASS | Old candidate/crosswalk/lock records remain untouched; public record uses relative toolchain paths and contains no local absolute path or session data. |
| ST5 — Integration | NOT_RUN | Root review and required PR/post-main CI are still pending. |
| ST6 — Final payload, NOTICE, signature, VM, CRT | NOT_RUN / NOT_BOUND | This stage does not establish final source-to-binary membership, recipient notice delivery, CRT terms/deployment, signature, installer, clean-VM, R2/R4, P0/N or release acceptance. |

No Cargo inputs, product source, candidate binary, installer, or CI files were
changed. No product was built or run, and no archive was downloaded. Source
and installed-component observations are recorded here for later reconciliation
with an exact candidate and recipient payload; they do not clear any remaining
release gate.
