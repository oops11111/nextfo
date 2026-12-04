# Fixed repository redirects: five tree-gap corrections

Base: `58c69df5e02e0a2bfbb51a2d00c8f949f81f4abd`; 2026-12-04.
Scope is only boring-noise, pageant, russh-cryptovec, russh and tonic-prost.
Russh-util dirty=true is excluded and remains unresolved. No commit, version
or path_in_vcs was changed to obtain a readable object.

## What the earlier failure actually was

The five original API URLs returned a JSON message of Moved Permanently and
a repository-ID URL; they did not return an incomplete/truncated Git tree.
The earlier tree_incomplete classification meant no complete tree was obtained,
but did not preserve this cause. Read-only repository lookup and the redirects
agree on the following identities as observed now; this is URL/repository
identity evidence, not a finding about control, ownership or licensing rights.

| Original repository | Canonical API repository | Repository ID |
| --- | --- | --- |
| watfaq/boring-noise | Watfaq-legacy/boring-noise | 931669192 |
| warp-tech/russh | Eugeny/russh | 456693383 |
| hyperium/tonic | grpc/grpc-rust | 201517171 |

For each package the canonical repository returned the exact existing complete
commit, its tree and an untruncated recursive tree. Target package Cargo.toml
blob/name/version matched the fixed identity; no branch/tag fallback was used.
Tonic-prost has literal package version 0.14.6; workspace-inherited dependency
versions must not be confused with its package version.

## Fixed material findings

| Package | Unchanged commit | Scope/result |
| --- | --- | --- |
| boring-noise 0.1.0 | 9ddf1b54d0c9679e7bc50e9151f72d526190db1a | Complete tree read; no named material found under the bounded scan |
| pageant 0.2.5 | 183a22e8f8f490fa09b6eb7bd044ef99d8c4414f | Root LICENSE.txt regular blob d645695673349e3947e8e5ae42332d0ac3164cd7 read |
| russh-cryptovec 0.61.0 | 1947d6b1bb3a9d79840b5adf7eb9b33df2c6e4a7 | Same root LICENSE.txt blob, independently bound to this commit |
| russh 0.61.1 | a2ffd0fafd2522793761b12ebc9496007e4b287a | Same root LICENSE.txt blob, independently bound to this commit |
| tonic-prost 0.14.6 | 6cb6056b5a748bc5a29bd48f4602dbc4e552bb7d | Root LICENSE regular blob c7f571db6142050277458e1e29e9a6398c889567 read |

These are four package/material associations and two unique material blobs,
all repository-root context. They do not establish that full license material
was included in the published crate or that it applies to every nested file.
No material text/source is copied, no filesystem symlink followed, and
boring-noise's missing named material is not an unlicensed/incompatible finding.
Exact manifest/tree/material identities and fixed URLs are in the JSON.

## Candidate and limits

Updated canonical JSON: UTF-8/LF without BOM, 496511 bytes, SHA-256
`6064a5d949f5f7898e5a619062eac28b5835ce9adabae397b086d96e20f37ee2`.
Input inventory is the fixed-main blob 322a5cb75cc8b5e515f99144f5596473d305932f,
SHA-256 `2526ad5b7d6c9533e86f06a303a8d652af91e404ce2a82c55027c455658522be`.
Original 505 packages, 913 materials, filename-scan states, issues and prior
follow-ups remain unchanged. Five separate redirect follow-ups plus a summary
correct the retrieval cause and add fixed-tree observations; original records
are not silently overwritten.

Validation covers repository IDs/redirect response, full commits and tree
coverage, package manifest versions, regular blob modes, exact baseline
preservation, unique identities, privacy/relative scopes and whitespace.
No Cargo, source download, builds/tests, package execution, maintainer contact,
product/lock change or dirty-worktree edit. **R2/R4 HOLD remains**: repository
access and material presence do not prove provenance or legal clearance.
No final NOTICE or release authorization; Root reviews candidate before PR.
