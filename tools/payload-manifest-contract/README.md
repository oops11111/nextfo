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
fixed `Busy` result while a writer holds the file. The feature does not
provide installer, MSI, service, or filesystem replacement operations. A journal receipt is evidence that the
component observed the specified bytes on read-back; it grants no permission
to execute an operation and does not prove a real owner or system state.

Journal format v1 remains readable for inspection only, but new journals and
records are written only as format v2. Recovery records (format v3) are
appended only to v2/v3 journals: the recovery writer refuses a v1 journal,
so a v1 interrupted transaction can only hold for manual adjudication; it is
never migrated or resumed (I-14). Both formats use bounded fixed-size frames with
magic/version, frame length, monotonically increasing sequence, runtime attempt
identifier, manifest SHA-256, operation/result tags, previous-frame digest, and
a SHA-256 digest over domain-separated canonical frame bytes. V1 and v2 use
different record magic, versions, and digest domains; a journal cannot mix the
two formats. V1 supports the original four operation tags. V2 retains those
tags and adds `StageImage`, `AcquireStartBarrier`, `RestoreStartMode`,
`RequestServiceStart`, and `CheckServiceHealth`. Readers accept historical v1
records but reject v1 records using v2-only tags. The digest detects accidental
alteration; it is not a MAC, signature, authentication, or authorization.
Anyone with write access can forge a complete self-consistent journal, so
production journals live only in the protected namespace and the raw
writer constructor is crate-private (I-13). No
paths, free-form errors, or raw manifest text are stored in the journal.
The v2 change is limited to record framing/domain and operation-tag support;
manifest and scope binding domains are unchanged.
Readers reject truncation, unsupported versions/tags, digest or sequence
mismatch, and oversized input. Pending and unknown outcomes are returned only
as non-success recovery statuses; they never create a live writer or receipt.
Readers never truncate, replay, migrate, or treat missing or corrupt state as
fresh. V1-only binaries do not understand v2 journals; this change does not
rewrite or migrate existing journals. Receipts are in-memory values bound to
one journal instance and attempt; they cannot be reconstructed after restart.
An inspection attempt during a live writer returns `Busy` without parsing a
partial snapshot; after the writer handle is dropped, cold inspection may parse
the stored claims.
`RecordedConfirmations` means only that every parsed result tag was
`Confirmed`; it does not assert that an external action actually completed or
that the transaction is complete.
A valid observed prefix cannot prove that no complete trailing frame was
removed; there is no external anchor or authentication claim.

The operation tags are caller-supplied claims; the journal does not enforce a
complete service or installer schedule. In particular, `RestoreStartMode` may
itself cause a service start and therefore has its own explicit intent/result.
`RequestServiceStart` confirmation is not a health observation; callers record
`CheckServiceHealth` separately. The protected writer enforces the canonical
operation order (I-12); the recovery planner in installer-support is the
single recovery decision logic. The former offline synthetic transaction
model was removed (I-20) so the two cannot drift.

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
overflowing sequences; (J8) an independently fixed v1 intent/result vector
that remains readable without rewriting; (J9) v2 writes for all nine operation
tags while v1 rejects the five new tags; and (J10) mixed-format chains, mismatched
magic/version pairs, wrong digest domains, and checksum-valid unknown tags.

These checks establish only the bounded component behavior. They do not prove
ACL/security policy, directory durability, power-loss or process-kill recovery,
multi-process concurrency, service/installer integration, clean-VM behavior,
signing, or release acceptance.

## Optional Windows handle observations

The opt-in `windows-handle-facts` feature adds Windows-only observations for a
borrowed `File`: handle-reported file kind, reparse-point attribute, link
count, and a filesystem-provided identity that can compare two handles while
both remain open. `FILE_TYPE_DISK` is an API classification; it does not prove
a local physical disk or path. The observation borrows the same handle; it
does not read file contents, change the cursor, close or reopen the file, or
resolve a pathname. The two metadata queries are separate and are not an
atomic snapshot. Fixed errors reject unsupported identity or handle types
without exposing OS error text, paths, or identifiers.

