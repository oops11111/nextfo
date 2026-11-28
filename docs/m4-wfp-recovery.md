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

If `nextfo-cli.exe` is missing, copy the same build from another machine
or USB; it has no runtime dependencies for `guard`.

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

## 3. Last resort: registry (Safe Mode, CLI unusable)

Not yet exercised on K93; verify on a test machine first.

BFE stores persistent objects under:

```text
HKLM\SYSTEM\CurrentControlSet\Services\BFE\Parameters\Policy\Persistent\Filter
HKLM\SYSTEM\CurrentControlSet\Services\BFE\Parameters\Policy\Persistent\SubLayer
HKLM\SYSTEM\CurrentControlSet\Services\BFE\Parameters\Policy\Persistent\Provider
```

Each value is named after the object key, e.g.
`{7f30e8bf-c7ab-49b8-8566-9a4100b40000}`.

1. Boot into Safe Mode (Administrator account). Export the three keys
   above to a `.reg` backup first.
2. Under `...\Persistent\Filter`, delete **only** values whose name starts
   with `{7f30e8bf-c7ab-49b8-8566-9a4100b4`.
3. Under `...\Persistent\SubLayer`, delete **only**
   `{9cc6b19d-e14d-45d0-83df-446e33387fd3}`.
4. Under `...\Persistent\Provider`, delete **only**
   `{14e3bb9a-857b-4c2e-b892-ead698f86c08}`.
5. Reboot normally. BFE reloads persistent objects from these keys at
   start, so the deleted Nextfo objects are gone. Confirm with
   `netsh wfp show filters` and `nextfo-cli guard status`.

These keys may be writable only by SYSTEM; if so, use the CLI path
instead. Do not touch any other value.
