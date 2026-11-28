# C1 发现的独立修复：服务端出口探测存活门槛

日期：2026-11-29。基线 main `62eb26d915ef6bacc40529077413cd37d8dd0399`。[B3b #45](https://github.com/oops11111/nextfo/pull/45) 最终 head `c19e32b`，run `46169527863` Ubuntu `141054546876` / Windows `141054547161` 双绿后主代理 pin squash 合并，B 开发 gate 已验收；D 真实设备仍 pending。

## 触发证据

C1 在真实 ServiceCore + ServiceSession(FakeHost) 上直接调用 Check，不先调用 Diagnose，新增两个固定序列首次运行 0 passed / 2 failed：

```text
events=Connect,ChildUnavailable,DirectCheck expected=ZeroHttpAndProbe actual=HttpOrProbeObserved
events=Connect,DirectCheck,HttpSuccess,ChildExited expected=SuccessDiscarded actual=OldSuccessAccepted
```

FakeHost 的共享 AtomicU8 代表可独立变化的 child 状态，HTTP fake 可在返回前设置为 Exited / Unknown；不是“只有 Diagnose 才有退出”的脚本。成功 body 来自已有合成 fixture，输出只含固定事件 / 预期实际分类，没有 payload、地址或错误正文。

原因是原 Check 仅看缓存 effective_session 和 guard，真实 child 的被动观测只由 Diagnose 触发。新 UI 的前后诊断不能替代服务门槛，CLI 可以直接 Check；HTTP 期间退出也可能在旧门槛下返回成功及国家码。

## 最小修复

core.rs 将 Diagnose 中已有的 source-context 验证与失效处理抽为私有 observe_owner，active Check 入场及探测返回后复用。后端先验证 current context / owner 再改 pending / probe，Core 再验证 context 后推进 generation / revision / 固定失败与阻断原因；旧 epoch / foreign owner 规则不变。

前置确认当前 owner 已退出 / 无法确认存活后，effective session 变为 Idle，不创建 probe context、不发 HTTP。若探测期间失效，则丢弃成功与国家码、返回 NoSession；session / first-hop 采用失效后的事实。保留 Running / pins / 恢复 ledger，观测不会 restore、refresh、改变 WFP 或解除。重复 Check 不再发 HTTP，也不重复推进代次。

没有新 wire、公开 API、依赖、feature、线程或自动恢复。原 guard-clean / no-session 门槛不变；明确仍存活且处于阻断时仍可返回成功枚举和国家码。

## 验证与边界

- 三项参数化固定回归：入场 Exited / Unknown × 有 / 无公开 identity；HTTP 期间 Exited / Unknown 丢弃成功 / country、保 owner、代次 / revision 仅推进一次；重复 Check 零新增 HTTP。guard-clean / no-session 均零 HTTP / probe scope，真实存活 fake 对照确认原成功及国家码解析成立。
- service lib 256 passed / 17 ignored；UI lib 94 passed，CLI bins 26 passed；fmt、workspace clippy all-targets `-D warnings`、build 通过。后续 first-hop 参数改用返回时 effective_session，并增量复核相关服务检查；最终以本 PR head 双 CI 为合并门槛。
- service 全库沿用既有合成临时目录 ACL 的窄 sandbox 放行；新增序列无真实 HTTP / DNS / child / pipe / SCM / WFP / 路由或安装目录操作。旧 v2 DTO 与先校验 source 的负例继续通过。

这是同步 pre / post 检查，不是 HTTP 期间的即时取消或连续进程监控。前后观测不能保证子进程在最后一次观测后绝不退出，也不把多个系统查询称为原子健康快照；真实驱动 / 网络留 D。此修复是服务 Check 门槛，不将 B3b Diagnose → Disconnect 的已知 compare-and-act 边界称为解决。C1 矩阵合并暂缓，C2 不提前加入。

## C1 工作保留

主代理批准精确 stash 三个非 probe tracked 文件：dataplane/tun_recovery_tests.rs、guard/txn_flow.rs、session/flow.rs。OID `0a881c36429da83e219787edf924e4b1682e522c`，已核对恰好三项；未使用 -u、未 pop / drop 任何 stash。flow_fault_tests.rs 仍是未跟踪的本阶段文件、暂未 include / stage。待本修复合并 main 后，按该指定 OID 恢复 C1，避免混入此窄 PR。
