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
