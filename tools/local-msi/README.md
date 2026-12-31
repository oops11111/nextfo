# Nextfo local MSI authoring (0.1.24)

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
  This build keeps the cbd90cf ProductCode and path-derived component GUIDs
  and generates a fresh package code. Preserve component membership and
  feature layout for this minor update. Other product families are excluded.
  A fresh install checks the actual resolved application directory in a
  deferred SYSTEM action. Only a missing or empty trusted directory under
  the native Program Files root is eligible, with no registered guard or
  existing machine-wide Nextfo product. There is no recursive overwrite.

## Updating the matching 0.1.20 through 0.1.23 installation

Disconnect and explicitly unlock, then exit the tray UI. Leave NextfoGuard
running. Confirm the machine product is 0.1.20 through 0.1.23 with ProductCode
`{69980A67-993F-4BEC-A1F3-4D2E9F2AB7D3}`. From the package directory use
`msiexec.exe /i "<original-package-name>.msi" REINSTALL=ALL REINSTALLMODE=vamus`
using a copy of the new package under the original registered MSI filename in a new folder. A different basename can trigger Windows Installer error 1316. For fresh installs omit both
REINSTALL properties.
The update checks the trusted path, service identity, clean idle diagnostics
and WFP state. MSI stops the service before file replacement, checks recovery
and file availability, restarts the service and checks health before commit.
No uninstall cleanup is scheduled. Keep rollback enabled. A failed update
requires checking service and network state before reconnecting.
Test actual replacement, saved configuration, rollback and subsequent
removal on an isolated Windows machine before distribution.

The all-users package owns one shortcut on the UI component: the Start menu
launches the UI without arguments. Per the R1 decision there is no autostart,
so no common Startup folder link is installed. Full removal uses the standard
MSI `RemoveShortcuts` action for the link. The offline verifier checks its
target, arguments, ownership and action order, and that it is the only
shortcut row.

Only full removal schedules the privileged drain, WFP unlock and SCM removal.
NextfoRemovalId generates a fresh nonce for the removal, rollback and
commit actions. Before unlocking, the SYSTEM action writes and reads back
a DWORD named Nextfo.Uninstall.<nonce> under HKLM\SOFTWARE. It records
service presence, running state and whether WFP was nonempty. Rollback
before that checkpoint makes no protection changes. Later rollback restores
the recorded service registration and running state and only reapplies
blocking if WFP was previously nonempty and is now clean. Commit and
successful rollback clear the value. An interrupted transaction can leave
an unused value whose nonce is never reused. The drained session requires
a new connection. For U03 after session drain begins, check the MSI log
for QueryServiceStatusEx or OpenProcess and its Win32 error code.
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

## Windows CI and local test builds

Run from the repository root in PowerShell 7.4+ on x64 Windows, with the
pinned Rust toolchain, MSVC and Windows SDK. Use a fresh external directory.

```powershell
./tools/local-msi/build-host.ps1 -OutputRoot $stage
./tools/local-msi/package.ps1 -OutputRoot $stage -Archive $archive -Sha256 $approvedDigest
```

The archive is a separately reviewed ZIP containing only clash-rs.exe,
LICENSE and licenses/ at its root. Use slash-separated file entries without
directory entries. Keep the ZIP outside Git. Obtain its SHA-256 from the
review record. The sidecar must also match sidecar.sha256. That pin binds
the host build and packaging check to the same modified v0.11.0 binary.
The scripts expect Cargo's default target directory. Output host/ contains
only UI and CLI. The package/ directory contains the unsigned test MSI and
SHA256SUMS.txt after metadata verification and a complete CAB comparison.

Main pushes always build the two hosts and installer tools. Only after
clearance for public CI artifacts, set both repository variables
NEXTFO_MSI_INPUT_URL (credential-free HTTPS ZIP URL) and
NEXTFO_MSI_INPUT_SHA256 (approved archive digest) to enable the separate
MSI artifact. Missing both produces a host-only notice. Partial settings
or invalid materials fail packaging. The independent artifact job does
not attest to test success, grant release clearance or publish a release.

## Uninstall with the guard running

The service control entry declares stop on removal for NextfoGuard on the
CLI component. The deferred NextfoRemoveGuard action still owns the full
removal sequence. Standard stop and start actions run only for updates.
Keep Restart Manager shutdown disabled so network recovery happens first.
On a test VM, exit the tray UI, leave the service running and uninstall
from Settings. Check for a files-in-use prompt, confirm the service is gone
and verify network recovery. Repeat with another application holding a file
to check that unrelated locks are still reported.
