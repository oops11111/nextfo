# C2：固定 seed 有限生成与重放

日期：2026-11-29。依赖：C1 已由主代理验收；#47 head `93c3e2005c1bcd77c32823a024c48eb75a97d51e`，run `46172443216` Windows `141063649085` / Ubuntu `141063649386` 双绿，pin squash 为 main `dfaf1a12501bedaa0b9810fd2aaaf5f16cfc1882`。本阶段不自动代表 C 整体或 D 真实设备验收完成。

## 范围与交付

仅扩展 C1 的实际 production 入口测试 harness：flow、事务、Windows 路由 / DNS ledger、Core + ServiceSession。共享 std-only helper 位于 `tests/support/fault_sequence.rs`，仅由 cfg(test) include；没有新 crate、依赖、公开 API、线程、真实 sleep 或系统操作。没有另造预期状态机：事务失败直接比较调用前 committed 快照，owner / pins / probe 约束读取实际 ServiceSession 和 ledger。

每适配器始终运行固定 16 seeds × 64 events（1024 输入）；版本 1 wrapping LCG 的常量、事件数组顺序和映射属于重放契约。seed=0、四事件集合的十二项 golden 前缀为 `1,1,2,2,1,2,1,1,1,3,3,1`，另验证同 seed 完整序列一致。可选 `NEXTFO_SIM_SEED` 只追加一个十进制 u64，不替换固定 corpus；拒绝空串、符号、空白、非 ASCII、溢出和非 Unicode，错误固定为 `invalid simulation seed`，不回显输入。不在并行测试修改环境变量。

复现命令：`cargo test -p nextfo-guard -p nextfo-session -p nextfo-service -p nextfo-dataplane --lib seeded -- --nocapture`。可在该单进程环境设置 `NEXTFO_SIM_SEED` 后执行同命令追加重放；默认 CI 无需设置。失败输出仅 seed、固定事件 enum、固定 invariant / Expected / Actual，不打印配置、路由表、HTTP body、路径或原始错误。适配器内既有 C1 fake 的内部断言仍属于独立 contract 层，不宣称任意 panic 都会由 seed formatter 捕获。

## 真实入口与验收边界

| 适配器 / 测试 | 连续性与真实入口 | 核心不变量 / 平台 |
| --- | --- | --- |
| `seeded_flow_cases_use_real_start_stop_and_keep_failed_phase_one_protection` | 每生成事件是独立完整 start / stop case，复用 C1 ScriptedSteps；不是同一 session 的 64 步 | phase1 后失败不解除；restore 失败保阻断；只有显式 UOE 且 restore 成功才 cleanup。跨平台，route / partial 是编排层错误 |
| `seeded_transactions_keep_committed_state_on_failure_and_release_each_transaction` | 同 backend 连续 64 事件，实际 txn_flow apply / cleanup | 故障保 committed 快照、staged 释放、完整成功或明确显式 cleanup。跨平台，非真实 Fwpm |
| `seeded_ledger_sequences_preserve_foreign_routes_and_retry_owned_steps` | 同实际 WindowsTunGuard 连续写 / restore；成功清理后才换新生命周期 owner | DNS unknown 保 ledger、失败可重试、foreign 同 CIDR 异接口行不变、uncertain 不认领；外部删除输入后以明确 absent 完成。Windows-only，纯 FixtureRunner，非 PowerShell / CIM 执行 |
| `seeded_core_sequences_exercise_actual_owner_probe_and_cleanup_gates` | 同 Core + ServiceSession 连续 64 事件，FakeHost 共享故障输入；仅成功新 start 重置其新 child 为 Running | pending 不 active / probe，pins 跟真实 owner、只有显式 Connect / Retry 可 start、旧 owner 事件不能改当前事实、无隐式 unlock。跨平台 |

Core 的 Stop 后再 Connect 是独立 Core API 事件序列，不能声称 SCM Stopped 后服务器仍接收请求；实际 admission / I/O stop 复用 A 隔离证据，D 真 SCM 待测。failed-start owner 不伪装 Running；无 identity 用内部 OwnerKey / context，不用 None==None。B3b 两请求 compare-and-act 的非原子边界没有在本阶段解决。

