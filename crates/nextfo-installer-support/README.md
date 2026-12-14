# Installer support

This crate currently provides a fixed read-only `NextfoGuard` stored-configuration preflight. It accepts only the registration profile declared by the service source: own-process, automatic start, normal error control, explicit LocalSystem account (`LocalSystem` or `NT AUTHORITY\SYSTEM` stored form), and the BFE dependency.

Run the executable only with the exact argument `preflight-upgrade`. Its fixed output says only whether those stored configuration fields match. It does not prove the current process token, running service owner, executable image, upgrade eligibility, or release readiness. The library function is reusable by a future synchronous action, but this crate does not yet consume the protected journal or perform an upgrade.

The command is read-only and requests only SCM connect and service query-configuration access. It does not stop, start, reconfigure, delete, or inspect a binary path. Non-Windows targets return a fixed unsupported result. Tests do not invoke SCM; actual binary tests exercise only malformed arguments.

## Opt-in start barrier source

The default-off `i2-start-barrier` library feature adds the journaled start-barrier seam used by the staged transaction below. It validates the fixed profile on one retained `NextfoGuard` service handle, records `AcquireStartBarrier` in the staged transaction's protected journal, changes only the service start type to disabled, and reads the profile back through that same handle. There is no barrier-only public entry point: a barrier without a staged image and bound old image cannot be acquired (I-4).

Transaction creation and image staging require a `ManifestAuthentication::HostVerifiedPackageSignature` attestation and refuse an unauthenticated manifest before any namespace mutation (I-6). The attestation is not proof: the host must have verified a package signature covering the manifest and image bytes; the signing identity itself is undecided and nothing here verifies a signature.

This feature adds no maintenance command to the executable. Callers must be a trusted non-impersonating LocalSystem installer host and invoke the action only at the reviewed upgrade barrier phase; the current package does not authenticate an MSI origin or provide the deferred MSI action. A failed or uncertain write/effect is held in the journal; interrupted transactions are reconciled through the recovery entry below, including pre-switch recovery that restores automatic start. A successful barrier does not prove the old service owner exited or authorize a file switch.

The feature tests use the same production ordering seam with fake service and journal adapters. They do not call SCM or the protected ProgramData factory. Subsequent opt-in source stages are described below; none establishes installation or runtime acceptance.

## Optional old-image command observation

The default-off `i2-image-stage` library feature can bind the old expanded
service executable recorded by the same live staged-image journal, verify its
installed bytes and single-link file identity, and compare the fixed service's
stored command line and configuration profile through one retained SCM service
handle. It returns an opaque owner retaining that service handle and the file
and ancestry handles; only the old image digest and length are exposed. The
feature does not change the CLI, service configuration, or journal, and does
not stop the service or authorize a switch.

The command/profile observation is about stored SCM configuration. It does not
prove which bytes a running process mapped, signer identity, release
authorization, or upgrade eligibility. Tests use fake SCM snapshots and owned
temporary files; they do not call the production SCM or Program Files path.
Actual SCM observation, production Program Files access, stop/switch/start,
installer integration, signing, VM, and release checks remain `NOT_RUN`.

## Same-transaction disable and stop source

The default-off `i2-image-stop` feature composes staged-image verification,
the disabled-start barrier, and old-owner stop over the candidate's existing
journal writer and one retained `NextfoGuard` service handle. It is a
single-use library action: it checks the old image and stored command/profile,
records the barrier intent before disabling, opens the owner pipe within the
same bounded deadline, then records the stop intent before issuing one STOP.
It confirms only after the retained peer process signals and the same service
handle reports normal STOPPED while the service remains disabled and its
stored command still matches.

Failures and uncertain outcomes preserve the candidate and acquired owners
inside fixed, private error fields; the journal phase stays held and cannot be
retried through a new claim. The successful owner retains the completed
transition capability for a later reviewed switch stage, but exposes no
switch, start, health, or restoration operation. This feature adds no CLI
verb. It assumes a trusted non-impersonating installer host; it does not
authenticate an MSI origin or itself prove that a caller is such a host.
Tests use fake service/journal/peer ports only for this composite flow. The
new action has not been run against SCM, the production Program Files root,
an installer, or a VM; switching, restoration, restart reconciliation,
signing, and release checks remain `NOT_RUN`.

