# R4: payload identity, reference and rejection contract

Date: 2026-12-08. Source baseline: main
`9f1fc5700035f39084a54702d4221bb3e036583d`.
Status: **DESIGN_ONLY / NO_PAYLOAD / R2_HOLD / R4_HOLD**.

## Stage boundary

Dependencies are the [adopted R1 baseline](release-r1-adopted-planning-baseline.md)
(decisions 6 and 8), [release gates](release-and-installer.md),
[final payload inventory](../reports/release-r4-final-payload-inventory.md) and
[official Wintun evidence](../reports/release-r2-official-wintun-payload-review.md).
The inventory already lists required identity fields. This document adds reference
closure, rejection semantics and synthetic test vectors; it does not duplicate
that inventory or instantiate a payload manifest.

Deliverable is this contract only. No installer, validator, actual layout/GUID,
signing identity, artifact or approval is created. The existing source-material
integrity checks are not final-package validators. A future implementation must
be separately scoped, reviewed and tested before consuming real candidates.
Documentation checks cover links, consistency, privacy and whitespace only.
Rollback removes this document without changing any candidate or historical record.

## Object roles and identity edges

A future record must identify its role explicitly. A dependency's presence in a
build graph does not establish that its bytes are distributed.

| Role | Required relation | Reject / retain HOLD |
| --- | --- | --- |
| Installed file | One unique object identity, package-member identity and relative destination under an approved symbolic root | Missing member, ambiguous destination or unsupported root |
| Embedded content | Containing object plus independently identified embedded source/material and build input relation | Treating absence of a standalone installed file as absence of embedded content |
| Recipient-facing material | Exact material bytes and a destination/member reference; explicit component coverage | Repository existence alone, dangling coverage or undocumented substitution |
| Build-tool-only input | Source/build identity and explicit non-payload classification | Silently counting a tool as delivered, or excluding its generated/embedded output without evidence |
| Generated output | Identified producer/input set and observed output identity, classified separately from the producer | Inferring actual output bytes or ownership from a tool version/metadata declaration |

References use unique, case-sensitive record identifiers, not display names or
paths as implicit identifiers. A reference must resolve to exactly one object of
the required role. Reject duplicate IDs, missing targets, contradictory roles,
self-containment and cycles in containment/production relations. Shared material
may cover several components only through explicit coverage edges; one broad
root license cannot silently cover every dependency or resource.

## Evidence and material closure

The intended identity chain is source/archive + patches + lock + toolchain/features
and target -> observed unsigned output -> observed signed output (if applicable)
-> actual package member -> approved destination. Each arrow needs its own evidence
reference. Matching names, versions, timestamps or lengths alone do not prove an
arrow. SHA-256 and byte length identify an observed object together; reject a
conflicting digest or length for the same claimed byte object.

Unsigned and signed outputs are separate identities. A signing operation may
change bytes; do not carry the unsigned hash over as the signed hash. Original
third-party bytes that must remain unchanged need an explicit original-to-member
identity check, rather than a fictional Nextfo signing step. Packaging transport
or CAB membership is not evidence of license compatibility or installation safety.

Every installed/embedded/generated third-party object requires explicit source,
license, copyright/NOTICE and modification-material coverage as applicable. Each
required material reference must resolve to observed bytes and recipient-facing
placement. These references establish auditable mapping, not legal sufficiency.
Unknown applicability is HOLD, not an empty material list presented as complete.
Do not copy license text into the manifest or this contract.

| Selected relation | Required future check | Remaining boundary |
| --- | --- | --- |
| External Wintun DLL -> actual loader | Exact original DLL version/architecture/hash/length, observed signature and declared adjacent destination relative to the actual loader | A matching relative layout does not prove runtime load-path/ACL safety or API-only use |
| Wintun DLL -> complete official PBL | Explicit DLL coverage; exact complete material bytes and actual recipient-facing package member/destination | Existing repository PBL and earlier DLL measurements do not prove final-package inclusion |
| Embedded UI font -> OFL/copyright/modification material | Bind actual embedded font input to its containing output and explicit material coverage | Root product license or lack of a standalone TTF cannot replace this mapping |
| Sidecar -> patched source and selected dependencies | Exact revision/patch/lock/build inputs and output, with component/material coverage | A recipe, graph or old binary result is not the final package; unresolved source/rights-holder questions remain HOLD |

