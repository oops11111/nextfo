# R4 current UI source binding

Date: 2026-12-12. Status: bounded source binding for the current UI/CLI graph. The final payload and recipient notice remain unbound.

## Historical registry record

The immutable [176-row UI/CLI registry crosswalk](release-r4-ui-cli-selected-material-crosswalk.json) remains unchanged (SHA-256 `bfc742b313ccb6961ad4dbd2f9443915d64f780494843d612d320b20db739479`). This overlay retains its 175 non-`egui_glow` rows by canonical digest `cf249198c31836fa1cb6118994b1aa7e52e16865d67a9d61890d878c446093eb` and verifies all 175 name/version/source/checksum identities and selected-feature unions against the current lock and captured normal/build tree. Their existing row-level review states are inherited without escalation.

The historical registry `egui_glow 0.37.0` row remains `OPEN` in that record because it describes the original registry source and unresolved shader. It is not evidence for the local modified component below.

## Current local component

`egui_glow 0.37.0` is now a modified local path source at `vendor/egui_glow-0.37.0`; it is not an added Nextfo workspace member. The root patch redirects only this package. The selected dependency/features and lock graph are otherwise unchanged. All 13 current local files match the reviewed S1 inventory and hashes in [the source override report](release-r4-egui-glow-local-override.md).

The upstream declaration remains `MIT OR Apache-2.0`. For the combined modified component, the reviewed route selects Apache-2.0 and identifies the Nextfo-authored shader calculation under that option. The upstream MIT text remains preserved, and the complete selected Apache-2.0 terms are included at `vendor/egui_glow-0.37.0/LICENSE-APACHE`; this does not claim upstream licensed the new calculation. The exact local source inventory and material digests are recorded in [the overlay JSON](release-r4-ui-current-source-overlay.json) (SHA-256 `e79f95feb73581ea0dda3e92d67f769ee4db4607c5f5bd42655631b7cff01d8e`).

## Graph observation and limits

The Windows x64 UI/CLI normal/build graph was observed at source revision `052279983171e28c0ae096037dd2c184f82d5a8e`: 23,795 lines, 872,794 bytes, SHA-256 `dd476a9709f4fe008bc6253d0e0d3651a2c6ac923b20587c8ee6f562bc429cf1`. It has 186 distinct package labels including the local source; the 175 retained registry rows join exactly. This observation predates current base `08ae2efeba1d8f41ab0b16c9873917367d7af14b`. The intervening merged changes are material/report/checker updates, and current `Cargo.toml`/`Cargo.lock` hashes match the recorded inputs; the graph was not rerun at this base.

The prior recorded candidate inputs predate this local override; none is rebound here. This binding does not establish candidate membership or produce a fresh binary. The separate [SR3 graphics observation](ui-ordered-dither-sr3-graphics-fixture.md) is limited to its observed Windows desktop GL 3.3 / GLSL 140 profile and was not repeated here.

All rows remain `NOT_BOUND` to a recipient payload. This overlay is not a final NOTICE, package manifest, signature, installer, VM result, global rights clearance, or release acceptance. Existing R2/R4 and P0/N gates remain in force.