## Opt-in same-transaction image switch source

The `i2-image-stop` feature now exposes a consuming switch step for the opaque
owner returned after the recorded start barrier and old-owner stop. It first
converts the staged writer through an overlapping read bridge into a strict
share-read-only handle, checks that both handle transitions identify the same
file, and rechecks the complete digest, length, EOF, ancestry and link count.
The retained file identity and link count are checked again before the
`SwitchImage` intent, immediately before the SCM change, and after readback;
share mode alone does not prevent a hard link from being added.

The switch records one `SwitchImage` intent, changes only the fixed service's
stored binary path through the same retained SCM handle, and confirms only
after a full disabled-profile and exact manifest-derived command readback.
Any mutation error, mismatch, cancellation, late journal outcome or candidate
revalidation failure remains unknown/held and keeps the owners. The API does
not start the service, restore start mode, perform health checks, roll back,
delete images or grant release/signature authorization. Tests use fake SCM and
journal ports plus owned temporary files; actual SCM, Program Files, MSI/VM,
service loading, restart, rollback and release checks remain `NOT_RUN`.

## Opt-in start-mode restoration

After a confirmed `SwitchImage`, the same `i2-image-stop` transaction owner can
be consumed by the start-mode restoration step. It records `RestoreStartMode`
before changing only the fixed service's stored start type to automatic through
the retained SCM handle, then reads back the complete profile and candidate
command on that handle and rechecks the retained image. Errors, cancellation,
readback mismatch, mutation errors and uncertain journal results keep the
owners and do not permit a retry through that transaction.

A successful result means only that the automatic-start configuration was read
back and recorded. Restoring this setting may allow the service to start; it
does not claim the service remains stopped, has started, or is healthy. Startup,
health checks, recovery, rollback and release acceptance remain separate and
`NOT_RUN`. Tests for this step use fake service and journal ports; no real SCM
configuration change was run.

## Opt-in service start request

The same `i2-image-stop` transaction can use
`disable_and_stop_staged_old_owner_for_service_start` to acquire
`SERVICE_START` before the earlier mutation steps. The existing stop-only entry
keeps its narrower rights. After the same retained service handle reads back
the restored automatic-start profile and manifest-derived image command,
`request_staged_service_start` records `RequestServiceStart` before calling
StartService once.

The request is issued only when the service is observed stopped immediately
before the call. If the handle already reports `RUNNING` or `START_PENDING`, the
action returns that observation without issuing StartService or recording this
call as a confirmed request. After a successful StartService return, the action
reads the same handle and retains a separate `RUNNING` or `START_PENDING`
observation. The journal confirmation means only that SCM accepted the request;
it does not establish process identity, successful initialization, health, or
release readiness. A failed or already-running API result, profile/command
drift, unknown status, cancellation, journal uncertainty, or late return stays
held and cannot be retried through the consumed owner.

The request has a 30-second observation budget. Synchronous SCM calls cannot be
interrupted; if one returns after the budget, the action still reads back the
same handle and returns an unknown result without claiming completion. Tests
exercise the shared fake service/journal ordering and deadlines only. The new
entry, StartService, SCM status observations, installer host, Windows VM,
startup identity/health, rollback, signing and release checks remain
`NOT_RUN`.

## Opt-in service health observation

After the same transaction records a start request (or observes automatic
startup after the confirmed image switch), `check_staged_service_health`
requires the old retained process handle to remain signaled. It waits within
one 30-second monotonic budget for the retained SCM service handle to report
`RUNNING`, opens a fresh fixed local pipe with an absolute remaining deadline,
and performs only the read-only Hello. The new pipe peer must be a distinct
process instance from the stopped owner, match the current SCM PID and remain
live. Its native process image name is compared in memory with the NT name
derived from the retained candidate file; the candidate bytes, single-link
identity, protected path ancestry, service profile and stored command are
rechecked before the same journal records `CheckServiceHealth`.

