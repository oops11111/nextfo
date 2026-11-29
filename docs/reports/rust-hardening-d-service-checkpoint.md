# D：服务与 UI 验收 checkpoint

日期：2026-11-29。以下时间均为 UTC。状态：部分真机 gate 已验收，D 整体 pending，E / F 尚不得开始实施。范围为 K93 本轮有限组与独立收尾证据，不代表持续稳定性或完整 M6 验收。

## 依赖、来源与执行边界

依赖 [核心加固计划](../plans/rust-core-hardening.md) 的 A / B / C 开发 gate，及已有 M3 / M4 单组。CLI 代码基线为 #53 合并的 425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419；UI 基线为 #54 合并的 19b4c44c026dfacc02be8657aaff55298b42b1c1。#54 最终 head 8a378611 经主审及 CI 46225953386 的 Windows / Ubuntu 双绿后 pin 合并。

操作员本轮在场授权，由主代理审查工具并唯一启动管理员流程。每个危险组均先实际执行独立 SYSTEM 恢复任务并重新设置十分钟期限；连接态救援另作真实证明。子代理只准备工具、做限定的合成测试和文档，不并行执行真机组。恢复与正常业务验收分别记录：补偿或救援 fallback 不得掩盖自动恢复缺陷。

真实配置、原始 CLI / sidecar 输出和原始 receipt 不入库。本文仅保留固定枚举、布尔、计数、时间、公开提交及二进制 SHA；出口使用 <EGRESS>。国家码未知时保持未知。临时测试脚本、任务标识、进程 creation ticks、用户 SID 和运行目录明细不随本文提交。

## M5a：标准用户服务组

| 项目 | 已确认事实 |
| --- | --- |
| 真实组 | 04:39:07 完成；同 SID 的 Interactive Limited 任务证明 Medium、非提权、非管理员 |
| 配置 | 仅使用既有存储副本；未导入、覆盖配置或调整其 ACL |
| 连接 | Connect 成功；TUN、物理网卡绑定、高端口 UDP DNS 监听和服务子进程归属通过 |
| 出口门槛 | 前后诊断 Current / Active / Running / 无待清理；生产 CheckEgress 返回 Connected / Blocking / matches_landing；国家码未知 |
| 权限 | 非提权 Unlock 返回 forbidden_not_elevated_admin，守卫仍阻断 |
| 断开 | 显式 Disconnect 成功、keep-block；随后 Idle / 无待清理；DNS / 路由自动回到基线 |
| 救援 / 清理 | 三次 SYSTEM proof 通过，无 DNS 补偿、无 SCM fallback；最终资源与两类任务计数均零 |
| 独立核验 | 04:42:21 再核守卫 clean、同网卡 DHCP、路由基线、网络、服务运行和 sidecar / TUN / guardian / UI / 两类任务全零 |

两次较早工具尝试分别在连接前被 typed SID ACL 构造和任务 Principal 规范化假设拦住。两次均没有 Connect，机器保持安全基线；修正仅发生在本地测试工具。不得将这两次工具失败写成服务功能通过，也不得删去其失败证据。

## M5b1：服务数据面退出

| 尝试 | 结果与边界 |
| --- | --- |
| 首次连接态救援证明 | 04:59:14 完成实际服务会话断开、最终解除与基线恢复 |
| 首次故障组 | 05:00:36 被工具枚举假设拦住；精确 native SCM / 服务进程 / 子进程双 creation 身份及终止事实成立。生产诊断为 CleanupPending，而工具错误要求 Idle + pending；因此没有发送退出后的 Check、杀后三项物理探测或正常 Disconnect。最终使用 SCM fallback，整组判失败，不记通过 |
| 首次安全恢复 | 守卫、DHCP、路由、网络及任务 / 资源归零；无 DNS 补偿。保留 case failure 与 fallback，而不是以 safe_recovered 宣称整组成功 |
| 修正后连接态证明 | 05:06:05 真实服务会话救援通过；已完成且清理后才明确建立下一会话，旧断开标记归档，不重放未知控制 |
| 修正后故障组 | 05:07:44 完整通过；精确 native owned child 终止，服务 / child 双 creation 与 SCM 归属已确认 |
| 退出后被动事实 | Current / CleanupPending / Exited；旧 Status 为 Idle / Blocking。被动观察只失效探测依据并保留 owner，不要求它隐式恢复系统设置 |
| 退出后服务门槛 | 实际 CheckAfterExit 调用生产 service check --egress，返回 ok / Idle / Blocking / no_session，国家码为空。该项证明拒绝门槛，不是实际出口探测 |
| 物理通路对照 | 本组新鲜三项阳性基线；保护及 owned child 退出后均为三项负观察；解除后恢复三项阳性。各固定阶段保留前后守卫计数和同网卡窗口，计数是 WFP filter 数量，不是丢包计数。反例不得被后续基线变化覆盖 |
| 显式清理 | Disconnect 后新诊断 Current / Idle / 无待清理；DNS / 路由自动恢复基线且守卫仍阻断。无 DNS 补偿，无 SCM fallback；最后独立救援解除并清点任务 / 资源零 |
| 独立核验 | 05:09:59 核对 native kill proof 与 case proof、基线及两类任务 / 资源全零；不重新执行终止工具 |

