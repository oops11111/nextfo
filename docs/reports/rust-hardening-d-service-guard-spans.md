# D：实际服务 guard 总长与关闭确认失败 checkpoint

基线 main `4bbafceff5641a4ab7fbf8a3665133ad054b9e4c`；以下现场时间均为 2026-11-29 UTC。
本组取得有限真实服务诊断，但关闭确认超窗，整个 S / 临时部署 case 仍失败。D pending，E / F 等待。
[前次 mutex / progress 失败](rust-hardening-d-mutex-rights-progress.md)及原并发可用性失败保持原结论。

## 依赖、范围与离线门槛

后继只修内部 public progress 的单次逻辑发布：同路径 / temp / payload，精确 1175 条件下至多三次 File.Replace、最多两次固定 20ms 暂停，所有校验及暂停消耗同一 100ms 再发起窗口。
不声称同步调用可被 100ms 硬取消；原 60 / 120 / 2s 与十分钟任务预算不变，protected control / proof、CLI / SCM / Task / WFP 不重放。
每次 native 1175 须留有限诊断，丢失 / 未解决 / overflow 保持失败；独立 verifier 的 measurement 分支也验证 journal。
实 WinPS5 四套 107 / 126 / 75 / 49 项及 Parser / 源码、产物前检通过，纯测不替代现场；实际发布 journal 为 549 次 logical publication、1175 观察数 0、gap=false、complete=true，**没有现场验证 1175 恢复分支**。
Rust candidate / helper 保持实际 main `79418e9fc7adc033bc5681f3e98d4db3e29bbec7` 来源；安装 UI F1 仍来自实际 main `b8e3d4ccc627ac5b6bc8073510942134ac8dde69`，不重标成文档 main。

## 实际执行、失败与恢复

首个自然 SYSTEM proof 通过后，candidate 实际 ready；主代理经 Sky 见真实 F1 中文 Promises，并发送 OBSERVED。
唯一普通 helper corpus 为两个真实 OS children 各一次 Status：两次 Ok，measurement_complete / replies_all_ok=true、owners 已退出；实际 UI poll 次数未测。
helper 固定结果 SHA256 `6E92B5E5E682F21D6A737ABE10C835D6677C524E2576029043EBCF9BB59935CC`。

主代理核对唯一自有 UI 的路径 / 创建身份 / F1 hash 后，于 23:00:47.979 精确终止；CLOSED 未及时送达，host 在 await_ui_exit 失败，closed_hint_sent=false。
不可变首错为 hint_deadline / await_ui_exit / 23:00:48.6787919；这是主代理关闭确认超窗，不能以 UI 已退出或两次 Ok 洗掉失败。
父保持当前第二自然任务至回调终态后退出；第二次实际 SYSTEM entry=23:08:53.224513、end=23:09:06.7255701，safeRecovered=true，但 success=false / scmFallback=true / restoredOriginal=true / disconnectConfirmed=false。
这次恢复与首 proof 分开：不能宣称两次正常成功 proof，也不宣称 killed-parent 或无 fallback 的 candidate 转换验收。

23:14:49.78516 独立 fresh、同源 default verifier exit0：guard clean / CurrentIdleNoPending、同 NIC DHCP / 全表路由 / 网络可达 / 四安装 hash / 服务配置均通过；task absent、12 类资源及 native / unknown owners 均 0，system_changes=false。
原04D已恢复为**新实例**，不沿用 UI-only 的 same-service-PID 合同；安装 UI F1 / clash / Wintun 不变。
主代理仅接受安全收尾，验收记录 SHA256 `87CB12AE48675C7212FE0984C78985513FA3357F83E3F7939020FB63B36F00CD`。

## ArchiveFinal：服务原始行的有限诊断

全 actor 终态及独立安全后，主代理一次显式 ArchiveFinal 只读采集，来源为可信 archive 的 final；不是 parent 的 observed-final，不复制或静默 fallback。
投影 SHA256 `A3B47051A9FD5CD45D7C311BF91D4ADE9B29292ED33FB5FA860A979BDAB9F625`；独立算术审核 SHA256 `18606153BAC6470C2B732A22711FEAC58CAB4BD13142C473099323B6C1AE64F5`。
主代理复核原始九点顺序、窗口、各一次 guard call、已知 SYSTEM token 上下文及客户端整次区间；PowerShell 5 JSON 的 points 为 value / Count 包装，显式取 value 复算，原投影未重写 / 重读。

| role | guard total ms | server total ms | core lock wait ms | send ms | whole client call ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| A | 522.7975 | 522.8348 | 0.0001 | 0.0198 | 1051.8720 |
| B | 528.1708 | 528.2117 | 0.0001 | 0.0184 | 528.6316 |

两行 process / effective System=true、thread_state=none、before / after context known；native_rc=null，guard_ok / send_ok / complete=true，worker_joined / core_cleaned=true，first_failure=null。
guard total 含固定 hooks / bookkeeping 成本，native leaf 分段未测；send_ok 仅表示原 encode / write / flush 返回，不等于客户端收到；whole client call 含 open / Hello / Status，不是 guard 耗时。
本轮不能定位某个 native leaf，也不能用两次 Ok 替代[原 122 Ok / 78 ReadTimeout](rust-hardening-d-real-overlap.md)或[后续六次 4 Ok / 2 ReadTimeout](rust-hardening-d-client-phases-live.md)的可用性拒绝。

## 后继与停止条件

下一步只读提出最小 Rust 性能修复 Plan：依据实际 guard 约 0.5s，评估减少全枚举 RPC 批次与 foreign name 投影，保持 provider OR sublayer OR key-prefix 完整 ownership 语义及清理顺序。
未授权性能实现、预算延长、Current 缓存、执行模型变化或新现场；先审原始诊断及 Plan，不为取得 full-S 绿色无条件重跑相同候选。
完整 UI、真实 UAC 取消、订阅 / 控制交错 / 并发可用性 / 网络变化 / IPv6 与硬件限制等既有边界不变；已接受 UI 安装链和 26 视图布局 gate 不重新列缺口。分发许可证门槛保持。
本 PR 只改文档，定向检查链接 / 隐私 / 空白 / diff；Windows 与 Ubuntu exact-head CI、主代理审核后才可合并，不重复真机。