Use the existing official Wintun report and repository license as evidence sources;
this document introduces no replacement license or legal conclusion. Selection of
real destinations, identifiers and signature authorities remains outside scope.

## Windows destination rejection contract

This is a conservative lexical acceptance boundary for a future audit, not a
filesystem resolver or a claim that a destination is protected. Keep a symbolic
approved root separate from a relative path. Use a single canonical separator and
reject noncanonical spellings rather than silently rewriting them.

Reject empty components, dot/dot-dot traversal, leading separators, drive-relative
or absolute paths, UNC/device namespace forms, colon/ADS syntax, NUL/control
characters, wildcard characters, trailing dot/space components and reserved DOS
device basenames (including extension forms). Reject duplicate destinations,
Windows case-insensitive aliases, file/directory prefix collisions and collisions
between installed files and recipient-facing materials. Do not use host-dependent
case folding as proof of Windows equivalence: if the future implementation cannot
establish an unambiguous comparison key, reject the record pending review.

A lexically valid path is not evidence against reparse points, hardlinks, ancestor
replacement, ACL defects or concurrent changes. Those require later handle-based
filesystem and installation evidence. No such inspection or mutation occurs here.
Do not introduce user-specific paths, configuration, secrets or private receipts
as package destinations, sources or evidence payloads.

## Acceptance matrix for a future pure validator

These are test-vector requirements, not tests executed in this documentation stage.
All values in future fixtures must be synthetic; use no real installation root,
certificate identity, user address or private artifact.

| ID | Synthetic scenario | Required result |
| --- | --- | --- |
| C1 | Unique role-correct records, explicit acyclic edges, observed byte identities and required material coverage | CONTRACT_CONSISTENT only; never RELEASE_ACCEPTED |
| C2 | Duplicate ID, unresolved/wrong-role reference, self-containment or production/containment cycle | REJECT; identify fixed error category without private values |
| C3 | Same claimed object with different SHA-256 or byte length | REJECT; no preferred copy selected |
| C4 | DLL material absent, truncated/different material identity, or coverage points to the wrong DLL | REJECT the claimed closure; no PBL delivery pass |
| C5 | Embedded font has no material edge, or broad product license is offered instead | REJECT the claimed closure |
| C6 | Tool-only record is treated as an installed member, or generated output has no observed producer/output edge | REJECT the claimed classification/closure |
| C7 | Absolute/UNC/device/drive-relative, traversal, ADS, NUL/control, reserved basename or noncanonical path | REJECT before any filesystem action |
| C8 | Case alias, trailing-dot/space alias, duplicate or file/directory prefix collision | REJECT, including collisions across material and installed-file roles |
| C9 | Source, signature, material applicability or actual package-member observation is unknown | HOLD; never promote missing evidence into an accepted arrow |
| C10 | Signing changes bytes but only the unsigned identity is recorded | REJECT claimed signed-output binding |
| C11 | A field is explicitly not applicable with role-specific evidence | Record that limited conclusion; do not treat it as observation or blanket waiver |
| C12 | Fully consistent synthetic manifest with no actual final package | CONTRACT_CONSISTENT; final payload, runtime, signature and installation gates remain HOLD |

Missing, unknown, not observed and not applicable must remain distinct. An
unsupported/unknown field or schema version must fail closed in a future validator;
it must not be dropped while reporting closure. Error output should use fixed
categories/counts, not paths, raw records, hashes or user data.

## Acceptance and stop conditions

This stage is accepted only as a reviewed design with explicit cross-reference
and rejection semantics beyond the inventory. No actual package, signature,
material delivery, filesystem safety or installer behavior is accepted. R2/R4,
P0/N and VM/lifecycle gates remain unchanged. The Phase C fixed-sidecar availability
blocker is independent and is not worked around by this contract.

Stop if an existing equivalent contract makes this redundant, if implementing it
requires product/layout/signing/legal decisions, or if source/material identity
conflicts arise. Unknown source/rights-holder, notices, lineage and permission
remain HOLD. Do not generate a placeholder complete manifest or infer clearance
from synthetic consistency. Real candidate binding and a pure audit implementation
are separate future stages requiring review.
