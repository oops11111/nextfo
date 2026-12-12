# Nextfo fork modifications and attribution clarification

This fork retains the upstream Apache-2.0 [LICENSE](LICENSE) and existing source
notices. This record identifies fork changes; it does not assign a new copyright
owner, add a separate license grant or establish complete provenance/legal clearance.

## Fixed source and modification scope

Base: `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a` (tun-rs 2.8.16).
The conflict-resolved helper reversal and bounded retry follow-up were merged by
[PR #1](https://github.com/oops11111/tun-rs/pull/1) as
`670271e3302e735089ac867912d8747be8ca3c67`. This append-only follow-up adds
prominent file notices and this clarification; it does not rewrite those commits
or change their executable code, dependencies or feature selection.

| Surviving changed file | Fork modification/addition identified by the file notice |
| --- | --- |
| Cargo.toml | Remove Windows features used by the reverted orphan helpers; retain the package/dependency versions and remaining features |
| src/platform/windows/device.rs | Remove orphan-helper selection and broad create retries; keep explicit same-name open fail-closed and return the GUID definition to TAP |
| src/platform/windows/tap/iface.rs | Restore the local adapter GUID while retaining later TAP/SetupAPI code |
| src/platform/windows/tun/create_retry.rs | Add a bounded policy and fake tests; production supplies the CreateAdapter name-conflict code, with at most three calls and 250/500 ms waits |
| src/platform/windows/tun/mod.rs | Remove orphan-helper modules/export and apply the policy only to CreateAdapter; retain external DLL loading and remaining API calls |

The merged tree removed `tun/adapter.rs` and `tun/adapter_win7.rs`. Removal from
this candidate does not retroactively decide their historical origin or license.
Existing copyright/attribution notices are retained; root LICENSE and file notices
do not substitute for any applicable downstream redistribution materials.

## Historical audit trailer and unverified attribution

The historical commit includes the trailer
`Co-authored-by: Nextfo source audit <audit@example.invalid>`.
The reviewed source records do not establish a verified identity or rights holder
for that trailer. It must not be used as evidence of a legal person's authorship,
copyright ownership, maintainer identity or permission grant. This clarification
invents no replacement identity or copyright owner. The file notices identify
maintenance-fork changes only; they do not cure the authorship/rights uncertainty.
Historical commit metadata is preserved, not rewritten by this follow-up.

## Downstream and verification boundary

This notice-only commit has a new source identity. Nextfo's existing consumer pin
and its older build/test records remain bound to their recorded revision until a
separately reviewed re-pin updates all source/lock/hash/material evidence and runs
the required validation. No DLL, installer or distribution acceptance follows
from these notices, fake tests, or CI; outstanding R2/R4 evidence gates remain.
