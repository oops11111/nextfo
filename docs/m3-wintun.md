# wintun.dll for Nextfo (Windows TUN)

Nextfo does **not** commit `wintun.dll` or any other Wintun binary. The
sidecar loads the official prebuilt DLL at runtime.

## Official source

- Site: <https://www.wintun.net/>
- Official 0.14.1 zip: <https://www.wintun.net/builds/wintun-0.14.1.zip>
- Zip SHA-256: `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`
- Official amd64 member: `wintun/bin/amd64/wintun.dll`
- amd64 DLL SHA-256: `e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce`

Keep a verified copy **outside** the repository, for example
`%USERPROFILE%\.nextfo\wintun\wintun.dll`. Pass the path with
`--wintun-dll` or the `NEXTFO_WINTUN_DLL` environment variable.

## License

Current staged candidate (2026-12-07): tun-rs 2.8.16 at
`8b9148b4891c4b4676c7467d1a265b29b2f42527`; see the
[fixed current x64 API map](reports/release-r2-wintun-selected-api-map.md#current-candidate-8b9148b-2026-12-07).
It records external libloading, no wintun-embed, and 14/14 public-header export matches;
source observations do not prove runtime or clear auxiliary attribution/rights holders.
The [adopted direction](plans/release-r1-adopted-planning-baseline.md) is original official
0.14.1 DLL side-by-side with its actual consumer plus the [full unmodified PBL](../licenses/wintun-prebuilt-binaries-license.txt).
This remains a plan: final DLL/path/signature/payload, complete notices and R2/R4 stay HOLD.
Older registry/796/670 selection, helper and inventory statements below are historical
checkpoints; their old helper descriptions do not assert those files exist in this 8b tree.

Evidence updates: [official prebuilt terms and artifact gaps](reports/release-r2-wintun-binary-terms.md) and [selected fork/consumer API map](reports/release-r2-wintun-selected-api-map.md). The map binds a candidate recipe only, not product integration or license clearance; actual DLL/signature/notices and whole-integration verification remain open. R2/R4 remain HOLD.

The Wintun **driver source** is GPL-2.0. Nextfo does not vendor, compile,
or ship that driver implementation. The official **prebuilt signed DLLs**
have a separate [Prebuilt Binaries License at tag 0.14.1](https://github.com/WireGuard/wintun/blob/0.14.1/prebuilt-binaries-license.txt).
Its exact scope is not a blanket license for arbitrary Wintun builds:

- Section 1 covers the precise DLL contents in the official downloaded ZIP.
  Section 2 grants limited, non-exclusive/non-transferable lawful use.
- Section 3(a) prohibits reverse engineering, decompilation, disassembly,
  extraction or other modification of the DLL. Section 3(b)'s exception for
  derived work is limited to the distributed `wintun.h` interfaces (the
  Permitted API); it does not permit reverse engineering.
- Section 3(d) permits redistribution alongside software using the DLL only
  through that API; otherwise written consent is required. This is not a grant
  to redistribute an independently modified DLL or sell a standalone DLL.
- Section 3(c) forbids removing proprietary notices, labels or copyrights;
  section 3(e) forbids endorsement using the project/contributor names without
  consent. Sections 4–5 disclaim warranties/liability; section 6 terminates
  rights on non-compliance and requires deletion/cessation of distribution.

The official [0.14.1 `wintun.proj`, lines 87–93](https://git.zx2c4.com/wintun/tree/wintun.proj?h=0.14.1#n87)
places this license at `wintun/LICENSE.txt`, together with README, the API
header and architecture-specific DLLs. The license does not explicitly require
redistributing that entire ZIP. A future Nextfo package must nevertheless
verify the exact official DLL and preserve applicable notices/terms; include
the unmodified prebuilt license text in its third-party material rather than
substituting Nextfo's Apache license. No permission to distribute is inferred
merely from a checksum or a successful local build.

### Pinned tun-rs interface and header

The pinned clash-rs build resolves crates.io `tun-rs` **2.8.16**, checksum
`280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`.
Its package VCS revision is `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`;
the package itself declares Apache-2.0. The actual local feature record uses
the pre-generated Windows bindings, not the optional `bindgen` feature.

The vendored [tun-rs Wintun header](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/wintun.h)
and the [official 0.14.1 API header](https://github.com/WireGuard/wintun/blob/0.14.1/api/wintun.h)
have the same Git blob `6b7e0da1341cd3f8d17a465db5ffb5174ae58660`.
Both say `GPL-2.0 OR MIT` and retain WireGuard's copyright notice. MIT is an
available choice: this dual declaration is not GPL-only incompatibility.
The header contains API types/declarations, not the driver's implementation;
the Rust bindings are generated declarations plus dynamic-library wrappers.
Applicable header/MIT and tun-rs/Apache notices still need packaging review.

[`wintun_raw.rs`](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/wintun_raw.rs)
selects the pre-generated binding. Its
[`bindings_x86_64.rs`, lines 320–388](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/bindings_x86_64.rs#L320-L388)
loads the DLL with libloading and resolves only the 14 public Wintun exports:
Create/Close/OpenAdapter, GetAdapterLUID, GetRunningDriverVersion, DeleteDriver,
SetLogger, Start/EndSession, GetReadWaitEvent, Receive/ReleaseReceivePacket and
AllocateSend/SendPacket (all with the `Wintun` prefix). No private DLL export,
embedded DLL, driver source build or direct Wintun IOCTL path was found here.
The separate DeviceIoControl helper is used by the TAP path, not this L3 path.

### Auxiliary attribution boundary — not yet cleared

This does not prove that every Windows helper has only API-interface provenance.
For an existing named adapter, tun-rs
[`device.rs:57–70`](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/device.rs#L57-L70)
calls an orphan check. [`tun/adapter.rs`](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter.rs)
uses Windows SetupAPI/device-node status and private Wintun DEVPKEY identifiers;
[`adapter_win7.rs`](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter_win7.rs)
also examines an owning-process property. The general Windows
[`ffi.rs` helpers](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/ffi.rs)
wrap SetupAPI/CM operations too. These are Windows OS calls, not any of the
14 Wintun DLL exports, and these helpers are outside `wintun.h`.
They are OS metadata operations, not evidence by themselves of forbidden DLL
modification or a license violation. Their attribution/origin and relationship
to the Permitted-API-only condition remain unverified; the crate-wide Apache
declaration alone is not proof of every upstream fragment's origin. Do not
claim the entire auxiliary path has passed license review.

### Repository/artifact inventory and distribution gate

The 2026-12-03 read-only inventory found **zero Wintun DLL, ZIP or prebuilt-license
files** in the tracked repository and its ignored local build/artifact tree
(fixed-name search for `wintun.dll`, `wintun-*.zip`, `*wintun*license*` and
`prebuilt-binaries-license.txt`). No DLL/ZIP or original license-payload bytes
are stored as project or reviewed release-build inputs; source constants
and this paraphrased audit are not bundled payloads. This is not a forensic
claim about arbitrary opaque user archives. The sidecar loads an
external DLL, and Nextfo's source contains no DLL `include_bytes!` embedding.
The API header above is in the external Cargo package cache, not vendored into
Nextfo. This audit downloaded/copied no binary, read no installation directory
and changed no machine state. It did not reverify an actual DLL signature or
the historical recorded DLL digest by downloading the official ZIP again.

**No package may distribute Wintun until its actual DLL provenance, applicable
notices/terms and the auxiliary attribution boundary above are verified.**
The prebuilt license offers a conditional distribution route; it is not an
unconditional clearance of Nextfo's whole package. clash-rs and Wintun remain
caller-supplied external runtime files; installation/signing and other
third-party notices are separate release gates.

## Load and checksum

`nextfo-cli connect --tun` verifies the SHA-256 of the configured DLL
against the official amd64 digest above (or against `--wintun-sha256` if
you deliberately pin a different official build) **before** the sidecar
is started. A mismatch is a hard error; the file is not loaded.

clash-rs v0.10.12 (via tun-rs) loads `wintun.dll` from the executable
directory. Nextfo therefore copies the verified DLL next to a session
copy of `clash-rs.exe` in the temporary work directory. The copies are
deleted on stop.
