# D：两次自然 SYSTEM 救援与仅 UI 部署

本报告基于 main 6264ce0b1eaf37f1b1cc4a0f1357760301b9545f（#63 双绿合并），时间均为 2026-11-29 UTC。依赖此前失败组的独立安全收尾与[任务时间采证](rust-hardening-d-task-timing.md)，本次主代理接受的范围仅为两次自然定时、实际 SYSTEM 真实救援代码验证后的 UI-only 部署及独立最终核验。旧失败、原 noop 合同失败与各自冻结证据保持原判定，不接受整个 D。

## 来源、范围与新合同

复用已构建的实际 main b8e3d4ccc627ac5b6bc8073510942134ac8dde69 UI，不重新构建，不将文档 main 6264 标作二进制来源。独立 manifest 的 installation_performed=false 仍是构建时事实；本次部署由另行 receipt 证明。

| 文件 / 证据 | SHA256 |
| --- | --- |
| 实际 b8 UI release，6596608 字节 | F1AB88070526B8BE42A3DD5AAC54640B56099A16FB3FBCB8903A02CBA7D93689 |
| 原构建 manifest | AB0D06915482096A5D4B3D6A47352E79F5BF7953A4B2442FCB5A7E93BE0F0CC2 |
| 部署父结果 | 2BD4AA920DBA13431BAEA94AB7AF5ECBB5B9AD077F4A74EF963DAEEE8B9E6EE6 |
| 独立最终核验结果 | B674BE600D33BB328F94917C932410CB1E4C18562A7D03DE1953AEA8F9AC9F45 |

原 watchdog 0337 的实际恢复体保持不变，只窄增 SYSTEM 身份、hash 绑定的执行标识、entry / end UTC、QPC / frequency / high-resolution 证明与每次执行 CreateNew proof。不是 noop，也没有缩短首次证明：第一次自然十分钟真实 quiescent 救援已完成、验证无 owner 后，才设新执行标识与新的十分钟 once 定时，在其间备份并仅复制 UI。最终只观察新的自然执行，不调用手动 Start / Run 或重放未知控制。

新权限合同验证实际 owner 为 System / Admin、有效 allow 主体仅 System / Admin 且双方有必要完整权限；允许已知重复 System read ACE，记录 P / count，不机械套用前次两个 ACE 加 P 的失败假设。目录写权限仍仅 System / Admin。单个 once TimeTrigger、原 boundary、无 Repetition、固定 action / principal / settings 必须匹配。显式 zero 构造与实际 XML 的 omitted_schema_default 分开记录；缺失属性 / 元素仍为 null，仅依据已核 schema 解释定义默认值，不冒称 runtime zero，也不倒补旧 case。

UTC due 向上取整到整秒；真实 SYSTEM 入口须不早于原 due，并满足同机正频率 / high-resolution 的保守 QPC 区间门槛。跨线程 ±1 tick 或采样区间内的不确定不作为提前容差。复制完成的 UTC / QPC / frequency 同时证明早于第二次原 due；父流程和独立 verifier 均核对。CIM Next / Last 仅作带类型 / 时点的诊断数据，不再单独作为本次执行 acknowledgement，不要求其与 COM 日期相等。QPC 不是外部 UTC 权威。

proof 发布 / 读取保持同 owner：Running / Queued / unknown 或已持 handle 未退出时先等待，不把可见的部分 JSON 立即判为无效；到真实 terminal / zero owner 后再解析和接受。首失败先持久化再回滚或观察安全恢复，ledger 合并失败标志，不让后成功清洗。失败仍须保留精确任务待另审退役，不启动第二份未知恢复。权限、时间或定义合同有证据支持的新解释，不改变旧失败的验收结果。

## 实际两次自然执行与部署

主代理审完整源码、Parser、pins 和 Windows PowerShell 5.1 的 51 项 pure 断言后，单次通过 RunAs 发起提权，UAC 交操作员处理。pure 使用 fake / 临时 JSON，没有实际 Task、CIM / COM、CLI、网络、服务或 GUI 调用；它们不替代下列真实证据，也不单独证明整个 D。

