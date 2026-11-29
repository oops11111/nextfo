# Windows usable TUN 预算调整及有限 M3 验证

基线 main 96e131053177a6996d85cb9e803deaf0e83489fa。候选 85614552381ba2a46a94bb4012e3da9379903001 已经主审并在保护下通过唯一一组 M3，随后获得进入常规 PR / CI 流程的授权；D 整体仍 pending，不宣称完整根因已确认。安装目录及服务均未更新。

## 依赖、范围和交付

依赖既有取消、aggregate 预算与 owner 恢复机制。仅将 clash-rs sidecar 的 Windows 完整可用 TUN 阶段调用预算，从内联 15 秒改为命名常量 WINDOWS_USABLE_TUN_READY_TIMEOUT 的 30 秒。SOCKS 15 / TUN 模式 SOCKS 45 秒、LUID 15 秒、setup 120 秒、cleanup 30 秒、helper 10 秒均不变。配置、上游二进制、四个 readiness 谓词、child 前后检查、绝对期限、取消和守卫策略不变；不增加依赖。

交付为源提交、虚拟时钟回归、独立 target 下 CLI 及 SHA / 来源清单、脱敏单组实测证据。候选 CLI 在现场先校验来源 SHA，复制至本组 SYSTEM / Administrators 保护目录后再次校验，再由独立 guardian 启动；rescue-cli 独立留存，不覆盖安装目录。后续真实组失败仍保留证据并停止，不循环尝试。PR 合并须主审及双 CI；D、M4、M5 及 E–F 均未因此验收。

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
| 02:52:12 | 30 秒候选唯一 M3：完整 TUN / profile physical binding / ifIndex 10 / 高端口自有 UDP DNS / system DNS 均 true；CLI / sidecar 各 1，UDP 1 / TCP 0 | 本候选单组 M3 已通过，不证明稳定性、DNS 泄漏或 M4 / M5 |

所有上述真实组最终 safe_recovered=true，DHCP 无补偿、路由 hash 回 baseline、Nextfo child / adapter 为 0、网络可用。失败 M3 的 recovery.success / graceful_exit 为 false，不能写成完整优雅成功。两次 synthetic 的 diagnostic owner 确认退出且 recovery.success=true；退出码为默认控制台退出，graceful_exit=false，绝不当成 CLI 优雅退出或 M3 成功。任务清理由主代理依据独立 receipt 精确核验；最新 synthetic-route 于 02:43:16.2757 UTC 确认 guard / DHCP / routes / 网络正常，child / guardian / adapter / watchdog 四计数均为 0，不宽泛删除。

源码：clash-rs runner 的 route_setup 日志在 build_async 和名字可见性检查之后、maybe_add_routes 之前；route_all=false 且 routes 为空跳过显式 route / DNS 分支，单 /32 走相同 IPv4 add_route 入口。日志时间为 guardian 从 spawn 起观察到完整日志行的单调时钟时间，不是上游事件精确发生时间；排空、调度、配置差异及阶段起点不同均限制结论。不能仅凭 16096 ms 宣称延长期限必然修好。

## 候选单组 M3 与清理证据

候选 release CLI 为 3552768 bytes，SHA E17ED95326A016C46570C9C8E3EB376B707AFB7633081FD272843B947C43E4AB；来源 8561455，包括代码提交 389b83e 及仅文档跟进，最终文档提交后重新执行 release build 验证。原 manifest 归属保留在 target，不随后续 PR 文档提交重贴标签。

现场先实际触发 SYSTEM 十分钟恢复任务，核对 proof 后重新 arm 完整十分钟，才启动候选。唯一 M3 receipt 为 success / m3_complete，guardian ready / child_exited 为 true，CLI 正常 exit 0、stderr 0。connected task proof 为 true；recovery.success / safe_recovered / graceful_exit 均 true，dns_compensated=false，DNS / route baseline / network 均 true。出口未请求；system DNS 仅功能布尔，不证明无缓存或流量路径 / 泄漏。

主代理于 02:54:41.3796613 UTC 另行提权只读核验：guard clean、同 NIC DHCP、route baseline、network、exact task absent、service Running 均 true；Nextfo temp child、候选 CLI、guardian、Nextfo adapter、remaining watchdog 五计数均为 0，system_changes=false。没有更新安装文件、服务配置、clash 或用户 Clash Verge。

这些结果支持启动窗口不足的假设以及这次 30 秒调整的单组有效性，不证明每次初始化都需超过 15 秒，不确认全部上游因果链；产品仍要求四条件全部满足且 child 存活，不能把适配器可见或 Recorded 快照当当前就绪。

## 测试和候选验收

新增五个虚拟时钟用例直接调用生产 wait_tun_ready_with，使用候选常量：16 秒 partial 后完整 ready 可接受；持续 partial 到 30 秒拒绝；更早 parent deadline 仍拒绝迟到完整快照且下传同一 deadline；取消或 child 退出后完整快照仍拒绝。没有真实 sleep、helper、TUN、连接或系统变更。

已完成：cargo fmt --all -- --check；cargo clippy --workspace --all-targets -- -D warnings；非 CLI workspace 回归、CLI --bins 26 passed；workspace build；候选 release build。候选五项 5 passed，既有 readiness 过滤组 16 passed / 1 ignored。dataplane 合计 115 passed / 10 ignored，service 合计 264 passed / 17 ignored，UI 94 passed；其余 workspace crates 及默认集成 / doc tests 通过。未运行可能接触已安装服务管道的 CLI help 集成测试。

首次 sandbox workspace 执行中，dataplane 四项既有临时 profile ACL fixture 因 icacls code 5 被拒；精确过滤后在普通非 sandbox token 重跑 3 + 1 全通过。其余 crates 回归继续执行；服务临时目录 ACL fixture 单独在普通非 sandbox token 执行通过。没有提权测试、真实 helper 配置变更或放宽测试断言。CI 尚待本 PR 双平台运行结果，默认 ignored 原生系统 / 长测试不冒称已执行。

后续验收条件：主代理审查最终 PR 并等待双 CI；候选单组已验收，D 其余现场项仍按原 watchdog / 授权 / 安全恢复要求推进。通过一组不能代替 M4 / M5、稳定性或 UI 验收。若实际安全恢复失败、期限 / 取消约束回归、或出现新的明确缺陷，停止该组并保留证据，不改变预期凑绿。
