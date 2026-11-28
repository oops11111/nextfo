# C1：固定故障序列与分层证据矩阵

日期：2026-11-29。依赖：A / B 开发 gate 已验收，D 未验收。当前基线 main `46b78ffef869a19e90d18549f39c937d92327976`：C1 首先发现服务 probe 缺陷，独立 [#46](https://github.com/oops11111/nextfo/pull/46) 最终 head `e6c0416` 经 run `46171181445` Windows `141059731057` / Ubuntu `141059731356` 双绿，主代理 pin squash 合并。原两条失败 trace 和修复边界保留在 [probe 记录](rust-hardening-probe-liveness.md)，本 PR 不重复这三项回归实现。

## 阶段交付与范围

C1 交付固定事件脚本、调用实际 production 入口的回归、逐项矩阵。C2 依赖 C1 审查 / 双 CI / 合并后，再在同一批 harness 加固定 seed 有限生成与重放；本 PR 没有 seed、随机生成器、镜像状态机、新依赖、公共注入 API 或生产行为变更。

新代码全部位于已有 cfg(test) 模块或其 include 文件。脚本仅控制原 GuardOps / TunSteps / Runner / FakeHost 输入，调用实际 flow、txn_flow、WindowsTunGuard、readiness Stage、ServiceCore / ServiceSession。各层是分别验证的证据，不是同一个集成 kernel 仿真，更不能视为 Windows WFP / CIM / 网卡 / 驱动通过。

C1 恢复前核对并精确 apply stash `0a881c36429da83e219787edf924e4b1682e522c`，只有 tun_recovery_tests.rs、guard/txn_flow.rs、session/flow.rs 三个 tracked 路径；未 pop / drop，用户其他 untracked 文件保留。自有 flow_fault_tests.rs 接回测试 include。

## 新增固定组索引

| 编号 | 测试 / 文件 | 主要 production 入口 | 默认执行平台 |
| --- | --- | --- | --- |
| F1 | `fixed_fault_phase_one_success_then_later_failure_never_unlocks_during_recovery_retries`，[flow scripts](../../crates/nextfo-session/src/flow_fault_tests.rs) | flow::start、TunSteps::restore | Windows / Ubuntu |
| F2 | `fixed_fault_explicit_unlock_policy_is_only_applied_after_successful_restore`，同文件 | flow::start / stop | Windows / Ubuntu |
| G1 | `fixed_fault_failed_reapply_then_recovery_can_begin_a_new_transaction`，[txn_flow](../../crates/nextfo-guard/src/txn_flow.rs) | txn_flow::apply / cleanup / in_txn | Windows / Ubuntu |
| R1 | `fixed_fault_dns_unknown_then_two_failed_recoveries_preserve_only_owned_steps`，[ledger tests](../../crates/nextfo-dataplane/src/tun_recovery_tests.rs) | WindowsTunGuard::ensure_route / apply_physical_dns_hijack_target / restore | **仅 Windows cfg** |
| T1 | `fixed_fault_readiness_sequences_charge_probe_time_and_never_accept_partial_or_dead_child`，[clock scripts](../../crates/nextfo-dataplane/src/readiness_fault_tests.rs) | wait_tun_ready_with、Stage | **仅 Windows cfg** |
| T2 | `fixed_fault_luid_late_appearance_counts_helper_cost_inside_the_same_stage`，同文件 | tun_adapter_luid_with、Stage | **仅 Windows cfg** |
| S1 | `fixed_fault_network_disconnect_serial_orders_do_not_revive_a_stopped_owner`，[service scripts](../../crates/nextfo-service/src/service_fixed_fault_tests.rs) | Core::handle / on_network_change、ServiceSession::disconnect / refresh_lan | Windows / Ubuntu |
| S2 | `fixed_fault_pending_disconnect_rejects_refresh_and_new_resources_until_real_recovery`，同文件 | Core status / check / connect / disconnect、retained ServiceSession | Windows / Ubuntu |
| S3 | `fixed_fault_stop_at_start_completion_boundaries_retries_owner_and_keeps_guard_even_for_unlock_policy`，同文件 | production OperationContext、Core::handle / on_stop / authorize | Windows / Ubuntu |
| S4 | `fixed_fault_multiple_reconnects_ignore_original_owner_before_mutating_backend`，同文件 | Core::handle、ServiceSession source context / owner 校验 | Windows / Ubuntu |

新增组共十项：七项平台无关，三项 dataplane / Windows-only。Ubuntu 不会覆盖 R1 / T1 / T2；不能把 Ubuntu 的成功称为底层全平台证明。

## 原场景到证据 / 不变量

| 场景 | 固定证据及验收断言 | 层级边界 |
| --- | --- | --- |
| TUN 晚出现、仅部分就绪 | T1 partial→ready、partial-only，虚拟探测耗时 20ms + pause 10ms，分别在 50ms 成功 / 60ms 到期；T2 两次缺失后 LUID 在虚拟 80ms 出现 | production helper 解析 fake Runner 输出；没有真实适配器 |
| 只 SOCKS / LUID 不代表完整 TUN | T1 与既有 `readiness_requires_operational_address_and_both_routes` 验证缺 address / split route 不能 ready；既有 `socks_readiness_counts_probe_time_and_rechecks_child_before_connect` / `socks_late_or_cancelled_second_child_check_cannot_report_ready` 保留独立 SOCKS 门槛 | 不伪造实际 sidecar 的跨阶段完成顺序；各 helper 分层验证 |
| probe 自身耗时、子进程前后退出、停止下一 probe | T1 helper overrun 虚拟 72ms 不接受 late-ready；child 在首 probe 前退出为零调用、成功 probe 后退出不报成功；Stop 标志在下个 probe 前设置则不再发 helper；捕获的 stage deadline 不续期 | 假 child 回调 / 时钟；不是 OS 调用硬实时取消 |
| phase1 成功后 route / partial TUN 出错 | F1 RouteWriteFailed / PartialTunFailed，production flow 收到 start_tun 错误、不产 ActiveSession、固定 TUN start 阶段、守卫 cleanup=0，恢复再失败 / 成功均不解除 | **这两个是编排层的 start_tun 错误，不是底层 route 或 partial-ready 证明**；底层对应 R1 / 既有 ledger cases、T1 / T2 |
| WFP phase2 失败、route 完成后 DNS 失败 | F1 分别报告 guard phase2 / DNS setup；phase1 后失败不解除，restore 共三次而非空成功 | guard / steps 输入 fake；跨 WFP、路由、DNS 不原子 |
| DNS 写后未知、恢复再次失败 | R1 实际 dirty-before-write ledger；两次恢复失败保留 DNS 步骤，成功的 route removal 仅一次，第三次成功、再次 restore 无新调用 | 内存行表与 receipt contract，不执行 PowerShell / 系统 cmdlet |
| 不重复创建 / 不删外部资源 | R1 成功步骤不重删；既有 `landing_and_front_sharing_an_address_reuse_one_created_route`、`preexisting_same_prefix_other_interface_and_split_defaults_are_preserved`、`unknown_create_result_does_not_become_owned_because_the_route_exists`；S2 pending 时新 Connect 被拒、started 始终一次 | 真实 ledger / ServiceSession 逻辑；CIM 对象选择仍有 A2b1 离线 mock 证据，D 系统效果待测 |
| 断开与换网交错 | S1 两种串行顺序，仅断开前可 refresh、断开后 NoSession；S2 restore 失败 pending 期间换网也不 refresh / probe / 新建 owner | core 本来持 mutex，验证可序列化次序，不宣称同时执行两个 core 业务 |
| Stop 与连接完成交错 | S3 setup 取消结果 / 完成边界后调用真实 Core.on_stop；两次恢复失败保 owner / pins，第三次真恢复，历史 UOE 也不因 Stop 解除 | **setup 取消由 FakeHost 边界注入并使用 production OperationContext；不是真实 SCM 信号穿透**。A2a 隔离管道停止与既有 finalize_core_owner / completed_status fake 测试是另一层；D 实际 SCM 待测 |
| status / 控制 / 诊断交错 | S2 在 pending 中穿插 Status、Check、Connect、Disconnect，effective Idle、不探测、不空成功；S4 重连后 Diagnose；既有 `execution_with_lost_reply_is_never_replayed` 约束客户端不重放 | 不给单线程 core 制造假的并发模型；native 并发另见 A / B3a |
| 连续重连旧 epoch / owner | S4 逐次确认三次 Connected、两次 Disconnected、公开 identity 存在时 generation=5；旧 mailbox 事件不能先改变 backend，再让 Core 发现 stale；无 identity 时比较真实内部 epoch / OwnerKey，保持 revision / probe target / live pins | 事件只含固定状态，不把 None==None 当同一会话；B1b 的单独 wrong-epoch / foreign-owner 负例继续随 service lib 验证 |
| 直接 active Check，不依赖 UI Diagnose | 复用 #46 三项参数化回归：已 Exited / Unknown 前置零 HTTP / probe scope；HTTP 期间失效丢成功 / 国家码；guard-clean / no-session 零网络，对照 live 成功仍保留 | 服务同步前后观测，不是连续监控或 HTTP 即时取消 |
| WFP 事务失败保旧策略 / 释放 | G1 Probe / Begin / Cleanup / Provider / FilterN / Commit 故障后 committed 不变、staged 为空，清 fault 后新事务成功，再显式 cleanup；既有 first-install rollback / commit abort cases 继续通过 | 使用 production txn_flow + in-memory Backend，不能证明真实 Fwpm API / 句柄行为 |
| 显式原授权例外 | F2 仅 restore 成功才执行显式 UOE stop；S3 Stop 不解除，标准用户 Unlock 被拒后，原提权管理员 + confirm 才解除；既有 Retry pending 的完整授权负例保留 | UI 同意不替代服务权限，不给原 Disconnect / Unlock 新豁免 |

## 验证命令与结果

- `cargo test -p nextfo-guard -p nextfo-session --lib`：Windows guard 47、session 39 通过。
- `cargo test -p nextfo-service --lib`：260 passed / 17 ignored，包括 C1 新四项、#46 已有三项，以及旧 context、v2、授权、owner 回归。仅既有合成临时目录 ACL fixture 使用已批准的窄 sandbox 放行。
- `cargo test -p nextfo-dataplane --lib tun_windows::`：33 passed / 2 ignored（显式 offline PowerShell parser / cmdlet mock 未在本阶段重跑）；新 R1 / T1 / T2 三项均在 Windows 默认测试组，不 ignored。`cargo test -p nextfo-dataplane --lib socks_`：3 passed。
- UI lib 94、CLI bins 26 回归通过；workspace fmt / clippy all-targets `-D warnings` / build 通过。没有 CLI help 生产管道集成、真实 sidecar / DNS / route / WFP / SCM 或安装目录操作；没有新增线程 / 真实 sleep / seed / 依赖 / feature / lockfile 变化。

新失败输出限事件 enum、静态 invariant 名与固定 Expected / Actual code，不格式化配置、report、路由表或 raw error。本批新增序列未再发现生产缺陷；不能为通过而减少已批准场景。最终本 PR head 需主代理审查、Windows 与 Ubuntu CI 全绿后才合并。

## 下一步 / 停止条件

C1 不自动代表 C 整体 accepted；C2 仍 pending，依赖本 PR 合并后在同一 harness 添加固定 seed / 有限生成 / 重放，并把失败 seed 先落固定回归。若发现生产缺陷，先保留固定 trace、报告最小修复，再独立处理；涉及 wire、许可、新执行 owner 或真实系统操作则先报告边界，不扩大范围。B3b 两请求 compare-and-act 已知边界未在此解决。D 的实际 kernel、驱动、网络、UI / DPI、SCM 仍需操作员现场授权和已验证 watchdog，不能被本矩阵替代。
