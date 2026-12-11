# R4: egui_glow local ordered-dither source override

Date: 2026-12-12. Status: S1 source, CPU-contract, and Rust integration checks
are complete for review. GLSL compile/link and actual rendering are not
verified. This report binds the local source override; it does not update the
historical registry crosswalk or bind a candidate/recipient payload.

## Identity and first-add boundary

The source base is the exact locked `egui_glow` 0.37.0 archive, SHA-256
`9275ca5cc35a6b7c94e0e8cedf22542f66cb0cf45ed8ab2657c78ff49fec7268`.
Its archived `src/shader/fragment.glsl` was 1,956 bytes, SHA-256
`3251956e1f1510d7f4131e95f7741dafb6cd0d31ac3332020fc654e04b56ac97`.
The existing `src/painter.rs` includes that asset and supplies the compile-time
`DITHERING` setting.

At the reviewed base, `vendor/egui_glow-0.37.0` did not exist in the Git tree
or worktree. The vendor directory was first created from an in-memory archive
projection after replacing the dither helper region. No pristine vendor copy,
intermediate shader, or deletion patch was written. The new tracked fragment
is a complete readable file, not a negative-hunk patch. The in-memory check
confirmed the original shader prefix, pre-dither body, and output suffix remain
byte-identical; the removed source span is absent from the new fragment. Only
path, length, digest, and the bounded modification description are retained.

## Local component and source inventory

The local component is `vendor/egui_glow-0.37.0`. Eight copied archive files
are byte-identical; three archive files have bounded edits; two full license
texts were added. No `.cargo_vcs_info.json`, crate-local `Cargo.lock`, or
`Cargo.toml.orig` was copied.

