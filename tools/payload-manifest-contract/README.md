# R4 payload manifest contract checker

By default this standalone Rust crate validates only typed records and
references supplied in memory. Its fixed result categories never include
caller-provided paths, digests, or raw records. Contract consistency is not
release acceptance, legal clearance, or evidence that a real package is safe.

Unknown source, signature, material-applicability, and package-member evidence
remains `HOLD`. Contradictory records are `REJECT`. An explicitly scoped
not-applicable claim returns a limited `HOLD`; it is not treated as observed
evidence or a waiver. The default profile performs no filesystem, network,
process, signing, or MSI operation. It is deliberately separate from the MSI
audit root and its synthetic authoring tests.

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

## Optional file journal

The default feature set remains filesystem-free. The optional `fs-journal`
feature enables a separate append-only journal component. It validates a
caller-supplied manifest internally, binds records to its canonical digest and
the selected old/new package and installed-file identities, then performs
bounded create/write/`sync_all`/read-back checks through one retained read/write
file handle. A nonblocking per-file lock is held for the writer lifetime;
inspection takes its own short lock after the writer is dropped and returns the
fixed `Busy` result while a writer holds the file. The feature does not change
the in-memory `transaction` model or provide installer, MSI, service, or
filesystem replacement operations. A journal receipt is evidence that the
component observed the specified bytes on read-back; it grants no permission
to execute an operation and does not prove a real owner or system state.

Journal format v1 is a bounded sequence of fixed-size frames. Each frame
contains a magic/version, frame length, monotonically increasing sequence,
runtime attempt identifier, manifest SHA-256, fixed intent/result tags,
previous-frame digest, and a SHA-256 digest over domain-separated canonical
frame bytes. The digest detects accidental alteration; it is not a MAC,
signature, authentication, or authorization. No paths, free-form errors, or
raw manifest text are stored in the journal. Readers reject truncation,
unsupported versions/tags, digest or sequence mismatch, and oversized input.
Pending and unknown outcomes are returned only as non-success recovery statuses;
they never create a live writer or receipt. Readers never truncate, replay, or
treat missing or corrupt state as fresh. Receipts are in-memory values bound to
one journal instance and attempt; they cannot be reconstructed after restart.
An inspection attempt during a live writer returns `Busy` without parsing a
partial snapshot; after the writer handle is dropped, cold inspection may parse
the stored claims.
`RecordedConfirmations` means only that every parsed result tag was
`Confirmed`; it does not assert that an external action actually completed or
that the transaction is complete.
A valid observed prefix cannot prove that no complete trailing frame was
removed; there is no external anchor or authentication claim.

The component uses a cooperative per-file lock and a caller-owned trusted
directory. The lock does not provide global single-install or cross-attempt
exclusion and does not protect against an uncooperating writer. It does not
validate reparse points or provide race-free path resolution. The test suite
creates and cleans only its own uniquely created temporary directories. This
is not an ACL/reparse-point hardening claim. `sync_all` and read-back do not
establish directory-entry durability, power-loss survival, or crash-safe
installation. Standard `File` drop has no close-error result; tests do not
verify an OS close error.

Feature-enabled checks:

```text
cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features fs-journal -- -D warnings
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features fs-journal
```

J1–J7 acceptance vectors cover: (J1) real temporary-file intent persistence
and same-handle verification before receipt; (J2) cold inspection after the
writer drops without restoring a live receipt;
(J3) truncated, corrupt, unsupported, and oversized records; (J4) injected
write/sync/read-back failures with sticky first failure and
preserved bytes; (J5) pending/missing/corrupt recovery holds without replay;
(J6) cross-instance, cross-attempt, stale, duplicate, and late receipt
rejection; (J7) changed read-back, broken digest chain, repeated/gapped or
overflowing sequences. Existing transaction-model assertions remain intact.

These checks establish only the bounded component behavior. They do not prove
ACL/security policy, directory durability, power-loss or process-kill recovery,
multi-process concurrency, service/installer integration, clean-VM behavior,
signing, or release acceptance.