These facts do not establish how the caller opened the handle, whether an
initial path lookup followed a reparse point, a protected root or ACL, stable
identity across time, or authority to perform an operation. Filesystem support
can vary; only the tested host profile is observed. This optional feature is
independent of `fs-journal` and is not enabled by default. The standalone tool
lock adds `windows-sys` 0.61.2 and `windows-link` 0.2.1. Their selected MIT
license text is the same byte-identical text already retained in the
repository's content-addressed [MIT material](../../licenses/ui-cli-selected/c2cfccb812fe482101a8f04597dfc5a9991a6b2748266c47ac91b6a5aae15383-license-mit);
this is not final-payload clearance.

On Windows, the feature tests use only uniquely created temporary files,
hard links, and a rename in their owned temporary directory. Cleanup removes
only tracked files and that directory. A native query-error case is not
fabricated or tested.

```text
cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features windows-handle-facts -- -D warnings
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features windows-handle-facts
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --doc --features windows-handle-facts
```

## Optional Windows relative child open

The opt-in `windows-relative-child` feature opens one existing child relative
to a caller-supplied directory `File`. It accepts one bounded component,
requests read-attributes access, uses `FILE_OPEN` with
`FILE_OPEN_REPARSE_POINT`, and checks the returned handle's type and reparse
attribute before returning its owned handle. It never creates, overwrites, or
deletes a child. A child borrow keeps the supplied root `File` borrowed, but
does not prove how that root was opened or prevent unsafe/raw-handle use by the
caller. This is not a trusted-root, ACL, path-provenance, journal, or installer
primitive.

The process-local nonblocking gate covers this primitive's root/child metadata
queries and open operation. An unexpected `STATUS_PENDING` retains the stable
request and cloned root handle until process exit and immediately refuses later
calls through this primitive; it does not inspect pending outputs or claim
cleanup. A shared fake completion seam covers this pending decision; an actual
OS `STATUS_PENDING` was not observed (`NOT_RUN`). A missing child was exercised
and returns `OpenFailed`. No native query-error condition was fabricated or
claimed as tested. Other code using the handles or Windows APIs is outside this
gate. Native query failures are fixed errors without paths or OS text.

Windows tests use uniquely created, owned temporary directories and children.
They check relative opening, missing/type-mismatched children, a held root
across rename and same-name replacement, and temporary file/directory symlinks with
`ALLOW_UNPRIVILEGED_CREATE` requested, without requesting elevation or changing
privileges. If that symlink cannot be created, the test fails as blocked rather
than silently skipping it. Cleanup removes only tracked files and directories
nonrecursively. These tests do not establish behavior for other filesystems,
protected roots, ACLs, services, installers, or every Windows profile. The
`windows-relative-child` feature forwards SDK features on the already-audited
`windows-sys` dependency; it adds no package or lockfile entry and is off by
default.

```text
cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features windows-relative-child -- -D warnings
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features windows-relative-child
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --doc --features windows-relative-child
```

## Optional Windows handle security facts

The independent `windows-handle-security-facts` feature observes the owner and
bounded DACL representation through a caller-owned `File` handle that must
already permit `READ_CONTROL`. It does not change ACLs, evaluate whether a
caller is authorized, or establish path provenance, a protected root, or
installer authority. The returned owner and ordered basic allow/deny ACE facts
are observations, not a security decision. Absent, null, empty, and populated
DACLs remain distinct. Unsupported or complex ACEs fail closed as
`UnsupportedAce`; they are not silently omitted. SID bytes have no formatting
or account-name lookup API.

The Windows query requests one security descriptor with owner and DACL
components; only a nonnull descriptor returned on API success establishes the
single allocation owner. Failure outputs are untrusted and are not dereferenced
or freed. Component pointers are borrowed from the descriptor and are never
separately freed. The descriptor is validated, required to be self-relative,
bounded to 65,536 bytes, copied to owned storage, and then released before
parsing. A release failure is retained as unconfirmed, the allocation owner is
kept until process teardown, and it is not retried. A best-effort Drop fallback
does not produce a cleanup receipt. Fake tests exercise this one-shot ownership
rule. Native query and `LocalFree` failure paths were not forced (`NOT_RUN`).
Separate Windows queries do not make an atomic snapshot with identity, type, or
reparse observations. Filesystem/provider support may vary; only the tested
host profile is observed.

