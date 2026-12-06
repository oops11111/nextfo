# R2: official Wintun prebuilt terms and remaining artifact evidence

Date: 2026-12-06 (Perth). Source baseline: `d6ea4645bcbb1ae9c677a6d21acfdf61a1f2d5fa`.
**R2/R4 remain HOLD. This is an evidence update, not distribution approval or legal advice.**

## Stage contract

- Dependencies: [M2](../m2-clash-rs-license.md), [M3](../m3-wintun.md) and the [separate input/artifact matrix](release-r2-r4-input-artifact-binding.md).
- Scope/deliverable: distinguish published prebuilt-DLL conditions from final candidate and notice evidence. No new source-provenance conclusion or dependency audit.
- Validation: official text reading, fixed-reference review, relative-link/privacy/whitespace checks; required repository CI remains a merge gate. No binary/archive download, Cargo, build, runtime, system access or maintainer contact.
- Acceptance: every condition below has a source and an explicit unresolved artifact check. Stop distribution if a required condition cannot be demonstrated; confirmed incompatibility stops the affected route. No runtime or release acceptance follows from merging this document.

## Primary evidence and limits

The [official website](https://www.wintun.net/) separates GPL driver source from signed prebuilt DLLs and identifies 0.14.1 with ZIP SHA-256 `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`. This is a published identity, not a newly verified download. Its license text is available through the [official repository](https://git.zx2c4.com/wintun/tree/prebuilt-binaries-license.txt?h=0.14.1); that endpoint was unreadable through this stage's web reader. The text was read from the [fixed project mirror](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/prebuilt-binaries-license.txt), already cited by the input/artifact matrix. No ZIP member comparison was performed.

| Published text | What remains necessary for Nextfo |
| --- | --- |
| Sections 1–2 limit the grant to exact official ZIP DLL contents and lawful use. | Bind actual architecture/member bytes, origin and signature to the candidate; M3's historical DLL digest is not a new verification. |
| Section 3(d) has a redistribution exception for accompanying software using only the supplied header API; otherwise prior written consent is required. | Review the whole candidate integration, including the selected fork, against that condition. A dynamic-loader export list alone is insufficient. |
| Sections 3(a–c) restrict modification/derivation and removal of proprietary notices; 3(e) restricts endorsement. | Preserve original DLL bytes and notices; review package labels and marketing. Source-helper attribution is a separate question. |
| Sections 4–6 disclaim warranties/liability and terminate rights on noncompliance, requiring deletion and cessation of distribution. | Preserve the applicable agreement and track compliance separately from Nextfo's Apache license. |

The [fixed packaging source](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/wintun.proj#L87-L93) puts the agreement in `wintun/LICENSE.txt`. Neither this placement nor the reviewed agreement expressly imposes redistribution of the entire ZIP. Including the unmodified agreement in Nextfo third-party materials is the conservative packaging requirement already recorded in M3; it is not presented here as an independently identified express whole-ZIP or separate-license-file clause.

## Unclosed gate and independent issues

No actual release payload, original license-payload bytes, final notice destination, candidate signature or complete API-only mapping was verified here. The published exception is a conditional route, not evidence that a candidate satisfies it; no incompatibility determination follows from this text-only review. Before distribution, bind the actual DLL and agreement to the final payload manifest and review integration/notice preservation. Missing evidence remains HOLD.

The [sock2proc gap and removal recipe](../m2-clash-rs-license.md#23-待处理sock2proc) remain independent: this DLL agreement grants no permission for that Rust source or for disputed helper fragments. The [tun-rs provenance review](tun-rs-provenance-review-2026-12-04.md) and existing R4 material/payload holds are unchanged. Unknown lineage is not proof of GPL derivation; these binary terms neither prove independence nor cure source authorization gaps.

No private paths, receipts, candidate binaries or license text are published with this update. CI checks document/repository consistency, not legal permission, signature validity or runtime behavior.
