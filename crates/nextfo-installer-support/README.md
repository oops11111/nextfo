# Installer support

This crate currently provides a fixed read-only `NextfoGuard` stored-configuration preflight. It accepts only the registration profile declared by the service source: own-process, automatic start, normal error control, explicit LocalSystem account, and the BFE dependency.

Run the executable only with the exact argument `preflight-upgrade`. Its fixed output says only whether those stored configuration fields match. It does not prove the current process token, running service owner, executable image, upgrade eligibility, or release readiness. The library function is reusable by a future synchronous action, but this crate does not yet consume the protected journal or perform an upgrade.

The command is read-only and requests only SCM connect and service query-configuration access. It does not stop, start, reconfigure, delete, or inspect a binary path. Non-Windows targets return a fixed unsupported result. Tests do not invoke SCM; actual binary tests exercise only malformed arguments.
