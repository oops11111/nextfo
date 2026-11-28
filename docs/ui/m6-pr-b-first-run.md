# M6 PR-b: first run (implementation notes)

The spec is `docs/ui/sketch.md` §3 and `docs/policy/m6-ui.md` ("首次运行顺序
（硬门槛，不得重排）" and the §7 items). Deviations are recorded at the end
of `docs/policy/m6-ui.md`. This file only maps the spec onto the code.

## Modules

| Module | Content | Platform |
| --- | --- | --- |
| `first_run` | Five-step state machine; only the current step can complete; no way back | all |
| `elevate` | `Elevator` trait, `install_guard`; `ShellRunas` (`ShellExecuteExW` `runas`) | trait all, impl Windows |
| `backend` | `FirstRunCall` (`import_landing` with a path, `update_subscription` with a URL) through the same worker | all |
| `app` | First-run screen, file-open dialog, marker file | Windows |

## Steps

| Step | Completes when | Buttons |
| --- | --- | --- |
| ① 守卫 [必需] | the guard service answers `status` on its pipe | 「安装并授权」 only (no skip) |
| ② 承诺 | button | 「我已了解，继续」 |
| ③ 出口 | `import_landing` says the landing can connect, then button | 「选择出口文件」 / 「重新导入文件」, 「继续」 |
| ④ 加速 [可选] | subscription stored, or skip | 「更新订阅」, 「继续」, 「跳过，直接连 VPS」 |
| ⑤ 连接 | button sends `connect` (imported landing, no front, block kept on exit) | 「先启用保护，再连接」 |

- Step 1 shows a stronger hard-gate box (赭红 frame). The install runs
  `nextfo-cli.exe service install --i-understand` from the UI's folder
  through the UAC prompt and waits for it; a declined prompt, a missing CLI
  or a non-zero exit code keep step 1 with a fixed text. Tests use a fake
  elevator and never elevate or start a process.
- Step 3 uses the system file-open dialog (`.yaml` / `.yml` / `.json`); there
  is no input box. Only the file name is shown, never the path's directory
  or anything from the file.
- Step 4's link field is masked; the link is sent once as a `SecretUrl`
  (masked in `Debug`) and the field is cleared.
- While first run is open the tray cannot connect (its commands open the
  window instead); emergency unlock and 退出 still work.
- Completion is remembered in `%LOCALAPPDATA%\Nextfo\ui\first-run-complete`.
  `nextfo-ui --first-run` shows the steps again.

## Not in PR-b (PR-c)

- Exit-file panel, acceleration panel (node choice needs a read-only node
  list in the protocol first), main-window landing / acceleration meta rows,
  the subscription-failure note on the blocked window, the exit card with
  the result enum and country code.
- A manual run on a real desktop (UAC prompt, file dialog, layout); not run
  on the dev box.
