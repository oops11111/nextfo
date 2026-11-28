# Nextfo WFP guard: offline recovery

Use this when public traffic is blocked by leftover Nextfo WFP filters and
the normal path does not work. This page needs no network. It is for
recovery, not daily use. Policy: [`docs/policy/m4-wfp.md`](policy/m4-wfp.md).

## What Nextfo installs

Only these objects, all persistent (they survive reboot):

| Object | Key | Display name |
| --- | --- | --- |
| Provider | `{14e3bb9a-857b-4c2e-b892-ead698f86c08}` | `Nextfo Guard` |
| Sublayer | `{9cc6b19d-e14d-45d0-83df-446e33387fd3}` | `Nextfo Guard sublayer` |
| Filters | `{7f30e8bf-c7ab-49b8-8566-9a4100b4XXXX}` (`XXXX` = 0000, 0001, …) | start with `Nextfo: ` |

Nothing else belongs to Nextfo. Never delete other providers, sublayers, or
filters.

## 1. Normal recovery (CLI, works offline)

From an **elevated** (Administrator) prompt:

```text
nextfo-cli guard unlock --i-understand
```

or, after a failed apply / reboot / lost state:

```text
nextfo-cli guard cleanup --i-understand
```

Both delete only the objects above, need no state file, no service, no UI,
and no running dataplane. Running cleanup twice is safe (second run:
"nothing to delete"). Check with `nextfo-cli guard status`.

`guard` talks to the Base Filtering Engine (BFE) service. If it reports
that the engine cannot be opened (e.g. `FwpmEngineOpen0 failed with
0x000006D9` / `0x80070422`), start BFE first and retry:

```text
net start bfe
nextfo-cli guard unlock --i-understand
```

Never stop or disable BFE to "unblock" the network: with BFE stopped the
Windows Firewall and every WFP-based product (including Nextfo's
persistent filters on the next start) are affected, and on start BFE
loads the persistent Nextfo filters again.

If `nextfo-cli.exe` is missing, copy the same build from another machine
or USB.

### VC++ runtime

Release builds use the default MSVC toolchain and link the C runtime
dynamically, so `nextfo-cli.exe` needs the **Microsoft Visual C++
Redistributable 2015–2022 (x64)** (`vcruntime140.dll`). If the exe fails to
start with "VCRUNTIME140.dll was not found", install that redistributable
(from a USB copy if the network is blocked), or use a build made with
`-C target-feature=+crt-static`, which has no such dependency.

## 1b. Safe Mode with Networking

If Windows itself cannot get far enough to run the CLI (or something else
on the normal boot interferes), boot into **Safe Mode with Networking**
(Settings → Recovery → Advanced startup → Troubleshoot → Advanced options →
Startup Settings → 5). Plain Safe Mode may not start BFE; Safe Mode with
Networking does. Then, from an elevated prompt:

```text
net start bfe
nextfo-cli guard status
nextfo-cli guard cleanup --i-understand
```

Persistent Nextfo filters are still enforced in Safe Mode with Networking,
so cleanup is needed there too. Reboot normally afterwards.

### After `connect --tun --guard`

By default `connect --tun --guard` **keeps** the WFP block when it exits
(normal exit, failure, or crash), so public traffic stays blocked after the
session; this is intended. Run `nextfo-cli guard unlock --i-understand`
(printed on exit) to restore normal networking, or use `--unlock-on-exit`
next time. A kept block also blocks system DNS. A later
`connect --tun --guard` will, when a kept block is present, fall back to
the last successfully resolved address for that hostname, stored in
`%USERPROFILE%\.nextfo\first-hop-cache.txt` (not in the repository). The
CLI says it is using the cached address and redacts it as `<FIRST-HOP>`.
If there is no cache for this hop, unlock first, or use a literal IP. If
the cached address is stale (the hop changed), unlock, delete that cache
file if needed, and reconnect.

## 2. Inspect without the CLI

From an elevated prompt (writes XML files into the current directory):

```text
netsh wfp show filters
netsh wfp show state
```

Search the output for `Nextfo` or the keys above. `netsh wfp` can show but
cannot delete filters.

Do **not** use `netsh advfirewall reset` or similar: it resets the user's
Windows Firewall policy and does not target Nextfo objects.

## 3. Last resort: registry (CLI unusable)

Not yet exercised on K93; verify on a test machine first. Prefer section 1
or 1b whenever BFE can start.

