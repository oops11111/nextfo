# R4b: CLI/setup locked-source material facts

Date: 2026-12-06 (Perth). Base main `fd6a52bb5bb141624bcc86cbefac245fca7b8793`; embala `a9da33563504e8b9848b8159d95e817aa5cb18d5`. R2/R4 HOLD; no legal clearance, final NOTICE, stub or release acceptance.

## Stage contract

Dependencies: merged [R4 graph workflow](release-r4-cli-actions-graph.md), run `47608312794`, artifact `15970725706` (published digest `38cb2f9994671e8b8289d073092429f59288ed6daa121e3ebc4d70e977506f7d`) and upstream lock SHA-256 `bbe084eeea018f82c9006f48248bdeee344a35c94bab47807c23ed49066e2ed1`. Scope is Windows x64 CLI/setup/runtime normal/build production union and separately identified dev-only packages. Deliverables are a bounded [source/material table](release-r4-cli-source-material-facts.json) and this explanation, not redistribution material. Validation requires exact source/archive identity, manifest declarations and actual material scope. Confirmed incompatible source or unavailable actual licensing evidence stops submission; MPL metadata alone is not an incompatibility decision. Root reviews candidate evidence before any commit/PR, then required CI governs merge.

No package code, Cargo/build/test/build.rs/generator, stub/MSI/installer, system or runtime action was executed. Source archives were read as gzip tar in memory, never extracted or run; downloaded originals remain private audit inputs.

## Coverage and identity

Connector job-text logs independently reproduce root unique counts: CLI 206/206, setup 89/92, runtime 59/59 (normal/build versus dev-inclusive). Production union is 219 including seven workspace packages: 212 registry packages. Dev-only adds `fastrand 2.5.0`, `once_cell 1.21.4`, `tempfile 3.27.0` in setup, giving 215 registry packages total. Per-root dev labels are not inferred from the all-workspace lock inventory.

All 215 archive SHA-256 values match the original lock; existing cached originals were accepted only after checksum verification, and missing originals came from exact official static.crates.io URLs. The accompanying JSON separately records `lock_checksum` and independently recomputed `observed_archive_sha256`, plus package/source/version, manifest digest, declared license/license-file and actual material path/bytes/digest. It records 399 named archive materials. This is actual-file availability/content observation, not an exhaustive every-source-header or generated-output applicability review. A declaration does not override different vendored/file-level licenses.

The seven workspace packages inherit fixed version 0.17.1 and MIT from the same-commit root manifest. Root LICENSE and the four local LICENSE files in embala/msi/nupkg/pkg are each 1,073 bytes, SHA-256 `bba869cf3870fe6f01b16fd6a491501ca89e677281ff724001431ce6ba385a0d`. Setup/overlay/runtime have no local LICENSE; their root-scope context is recorded separately rather than invented as package-local materials. Existing Deno attribution/source-revision limits remain.

### Manifest license-expression counts

Counts below preserve exact observed strings across 215 registry packages (including three dev-only packages); they do not classify actual file-level coverage or permission. Slash forms and `bzip2-1.0.6` are retained as observed rather than silently normalized into an alternative expression. MPL has three entries; Unicode-3.0 alone has 18, with one additional compound Unicode expression. Vendored zstd includes GPL text despite its BSD manifest declaration; actual final-output license selection/applicability remains unaccepted.

| Observed license field | Count |
| --- | ---: |
| MIT OR Apache-2.0 | 109 |
| MIT | 26 |
| Apache-2.0 OR MIT | 20 |
| Unicode-3.0 | 18 |
| MIT/Apache-2.0 | 7 |
| BSD-3-Clause | 4 |
| Unlicense OR MIT | 4 |
| MPL-2.0 | 3 |
| Apache-2.0 | 2 |
| BSD-2-Clause OR Apache-2.0 OR MIT | 2 |
| BSD-3-Clause OR Apache-2.0 | 2 |
| MIT OR Zlib OR Apache-2.0 | 2 |
| Unlicense/MIT | 2 |
| Zlib | 2 |
| (Apache-2.0 OR MIT) AND BSD-3-Clause | 1 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | 1 |
| 0BSD OR MIT OR Apache-2.0 | 1 |
| Apache-2.0 / MIT | 1 |
| Apache-2.0 AND ISC | 1 |
| BSD-2-Clause | 1 |
| BSD-3-Clause AND BSD-2-Clause | 1 |
| CC0-1.0 OR MIT-0 | 1 |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | 1 |
| ISC | 1 |
| Zlib OR Apache-2.0 OR MIT | 1 |
| bzip2-1.0.6 | 1 |