| Vendor file | Bytes | SHA-256 | Source relation |
| --- | ---: | --- | --- |
| `Cargo.toml` | 6,324 | `f5df0f7e029c28ed7c98b9139b89de98a241222675395ac374688ba3fc494ea3` | Local manifest: Apache route, repository, and license include paths updated; dependency declarations preserved. |
| `LICENSE-APACHE` | 11,358 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` | Complete selected Apache-2.0 text, byte-copied from the existing reviewed repository material. |
| `LICENSE-MIT` | 1,092 | `95ca92f5f8ea5231f1580b3a2a799e8260af3114b900e1def5355a7f44bcf60c` | Complete upstream egui 0.37.0 MIT text, byte-copied from the existing reviewed material. |
| `README.md` | 1,593 | `5bad50ecd66bd2341c3f4da067a96742c119de5b430bf6b98c6f6afbcdec45a0` | Upstream README plus local-override and modification-license notice. |
| `examples/pure_glow.rs` | 12,740 | `b0148400017588905089ac6f088d87d0e243755f1e5e2947a46f5a6297419425` | Archive-byte exact. |
| `src/lib.rs` | 5,473 | `671df91c2f99cd7784892819007cefac2c737e2279450506a1e8cf1f218aef51` | Archive-byte exact. |
| `src/misc_util.rs` | 993 | `e11c70e50f84468875805394b640381ccaf8f9fac152f59785e0d36781c1e7d9` | Archive-byte exact. |
| `src/painter.rs` | 27,515 | `fbebbfb983c2100993a2351a8513c675fe3ec6a099067993a192bedc5030140d` | Archive-byte exact; existing fragment include and painter interface retained. |
| `src/shader/fragment.glsl` | 1,838 | `3e7dbf1140b4126ca61bc7422cfe909d75fd44010b5fc915ae3d4b5ef1b15f8c` | Clean first-added shader with the bounded Nextfo-authored ordered-threshold calculation. |
| `src/shader/vertex.glsl` | 917 | `3cb1b2595e55858acf4aca1179ab20c192d571c46a1498e3206c73887dc9b0c7` | Archive-byte exact. |
| `src/shader_version.rs` | 2,846 | `450c2cc0cd3efd8aad788ad2f047409973101916998631dec72d53ce721e6d0a` | Archive-byte exact. |
| `src/vao.rs` | 5,769 | `132716ca5268b66caf76f1767de00b31380abf8ff054dd26c790747284ccccf1` | Archive-byte exact. |
| `src/winit.rs` | 4,447 | `3bed8a69e267cf1dec015770f8c00a5d07425ac204477470946652ce2a96b197` | Archive-byte exact. |

The upstream crate declares `MIT OR Apache-2.0`. This local modified component
selects the Apache-2.0 option for the combined source; Nextfo-authored shader
changes are also identified as Apache-2.0. The upstream MIT text remains
preserved. This local selection does not change the upstream registry metadata
or claim that upstream licensed the new calculation.

## Ordered-threshold contract

The shader keeps the current gamma-space multiplication, optional compile-time
guard, RGB-only update, 256-level scale, and final vec4 output. It uses a 2x2
rank matrix `[0, 2; 3, 1]`; the resulting row-major offsets are
`[-0.375, +0.125; +0.375, -0.125]/255`. All four thresholds occur once per
tile, average to zero, remain within 0.375/255, and repeat every two pixels.
The CPU model covers finite binary32 pixel-center coordinates with
`abs(coord) < 2^23`, including signed and boundary values. No parity claim is
made outside that representable test domain or for unverified GLSL profiles.

`crates/nextfo-ui/src/ordered_dither_tests.rs` reads the actual shader and
painter source with `include_str!`. It checks the included asset, rank vector,
rank selection, divisor, 256-level call, compile-time guard, RGB channel, and
final output line against hard-coded source goldens. Independent CPU checks
cover the row-major golden offsets, range, zero mean, tile frequency, and
periodicity. This binds the model to the included shader text but does not
execute GLSL.

## Cargo boundary

The root manifest patches only `egui_glow` to the local path and excludes that
path from workspace members. The local crate manifest keeps the pinned direct
dependencies/features; its `include` list points at the two local license
files, and its repository/selected-license metadata describes the modified
component. The lockfile change removes only the registry source/checksum fields
for `egui_glow`; its dependency list remains unchanged. No registry package,
version, feature, or Nextfo workspace member was added.

An independent Windows x64 normal/build tree comparison reported the same
23,795-line selected dependency/feature sequence after normalizing the single
`egui_glow` source display from registry to local path. No other graph edge,
feature, or package identity changed. The historical 176-row registry
crosswalk remains unchanged; its `egui_glow` row is not evidence for the local
fork, and the local source is not yet bound to a candidate executable.

## Verification and remaining gates

| Check | Result |
| --- | --- |
| First-write archive/source identity and byte-range check | PASS: locked archive hash matched; 8 copied files exact; fragment prefix, pre-dither main body, and output suffix exact; replaced helper span absent. |
| `cargo fmt --all -- --check` | PASS after formatting the new test file. The initial check found formatting differences only in that file; `cargo fmt --all` resolved them. |
| `cargo check --offline --no-default-features --target x86_64-pc-windows-msvc -p nextfo-ui` | PASS; refreshed only the expected local `egui_glow` lock source. |
| `cargo +1.99.1 test --locked --offline -p nextfo-ui --lib ordered_dither_tests::` | PASS: 4 passed, 230 filtered. |
| `cargo +1.99.1 clippy --locked --offline --target x86_64-pc-windows-msvc -p nextfo-ui --all-targets -- -D warnings` | PASS. |
| `cargo +1.99.1 build --locked --offline --no-default-features --target x86_64-pc-windows-msvc -p nextfo-ui` | PASS; executable was not run. |
| GLSL compile/link and actual UI rendering | NOT_RUN. |
| Fresh candidate inventory, final recipient notice, signatures, install/VM, CRT deployment, and overall R2/R4 | NOT_RUN. |

This S1 result is source/build evidence only. It does not establish GLSL profile
compatibility, visual quality, binary membership, recipient notice delivery,
signature validity, installation behavior, or release acceptance. The shader
graphics gate and candidate/signing/VM gates remain separate.
