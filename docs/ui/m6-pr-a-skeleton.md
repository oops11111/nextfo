# M6 PR-a: UI skeleton (implementation notes)

The spec is `docs/ui/sketch.md` and `docs/policy/m6-ui.md` (verbatim; not
edited). This file only records how PR-a maps the spec onto the code and
what it leaves for later PRs.

## Crate `nextfo-ui`

| Module | Content | Platform |
| --- | --- | --- |
| `copy` | Every string, one zh / en table (`Key`), banned words | all |
| `model` | View-model: resident states, banner, main button, unlock overlay, tray menu | all |
| `backend` | `Backend` trait, pipe client (`nextfo_service::client`, protocol v2), polling worker | all |
| `icons` | The five state marks rasterized in code (16×16 tray, larger in the window) | all |
| `fonts` | System font lookup in `%WINDIR%\Fonts` | all |
| `app` | eframe / egui window, tray-icon tray | Windows |

`eframe` (glow renderer, no `default_fonts`) and `tray-icon` (no default
features) are `cfg(windows)` dependencies, so the view-model, copy, icons and
fonts code also build and run their tests on Linux without any egui system
library.

## States

Status is pulled over the pipe (`status`, protocol v2) every second by a
worker thread; each exchange opens the pipe, says `hello` and closes it, so
the UI never holds the pipe between polls. `revision` tells the view-model
whether anything changed.

| `ui.state` (v2) | Window | Shape / colour | Main button |
| --- | --- | --- | --- |
| `unprotected` | 未保护 | hollow circle, 石灰 | 「先启用保护，再连接」 solid 青绿 |
| `connecting` | 正在连接 | notched ring, 钢蓝 | 「断开」 outline + 「断开后将保持阻断」 |
| `protected` | 已保护 | solid shield, 青绿 | 「断开」 outline + 「断开后将保持阻断」 |
| `blocked` / `connect_failed` | 已阻断, banner 链路失败 (deep) | octagon with bar, 赭红 | 「重试连接」 solid 赭红 |
| `blocked` / `kept_after_disconnect` | 已阻断, banner 你已断开 (light) | same | 「重新连接」 solid 赭红 |
| `blocked` / `found_at_startup` | 已阻断, banner 启动时已处于阻断 (light) | same | 「重新连接」 |
| `blocked` / `guard_unreadable` | 已阻断, banner 无法读取阻断状态 (deep) | same | 「重试连接」 |

The spec names two blocked reasons; the service has four. The two extra
ones reuse the light / deep shade of the closest spec reason. Every banner
ends with 「公网保持阻断，不会改走直连」. Both shades are the 赭红 hue, away
from the amber of the unlock triangle (tested).

When the pipe cannot be opened the window says 「未连接到守卫服务」 with the
hollow circle and a 「重新读取状态」 button. This is a connection condition,
not a fifth resident state; the block itself is kept by the service.

## Unlock overlay

Opened from 「紧急解除」 (disabled while unprotected) or the tray. The
checkbox 「我知道此时公网不再经 VPS，保护已关闭」 gates 「解除保护」;
「取消，保持阻断」 receives keyboard focus when the overlay opens (so Enter
cancels) and has the blue focus ring. Escape and a backdrop click also
cancel. The tray shows the triangle while the overlay is open. Unlock needs
an elevated Administrator on the service side; a standard user gets the
fixed text 「此操作需要以管理员身份运行界面」.

## Window and tray

- Fixed 380×520, title 「跨步」 then small 「Nextfo」, 中 | EN toggle.
- Closing the window hides it to the tray. The tray 「退出」 closes only the
  UI; its small line says 「仅关闭界面，阻断在关机、重启或崩溃后仍保持」.
  If no tray icon could be created, closing the window exits instead.
- Tray menu per sketch §4, with small lines under 断开 (断开后保持阻断),
  检查 (经当前隧道验证) and 退出.
- Protected window footer: 「你的 VPS 运营方可以看到出口流量」.
- Service error messages are never shown; failures map to fixed texts plus
  the error code.

## Commands wired in PR-a

`connect` (imported landing only, no front, block kept on exit), `retry`,
`disconnect`, `unlock` (confirmed overlay only), `check` with the egress
probe (protected only; the result line is one of four fixed texts, no
address or country), `update_subscription` with the stored URL (tray), and
`open_log_dir` (the client opens Explorer).

## Not in PR-a

- First run (five steps), exit-file panel, acceleration panel: PR-b / PR-c.
  「导入出口文件」 and 「加速订阅」 are shown disabled.
- Exit information card (IPv4 / IPv6 / ASN): protocol v2 deliberately
  returns no addresses; the card needs a design decision first.
- Landing / acceleration metadata (file name, import time, subscription
  name, node count): needs a status field or the panels.
- The light / dark taskbar icon variants and a manual check on a real
  desktop (not run on the dev box).