This is a bounded service-instance/path binding under the protected namespace
and trusted installer-host assumptions. It does not read a process-mapped
image file ID or prove mapped image-section bytes, network connectivity,
signature validity, or release readiness. Unknown state, peer/path mismatch,
cancellation, timeout, or uncertain journal completion does not produce a
health-confirmed owner. Fake ordering and name-comparison tests run without
SCM, the pipe server, Program Files, or the production journal factory; those
runtime paths remain `NOT_RUN`.

## Opt-in image commit marker

`commit_staged_service_image` consumes the health-confirmed transaction owner
and writes the existing `CommitImage` intent and result to that transaction's
journal. On success it releases the file, service, and peer handles owned by
that transaction owner. The caller owns the journal. Cancellation, a refused
intent, or an uncertain result returns an error that retains the owner.
Even a late cancellation after a confirmed write
does not return success. The commit marker is not a signature, distribution,
or release authorization. Tests use fake journal ports; production journal and
installer execution remain `NOT_RUN`.

## Completing an already staged upgrade

With the default-off `i2-image-stop` feature, a trusted Windows host can call
`complete_staged_service_upgrade` with the manifest, transaction scope and
`StagedServiceImage`. It disables and stops the old owner with start access,
switches the image, restores automatic start, requests or observes startup,
checks health and commits. Both `START_PENDING` and `RUNNING` go through the
existing health checks. Only the final successful commit returns success.

The first failure returns a `StagedUpgradeFailure` variant holding the original
error and its retained owners. The entry performs no retry, rollback or journal
close-out. The host still owns the journal and must follow the existing
recovery and process-exit rules. This entry does not stage images, authenticate
a manifest, wire an installer action or grant release approval. Offline tests
cover sequencing and ownership with fakes. Live Windows upgrades remain untested.

## Opt-in interrupted-upgrade recovery

The `i2-image-stop` feature also exposes `recover_interrupted_upgrade` for a
trusted installer host to reconcile an existing protected transaction. It
validates the recorded lifecycle before considering recovery, then rechecks
the manifest-bound old and new images and the fixed service configuration on
retained handles. V1 and V2 journal records remain readable; recovery decisions
are recorded in a V3 suffix, with each recovery step durably separated from the
next.

A healthy new image can be confirmed only after its fixed command, profile,
service state, retained file bytes and read-only service health observation
match. Otherwise, the recovery path may restore the old image command and
automatic-start setting, record that result, then perform a separate start
intent and verification. If that start intent is already pending and the
service is still stopped, recovery re-issues StartService under the same
intent. A health-confirmed new service that has since stopped is rolled back
to the old image; a durably health-failed new service still running is
stopped under the journaled restore intent before rollback. Failed or
unknown recovery results may be retried only after fresh live observation;
a live state matching no safe retry remains held for manual adjudication.
Recovery never deletes user data. A terminal transaction journal can be
closed out (`close_out_system_transaction`), deleting the lease, journal,
and transactions leaf so a later upgrade can start fresh; non-terminal
journals are refused and kept as recovery evidence.

This is a feature-gated source API, not wired into the CLI or an MSI action.
Tests cover the shared recovery planner and journal persistence using fake
service observations and owned temporary journal files. No production journal
factory, SCM mutation, service start, Program Files access, installer host,
rollback, Windows VM, signing, or release validation was run. These results do
not establish live recovery behavior or release readiness.

## Uninstall disposition (I-9 minimal contract)

Close-out deletes only a terminal transaction's lease, journal, and empty transactions leaf. A non-terminal journal is recovery evidence and must not be deleted by uninstall; recover or adjudicate it first. Generation image directories are not deleted by close-out; whether uninstall retains them for rollback or removes them is an R4/R5 decision, retained until then. Per-caller data, Meta, and marker bytes/ACLs are never touched by this crate, and default uninstall does not clear user data. MSI layout, ARP, Start Menu entries, and UI/CLI adjacency (R1 decision 6) are R4/R5 engineering and are not implemented here.