## Specific scope decisions

Fixed primary references: [Mozilla MPL FAQ](https://www.mozilla.org/en-US/MPL/2.0/FAQ/), [mlua exact root LICENSE](https://github.com/mlua-rs/mlua/blob/a186d461c7772aed4cb0a9fa1d1899121c6450e7/LICENSE), [mlua-sys exact manifest](https://github.com/mlua-rs/mlua/blob/a186d461c7772aed4cb0a9fa1d1899121c6450e7/mlua-sys/Cargo.toml), [lzma build source](https://github.com/alexcrichton/xz2-rs/blob/f68a0980b0a478a54b3f069c643867853dac4ed9/lzma-sys/build.rs). The archive checksum remains the primary byte binding for vendored files; no version-tag guess is used.

| Case | Exact source evidence and boundary |
| --- | --- |
| MPL declarations | apple-bundles 0.21.0, apple-xar 0.20.0, x509-certificate 0.24.0 have actual MPL 2.0 material. Mozilla's official FAQ permits combining MPL and Apache code but is not legal advice. Preserve MPL/file-level/source-distribution obligations for review against actual integration; this is neither an automatic incompatibility nor clearance. |
| mlua-sys 0.13.0 | Archive checksum `1631cda17bd6486410ab751d91f5fd4484f441589278cdad879eb3afc721a285`, 39,487 bytes. MIT declaration, no package license-file or named material. Its VCS metadata binds `a186d461c7772aed4cb0a9fa1d1899121c6450e7`/mlua-sys; original manifest blob `9324784115f0ea98e02a09d42127e8530a5134e7` matches that upstream path. Same-commit root LICENSE is MIT, 1,182 bytes, blob `66f2fa32dff88afeceb8d5f9e3093f6b9b604f98`, SHA-256 `63b61a30d3e3abcfcb1bda4b99f4eea9fdb7d6ab05fbc513461fef6cf89baf29`. Root material is not present in the archive; keep this packaging/notice distinction. |
| lzma-sys 0.1.20 static | Archive checksum `5fda04ab3764e6cde78b9974eec4f779acaba7c4e84b36eca3cf77c581b85d27`; build.rs SHA `052d600babd2f95d9549f2b846e6dcf1e39b1c15d4fa6a293797ce1c85199e24`. Its static/MSVC branch selects direct .c files in liblzma common/lzma/lz/check/delta/rangecoder/simple, excluding crc32_small/crc64_small and *tablegen; adds only common/tuklib_cpucores.c and tuklib_physmem.c. The resulting 73-item canonical LF JSON list SHA is `2fa34480fa876528c019d6e9ecdd68bbbc9f8d83b7c8c22ce9f9b62d02e0d948`. GPL scanlzma.c and LGPL getopt files are outside that explicit C-source set. COPYING describes liblzma as public domain and other archive areas differently. This is static source-list mapping, not preprocessing/link-output proof; archive GPL texts are not proof those GPL files enter the binary. |
| zstd-sys 2.2.0+zstd.1.6.0 | Actual archive has GPL COPYING plus BSD materials; lib/zstd.h explicitly offers BSD-style or GPLv2 selection. A GPL text's presence is not a GPL-only conclusion. BSD path and nested BSD-2/BSD-3 notices still need actual-output applicability review. |
| Vendored/native and existing lineages | Lua/LuaJIT packages have MIT materials; bzip2-sys has its nested bzip2 license; ring has ISC/Apache and nested attribution materials. These do not eliminate source-specific notice mapping. cfb/ICU, flate2/Rust, simdutf8 and Deno limits remain as previously recorded. |

## Validation and remaining acceptance

The separate [C-input manifest](release-r4-lzma-static-c-inputs.json) is the canonical UTF-8/LF 73-item relative-path list (3,432 bytes; SHA-256 `2fa34480fa876528c019d6e9ecdd68bbbc9f8d83b7c8c22ce9f9b62d02e0d948`), supplied for independent source-selection review. It contains no local path or source text and does not claim preprocessor/link equivalence. Public material entries contain only relative path, byte count and SHA-256; no license-text excerpts or first-lines fields are included.

The private registry scan exited 0 after exact-VCS mlua follow-up; standalone lzma mapping exited 0. A temporary assertion comparing LF-generated list bytes with a prior Windows newline export failed; parsing confirmed the same 73 filenames. The original Windows list (3,507 bytes, SHA `063fed40fed1fcebab006ccb01363a45e164753b8bf4a5cd6a19bcd3ff6fda34`) is preserved separately; the canonical LF digest above is the reproducible content digest. An initial private Git-blob hash calculation used an incorrect separator and was corrected to Git's NUL separator, then independently matched the upstream tree blobs stated above. No failed calculation is treated as successful evidence.

No final installable output exists in this stage. The table supports identity/declaration/material facts and limited static native-source mapping; it does not certify all code fragments, vendored headers/preprocessing, tool-generated assets, original authorship, final notice obligations or distribution permission. No confirmed GPL-only selected-source inclusion was established by this review. Unknown or partial applicability remains HOLD. Public submission remains pending Root review of the complete candidate and source evidence.

## R4c: exact zstd-sys static source/permission-path follow-up

2026-12-06; dependency/base main `ae8c53249ad82569d233fca4ff0103bb24cedab3`, #227 graph run `47608312794` and #228 material facts. Scope is only zstd-sys `2.2.0+zstd.1.6.0`, its manifest/build.rs, selected Windows x64 source inputs and material paths. Deliverables are this fact update, the existing inventory follow-up and a [static input manifest](release-r4-zstd-static-inputs.json). Validation is checksum-bound archive reading and independent static enumeration; no crate build.rs, Cargo/build/test, generator or compiler execution. GPL-only actual selected source would stop submission; this review found no such C input. Root exact-head/CI review is still required. **NOTICE, actual assets and R2/R4 HOLD remain.**

Official archive SHA-256 reverified as `c3f4089cda6dda4dc43c43dd9f8964140064fd2f752f3da46c3a483c3c175160` (809,185 bytes), equal to the fixed upstream lock. Archive VCS metadata points to `gyscos/zstd-rs@3ba9bc99e92a4ecce04f6fff0d7a3e86337f8c17`, path `zstd-safe/zstd-sys`; the archive, not a guessed release tag, binds the actual vendored file bytes. Manifest SHA remains `232a54579c9be3cd89af53cefe049c48f916de496eb0fdbb8566a67bc0100d5f`; build.rs SHA is `1a5d78f7bc6cfe266bb0c1e09442e36ffcbfeec710f574e6cdadf3638be7429b`.

The six recorded graph views show zstd-sys **only `std`**, in CLI/setup normal/build and dev-inclusive views, absent from runtime views. Neither `default`, `legacy`, `zdict_builder`, `seekable`, `cmake`, `bindgen`, `pkg-config` nor `rust-backend` is selected. Thus default-feature assumptions would overstate the input set. Under the source's ordinary branch with `ZSTD_SYS_USE_PKG_CONFIG` absent, build.rs calls the non-cmake cc path. An externally set override can instead select a system library: the graph does not prove environment absence, and no such external artifact is accepted by this mapping.

| Static decision | Fixed-source fact |
| --- | --- |
| C inputs | Direct `.c` children in `zstd/lib/common` (7), `compress` (14), `decompress` (4); filename containing `xxhash` is skipped, entries sorted. Exactly 25 files. No selected legacy/dictBuilder/seekable directory. |
| ASM/platform | The Windows branch defines ZSTD_DISABLE_ASM, so no huf_decompress_amd64.S input. Windows x64 is not a wasm-shim target. This does not execute the platform checks or compiler. |
| Rust bindings | With bindgen/experimental/zdict_builder/seekable/rust-backend absent, src/lib.rs selects existing bindings_zstd.rs; no binding generator runs. Their byte hashes are listed separately. |
| File-level grant | All 25 C inputs and the 38 inspected headers in those source directories plus zstd.h/zstd_errors.h expressly offer a BSD-style or GPLv2 choice. BSD material is `zstd/LICENSE`; the GPL COPYING file is an alternative text, not evidence of GPL-only compilation. This narrows the prior zstd ambiguity only for this inspected surface. |
| Headers/context | Header enumeration is a bounded context inventory, not exact preprocessor include tracing. XXH_PRIVATE_API is defined by build.rs; common/xxhash.h is in that inspected context. Root wrapper BSD-3 and accompanying BSD-2/BSD-3 materials remain separate; no blanket assignment of one file's grant to all artifacts. |

The input manifest is 19,509 bytes, SHA-256 `87c1f20e8aed358366dc96521599adbfb869fbc44856c717b9f2f0a17e93a2a4`. It contains per-file relative path/size/SHA and short observation labels, not source or license text. It includes the 25 C inputs, 38 header context files, two Rust inputs and seven control/material entries (including build.rs and Cargo.toml); these groups are not claimed to be a linker map. No GPL-only selected C was identified; no legal conclusion, actual binary provenance, compiler-added code, final notice applicability or release permission is established.

## Lua54: archive-bound static native-source selection

2026-12-06; base main `51884e6a240261d3f0ecd1556de7085f04ba97aa`, #227 graph and #228/#229 material facts. Scope/deliverable: a [fourth fixed input manifest](release-r4-lua54-static-inputs.json), this bounded fact update and audit-only integrity fixtures. Only existing checksum-verified archives were read in memory; no download, extraction, Cargo/build/test of package code, build.rs execution, generator, compiler or native/runtime action. Source/feature ambiguity or incompatible selected source stops the stage. Root review and required CI accept evidence integrity only; NOTICE, actual stubs and R2/R4 remain HOLD.

| Locked package | Archive SHA-256 | Archive VCS metadata (commit / path) |
| --- | --- | --- |
| mlua-sys 0.13.0 | `1631cda17bd6486410ab751d91f5fd4484f441589278cdad879eb3afc721a285` | `a186d461c7772aed4cb0a9fa1d1899121c6450e7` / mlua-sys |
| lua-src 551.0.2 | `d400ffef0e3d4d29287092bdc5a276d0bf468b2c69709d5bab0d469312d9f947` | `3c65a4674fd25a89fb924538ce7fe1c89c64a71b` / empty |
| luajit-src 210.7.5+63c8f1a | `a98fb6f037124098f4c2283286a0431a4bb0b1d243b90ca1a4d34dd268ea5b96` | `15ffcaec5a840723d9ad6afbce35d771575189f3` / empty |

The lua-src VCS pointer equals the independently reviewed v551.0.2 tag commit; that equality is not a blanket archive/tree byte-equivalence claim. Per-file SHA values here come from raw verified archive bytes, not current upstream HEAD. Fixed context links: [mlua vendored selector](https://github.com/mlua-rs/mlua/blob/a186d461c7772aed4cb0a9fa1d1899121c6450e7/mlua-sys/build/find_vendored.rs), [lua-src builder](https://github.com/mlua-rs/lua-src-rs/blob/3c65a4674fd25a89fb924538ce7fe1c89c64a71b/src/lib.rs). No LuaJIT tag equivalence is inferred.

Only runtime graph views contain this chain: mlua has `lua54,vendored`; mlua-sys has `lua-src,lua54,luajit-src,vendored`, **not `luajit`**. Its build/main.rs requires one Lua version; main_inner.rs selects find_vendored.rs, whose lua54 branch calls `lua_src::Build::build(Lua54)`. LuaJIT remains a selected host build dependency, but its native builder call is gated by the absent luajit feature. Both source-package manifests explicitly have `build=false`; lua-src's actual build logic is its src/lib.rs method called by mlua-sys, not an automatic lua-src build.rs.

That method maps Lua54 to `lua-5.4.9`, adds direct `.c` directory members, and sets LUA_USE_WINDOWS and LUA_COMPAT_5_3 for this target/version. The archive has **32 C inputs**, excluding lua.c/luac.c. Its filesystem enumeration is unsorted and suppresses individual directory-entry errors; the canonical sorted manifest proves static membership, not successful runtime enumeration, order or compiler output. **27 headers** are all direct regular `.h` members of that directory, a context inventory rather than a traced preprocessor closure.

Every selected C's opening comment points to lua.h's copyright notice; no GPL/LGPL marker was observed in any of those 32 files. The source notice in `lua-5.4.9/lua.h` is Lua.org/PUC-Rio MIT, 15,949 bytes, SHA `06138352a12f0710bc214eb3a2e134889979cadc9a7a761a4e43dafa926419af`. Package-root LICENSE is separate material (2,163 bytes; SHA `bb53bb4136a0ac250ba54c3baf6fb0ee22f33879a696848dc0d0aa64dfa9412d`), not a replacement for file-level notice mapping. Existing mlua-sys root-MIT follow-up and LuaJIT material observations remain separately scoped; no entire-package or final-output legal clearance follows.

Manifest: 21,975 bytes, SHA `5edda19f4c184adba3f911ecc6ad813622cefc84248ecdbbc5d5a7916bd4d48d`. It binds the unchanged inventory hash one-way, records package/archive/VCS/control/material hashes and 32 C/27 context rows without source/license text. The existing offline checker now reads four fixed repository inputs and pins this reviewed manifest digest; fixtures reject package/source/VCS/feature errors, traversal, duplicate rows, hash drift and text fields. No product dependencies/data were changed. This closes only the bounded static selection observation; preprocessing, actual native artifacts, permissions/notice applicability and all release gates remain unaccepted.