The feature is off by default and is independent of both `fs-journal` and
`windows-relative-child`. It forwards the already-present `windows-sys`
0.61.2 Security and Security Authorization SDK features; it adds no package or
lockfile entry. The selected MIT terms are already retained in the
content-addressed [license material](../../licenses/ui-cli-selected/c2cfccb812fe482101a8f04597dfc5a9991a6b2748266c47ac91b6a5aae15383-license-mit);
this is not final-payload clearance.

Windows native tests observe only uniquely created ordinary files in their
owned temporary directory and check that an owner was returned, the DACL state
matches the reported ACE count, and bytes and cursor position are unchanged.
Cleanup removes only tracked files and the exact directory. These tests do not
mutate ACLs or exercise protected paths, services, installers, networks,
elevation, or product operations. The component itself does not claim that a
caller-supplied file handle refers to a local filesystem.

```text
cargo clippy --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features windows-handle-security-facts -- -D warnings
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --all-targets --features windows-handle-security-facts
cargo test --locked --manifest-path tools/payload-manifest-contract/Cargo.toml --doc --features windows-handle-security-facts
```

## Experimental protected transaction storage

The non-default `protected-transaction-storage` feature adds an experimental
bootstrap path in this standalone contract tool. Its constructor is restricted
to a process observed as LocalSystem with no thread impersonation token. It
checks the fixed `FOLDERID_ProgramData` profile and then walks a volume-root
handle to `ProgramData\Nextfo\installer\transactions`; the implemented
profile is deliberately narrow and rejects unsupported drive/path/filesystem
observations. This is not wired into the product, service, installer, or a
System worker.

New `Nextfo` and `installer` directories use an explicit protected DACL so
ordinary inherited ProgramData child-creation ACEs do not make the dedicated
application namespace inconsistent. Shared volume-root and ProgramData
handles are validated but are not ACL-modified and do not deny delete sharing.
Only the dedicated app namespace denies delete sharing; an exclusive sharing
lease is held on `transaction.lock`. The `transactions` leaf must be created
by this call. A collision or any pre-existing leaf is inspection-only/HOLD;
existing lease or journal files are never created, repaired, truncated, or
replayed. Every successfully parsed existing journal summary is marked
`ReconciliationRequired`, including apparently complete records. Missing,
empty, corrupt, or unavailable state remains HOLD through a fixed error result
and is never repaired here. Journal records are not external-effect receipts
or operation authority.

Cancellation is cooperative at effect boundaries and cannot interrupt a
synchronous filesystem call already in flight. If a namespace object may have
been created before a later failure, the returned fixed error preserves both
the first failure category and the possibility of residual state. No cleanup
by pathname is attempted. A pending relative NT request retains its stable
request, ancestry and any lease; it makes the shared process-local request
gate sticky and reports no completion or cleanup receipt. Existing journal
bytes and path-based journal behavior remain unchanged.

The protected feature reuses the already locked SDK dependencies and adds no
package or lockfile entry. The SDK feature forwarding is opt-in and does not
change default or prior helper profiles. This implementation stage has not
run the protected factory, LocalSystem/thread-token probe, Known Folder API,
ProgramData walk, ACL creation, or protected lease/journal path (`NOT_RUN`).
An owned-temp low-level test checks same-process exclusive file sharing and
release; it is not a cross-process or protected-root lease test.
Pure policy and lifecycle tests do not establish that the production
ProgramData profile is accepted. It does not implement I2 external
reconciliation, installer/service integration, crash recovery, or release
acceptance.

## Optional Windows service-owner observation

The default-off `windows-service-owner-observation` feature exposes a read-only
observation for the fixed `NextfoGuard` SCM entry. It requests only SCM connect
and service query access, and opens the reported process with limited-query and
synchronize rights. It retains the service and process handles and records a
private process creation-time observation; it provides no caller-supplied PID
constructor, raw-handle access, stop/delete operation, image-path check, or
positive transaction receipt.