BFE stores persistent objects under (in the live registry):

```text
HKLM\SYSTEM\CurrentControlSet\Services\BFE\Parameters\Policy\Persistent\Filter
HKLM\SYSTEM\CurrentControlSet\Services\BFE\Parameters\Policy\Persistent\SubLayer
HKLM\SYSTEM\CurrentControlSet\Services\BFE\Parameters\Policy\Persistent\Provider
```

Each value is named after the object key, e.g.
`{7f30e8bf-c7ab-49b8-8566-9a4100b40000}`. Delete **only**:

- under `...\Persistent\Filter`: values whose name starts with
  `{7f30e8bf-c7ab-49b8-8566-9a4100b4`;
- under `...\Persistent\SubLayer`: `{9cc6b19d-e14d-45d0-83df-446e33387fd3}`;
- under `...\Persistent\Provider`: `{14e3bb9a-857b-4c2e-b892-ead698f86c08}`.

Do not touch any other value. Export the three keys to a `.reg` backup
first. These keys are normally writable **only by SYSTEM**, so an
Administrator `regedit` usually gets "access denied". Use one of:

### 3a. SYSTEM context on the running system

Run the deletes as SYSTEM, for example with a one-off scheduled task, from
an elevated prompt:

```text
schtasks /create /tn NextfoRecover /ru SYSTEM /sc once /st 00:00 /f ^
  /tr "cmd /c reg export HKLM\SYSTEM\CurrentControlSet\Services\BFE\Parameters\Policy\Persistent C:\nextfo-bfe-backup.reg /y"
schtasks /run /tn NextfoRecover
```

then re-create the task with `/tr "reg delete <key> /v <value> /f"` for each
Nextfo value listed above, run it, and finally
`schtasks /delete /tn NextfoRecover /f`. Reboot so BFE reloads its
persistent store.

### 3b. Offline from WinRE

Boot the Windows Recovery Environment (Advanced startup → Troubleshoot →
Advanced options → Command Prompt). The Windows volume may not be `C:` in
WinRE; find it with `dir D:\Windows` etc. Then load the offline SYSTEM
hive (WinRE runs as SYSTEM, so the keys are writable):

```text
reg load HKLM\OFFSYS D:\Windows\System32\config\SYSTEM
reg query HKLM\OFFSYS\Select /v Current
```

`Current` is the control set number (usually `1` → `ControlSet001`). Back
up, then delete only the Nextfo values:

```text
reg export HKLM\OFFSYS\ControlSet001\Services\BFE\Parameters\Policy\Persistent D:\nextfo-bfe-backup.reg
reg query  HKLM\OFFSYS\ControlSet001\Services\BFE\Parameters\Policy\Persistent\Filter | findstr /i 7f30e8bf-c7ab-49b8-8566-9a4100b4
reg delete HKLM\OFFSYS\ControlSet001\Services\BFE\Parameters\Policy\Persistent\Filter /v {7f30e8bf-c7ab-49b8-8566-9a4100b40000} /f
rem ... repeat for each Nextfo filter value found above ...
reg delete HKLM\OFFSYS\ControlSet001\Services\BFE\Parameters\Policy\Persistent\SubLayer /v {9cc6b19d-e14d-45d0-83df-446e33387fd3} /f
reg delete HKLM\OFFSYS\ControlSet001\Services\BFE\Parameters\Policy\Persistent\Provider /v {14e3bb9a-857b-4c2e-b892-ead698f86c08} /f
reg unload HKLM\OFFSYS
```

Always `reg unload` before rebooting. Reboot normally and confirm with
`netsh wfp show filters` and `nextfo-cli guard status`.

## 4. Warning: the ignored admin tests remove the local Nextfo policy

`crates/nextfo-guard/tests/wfp_admin.rs` holds real-install tests that are
`#[ignore]` and never run in CI. If someone runs them on a machine
(Windows + Administrator):

```text
cargo test -p nextfo-guard --features fault-injection --test wfp_admin -- --ignored --test-threads=1
```

every test starts with `cleanup()` and ends with cleanup or unlock, so any
Nextfo policy installed on that machine is **deleted** (protection off),
and narrow documentation-range filters (`203.0.113.0/24`) are installed
for the duration of the test. Do not run them on a machine that relies on
an applied Nextfo guard; re-apply afterwards if needed. Tests that inject
faults only exist with the `fault-injection` cargo feature (off by
default).