## 固定 corpus 实际计数

以下是首次固定 16×64 通过运行的真实输入计数，不保证生成必达每个分支；不为追求命中改 seed 或增加次数。

| 适配器 | 事件 enum : 次数（按 v1 顺序） |
| --- | --- |
| flow-cases-v1 | RouteFail122、PartialFail115、PhaseTwoFail112、DnsFail126、RouteRestoreFail109、DnsRestoreTwice123、StopKept105、StopUnlocked106、StopRestoreFail106 |
| txn-v1 | Apply96、ProbeFail110、BeginFail100、CleanupFail100、ProviderFail95、FirstFilterFail111、LaterFilterFail106、CommitFail110、InjectBeforeCommit97、ExplicitCleanup99 |
| ledger-v1 | Ensure77、EnsureOther85、EnsureForeign80、Dns101、DnsUnknown81、RouteUnknown90、Restore86、RestoreDnsFail79、RestoreRouteFail85、Conflict89、Repair85、ExternalRemove86 |
| core-owner-v1 | Connect67、Retry89、Disconnect67、Status68、Diagnose61、Check79、Network87、Stop71、ChildExit85、ChildUnknown70、ArmStartFail75、ArmRestoreFail70、ArmHttpExit52、OldOwner83 |

Core 实际新 start 80、真正可注入旧 owner 的事件 36。79 次 Check 入场事实：inactive 67、guard clean 9、child unavailable 3、eligible 0，因此 HTTP 调用 **0**，ArmHttpExit 虽有 52 次输入，不能声称 HTTP 中退出已由随机语料执行。#46 三项固定回归 / C1 矩阵继续证明 live HTTP 对照、前置零 HTTP 和 HTTP 返回后失效丢成功。本阶段不改语料掩盖此缺口；完整固定 + 生成证据一起供主代理审查。

## 测试与验收

- 新增 4 个适配器测试及各 include 的 3 个 parser / corpus / replay 测试：Windows 新增 16 项，Ubuntu 新增 12 项（ledger 不编译）。
- guard lib 51、session lib 43 通过；service lib 263 通过 / 17 ignored，既有 `protected_dir_in_temp` 因 sandbox code5 单项失败，精确窄放行重跑该合成目录 ACL fixture 1 项通过，合计 264 通过 / 17 ignored。
- Windows dataplane `tun_windows::` 37 通过 / 2 ignored，覆盖 ledger 新 4 项及原 readiness / ownership 固定回归；没有重跑显式 native / 离线 PowerShell fixtures，没有真实 DNS、网卡、路由、WFP、SCM、网络或安装目录操作。
- UI lib 94、CLI bins 26 通过；workspace fmt / clippy all-targets `-D warnings` / build 通过。未运行 CLI help 生产管道集成；CI 必须 Windows / Ubuntu 全绿后才可由主代理合并。

本批尚未发现新生产缺陷。若发现，停止扩大本 PR，保留 seed 与固定失败 trace、补固定回归并报告最小修复；不得删 seed、弱化不变量或跳过场景换绿。原 C1 精确 stash `0a881c36429da83e219787edf924e4b1682e522c` 已恢复但继续保留，用户未跟踪文件未纳入。

主审后追加被动诊断证据：生成的 Diagnose 专属断言不仅比较 HTTP 次数，还比较 host stop / refresh / start 次数、pins、retained owner 是否存在及 guard unlock 次数均不变；允许当前 owner 失效使 metadata / probe 变化。此补强不改变事件序列或生产行为。

下一步由主代理依据 C1 + C2 diff / CI 决定 C 开发 gate；D 现场阶段仍要求当场操作员同意、验证 watchdog、真实清理与网络恢复证据，不能由这些纯 fake 测试替代。

合并后记录：主代理已审查 #48 final `b844b8f54074a09aeaea0793b1925a4368496fdb`，run `46173977021` Windows `141068411070` / Ubuntu `141068411106` 均成功，pin squash 为 main `9e05a8ac6cc123d466b2fecfa79f65982d34d1a9`，接受 C 开发 gate；上述 HTTP=0 和 D 未验收边界不变。