SCM state is a potentially lagging snapshot. PID and creation time, even with a
retained handle, do not prove that a service generation or loaded image is
authorized for replacement. Polling observes only the same process handle;
unknown and exited outcomes are sticky. Native handles receive one best-effort
close attempt on drop; the fake ownership tests do not claim that an OS close
succeeded.

The production observation entry point is not called by tests. This stage has
not queried the real SCM, opened a real service process, stopped/deleted a
service, read an image path, or established installer, journal, P0, VM, or
release acceptance (`NOT_RUN`).
Although this code does not modify service state, retaining its service handle
can delay completion of a deletion already requested by another actor; callers
must drop the observation promptly. This stage does not test `DeleteService`.

## Optional service-image staging

The default-off `protected-image-staging` feature builds on
`protected-transaction-storage`. `stage_nextfo_service_image` accepts the same
live `ProtectedJournal`, its manifest/scope, and an already-open source file. It
rechecks the writer attempt and manifest binding, requires the source bytes,
selected package member, and installed-file record to have the same SHA-256 and
length, and requires the manifest destination to name the computed
`images/<generation>/nextfo-cli.exe` below the validated Program Files
`Nextfo` root. The input package record in this slice represents the expanded
executable member, not an MSI/ZIP container.

`StageImage` intent is written before creating a missing `images` container,
generation directory, or executable. New generation/file creation is
create-only. The returned opaque `StagedServiceImage` retains the target file
and ancestry handles; `verify_staged_service_image` rechecks those same handles
and current bytes. Its integrity result does not prove signer, source
authorization, final payload status, or permission to select the image for
execution. Windows positional reads/writes move the source and destination
handle cursors. If an error follows a possible namespace or byte effect, the
component records/retains an unknown outcome and does not delete or retry the
partial generation.

Generation retention (I-18): the generation name binds attempt and candidate
bytes, so each upgrade attempt stages one new `images/<generation>` directory
holding one executable; directories are never deleted by staging, recovery,
or transaction close-out, and accumulate one per attempt until reclaimed.
Reclamation is owned by the R4/R5 uninstall/upgrade contract, not this
component. Its preconditions: the transaction that staged the generation is
terminal and closed out, the stored SCM binary path no longer references
that generation, and no running service process maps it. Until that
contract is implemented, generations are retained; hosts must not blindly
delete them, because a retained generation may be the rollback target or
the currently registered image.

This feature performs no SCM query or mutation, service stop/start, image
switch, installer action, signature check, or release operation. Tests use
owned temporary files/directories and fake ordering seams; they do not call the
production Program Files/ProgramData factories. The LocalSystem actor probe,
Known Folder lookup, production namespace validation, and production image
staging path remain `NOT_RUN`. A staged hash is not signer or release evidence.

The same `protected-image-staging` feature also provides an old-image binding
for the expanded executable member: the old package-member and installed-file
records must have identical digest and length, and the selected old path must
be a supported canonical service-executable path. It opens that file through
the retained namespace handles, checks its bytes, EOF, and single-link
identity, and keeps the file and ancestry handles alive. This specialized
check does not narrow the general manifest or journal model. It performs no
SCM query and does not establish which bytes a running process mapped.

## Optional offline package-input producer

The default-off `manifest-inputs` feature enables the
`nextfo-package-inputs` binary. It reads two caller-supplied expanded service
image package-member files and streams their actual bytes into SHA-256 and
length identities. Its input and output use a bounded fixed-order UTF-8
`key=value` format so this standalone tool adds no dependency or lockfile
entry. The input spec has exactly these eight lines, in this order:

```text
schema_version=1
old_package_member_id=old-package
old_installed_file_id=old-installed
new_package_member_id=new-package
new_installed_file_id=new-installed
destination_root_symbol=ProgramFilesNextfo
old_staged_member_path=<local staged file path>
new_staged_member_path=<local staged file path>
```

