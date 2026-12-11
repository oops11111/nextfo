# R4 `mlua-sys` license text material

Date: 2026-12-11 (Perth). Scope: one missing notice-text material for the already inventoried `mlua-sys@0.13.0` identity.

## Binding

The existing [source/material facts report](release-r4-cli-source-material-facts.md) records the crates.io archive as 39,487 bytes with SHA-256 `1631cda17bd6486410ab751d91f5fd4484f441589278cdad879eb3afc721a285`, and the selected VCS source as `mlua-rs/mlua` commit `a186d461c7772aed4cb0a9fa1d1899121c6450e7`, package path `mlua-sys`. Its `Cargo.toml` blob is `9324784115f0ea98e02a09d42127e8530a5134e7` and declares `license = "MIT"`.

At that same immutable source commit, the repository-root [`LICENSE`](https://github.com/mlua-rs/mlua/blob/a186d461c7772aed4cb0a9fa1d1899121c6450e7/LICENSE) has Git blob `66f2fa32dff88afeceb8d5f9e3093f6b9b604f98`, 1,182 bytes, and SHA-256 `63b61a30d3e3abcfcb1bda4b99f4eea9fdb7d6ab05fbc513461fef6cf89baf29`. The pinned package manifest is available at [`mlua-sys/Cargo.toml`](https://github.com/mlua-rs/mlua/blob/a186d461c7772aed4cb0a9fa1d1899121c6450e7/mlua-sys/Cargo.toml).

[`licenses/mlua-sys-MIT.txt`](../../licenses/mlua-sys-MIT.txt) is an unmodified byte-for-byte copy of that root license text: 1,182 bytes, SHA-256 `63b61a30d3e3abcfcb1bda4b99f4eea9fdb7d6ab05fbc513461fef6cf89baf29`, Git blob `66f2fa32dff88afeceb8d5f9e3093f6b9b604f98`. The upstream text names both `mlua` and `rlua` and retains its original copyright notices. This copy preserves that notice text for project distribution materials; it does not modify or repackage the crate archive.

## Acceptance boundary

| Item | Result | Evidence / limitation |
| --- | --- | --- |
| Exact source identity | PASS | Immutable upstream commit, package path, manifest blob and repository-root license blob are pinned above. |
| License text bytes | PASS | Repository copy matches the upstream 1,182-byte content by SHA-256 and Git blob ID. |
| Material availability | PASS, text only | The repository now has the source license text available for a future notice/payload review. The historical archive inventory still records `materials=[]`; that observation is retained and the archive is unchanged. |
| Whole-source license review | NOT ESTABLISHED | No additional source attribution or license-applicability review was performed. The manifest's MIT identifier alone is not a whole-source or legal-clearance conclusion. |
| Final notices, payload and release | HOLD | This file is not evidence that a build, generated stub, installer or release payload includes the notice. R2/R4, final NOTICE and distribution gates remain open. |

## Verification

The repository copy was checked for exact byte length, SHA-256 and Git blob ID against the pinned upstream text. The archive facts link to the existing inventory; the archive was not reread in this stage. Markdown links and whitespace were checked. No Cargo command, product build, package operation or native execution was performed for this documentation/material change; required CI remains a separate review gate.

This is a material-availability correction only. It does not close the source, build-output, package-payload or legal-review gates.
