# Nextfo local MSI authoring (Fix20)

These Windows x64 authoring and readback tools accompany the Rust host. The
workspace build alone does not supply the reviewed recipient materials or a
runnable TUN package. Use a separate, trusted staging directory. Never commit
the staging tree or any user configuration.

* The host expects the modified clash-rs v0.11.0 build with embedded Wintun.
  Verify the sidecar against the reviewed build record before setting
  NEXTFO_BUILD_CLASH_RS_SHA256 to its lowercase SHA-256 at host compile time.
  An unpinned build cannot start TUN. Do not substitute an external DLL.
* Build the UI and CLI with the icon resource. Build the custom action with
  cargo build --release --locked -p nextfo-service --example msi_remove.
  Use a consistent x64 toolchain and CRT configuration.
* Compile make.rs and verify.rs with rustc --edition 2021 -D warnings -O.
  Stage Nextfo.ico, msi_remove.dll, the approved input/ tree and its ordered
  relative paths in list.txt. Run make.exe Nextfo-Fix20-x64.msi and verify.exe
  there. Independently compare every expanded CAB entry with its reviewed input.
  The builder generates fresh product and package codes per local build.
  A fresh install checks the actual resolved application directory in a
  deferred SYSTEM action. Only a missing or empty trusted directory under
  the native Program Files root is eligible, with no registered guard or
  existing machine-wide Nextfo product. There is no recursive overwrite.

The all-users package owns two shortcuts on the same UI component. The
Start menu launches the UI without arguments. The common Startup folder
launches the UI at sign-in with `--startup`. Full removal uses the standard
MSI `RemoveShortcuts` action for both links. The offline verifier checks
their targets, arguments, ownership and action order.

Only full removal schedules the privileged drain, WFP unlock and SCM removal.
Before removing the service the installer checks whether all managed data
can be removed. The commit action validates and pins the entire tree again
before deleting recognized machine-owned files. If a later filesystem
operation fails, retry full removal after resolving the reported conflict. External import
sources and UI preferences stay in place. If the recovery marker is stale,
investigate the pending network cleanup before retrying. Do not discard it.
A failed removal may leave a stopped or removed service. Retry after checking
state. Older registered MSI packages retain their own removal actions.

The Windows and Linux host tests, historical R4 evidence and offline MSI
readback do not establish live removal, third-party clearance or release
acceptance. No signing or distribution is performed here.
