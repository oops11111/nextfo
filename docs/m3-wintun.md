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

The Wintun **driver source** is GPL-2.0. Nextfo does not vendor, compile,
or ship that source. The official **prebuilt signed DLLs** in the zip are
released under the more permissive Prebuilt Binaries License included in
the zip (and documented by WireGuard LLC). That license allows use of the
precise official `wintun.dll` and redistribution only alongside software
that uses the permitted `wintun.h` API. The DLL must not be modified or
reverse engineered.

This repository stays Apache-2.0 and does not include GPL code or the
DLL. clash-rs remains a caller-supplied binary, also outside the tree.

## Load and checksum

`nextfo-cli connect --tun` verifies the SHA-256 of the configured DLL
against the official amd64 digest above (or against `--wintun-sha256` if
you deliberately pin a different official build) **before** the sidecar
is started. A mismatch is a hard error; the file is not loaded.

clash-rs v0.10.12 (via tun-rs) loads `wintun.dll` from the executable
directory. Nextfo therefore copies the verified DLL next to a session
copy of `clash-rs.exe` in the temporary work directory. The copies are
deleted on stop.
