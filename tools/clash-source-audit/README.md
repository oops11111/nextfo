# Committed sidecar consumer evidence integrity

## Stage contract

Dependency: Nextfo main `07b7aa7737091572367fbd717afc9a5bf3f3b6be`, the reviewed [consumer recipe](../../patches/clash-rs/README.md), its two patch manifests, selected graphs and material delta. This audit-only Python standard-library tool reads eight fixed repository inputs. It adds no product dependency and does not run Cargo, Git, package code, build scripts, network requests or binaries. No existing evidence JSON or patch is rewritten.

Deliverable: reproducible integrity validation and malformed-evidence fixtures, wired into the existing stable Windows R4 evidence-integrity CI job. The job has no path filter; no required job is added or removed. Validation commands, from the repository root:

```text
python tools/clash-source-audit/check-consumer-evidence.py
python tools/clash-source-audit/check-consumer-evidence.py --self-test
```

Python 3.9 or newer is sufficient; no pip/install step is needed. The Windows Actions image supplies Python.

## Checks

- Fixed relative input roster; reject symlink/reparse inputs, malformed/duplicate-key JSON, invalid/traversing references and mismatched SHA-256 links. Hashes follow the existing UTF-8/CRLF-to-LF contract; BOM inputs are rejected.
- Original patch -> original lock/graph; consumer manifest -> Git-consumer patch, lock transition and selected graph; graph -> prior graph; material delta -> selected graph and original inventory. Referenced paths must equal the existing fixed filenames.
- Exact upstream commit, Windows x64 target, disabled default features and selected root features. Both graphs must contain the recorded 505 unique identities and 1615 unique, closed normal/build edges, with registry checksums and no sock2proc node.
- Compare package fields by identity, and feature arrays as unique sets, independent of JSON key/array order. Only tun-rs 2.8.16 may remap from registry to the fixed public Git revision; other identities remain unchanged. The sole other delta is removal of `Win32_Devices_Properties` from windows-sys 0.61.2. Edges must be identical after the tun-rs ID remap; the recorded delta must match independently computed differences.
- Exact existing material-delta identity, fixed Git tree/commit and root LICENSE blob/hash/size metadata, repository-root scope, relative source paths and retained non-cleared status. Material entries cannot contain additional license-text fields. This validates the committed record, not external material bytes or their legal applicability.

Existing Cargo ID representations are handled explicitly: percent-encoded branch selectors are compared after decoding; Git sources can omit a query but must retain a full commit. A version-only package-ID fragment is accepted only when the repository basename equals the package name. No name/version-only cross-source fallback is performed.

## Validation and limits

Local real-evidence validation: exit 0, 505 packages / 1615 edges / 504 unchanged identities. The 35 in-memory tests passed (0 failures); mutations cover missing input/field, patch and lock drift, references, source identity, counts, duplicate packages/edges/features/JSON keys, open endpoints, dev edges, unexpected features, omitted comparison, material identity/scope/path/digest/text and inventory links. Positive tests cover the real records, line-ending normalization and reordered fields/features. Fixtures derive malformed variants in memory from committed audit JSON and create no files or processes. `git diff --check` and relative-link/privacy checks pass. The generic Windows absolute-path rejection fixture is synthetic; no machine/user path is recorded.

The first local run rejected three existing Cargo ID representations (encoded branches/version-only fragment); the next rejected two query-less full-revision sources. Those parser assumptions were corrected against the unchanged records before the successful validation and fixtures. Evidence was not changed to accommodate the tool.

Acceptance is the actual records and pure fixtures passing, followed by Root review and required CI. Missing/ambiguous identities or reference/hash drift fail closed. The checker neither regenerates the Cargo graph nor applies patches, rebuilds an executable, checks a DLL signature or verifies license permission. A coordinated future change still needs human review. The fork PR merge/CI and consumer resolution are separate gates; this checker is neither a consumer build nor release approval. Candidate-only/product-integration limits, final NOTICE/payload review and **R2/R4 HOLD** remain unchanged.

## Merged-pin static rebinding (2026-12-07)

The fixed candidate revision is now `670271e3302e735089ac867912d8747be8ca3c67`.
Only exact evidence bindings and these audit constants/fixtures change. The
checker additionally pins the static tree-comparison record, the current
BLOCKED/NOT_RUN/no-new-executable record, and the quarantined historical 796
validation record. It rejects relabelling old results as merged-pin success.
Graph resolution for the new revision has not run; the 505/1615 closure check
validates a static remap of the earlier graph, not Cargo's acceptance of it.
The missing checksum-bound bitrs archive remains the resolver blocker. This
stage runs only standard-library integrity/fixture checks and static patch
application in private scratch directories, with no Cargo or dependency network.

Current static validation passed: 505 unique packages / 1615 closed edges / 504
other unchanged identities; 46 in-memory fixtures (35 retained plus eleven new
static-provenance/non-validation guards, including rejection of transient review
status and a parent release-clearance claim), no failures. No new Cargo/toolchain or
executable result was produced. Historical success counts above remain historical.
