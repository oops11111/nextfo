# Rust 核心加固 A2b3：启动失败资源所有权

日期：2026-11-28。基线：main `556094a`，分支：`fix/startup-recovery-ownership`。状态：主代理审查后已合并 [#33](https://github.com/oops11111/nextfo/pull/33)，最终 head `0d68a9d`，main `0a4257c`；[CI 46151502514](https://github.com/oops11111/nextfo/actions/runs/46151502514) Windows / Ubuntu 均成功；A 仍 active。

前置 [#32](https://github.com/oops11111/nextfo/pull/32) 已主审合并，最终 head `8aca54b`，main `556094a`；[CI 46149911840](https://github.com/oops11111/nextfo/actions/runs/46149911840) Windows / Ubuntu 均成功。

## 范围与结果

原先 start 返回 String 错误，局部 Running、TUN guard、profile 和 Child 可能随错误丢失，即使回滚失败也没有下一次恢复入口。现在 SessionHost.start 返回 StartFailure，携可选 Running；Debug 只显示是否有 owner，不展开原始错误或 owner，也不要求 owner 实现 Debug。纯 prepare 失败没有 owner；ServiceSession 对携 owner 的错误保留原 binary pins 与脱敏上下文，并复用 A2b2 的显式 Disconnect / Retry / on_stop 恢复路径。

WindowsHost 在 flow.start 前拥有 Running；WindowsTunSteps 在 apply_routes 前登记 guard。has_cleanup_resources 仅查询内存中的 DNS may-have-changed、Created / Uncertain 路由及 sidecar Child / workdir，不以 running 标记代替所有权。phase 1 尚未执行 TUN 操作且 guard 干净的失败不产生 pending，后续 Connect 仍可用。

sidecar 仅在 create_dir 确实成功后登记新目录；碰到已存在目录不认领、不删除。登记后才设置新目录安全权限、写秘密配置或复制文件，安全化失败不继续写配置。spawn 返回后立即登记 Child，readiness 失败通过相同 stop 路径回滚；清理失败保留 Child 或 profile owner，Stopped 但仍有 workdir 也属于 pending。旧的局部尽力 terminate 路径已移除。

保留 CLI 的 begin_tun_session 包装签名和原有尽力恢复语义；服务使用先登记 guard 再 apply 的接口。直接 CLI 包装错误不新增跨调用保留 owner 保证。未引入 journal、新线程、依赖、协议字段或等待期限；本轮不声称整个 A 完成。

## 验证

| 检查 | 结果 |
| --- | --- |
| cargo fmt / workspace clippy all-targets -D warnings | 通过 |
| cargo build --workspace | 通过 |
| 相关 lib 默认测试 | dataplane 75 通过 / 4 忽略；session 37 通过；service 202 通过 / 14 忽略；UI 66 通过 |
| CLI --bins | 23 通过 |
| 显式 synthetic-child readiness 回归 | 1 通过，无网络、真实 sidecar 或服务 |

fake host + 实际 ServiceCore / ServiceSession 覆盖：prepare 无 owner 后可继续连接；部分启动保留 pins；Disconnect 失败后 Retry 真恢复才新连接；Retry 在任何清理前完整授权；原内部 Idle 时重复 on_stop 仍真清理；Debug 隐藏原始错误和非 Debug owner。显式 Unlock 回归证明原授权解除后 Status 诚实 Unprotected，pending 仍拒绝新 Connect，随后显式 Disconnect 清理且不自动重连或重复解除。

实际 WindowsTunSteps 配合拒绝 phase 1 的 fake guard，证明未触发 TUN 操作且没有残留资源。实际 guard.apply_routes 配合 fake runner，覆盖第一条路由成功、后续结果未知后仍保留原 ledger，恢复只清已确认成功步骤。sidecar 生产初始化边界配合合成目录 / 文件与假 spawn，覆盖预存目录冲突、安全化失败、配置写入失败及 spawn 失败后的失败回滚留存。显式 readiness 测试只启动立即退出的本地合成子进程，证明 Child 已回收但 profile 删除失败时 owner 仍保留，修复 fixture 后再次 stop 才释放。

相关库既有 ACL / 合成 profile 测试使用精确 sandbox 外临时目录测试权限。首轮 clippy 的 needless_borrow 已修复，最终通过。没有执行真实生产管道、SCM、WFP、路由、DNS、连接、sidecar 或安装目录操作，也未操作 Clash Verge；未重跑未修改的原生管道 / 离线 PowerShell 测试。

## 剩余边界与下一步

- 留存限同一服务实例；进程结束后没有持久恢复保证，journal 不在本轮范围。
- helper、DNS、HTTP 总预算及 Child.wait 取消仍未解决；下一小 PR 处理具体等待，不将固定长超时声称为及时停止。清理不因业务取消而被跳过。
- 真实 Windows ACL / CIM、启动失败后的真实子进程回收和系统恢复仍需 D 当场授权验收。synthetic Child 测试不等于真实 kill 失败注入或子进程树验证。
- 已提权管理员在 failed-start 内部 Idle 时显式 Unlock 后，guard clean + pending 应显示 Unprotected；现有 UI 主按钮 Connect 会固定拒绝，需显式 Disconnect / Retry 恢复。core 路径已验证，UI 次级恢复入口列入 Plan B 验收 TODO，不能为绕过入口而放宽权限、谎报 Blocked 或自动重连。