工具修正仅使固定枚举匹配生产实际 CleanupPending；没有修改产品状态、协议或权限。自产子进程的底层终止测试不等于完整 SCM 身份链实机证明；完整身份链事实来自上述受控真机组。

## M5b2：正常服务停止 / 重启

05:23:01，正常服务 Stop / Restart 有限组通过：

- 正常 Stop 仅请求一次；实际观察到 StopPending，之后 SCM 为 Stopped，父进程持有的旧服务 native handle 确认真正退出。
- 在任何救援解除前，固定记录守卫仍阻断（21 个 filter：10 permit + 11 block）、DHCP / 路由回到基线、sidecar / TUN 均零。filter 数量不是丢包数。
- 明确启动新服务进程，确认新 PID / 新 creation time；新只读快照为 Current / Idle / 无待清理、FoundAtStartup / Blocking，没有自动连接。
- CLI 没有暴露 service instance，实机未比较 instance；不把 PID / creation time 比较冒称协议 instance 验证。
- 三次 SYSTEM proof 均通过，包含连接前跨 token Mutex 权限验证；无 DNS 补偿、无 SCM fallback。最后守卫、DHCP、路由、网络及任务 / 资源均回基线。

测试工具仅用同组 named Mutex 串行父进程与 watchdog 的 SCM 操作；watchdog 始终先独立解除，再等该 lease，父进程在 lease 内再次检查不可撤回的 abort 标记。正常 Stop 事实与救援 fallback 分开；本组没有触发 fallback。45 秒观察期限不伪造真实 Stopped 或旧进程退出。05:27:58 独立只读清理核验通过：normal-stop proof / case proof / 新 PID 判定均匹配，守卫 clean、同网卡 DHCP、路由、网络、服务运行及 sidecar / TUN / guardian / UI / 两类任务均为安全基线；没有以组内清点代替独立核验。

## UI 布局与仅 UI 部署

[首次运行布局修复](rust-hardening-d-first-run-layout.md) 的生产绘制回归 95 项通过，clippy / 格式 / 构建及双平台 CI 均通过。主代理在 K93 隔离 --no-service 首次运行窗口实际复核中英 Guard 标题换行、徽标、提示、正文和按钮均可见，接受局部布局 gate。隔离实例已关闭；这不是完整首次运行验收。

main 19b4c44 的 release UI 构建用时 33.01 秒。05:12:03，仅 UI 部署通过：保留唯一受保护旧 UI 备份，部署前后实际 SYSTEM proof 均通过，重新设置十分钟期限；只替换 UI 文件，不启停服务。独立核对四个安装文件 SHA 匹配，服务 PID 不变，守卫 / 同网卡 DHCP / 路由 / 网络正常，无 owner 或残留任务。

| 安装文件 | 本轮 SHA-256 |
| --- | --- |
| nextfo-ui.exe | DB50ACCF799156DB5C406FC3A2533621120CB3CD3042E67577CBBAEEC7658855 |
| nextfo-cli.exe | 04D69AA90FE00EFE26CC70BBB4CE72929E7BCCA43B5B081BDA65A505B8FC996A |
| clash-rs.exe | 35FBE68D8F0CAA2FECF3A923F80C654479F5AD25B0578D36F9ACDAAF23A3FFCC |
| wintun.dll | E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE |

旧 UI 备份 SHA 为 16B52A34FB425A944375B158CAB82C363D41AC6C415AFBAB462C5978F316A0D1。CLI、clash-rs 和 Wintun 文件没有改动。该次安装没有读取或覆盖用户配置，也没有修改 Clash Verge。

## U1：已安装服务的首次运行局部观察，整体未通过

