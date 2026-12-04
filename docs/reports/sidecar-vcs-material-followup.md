# No-name package VCS material follow-up

Base: `1b5c241d6de41c48f4c9ee0a8380462d1c6e1118`; 2026-12-04.
Scope is only the ten prior no-name packages. Graph SHA-256 remains
`96cb72e3944bd9c611f7427704c789115daae74dc3b5534e131b816e84bb572a`;
input inventory SHA-256 is
`dab7e64b0efd627b7ade4352ec2b17d6461d8c0d1682db396c17df2c55b48081`.
Their fixed-main Git blobs match the private canonical files used for analysis.

Nine registry archives were independently checksum-verified before reading
.cargo_vcs_info.json and manifest repository/path identity. All nine contain
a complete commit and path_in_vcs; boring-noise uses its already-pinned Git commit.
No tag/version/date was substituted for a commit. VCS metadata is a recorded
source pointer, not independent proof that every published byte equals the tree.

| Package | Fixed-object result | Limitation |
| --- | --- | --- |
| delegate 0.13.5 | Exact commit/tree, matching package manifest name/version; package-root Apache/MIT regular blobs read | Materials absent from the bounded archive-name scan are located in source, not retroactively included in the archive |
| etherparse 0.21.0 | Exact commit/tree, matching package manifest; repository-root Apache/MIT regular blobs read | Root context is not an automatic package grant |
| public-suffix 0.1.3 | Exact commit/tree, matching package manifest; root Apache/MIT plus generator/AUTHORS and generator/LICENSE regular blobs read | Generator-subdirectory context is separate; not automatically license evidence for all library/generated data |
| trait-variant 0.1.2 | Exact commit/tree, matching package manifest; repository-root Apache/MIT regular blobs read | Same root-scope limitation |
| boring-noise 0.1.0, pageant 0.2.5, russh-cryptovec 0.61.0, russh 0.61.1, tonic-prost 0.14.6 | Fixed source pointers recorded; a complete readable GitHub tree was not obtained | Object/material coverage remains a gap, not absence of a license or proof the repositories do not exist |
| russh-util 0.52.0 | Archive VCS explicitly records dirty=true | Commit alone cannot bind the modified publishing source; no source/material clearance claimed |

The four successful tree reads provide ten material objects. Each JSON entry
retains full commit, tree, manifest blob, relative package/root/subdirectory
scope, material blob/mode/size and fixed source URL. Only regular blobs were read;
no filesystem symlink was followed. No license body or source code is copied.
The other registry VCS records omit dirty; omission is not independently
established clean publishing state. The explicit dirty flag is retained rather
than ignored or inferred away. A private assertion rejecting dirty state failed
closed during checking; the package was then recorded as unconfirmed.

The candidate inventory is UTF-8/LF without BOM, 489785 bytes, SHA-256
`2526ad5b7d6c9533e86f06a303a8d652af91e404ce2a82c55027c455658522be`.
Original 505 package identities, filename-scan statuses, 913 original materials,
issues and prior declaration follow-ups stay unchanged. New VCS follow-up fields
apply only to ten packages: four exact-tree reads, five tree gaps, one dirty-source
gap. These statuses describe evidence retrieval/binding, not legal conclusions.

Validation: fixed main/graph/inventory blobs and hashes, archive checksums,
VCS and manifest identities, regular Git objects and relative scopes, baseline
preservation, package uniqueness, path/privacy/whitespace. No package download,
Cargo/build/test/generator, upstream maintainer contact, product/dependency edit
or dirty-worktree operation. Public GitHub fixed objects were read only.

**R2/R4 HOLD remains.** Source material availability narrows specific inventory
gaps but does not establish complete applicable copyright/notice mapping or
rights to distribute the final payload. No final NOTICE; Root must review the
candidate before commit or PR.
