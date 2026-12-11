# R4 payload manifest contract checker

This standalone, dependency-free Rust crate validates only typed records and
references supplied in memory. Its fixed result categories never include
caller-provided paths, digests, or raw records. Synthetic consistency is not
release acceptance, legal clearance, or evidence that a real package is safe.

Unknown source, signature, material-applicability, and package-member evidence
remains `HOLD`. Contradictory records are `REJECT`. An explicitly scoped
not-applicable claim returns a limited `HOLD`; it is not treated as observed
evidence or a waiver. The checker performs no filesystem, network, process,
signing, or MSI operation. It is deliberately separate from the MSI audit root
and its synthetic authoring tests.

The `transaction` module is also an in-memory decision model. It calls the
manifest validator itself, then requires fixed synthetic old/new package and
installed-image records with distinct observed byte identities. Its typed
phases record intent before returning a requested action; callers must not
interpret those returned decisions or caller-supplied synthetic observations as
real owner-wait, service-switch, compatibility, recovery, or installer proof.
The model has no persistence or side effects. Within one retained instance,
missing, pending, corrupt, unsupported, or otherwise unknown recovery state is
`HOLD`, and a held intent is not replayed. `FreshSyntheticAttempt` is an
explicit model input, not proof that a real installation is new or exclusively
owned; separate model instances do not provide a lease or durable replay
protection. Synthetic commit and compensation results are not release
acceptance or proof of a clean install/rollback, and establish no actual
filesystem, service, or user-data behavior.

Destinations carry an opaque symbolic root claim separately from a canonical
relative path. The symbol is not mapped to a real product directory or layout:
an unknown root remains `HOLD`, and an explicitly unsupported or malformed root
is `REJECT`. Collision checks compare relative paths only within the same
symbolic root.

Run the pure contract tests and static checks with:

```text
cargo fmt --manifest-path tools/payload-manifest-contract/Cargo.toml -- --check
cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets -- -D warnings
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets
```

`CONTRACT_CONSISTENT` means only that the submitted synthetic graph satisfies
this structural contract. This crate has no `RELEASE_ACCEPTED` outcome and does
not clear R2/R4 release gates.
