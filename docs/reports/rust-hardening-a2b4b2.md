# Rust 核心加固 A2b4b2：就绪探测与 sidecar 恢复期限

日期：2026-11-28。基线：main `477672a`，分支：`fix/readiness-cleanup-deadlines`。状态：主代理审查后已合并 [#37](https://github.com/oops11111/nextfo/pull/37)，最终 head `bbe5d3f`，main `88889ea`；[CI 46156604208](https://github.com/oops11111/nextfo/actions/runs/46156604208) Windows / Ubuntu 均成功；A 保持 active。

前置 [#36](https://github.com/oops11111/nextfo/pull/36) 已主审合并，最终 head `5909ae8`，main `477672a`；[CI 46155206310](https://github.com/oops11111/nextfo/actions/runs/46155206310) Windows / Ubuntu 均成功。

## 范围和行为

OperationContext.capped 只缩短绝对 deadline，保留取消来源及 setup / cleanup 类别。Clock / Stage 提供生产单调时钟与测试虚拟时钟；pause 使用最多 10ms 的小段，检查取消及剩余预算。

LUID、完整 TUN 与 SOCKS readiness 都在每次探测前后检查实际时间及 Stop；child 检查返回后、发起 helper / TCP 前再次检查，最后一次 child 检查也不能跨期限报告成功。helper scope 被 stage deadline 夹住，其自身 10 秒上限再取剩余值，不会因为每轮新 helper 而越过 stage 期限。探测自身耗时和 sleep 都计入总期限，timeout 为零不发起探测，不再用次数乘间隔估算。

LUID 仅接受退出成功的 helper 结果；TUN 仍要求 operational、配置地址及两条 split route 全部成立。readiness 错误只给固定阶段 / 取消 / 超时说明，不再附旧 LUID last_failure 的 stdout/stderr。SystemRunner 本身的启动 / 取消 / 期限错误是固定文本，输出仍只作内部解析；这里不声称其他历史诊断路径已全面脱敏，B 的统一诊断仍待完成。

普通 sidecar stop 不再调用阻塞 Child.wait；在同轮 cleanup aggregate 中 try_wait、必要时 kill、短段轮询，期限 / 检查错误返回固定 StopFailed 并保留同一 Child / workdir。确认退出才清 Child，目录删除成功或确认不存在才清 workdir。同步 OS 查询 / kill / 文件系统调用本身不具有任意驱动条件下的硬上限；如果查询跨期限但已确认退出，该资源确实可以释放，不虚称所有 OS 调用均硬限时。

两个 TUN CLI 路径和服务共用恢复预算：guarded / 服务已有 WindowsTunSteps.restore 的 scope 覆盖 sidecar + 路由 / DNS；no-guard 的退出和 DNS 失败分支补共同 scope。sidecar 启动回滚可能先于 enclosing flow 的路由恢复，begin_scoped_cleanup 将既有 setup scope 切换到一次独立 30 秒 cleanup；后续顺序步骤继续同一 deadline，外层 scope 退出恢复原 TLS，不污染无 scope 的独立调用。不继承 Stop 取消，不逐步骤续期。

## 最终 Drop 和必要后续

普通 stop 的失败 owner 可被显式 Disconnect / Retry 再次清理。最终 Drop 则不能遗弃 live Child：兜底 kill / try_wait 直到确认退出；异常 OS 无法确认时持栈等待，不宣称硬实时或已经回收。

Child 退出后，profile 只作一次尽力删除；失败使用不 panic 的 stderr 写固定 `cleanup_profile_pending` 类别，不输出路径或 OS 原文，不永远重试文件锁，不声称目录已删除。最终销毁后的剩余目录不是仍有内存 owner 的承诺，也不提供 journal / 持久日志保证。普通服务 stop 已取得的 cleanup 错误继续沿 StopReport / 非零 SCM 退出码传递；CLI 维持原错误退出路径。

**当前 SCM 顺序缺口尚未修复**：service.rs 仍可能先发布 Stopped、再销毁 retained core / Running。必须紧接窄 PR 在 PendingReporter 仍运行时确认唯一 core owner 并完成最终销毁，随后才发布 Stopped；否则不能验收停止完成前无 live Child。此项已列入 Plan A 必要验收，不在本 PR 静默扩大服务架构。

## 验证

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets -D warnings | 通过 |
| workspace build | 通过 |
| 相关 lib 默认测试 | core 33；dataplane 93 通过 / 9 忽略；session 37；service 205 通过 / 15 忽略；UI 66 |
| CLI --bins | 23 通过 |
| 显式合成 live Child | 1 通过，0.13 秒 |

虚拟时钟覆盖：ready 结果自身跨期限仍拒绝；child 检查耗尽预算 / 触发 Stop 后不发 helper；LUID 实际可用阶段预算从 15 秒减到 5.5 秒、再到 1 秒；失败退出 helper 不能提供 LUID 成功证据；SOCKS connect 与最后 child 检查的耗时 / 取消；暂停期间 Stop 后无第二次 connect；cleanup 超时保留同一 fake child，下一轮新预算继续；启动回滚与后续路由恢复的 deadline 完全相同。

显式入口：`cargo test -p nextfo-dataplane --lib native_child_budget_retains_owner_and_final_drop_confirms_exit -- --ignored`。只启动本 Rust 测试二进制中的 sleep-only fixture，不运行 clash-rs、网络或系统修改命令。检查真实 live Child 在过期 cleanup 后仍由相同 sidecar 持有，随后显式 stop 或最终 Drop 后复制的进程句柄已 signaled，合成 profile 已删除。另以合成非目录文件强制最终 profile 删除失败，确认只报告固定类别且不声称删除成功。

既有临时 profile ACL 测试按精确 sandbox 外测试权限运行；最初受 sandbox 限制的四项 icacls code5 已复核通过。一次 fmt 遇 Windows 文件映射暂时占用，随后重试成功。未重复未修改的原生管道 / DNS / PowerShell 用例，未执行真实 sidecar、SCM、WFP、路由 / DNS 修改、安装目录或 Clash Verge 操作。

无新依赖 / features / lockfile / 协议字段 / 权限 / 自动重连或默认守卫策略变更。下一步先完成 SCM 销毁顺序窄修复，再处理 b4c HTTP 进行中取消；真实设备完整 Stop / 恢复仍须 D 现场授权。