本轮 UI 使用隔离的每用户元数据目录；未修改服务安装配置或订阅，出口文件通过同内容受保护副本导入。已确认已安装服务应答后自动从守卫步骤进入承诺步骤；系统文件对话框取消后界面仍留在出口步骤；结合生产取消分支不会发起导入的代码证据确认取消路径，未新增导入计数审计；随后选择同内容受保护出口副本、跳过加速，默认直连 VPS。首次启用保护并连接成功，服务诊断为 Current / Active / Running，守卫 Blocking，TUN 计数为 1。UI 实际出口卡显示 matches_landing，不显示地址；国家码未知。

06:05:15 重新设置十分钟救援期限后，在测试界面发起一次显式 Disconnect。断开后失去远程观测，恢复时 timer 已介入；未重发控制请求。这是观察缺口，不能把原因归到产品，也没有证明 transport 根因。最早可靠的断开后快照在救援之后，因而不能据此验收 UI 显式 Disconnect → keep-block 或自动恢复。

06:15:21 的同次救援记录 directUnlock / finalUnlock 及 disconnectconfirmed 为真，随后 Current / Idle / 无待清理、DHCP、sidecar / TUN 零、服务运行、github.com:443 可达；没有 DNS 补偿或 SCM fallback。但是全机 IPv4 route hash 不匹配基线，因此 success 与 safe_recovered 均为假，必须保留为失败，不能以网络可达覆盖此差异。

06:20:54 安全退役完成：守卫 clean、Current / Idle / 无待清理、同网卡 DHCP、服务运行、github.com:443 可达，UI / sidecar / TUN / guardian / watchdog / limited 计数均为零，精确已执行任务已删除。只读路由分类为全 IPv4 33 条、split-half 0、未知接口 0、物理网卡 NetMgmt + metric 1 的 host route 0。全表 hash 既不匹配本组旧基线，也不匹配较早服务停启组；没有修改路由、DNS 或 Clash Verge。

基线仅保存全表 hash，没有逐条路由快照。这些固定计数与 hash 差异没有定位具体变化，也不能证明是 Nextfo 所留。服务清理只处理有所有权证据的精确路由；不能为消除全表差异而删除其他路由。U1 整体仍未通过，后续观察方案须独立审查，不能重写本次结果。

### 本次触发的限定 UI 修复

首次运行第 4 步空订阅页仅有「可选」，「实验」原本只在订阅成功的节点列表显示。根据两跳实验、默认关闭且界面标明实验的既定约束，本 PR 复用现有 AccelExperimental 中英文文案，在列表未显示前将同一 badge 行显示为「可选 · 实验」 / “Optional · Experimental”；列表已显示时标题仍为原可选 badge，实验标记由列表承担，不重复显示。列表加载期间也保持标题标记。

范围仅为首次运行绘制及私有回归，不改变窗口尺寸、五步动作、默认节点、协议、路由或依赖。窗口实际 client 逻辑尺寸 / DPI 与约 380×520 的一致性仍待核实，截图物理尺寸不能替代此验收；本次不改窗口设置或规格正文。

开发验证：UI 库 96 项测试通过；新增中英文 badge 唯一性与生产 heading 几何测试，复用已有字体路径，验证两种 badge 使用原单行高度且不越界。cargo build -p nextfo-ui、cargo fmt --all -- --check、cargo clippy -p nextfo-ui --all-targets -- -D warnings 及文档相对链接 / 敏感字面量 / diff 空白检查均通过。真窗标签复核、U1 完整断开观察及其他 D gate 仍待后续验收。

## 尚未验收及下一步

- 已安装 UI 的完整首次运行：原五步顺序、管理员授权、系统文件对话框、文件与订阅配置、节点选择、首次受保护连接；局部布局不替代流程。
- 最多 150 节点、长名称 / 长列表、订阅失败及其他错误展示、380×520 实际屏幕与 DPI 下的完整布局。
- UI / 多 CLI 并发、控制交错、失联 / 恢复、保护 / 断开 / 重试等实际组合；隔离 pipe 基线不替代真实组合测量。
- 网络变化及相关恢复真机组。K93 的待机模式由固件不支持，休眠未启用；睡眠 / 唤醒为 not_covered_hardware，不能将其写为通过，也不擅自启用休眠或改电源设置。
- 既有分发许可证证据缺口仍须在打包 / 外部分发前解决；本次没有引入依赖或扩大分发范围。

D 整体继续 pending。完成余项后由主代理逐项审查原始本地证据和清理结果，再决定 gate；E / F 继续等待 D。此前服务 checkpoint 仅改文档，验证为相对链接、敏感字面量及 diff 空白检查；本次实验标识修复的 UI 测试、格式、clippy 和构建验证见上节，未重复真机组。
