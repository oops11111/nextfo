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
  Component GUIDs are derived from each file's install-relative path, so
  the same file keeps the same component identity across builds (they
  differ from the old list-index GUIDs; the required full uninstall of the
  old product removes its components first).
  A fresh install checks the actual resolved application directory in a
  deferred SYSTEM action. Only a missing or empty trusted directory under
  the native Program Files root is eligible, with no registered guard or
  existing machine-wide Nextfo product. There is no recursive overwrite.

The all-users package owns one shortcut on the UI component: the Start menu
launches the UI without arguments. Per the R1 decision there is no autostart,
so no common Startup folder link is installed. Full removal uses the standard
MSI `RemoveShortcuts` action for the link. The offline verifier checks its
target, arguments, ownership and action order, and that it is the only
shortcut row.

Only full removal schedules the privileged drain, WFP unlock and SCM removal.
A rollback custom action is sequenced immediately before the removal action:
if a later uninstall step fails and MSI rolls back, it re-registers and
starts the guard service (files are restored first) and re-applies a
block-only WFP policy when the guard had been unlocked, so the product is
not left registered but unprotected. The drained session is not restored;
reconnect from the UI.
Preflight checks the data tree before service removal. At commit, the
installer checks and pins the tree again before deleting recognized
machine-owned files. It preserves other trusted regular files and their
containing directories, logs this outcome and sends an MSI warning for
interactive users. External import sources and UI preferences stay in place.
Unknown directories, ambiguous names, links, unsafe permissions and unreadable
metadata stop cleanup (U10 at preflight or U08 at commit). Sharing conflicts
receive bounded retries (U09 at preflight or U11 at commit if still busy).
Investigate any pending network recovery marker, including a staging record
without its primary, before retrying (U07). Do not discard recovery records.
A failed removal may leave a stopped or removed service. Retry after checking
state. Older registered MSI packages retain their own removal actions.

The Windows and Linux host tests, historical R4 evidence and offline MSI
readback do not establish live removal, third-party clearance or release
acceptance. No signing or distribution is performed here.
