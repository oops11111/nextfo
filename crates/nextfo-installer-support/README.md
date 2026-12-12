# Installer support

This crate currently provides a fixed read-only `NextfoGuard` stored-configuration preflight. It accepts only the registration profile declared by the service source: own-process, automatic start, normal error control, explicit LocalSystem account, and the BFE dependency.

Run the executable only with the exact argument `preflight-upgrade`. Its fixed output says only whether those stored configuration fields match. It does not prove the current process token, running service owner, executable image, upgrade eligibility, or release readiness. The library function is reusable by a future synchronous action, but this crate does not yet consume the protected journal or perform an upgrade.

The command is read-only and requests only SCM connect and service query-configuration access. It does not stop, start, reconfigure, delete, or inspect a binary path. Non-Windows targets return a fixed unsupported result. Tests do not invoke SCM; actual binary tests exercise only malformed arguments.

## Opt-in start barrier source

The default-off `i2-start-barrier` library feature adds a narrow, journaled action for a future trusted installer host. The action validates the fixed profile on one retained `NextfoGuard` service handle, obtains a fresh LocalSystem protected journal, records `AcquireStartBarrier`, changes only the service start type to disabled, and reads the profile back through that same handle. It returns an opaque live owner only after the disabled configuration and journal result are confirmed.

This feature adds no maintenance command to the executable. Callers must be a trusted non-impersonating LocalSystem installer host and invoke the action only at the reviewed upgrade barrier phase; the current package does not authenticate an MSI origin or provide the deferred MSI action. A failed or uncertain write/effect is held and cannot be retried from the same transaction namespace. Dropping the owner does not restore the start type. A successful barrier does not prove the old service owner exited or authorize a file switch.

The feature tests use the same production ordering seam with fake service and journal adapters. They do not call SCM or the protected ProgramData factory. Owner stop/wait, image switch, may-start restoration, candidate start/health, MSI scheduling, crash recovery and repeated-upgrade reconciliation remain later stages.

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
