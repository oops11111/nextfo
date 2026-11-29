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

| 05:12 安装文件（历史） | 当时 SHA-256 |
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

首次运行第 4 步空订阅页仅有「可选」，「实验」原本只在订阅成功的节点列表显示。根据两跳实验、默认关闭且界面标明实验的既定约束，#56 复用现有 AccelExperimental 中英文文案，在列表未显示前将同一 badge 行显示为「可选 · 实验」 / “Optional · Experimental”；列表已显示时标题仍为原可选 badge，实验标记由列表承担，不重复显示。列表加载期间也保持标题标记。

范围仅为首次运行绘制及私有回归，不改变窗口尺寸、五步动作、默认节点、协议、路由或依赖。窗口实际 client 逻辑尺寸 / DPI 与约 380×520 的一致性仍待核实，截图物理尺寸不能替代此验收；本次不改窗口设置或规格正文。

开发验证：UI 库 96 项测试通过；新增中英文 badge 唯一性与生产 heading 几何测试，复用已有字体路径，验证两种 badge 使用原单行高度且不越界。cargo build -p nextfo-ui、cargo fmt --all -- --check、cargo clippy -p nextfo-ui --all-targets -- -D warnings 及文档相对链接 / 敏感字面量 / diff 空白检查均通过。真窗标签有限复核已经完成，见下节；U1 完整断开观察及其他 D gate 仍待后续验收。

## #56 合并、实际 main UI 部署与有限标签复核