Use concrete local paths in the spec. Relative paths resolve beside the spec;
absolute paths are used as supplied. LF and CRLF line endings are accepted,
but mixed line endings are rejected. The tool never copies paths into its
output or error text. Unknown, repeated, reordered, empty, malformed, or
oversized fields are rejected. Generation validates and hashes both files
before creating output and refuses to overwrite an existing output. It writes
and syncs a unique sibling temporary file, then hard-links complete bytes to
the final path; filesystems that do not support same-directory hard links
fail closed without creating a partial final artifact.

```text
cargo run --locked --offline --manifest-path tools/payload-manifest-contract/Cargo.toml --features manifest-inputs --bin nextfo-package-inputs -- generate <spec.txt> <inputs.txt>
cargo run --locked --offline --manifest-path tools/payload-manifest-contract/Cargo.toml --features manifest-inputs --bin nextfo-package-inputs -- verify <spec.txt> <inputs.txt>
```

The generated bundle is deterministic for the same IDs and staged bytes. It
contains observed package-member hashes, selected package/installed record
IDs, and the fixed `attempt-bound-service-image-v1` destination strategy. It
does not contain an attempt ID or a concrete generation path. The accessor
`PackageInputBundle::planned_new_destination_path(attempt)` computes the
relative generation path through the same helper used by the journal. The
opaque bundle's `read_verified` entry point returns a value only after
re-reading the supplied files and checking exact canonical output bytes.

`bind_journal_scope` matches the bundle against the caller's complete validated
Manifest, including the installed records and `Installs` relations, and
requires copy-as-is byte identity for the old/new expanded executable members.
The caller still gives the returned scope and its original attempt to the
existing journal API, which remains the transaction-binding authority. A
trusted host must independently observe the old installed file; this tool does
not claim that the staged old member is installed. Actual post-install
observation is always absent. The bundle is not a complete release manifest,
signature authorization, installer execution, installed-file observation, or
release acceptance. Reentry must use the original attempt from verified
journal history; if the trusted host cannot supply it, it must hold.

Use a static, operator-controlled local staging tree, including the working
directory and the output directory. Drives must be local and unmapped. The
tool cannot detect mapped drives or remote mounts. Keep files and directories
unchanged during each operation. The path checks do not prevent replacement
between metadata inspection and use.

The producer rejects UNC and device paths, reserved DOS device names,
drive-relative paths, Windows root-relative paths and alternate data streams.
It checks directory components in order, including directories before `..`,
and rejects symbolic links and Windows reparse points (C-25). Inputs must be
regular files. Generation requires a new output path and never replaces an
existing entry. This offline feature has no product or installer-support
wiring and does not execute staged files or access the SCM.

## Optional offline recipient tree comparison

```text
cargo run --locked --offline --manifest-path tools/payload-manifest-contract/Cargo.toml --features manifest-inputs --bin nextfo-package-inputs -- verify-tree <trusted-list> <expanded-root>
```

Use an independently reviewed list **outside** the static, operator-controlled
local directory. Include every expected regular file, including all applicable
NOTICE files, license materials and product binaries. A list generated from
the directory under test cannot establish what should have been delivered.

The list is UTF-8 without BOM, up to 1 MiB and 1–4096 lines, in any order.
Use LF or consistent CRLF with an optional final newline. There is no header,
blank line or comment. Each line has three fields separated by literal tabs.

```text
<64 lowercase SHA-256 hex digits><TAB><byte length><TAB><relative path>
```

Lengths use decimal digits without leading zeros, from 1 through 1073741824.
Use ASCII paths up to 512 bytes and 16 components, with forward slashes and
exact case. Standard Windows destination restrictions apply. Do not list
directories. Parent directories are implied, and extra directories (even
empty ones), missing or extra files, case aliases and file/directory conflicts
fail verification. The same local path and link restrictions described above
apply to both arguments and all entries.

This read-only comparison checks names, lengths and file digests. It does
not execute files, authenticate the list, infer license obligations, verify
signatures or authorize release. It assumes static paths throughout and
does not defend against concurrent filesystem changes.