| UTC / 阶段 | 实际证据 |
| --- | --- |
| 第一次 due 13:40:03 | 自然 SYSTEM entry 13:40:03.2326829；proof 13:40:11.298569。实际原 watchdog 恢复体为 quiescent，无手动 Start / Run、无 Disconnect、无 SCM、无 DNS 补偿 |
| 已知完成后 | matching 源 / 身份 / 执行标识、UTC / QPC 证明、双 API Ready / result 0、native / unknown owner 0、held handle 实际退出均确认后，才创建第二次自然执行；保留首次 immutable proof |
| 复制阶段 | 核原 manifest 与 F1，原 UI 856 的唯一受保护备份及读回 hash 保留；仅 ProgramFiles UI 从 856 更新至 F1。复制完成 UTC / QPC 在第二次原 due 之前；其余三个安装文件、服务 PID / creation 未改变 |
| 第二次 due 13:50:22 | 自然 SYSTEM entry 13:50:22.2381503；proof 13:50:30.2466306。同为实际真实救援体 quiescent，无手动 Start / Run、无 Disconnect、无 SCM、无 DNS 补偿 |
| 父完成 13:50:44.5269583 | success / complete；两项 distinct NaturalTimed proof、失败 / 补偿 / fallback 标志均无、无持久化缺口。fresh 双 API Ready / result 0、native / unknown owner 0、held handles 已退出后仅删除精确任务，再核资源 / 任务零；rollback=not_needed |
| 独立核验 13:51:56.2263458 | 独立只读 verifier success / read_complete：核 receipt / protected plan / 两份 immutable proof / invocation 记录 / ledger / backup / copy UTC-QPC 先后与完整最终基线 |
| 主代理接受 13:52:29.6564885 | 只接受本次有限 UI-only 部署及安全收尾；whole_D_accepted=false，E / F 未解锁 |

before、after 与 independent 均确认 Guard Clean、Status Idle、Diag Current Idle / 无待清理、同物理网卡 DHCP、原全表路由 hash 相等、github.com:443 可达、服务运行且同 PID / creation，四文件 hash 匹配。UI / sidecar / TUN / guardian / limited / watchdog / CLI session 均为零，精确任务移除；父流程与独立核验进程均已退出。没有借网络恢复或资源分类计数零替代全表路由门槛。

| 最终安装文件 | SHA256 / 变化 |
| --- | --- |
| UI | F1AB88070526B8BE42A3DD5AAC54640B56099A16FB3FBCB8903A02CBA7D93689；由旧 856 更新，备份保留 |
| CLI | 04D69AA90FE00EFE26CC70BBB4CE72929E7BCCA43B5B081BDA65A505B8FC996A；未变 |
| clash-rs | 35FBE68D8F0CAA2FECF3A923F80C654479F5AD25B0578D36F9ACDAAF23A3FFCC；未变 |
| Wintun | E5DA8447DC2C320EDC0FC52FA01885C103DE8C118481F683643CACC3220DAFCE；未变 |

## 边界与下一步

交付为本报告和计划状态更新，仅做相对链接、隐私字面量、差异和空白检查，不重复产品测试或现场操作。等待本 PR 主审、Windows / Ubuntu 双 CI 与 pin 合并；不由实现代理合并。

本次没有启动 UI 或验收新的真实首次运行 / 布局组。此前真实 UI 安装按钮接受链与旧产物的有限首次运行 / v3 断开证据继续作为回归基线，不为 F1 无谓卸载重装；真实 UAC 取消仍未覆盖。F1 实际窗口 / 其他 DPI、完整 UI 剩余流程、订阅错误与隔离数据 keep-old / 150 节点、100 次严格并发、控制交错、网络变化仍须按依赖分组；睡眠 / 唤醒硬件未覆盖，不能写作通过。

后续真实 UI / WFP 组仍须主代理另审 Plan、现场边界及 fresh 已实际验证的连接态十分钟恢复任务；不能把本次空闲部署救援直接留作后来保护会话的证明。新组前必须确认现有任务已零，未知控制不重放。D 继续 pending，E / F 等待 D；未解决的许可证证据缺口仍阻断公开二进制发布。本次有限成功不清洗此前部署或 noop 失败，也不改变产品 fail-closed / 超时策略。
