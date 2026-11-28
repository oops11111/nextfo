# Rust 核心加固：SCM 最终销毁发布顺序

日期：2026-11-28。基线：main `88889ea`，分支：`fix/service-final-drop-order`。状态：主代理审查后已合并 [#38](https://github.com/oops11111/nextfo/pull/38)，最终 head `0db25e5`，main `d362f5a`；[CI 46157135808](https://github.com/oops11111/nextfo/actions/runs/46157135808) Windows / Ubuntu 均成功；A 保持 active。

前置 [#37](https://github.com/oops11111/nextfo/pull/37) 已主审合并，最终 head `bbe5d3f`，main `88889ea`；[CI 46156604208](https://github.com/oops11111/nextfo/actions/runs/46156604208) Windows / Ubuntu 均成功。

## 触发与结果

普通 stop 超时会保留 Running。原 service 在 on_stop 返回后立即推进 checkpoint 3、发布 Stopped，core 却在函数结束时才销毁；最终 sidecar Drop 可能此后仍在确认 live Child 退出。非零退出码本身不能替代销毁完成的顺序保证。

新生产辅助函数 finalize_core_owner 消费 core Arc：先调用 cleanup，只留下 disconnect_error 是否存在的 bool，不保留原始错误；之后 Arc::try_unwrap 确认唯一 owner。还有其他 Arc 时保留本 owner、短间隔等待并重试，不假定 strong_count 快照等于已取得唯一所有权。poisoned Mutex 仍取回实际 core，明确 drop 后才能执行 after_drop 回调。

服务顺序现在为：停止接纳并 join worker → checkpoint 2 → on_stop → 等待额外 owner / core 最终析构 → after_drop 推进 checkpoint 3 → 结束 PendingReporter → 清除控制回调发布句柄 → 发布 Stopped。PendingReporter 在最终 Child / core 销毁全程存活；等待只维持 checkpoint 2，不伪造进展。

worker join、普通 cleanup 或状态报告失败仍沿用 ServiceSpecific(2)，不能因最终 Drop 随后完成就抹掉既有失败。没有新增 audit schema、写入原始错误、自动解除或修改 fail-closed 策略。额外 owner 永不释放、Child 无法确认退出时仍可能持续 StopPending，不宣称硬时限。

## 验证

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets -D warnings | 通过 |
| workspace build | 通过 |
| service lib | 208 通过 / 15 忽略 |
| 新增默认 fake 生命周期 | 3 通过 |

三个 fake 测试调用与生产相同的辅助函数：阻塞析构发出 entered 后，释放前 publication channel 仍为空，释放并 join 后才能收到完成，且 cleanup failure bool 保留；额外 Arc 释放前尚未析构，唯一 owner 成立后才完成；poisoned Mutex 仍执行 cleanup 与真实 Drop，完成回调观察到析构已发生。原 checkpoint / 非零退出码纯测试继续通过。

测试不启动 SCM、生产管道、实际 sidecar、WFP、路由或 DNS；既有临时 ACL fixture 使用精确 sandbox 外测试权限。未重复未修改的原生管道、合成 Child 或客户端测试；CI 继续完整检查。无新依赖 / feature / lockfile / 协议字段 / 权限变更。

## 下一步与边界

主代理审查最终 head 并等待双 CI 后合并，才能将 SCM 发布顺序必要项记为 accepted。下一阶段是 b4c 的 WinHTTP 进行中取消及整体预算；A 尚未完成。真实 SCM shutdown、异常驱动、隧道与恢复仍需 D 当场授权验收；fake 顺序证据不替代现场。
