# B1b：绑定资源归属的被动诊断

日期：2026-11-29。基线 main `6cafe920b76a8eef2dd26a38c4cf0c345e199885`，来自 [B1a #41](https://github.com/oops11111/nextfo/pull/41)。B 仍 active；本 PR 不实现 B2 CLI / B3 UI，不宣称真实设备 gate 完成。

## 依赖与范围

B1a 同 head `7486e55` 首轮 Windows job `141031542306` 的既有共同 TCP/UDP 端口保留测试失败；未记录 UDP OS 错误码，不能归因。主代理仅重跑一次，同 head run `46162128144` 最新 Windows `141033013871`、Ubuntu `141033015890` 双绿后 pin squash 合并。重跑未复现不是根因已修；本 PR 不改端口算法、次数或测试门槛，真实端口行为留 D。

生产 getter 链为 ServiceSession → WindowsHost → WindowsTunSteps → ClashRsSidecar。只读取 Child.try_wait 与内存中的步骤完成标记 / 恢复 ledger，不调用 refresh、restore、helper、WFP 写入、HTTP、DNS 或适配器探测。原 Diagnose 的 guard.status 仍是只读查询；不扩审计内容。旧 Status / Check wire 与四态、授权、显式解除契约不变。

## 关联与失效

内部 ObservationContext 每个代次有独立 Arc allocation，OwnerKey 每次启动尝试独立创建；使用 Arc::ptr_eq，不序列化，Debug 不显示指针或值。即使公开随机 identity 缺失、public stamp 同为 None，也不能把两个内部 epoch 视为相等。溢出后新 epoch 仍使旧事件失效，不恢复新连接资格。

创建资源时的 setup context 和当前 capture context 分开。getter 返回明确的 owner key / capture context；ServiceSession 在清 active / probe、置 cleanup_pending **之前**验证二者仍匹配当前资源。Core 再验证内部 capture context 后才推进 generation / revision。旧 owner、旧 epoch、同公开 stamp 但不同 epoch 均无权修改会话或探测门槛。FakeSession 也使用相同原则，不再依据相同公开 stamp 重贴 context。

当前 Child 明确退出映射 Exited；try_wait 错误映射 Unknown，不能称确认退出。当前资源不能确认为 Running 时保守停用主动出口探测、保留 Running / pins / secrets redaction 上下文供显式恢复；不恢复或重新连接。只失效一次，后续被动读取可重新采集 retained owner 的清理事实。

RecordedReady 需要本次 TUN 启动与 LUID 阶段实际完成，并且 WindowsHost 仍有完成 phase-2/DNS 的 ActiveSession；RecordedApplied 仅为成功写入 DNS 的记录，均不表示实时系统健康。跨 setup context 的成功记录不重贴当前代次。cleanup_pending 时分别根据真实 dirty route / child / DNS ledger 报 RestorePending；仅 profile 或仅 route 待恢复不能推导 DNS 需要恢复，未写过的 DNS 是 NotApplied。公开 identity 不可用时，公开 freshness 保持 IdentityUnavailable，具体健康证据保持 Unknown；内部仍能安全撤销当前失效资源的探测资格。

## 验证与验收

- service lib：244 passed，17 ignored。新增 fake 覆盖部分 / 完整步骤、重复诊断零 stop/refresh/HTTP、旧 epoch / foreign owner、公开 identity 缺失、当前退出 / 观测错误、failed-start profile-only / route-only / DNS dirty、跨 capture context、Core revision / Idle / NoSession；同 stamp wrong epoch 负例直接覆盖 Core 和 FakeSession。既有 generation 溢出 / 授权 / 严格旧 v2 decoder 继续通过。
- dataplane lib：94 passed，10 ignored；新增固定分类测试，既有注入 runner 的未知 DNS 写入 / 部分恢复测试直接验证 pending_steps。session lib 37 passed，UI lib 66 passed，CLI bins 23 passed；不运行 CLI help 管道集成测试。
- 显式 `clashrs_sidecar::tests::native_passive_child_observes_exit_without_dropping_owner`：1 passed，0.08 秒。只启动本测试二进制的 sleep fixture，确认 Running → kill/wait → Exited、重复观测保留 owner；没有运行 clash-rs、没有网络请求。
- `cargo fmt --all -- --check`、workspace clippy all-targets `-D warnings`、workspace build；最终结果在交付 PR 中列明。
- service 临时 logdir ACL 与 dataplane profile ACL 的初次 sandbox code 5 失败，精确放开合成临时目录 fixture 后通过；无生产服务、管道、WFP、路由、DNS 或安装目录操作。

无新增 crate、Cargo feature 或 lockfile 变化；沿用既有依赖许可证结论。主代理 diff 审查及本 PR 双 CI 未通过前不合并。

## 局限与下一步

被动观测不是实时 NIC/DNS 健康证明；Child 检查之后仍可能退出，Current 仅表示同代次采集。OS try_wait 异常不承诺硬实时完成。无跨进程持久恢复 journal。B2 / B3 消费及 Unprotected + cleanup pending 的次级恢复入口尚未实现；D 真实 UI / CLI、端口、网络、SCM Stop 验收仍待现场授权和 watchdog。
