# Windows usable TUN 预算候选（未完成 D 验收）

基线 main 96e131053177a6996d85cb9e803deaf0e83489fa。此变更是待主审及单组实测的候选，不宣称根因已确认或 M3 已通过；本阶段不 push、不开 PR、不安装。候选现场检验获主代理批准前不运行。

## 依赖、范围和交付

依赖既有取消、aggregate 预算与 owner 恢复机制。仅将 clash-rs sidecar 的 Windows 完整可用 TUN 阶段调用预算，从内联 15 秒改为命名常量 WINDOWS_USABLE_TUN_READY_TIMEOUT 的 30 秒。SOCKS 15 / TUN 模式 SOCKS 45 秒、LUID 15 秒、setup 120 秒、cleanup 30 秒、helper 10 秒均不变。配置、上游二进制、四个 readiness 谓词、child 前后检查、绝对期限、取消和守卫策略不变；不增加依赖。

交付为候选提交、虚拟时钟回归、独立 target 下 CLI 及 SHA / 来源清单。产物不写入安装目录。若候选单组 M3 失败，保留证据并停止，不循环尝试；若通过，再进行后续 clippy / 回归 / PR / 双 CI / 主审 gate。D、M4、M5 及 E–F 均未因此验收。

## 现场证据及界限

此前 D1、D2 与多轮 M3 / UDP 预留 / readiness 文本诊断事实见 [readiness 诊断](rust-hardening-d-readiness.md)、[UDP 预留](rust-hardening-d-dns-reservation.md)及 [history 诊断](rust-hardening-d-readiness-history.md)。本轮所有真实日志均只投影固定枚举、计数及布尔；真实配置 / 地址不入库。

| UTC（2026-11-29） | 组及实际结果 | 能证明的范围 |
| --- | --- | --- |
| 01:41:39 | history：6 probes，15025 ms；snapshot 5 / timeout 1；Recorded probe 5 elapsed 13644 ms、age 1380 ms、四 false；latest Unknown | 排除该样本前五次全部 JSON 无法解析，不能说明四 false 的原因 |
| 02:06:14 | branch：CLI exit 1；5 snapshot false + 1 timeout；monitor Name exact / ignorecase 匹配，AllAdapters 同名与 Wintun 计数 1；本轮 SOCKS owner 核对为 CLI 的 sidecar | 适配器可见与生产窗口重叠，名字可见不能冒充完整就绪 |
| 02:19:06 | readiness branch：frames 12–21 匹配，stage complete / upper predicate，无捕获终止异常，四 false；生产 15030 ms 超时 | 本轮 observer 执行完整谓词，不支持把 all false 全归因 catch 吞终止错误；非终止错误当时未分类 |
| 02:23:35 | state：frames 12–21 属性存在、nonnull、cast 成功，operational Down、Wintun true、ifIndex 有效；IP 和 route 各 returned 0、error 1 / ObjectNotFound；生产 15031 ms 超时 | 观察到真实可用状态缺失，排除本轮属性缺失 / null / cast 失败；仍不是上游失败原因证明 |
| 02:34:32 | 无 routes 的独立 synthetic：观察到 route_setup，失败分类计数 0，未达到分类 cap | build_async 与名字可见性检查已走过；未采样完整四条件，不代表 M3 通过 |
| 02:40:54 | 仅一条文档保留地址 /32 的 synthetic：首次 creating 59 ms、首次 route_setup 16096 ms；init failure 未观察到，失败分类 0、未 cap | 从 child spawn 起接收到 route_setup 已超过 15 秒，支持给予更长初始化机会的候选；不是产品 readiness 阶段的精确起点 |

所有上述真实组最终 safe_recovered=true，DHCP 无补偿、路由 hash 回 baseline、Nextfo child / adapter 为 0、网络可用。失败 M3 的 recovery.success / graceful_exit 为 false，不能写成完整优雅成功。两次 synthetic 的 diagnostic owner 确认退出且 recovery.success=true；退出码为默认控制台退出，graceful_exit=false，绝不当成 CLI 优雅退出或 M3 成功。任务清理由主代理依据独立 receipt 精确核验；最新 synthetic-route 于 02:43:16.2757 UTC 确认 guard / DHCP / routes / 网络正常，child / guardian / adapter / watchdog 四计数均为 0，不宽泛删除。

源码：clash-rs runner 的 route_setup 日志在 build_async 和名字可见性检查之后、maybe_add_routes 之前；route_all=false 且 routes 为空跳过显式 route / DNS 分支，单 /32 走相同 IPv4 add_route 入口。日志时间为 guardian 从 spawn 起观察到完整日志行的单调时钟时间，不是上游事件精确发生时间；排空、调度、配置差异及阶段起点不同均限制结论。不能仅凭 16096 ms 宣称延长期限必然修好。

## 测试和候选验收

新增五个虚拟时钟用例直接调用生产 wait_tun_ready_with，使用候选常量：16 秒 partial 后完整 ready 可接受；持续 partial 到 30 秒拒绝；更早 parent deadline 仍拒绝迟到完整快照且下传同一 deadline；取消或 child 退出后完整快照仍拒绝。没有真实 sleep、helper、TUN、连接或系统变更。

已通过 cargo fmt --all -- --check；候选五项 5 passed；既有 readiness 过滤组 16 passed / 1 ignored。编译独立候选 CLI 不启动，其来源与 SHA 记录在本地 target 清单。此轮仅先行 targeted 验证，完整 clippy / 回归与 CI 尚待候选现场结果后开展。

验收条件：主代理审查精确 diff、来源提交与哈希；保持 watchdog 实际验证及完整恢复前提，只跑一组候选 M3，记录完整四条件、退出与 DNS / 路由 / 网络恢复。通过一组也不能代替 M4 / M5、稳定性或 UI 验收。若实际安全恢复失败、期限 / 取消约束回归、或出现新的明确缺陷，停止该组并保留证据，不改变预期凑绿。
