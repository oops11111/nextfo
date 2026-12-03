# P0-2 D3b：同进程 publisher 的取消与服务停止决策

日期：2026-12-04（Perth）；基线 main `64292c3e9df592e118249a12b0ee62c8e720a5cb`。**决策为 HOLD：同进程有界取消及 callback/context 生命周期目前未证明；不授权 publisher 接线或任何运行。**

## 阶段计划与接受边界

依赖 [D3a](front-quality-p0-2-generation-source-contract.md)、[D1](front-quality-p0-2-windows-collector.md)、[总计划](../plans/front-quality-p0-2-readonly-detector.md)和既有 M5 fail-closed 停止合同。范围仅源码/官方合同证据与决策记录，交付本文及总计划状态；不改代码、依赖、feature、SCM、安全或产品行为。检查为固定引用、隐私、相对链接、空白和合同一致性，Root pinned review/Windows+Ubuntu CI；接受仅是 HOLD 记录可审，不是生命周期能力通过。缺证不选新架构；现场、helper 或改变 stop 合同须另审，本阶段不推荐绕过。

## 固定源码的实际顺序

| 源码证据 | 结论 / 限制 |
| --- | --- |
| [service.rs:42–44](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L42-L44)、[pending/completed:96–116](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L96-L116) | 5 秒 STOP_WAIT_HINT 明确是 SCM 提示；不是 worker/cancel 可安全放弃的期限。只有 phase 3 才允许发布 Stopped |
| [handler:253–289](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L253-L289) | STOP 先置 stop signal/StopPending，再送事件；handler 与 core lock 分离，但仍有自身锁/状态调用。本阶段不能从代码意图推出严格 handler 延迟上界 |
| [notifier 与 event loop:338–377](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L338-L377) | 注册结果 .ok()；失败仍运行既有服务，不是新 publisher 的“所有来源健康”。NetChange/Resume 进入 debounce 后刷新，不是 C 即时失效票据 |
| [stop 顺序:378–413](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L378-L413) | stop.request→pending→drop(notifier)→pipe worker join→phase 2→core.on_stop→等最终 Arc owner/Drop→phase 3→停 reporter→发布 Stopped。新 cancel 阻塞会卡在 join/cleanup 之前；不能提前 Stopped 凑有限停止 |
| [JoinOnStop:198–218](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L198-L218)、[final owner:220–251](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L220-L251) | 实际 join 和 Arc::try_unwrap 等待不 detach；未返回保持 pending，证明 owner 顺序而非有限完成时间 |
| [owner tests:418–519](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L418-L519)、[publication tests:521–546](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L521-L546) | 既有测试覆盖真实 Drop 前不发布、额外 Arc owner、poison 与 phase gate；[ignored owner test:548–577](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L548-L577)另保留显式生命周期限制。本轮未运行，不能把 fake/channel 测试当原生取消时间证明 |
| [ChangeNotifier callbacks/owner:119–208](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-netwatch/src/windows.rs#L119-L208) | heap context 跨注册存活，Drop 逐个 Cancel 后释放 Box；目前忽略 Cancel 返回码。新 publisher 不能照搬为已证取消失败后 context 安全；也不据此声称实际发生 UAF |
| [POWER_EVENT:57–64](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L57-L64)、[accept:142–155](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L142-L155)、[映射测试:578–596](https://github.com/oops11111/nextfo/blob/64292c3e9df592e118249a12b0ee62c8e720a5cb/crates/nextfo-service/src/windows/service.rs#L578-L596) | 已有 ResumeAutomatic/ResumeSuspend 来源，不是“完全没有 wake 入口”；其完整性、事件丢失/停止期间空窗与 C wake 代际仍未证 |

## 官方合同与退出方案的限制

[Microsoft 服务控制合同](https://learn.microsoft.com/en-us/windows/win32/services/service-control-handler-function)区分控制 handler 的返回要求和较长停止工作；handler 返回期限不是整个 worker/资源销毁的上界。现有 wait hint/真实 checkpoint 也不能代替完成证明；不能用系统 shutdown 的外部期限证明应用 cleanup 已完成。

[NotifyRouteChange2](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-notifyroutechange2)说明进程终止时系统自动注销，并建议显式注销；[CancelMibChangeNotify2](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-cancelmibchangenotify2)禁止从同一通知 callback 线程取消，取消者也不能持有 callback 等待的资源。取消返回码与 in-flight context 生命周期必须受 owner 控制；这些合同不提供本设计已证明的硬期限。

因此，自动注销只说明**进程已经退出后**的系统行为，不能解除“服务先安全取消/清理、再发布 Stopped 和返回”的等待链；不能把退出作为 cleanup 成功 readback。相同注册 callback 的序列化不证明不同源、SCM handler、main 或 core 锁间无死锁。若取消失败或未返回，必须保留未确认状态，不能假定 context 已不再使用。

## 既有依赖与许可来源（无扩图）

根 [Cargo.lock](../../Cargo.lock)固定 windows-service 0.8.1，registry checksum `857224b3b211c6f3616921f081ee54721ee3ad2ace2fac6a6337e032f7b4dcf2`；[service manifest](../../crates/nextfo-service/Cargo.toml)及[netwatch manifest](../../crates/nextfo-netwatch/Cargo.toml)均未改。既有 windows-sys 0.61.2/windows-link 0.2.1 原材料沿 D1，不增加权限/API/feature。

上游 v0.8.1 annotated tag 解到固定 commit `aab40570b50c05b8e6f3c375171727e666ee42a0`：[manifest](https://github.com/mullvad/windows-service-rs/blob/aab40570b50c05b8e6f3c375171727e666ee42a0/Cargo.toml)声明 MIT OR Apache-2.0；实际 [LICENSE-MIT](https://github.com/mullvad/windows-service-rs/blob/aab40570b50c05b8e6f3c375171727e666ee42a0/LICENSE-MIT)署 Amagicom AB，[LICENSE-APACHE](https://github.com/mullvad/windows-service-rs/blob/aab40570b50c05b8e6f3c375171727e666ee42a0/LICENSE-APACHE)存在。[power mapping](https://github.com/mullvad/windows-service-rs/blob/aab40570b50c05b8e6f3c375171727e666ee42a0/src/service.rs#L908-L946)、[dispatcher](https://github.com/mullvad/windows-service-rs/blob/aab40570b50c05b8e6f3c375171727e666ee42a0/src/service_dispatcher.rs#L97-L113)可核，现有包已启用相关 Services/Power 等 Windows features。本轮核固定 tag/原始材料与仓库锁，不重新读取本地缓存归档；额外发布源 VCS-info 页面不可读，故不声称 tag 与锁归档已做本轮逐字节等同核验，也不作新增依赖/全图发行许可结论。

## 决策、后继测试与停止门

- **同进程方案 HOLD**：还没有能证明有限 cancel 完成、失败时 context 安全与现有 orderly stop 同时成立的策略；不据此宣称永远不可行。后继先补来源/生命周期证明，再另审实现。
- **进程退出不是解决方案**；不新增 helper、不 detach、不强杀、不泄漏 callback context，不提前发布 Stopped 或跳过真实 cleanup。若未来必须改进程/生命周期合同，单独提交产品/架构选项，不作为本记录默认决定。
- 后继获释放才做纯/fake 测试：注册部分成功、callback 进行中/跨源、取消失败/未完成、锁依赖、Stop 在各阶段到达、额外 owner、旧票据与提前 publication 拒绝。fake 只验证状态转移，原生时间/权限/事件连续性仍需独立有限运行计划，不能混入本 PR。
- D3a 已接受设计子门；D3b 仅 HOLD 决策记录。query/cancel 硬时限、完整 route/network/wake publisher、物理身份映射、生产 limits/age/span、独立 path proof、E ground-truth 分别开放。P0-2 NOT ACCEPTED，不接 collector，不改变 P0-1/N、R2/R4 或发行门。

## 实际检查

只通过 connector 和官方文档读取/内存编辑；未写本地文件或清理零空间磁盘，未运行代码/测试/构建/API/通知注册/网络探测/服务/WFP/现场。相对链接、固定 source anchors、隐私与尾随空白在内存核验；既有测试仅源码证据。必需 CI 尚待最终 PR head，不能称本地验证通过。