[#56](https://github.com/oops11111/nextfo/pull/56) 最终 head f1e6146dfcae3f51eada69bab7c1cf29619bbc30，经主审及 [CI 46233470983](https://github.com/oops11111/nextfo/actions/runs/46233470983) 的 Windows / Ubuntu 双绿后，pin squash 合并为 main 9f9fd815c82154fc15284f7f981dfc8a9f80f5d3。实际 main 的独立 release UI SHA 为 85670993ACD94B10DF0D591EB655732AD10EC1C45CA62A6D7BC91E0AD6567A89，长度 6589440 字节；构建来源与较早批准 head 的候选产物分开保存，不能混称同一产物。

06:43:36 UTC，仅 UI 部署通过：两次实际 SYSTEM proof 成功、同网卡 DHCP、本部署新鲜全表路由 hash、github.com:443 均通过；服务进程未更换，UI / sidecar / TUN / guardian / 会话 CLI / 两类任务均零，精确任务已删除，无 rollback、无 SCM 控制、未改服务安装配置或订阅。06:44:02 独立四个安装文件 hash 核对均匹配；CLI / clash-rs / Wintun 仍为前表的原 hash，只有 UI 更新为上述实际 main 产物。

原 U1b 过程中，已安装 UI 的中英文空订阅页实际可见「可选 · 实验」 / “Optional · Experimental”，以及系统文件对话框取消路径的有限真窗证据已保存。主代理接受该安装 hash 下的局部标签复核；没有以此验收原生逻辑窗口尺寸 / DPI 或完整首次运行。

## 原 U1b：预算工具失败、实际手动连接与独立恢复

| 项目 | 保留的事实与限制 |
| --- | --- |
| 只读工具失败 | LoadCase / AssertBinaries 均通过，本地 common.ps1 的 UI-State 默认读取预算（当时第 37 行）在 Windows PowerShell 5.1 抛 MethodException；原表达式 Math.Min 的数值重载未显式指定双 double。各 inspect 结果为 false / observation null，尚无可靠完整采样 |
| 实际会话来源 | 主代理自动化记录中的 NoConnectSent 只表示当时自动化意图；用户明确确认手动点过连接，实际 Status Connected / Current Active / Running、sidecar / TUN 各 1 的事实优先。不能据意图字段否认会话，也不归因 UI 自动连接 |
| 原 watchdog 缺陷 | 07:00:24 的原 proof 中，session_started 意图标志为 false 时跳过实际会话观察和 Disconnect，仅先后解除守卫并补偿 DNS。07:01:18 检查仍为 Status Connected / Current Active / Running、guard clean、sidecar / TUN 各 1；实际会话未收尾、route hash 不匹配，success / safe_recovered 均假；保留为失败，不因 guard clean 或网络恢复改判 |
| 独立恢复 | 新独立恢复记录以实际 Active 会话为前提，07:05:13 的一次 service Disconnect 与末次解除成功；07:05:23 父流程确认 Current Idle / 无待清理、守卫 clean、同网卡 DHCP、原 U1b 全表路由 hash 匹配、github.com:443、服务运行与全部资源 / 两类任务零。无 DNS 补偿、无 SCM fallback，精确旧任务与独立恢复任务均移除 |
| 再次独立核验 | 07:08:17 另行只读确认上述基线、原 U1b 路由 hash 和全部资源 / 任务零；此证据与恢复父流程分开，不把原 case 改成通过 |

## U1b-v2：工具修复通过纯测试，断开采样仍失败

本地工具 v2 只修两项：实际嵌套 Read-Seconds 的 Math.Min 改为显式双 double；watchdog 无论意图标志真假都先观察实际 Current 状态及 owned 资源，只有确证 Current Idle / 无待清理 / 资源零才略过 Disconnect，实际 Active / CleanupPending 进行一次收尾，未知或不一致走安全 fallback、不重放控制。产品源码、协议、路由规则及安装文件未因此修改。

Windows PowerShell 5.1 独立子进程执行新增 20 项预算 / 恢复合同断言及原 29 项 observer 合同断言，均 exit 0。预算断言调用真实 UI-State 及其实际嵌套 Read-Seconds，FixedCapture 和系统查询均为 fake。恢复选择断言覆盖意图 false / 实际 Active、Idle 但存在资源、Current Idle 零资源、unknown / marker 不重放；顺序静态检查保留先解除、清理、末次解除。它们是 pure 验证，不是 Active + 意图 false 的新真机恢复证明。

本组由主代理单次发起 UI Connect 与 Disconnect。服务已确认 Current Active / Running / Blocking、sidecar / TUN 各 1；本地 observer ready 和原生 ready 检查通过。以下按 UTC 保留时间线：

| 时点 | 事实 |
| --- | --- |
| 07:15:29 | 实际 SYSTEM prep proof：quiescent、无 DNS 补偿、无 SCM fallback |
| 07:25:34 | observer ready；120 秒名义观察期限至 07:27:34，独立十分钟救援仍已登记 |
| 07:27:12–07:27:19 | 本地 pre-rescue 采样持久化，结果 unconfirmed_snapshot，具体部分事实见下表 |
| 07:27:31 | observer 在落盘后启动原 invocation 的 watchdog；proof success / safe_recovered 真，quiescent、无 DNS 补偿、无 SCM fallback |
| 07:29:39 / 07:29:48 | 最终独立 cleanup proof 成功；finalizer 仍记 case_failed_safety_checked，精确任务移除、资源零 |
| 07:31:54 | 另行只读核验成功：Current Idle / 无待清理、守卫 clean、同网卡 DHCP、本 v2 原全表 route hash 匹配、github.com:443、服务运行，UI / sidecar / TUN / guardian / watchdog / limited 全零 |

| 救援前采样字段 | 实际结果 | 能证明及不能证明的边界 |
| --- | --- | --- |
| Status CLI | exit 1，unconfirmed，session / guard 未确认；原文按隐私规则没有留下 | 固定阶段 / 类型也被当时 parser 丢失，不能臆断 Busy、Timeout、pipe 或产品根因 |
| Diagnose CLI | exit 0，Current / Idle / 无待清理 / Blocking | 是有效的部分诊断事实，不能填补 Status unknown 或将完整采样改判成功 |
| 网卡 / DNS / 路由 | 同网卡、DHCP、本 v2 全表 route hash 精确匹配 | 不降低全表对照，也不解释更早 U1 的未定位 hash 差异 |
| 资源 | owned sidecar / TUN 均零 | 仅为该时点的资源事实，不补造不可见的原生已阻断窗口观察 |

本组的 prep、after-capture、final 三次 SYSTEM proof 均为 quiescent / noComp / noFallback；这是空闲路径及安全恢复的真实证明，不是新 watchdog 的 Active + 意图 false 路径实机回归。所有 cleanup 成功仍不改变原 pre-rescue 失败。没有实际目击原生 Blocked 页面，不能宣称其布局通过，也不能把单组读失败后恢复说成 100 次并发通过。

Ready 到失败采样开始约 98 秒，结束约 105 秒；没有可靠的 GUI click start / end 本地时钟，无法把这些时间分成点击前准备与点击后的过渡等待，更不能凭文件 mtime 归因主代理、模型或网络延迟。该观察缺口须在下组前收口。

## U1b-v3：有限 UI–服务断开 / 恢复组

依赖 [#57](https://github.com/oops11111/nextfo/pull/57) 双绿合并的文档基线 main 2eea67c7e3d7739e7e3503c528449a5035fe379f，以及前述已安装 main 9f9 / UI 856 产物。本组不更新安装文件，不改产品源码、协议、超时或规格正文；本 checkpoint 只交付计划与脱敏验收记录。原 U1、U1b 与 v2 的失败和各自恢复事实保持原判定，没有用新组覆盖旧组。

### 实施范围与纯合同

限定本地采集工具保留 A 的固定 stage / kind、只读 CLI exit code、UTC 与耗时，不留原文或片段；collector 启动 / 超时 / 输出限额与服务错误分开。只有已知可复核的只读 Open Busy 或非 Decode Timeout 可进入有限复核；拒绝、未知、Protocol / Decode、outcome_unknown=true、owner / invocation / abort 变化不复核。

正常等待 Active 的轮询与失败复核段分开计数。首次可复核失败起只有一个不超过六秒、且不超过原 120 秒剩余的子窗，全局最多两次额外完整 Status / Diagnose pair；每次调用使用新连接，不续期，不重放控制。每败先持久化，失败 Status 在下一 Diagnose 前落盘；完整快照返回时仍查期限，返回过晚不合格。已确认的非读取不变量错误不能被 Busy 掩盖；最终仍要求同网卡 DHCP、全表路由精确相等、资源零及完整状态 / 诊断门槛。

Windows PowerShell 5.1 三个真实子进程分别执行 553、20、29 项 pure 断言并 exit 0，主代理独立复核同样通过；覆盖白名单 / 隐私、逐败落盘、返回越界拒绝、全新快照门槛及原恢复顺序。这些是 fake 合同，不是实际服务争用或失败后复核的真机证明。

### 本组实际时间线与救援前事实

以下输入时钟来自已验证本机的输入 API 调用记录，代表 API 调用区间，不代表服务业务完成；没有用文件 mtime 或意图推导控制成功。主代理各发起一次 Connect 与 Disconnect，没有未知控制重放。

| UTC 时点 | 事实 |
| --- | --- |
| 08:34:51.855 | 单次 UI Connect 输入调用记录；之后服务 Active / Running / Blocking 已确认 |
| 08:38:51.897 | 单次 UI Disconnect 输入调用记录 |
| 08:38:52.711–08:38:58.494 | 本地 pre-rescue 完整采样持久化，candidate_success；具体事实见下表 |
| 08:39:11.318 | 采样落盘后的实际 SYSTEM proof success / safe_recovered 真，quiescent，无 DNS 补偿、无 SCM fallback |
| 08:41:27.843 | 最终实际 SYSTEM proof success / safe_recovered 真，quiescent，无 DNS 补偿、无 SCM fallback；finalizer success / complete，精确任务已删除 |
| 08:46:04.649 | 独立只读 verifier success / read_complete，主代理随后接受本次有限组 |

| 救援前字段 | 实际结果 | 验收边界 |
| --- | --- | --- |
| Status | Idle / Blocking | 来自本次完整新采样，不借用救援后的状态 |
| Diagnose | Current / Idle / 无待清理 / Blocking | 与 Status 共同满足门槛，不以单项代替完整快照 |
| 网卡 / DNS / 路由 | 同网卡、DHCP、本 v3 全表 route hash 精确匹配 | 没有降低全表对照；不解释或改判原 U1 的历史 hash 差异 |
| 资源 | owned sidecar / TUN 均零 | 在任何救援解锁之前保存 |
| 读调用 | Status 20 次、Diagnose 20 次；失败 0、复核 0 | 是本组 40 次实际调用，不是 100 次严格并发；没有触发 KnownBusy / Timeout 复核真机分支 |

独立 verifier 首次未能启动，Start-Process 报 0xc0000142，未生成 receipt，未得到验收证据；之后以同一已核 hash 重新启动 verifier，真实进程结束并取得上述独立结果，没有重跑连接组。其 functional_case_pass 字段故意为 null，表示核验只报告清理事实；有限功能组由主代理结合救援前证据另行接受。核验确认 Current Idle / 无待清理、守卫 clean、同网卡 DHCP、原 v3 全表路由 hash、github.com:443 可达、服务运行，UI / sidecar / TUN / guardian / watchdog / limited 全零。

操作员明确答复看到了「已阻断」页面，作为独立的人眼目击证据保存；主代理截图没有捕获该页面，不能冒称已有截图几何证据。逻辑尺寸 / DPI、完整原生 Blocked 布局仍未验收。

本组的停止条件仍是采样不完整、owner / abort 变化、超预算、全表路由不匹配或清理不完整即不通过；安全恢复不洗掉功能失败。当前仅接受 UI 发起断开的服务 / 恢复有限组。后续 fixture / 并发 / 布局项目须另行 Plan 与审查，本 PR 不实施下一阶段，D 仍 pending，E / F 继续等待。

## 尚未验收及下一步

- 已安装 UI 的完整首次运行：原五步顺序、管理员授权、系统文件对话框、文件与订阅配置、节点选择、首次受保护连接；局部布局不替代流程。
- 最多 150 节点、长名称 / 长列表、订阅失败及其他错误展示、380×520 实际屏幕与 DPI 下的完整布局。
- UI / 多 CLI 并发、控制交错、失联 / 恢复、保护 / 断开 / 重试等实际组合；隔离 pipe 基线不替代真实组合测量。
- 网络变化及相关恢复真机组。K93 的待机模式由固件不支持，休眠未启用；睡眠 / 唤醒为 not_covered_hardware，不能将其写为通过，也不擅自启用休眠或改电源设置。
- 既有分发许可证证据缺口仍须在打包 / 外部分发前解决；本次没有引入依赖或扩大分发范围。

D 整体继续 pending。完成余项后由主代理逐项审查原始本地证据和清理结果，再决定 gate；E / F 继续等待 D。此前服务 checkpoint 仅改文档，验证为相对链接、敏感字面量及 diff 空白检查；实验标识修复的 UI 测试、格式、clippy 和构建验证见上节；本次观察 checkpoint 仅改文档，验证相对链接、敏感字面量及 diff 空白，没有重复产品或真机测试。
