# Rust 核心加固 A2b2：失败清理 owner 留存

日期：2026-11-28。基线：main `3d6e69e`，分支：`fix/session-retained-cleanup`。状态：主代理审查后已合并 [#32](https://github.com/oops11111/nextfo/pull/32)，最终 head `8aca54b`，main `556094a`；[CI 46149911840](https://github.com/oops11111/nextfo/actions/runs/46149911840) Windows / Ubuntu 均成功；A 保持 active。

前置 A2b1 已经主代理审查并合并 [#31](https://github.com/oops11111/nextfo/pull/31)，最终 head `818142f`，main `3d6e69e`；[CI 46148732611](https://github.com/oops11111/nextfo/actions/runs/46148732611) Windows / Ubuntu 均成功。

## 触发与行为

原 ServiceSession.disconnect 先 take Running，再按值传给 host.stop。第一次清理失败就丢失了资源；第二次 disconnect 因无 owner 直接成功，核心还可能将失败后留下的内部 Connected 显示为已保护。Windows host 的 active session 和 sidecar profile 路径也在清理成功前被消费。

本 PR 将 SessionHost.stop 改为借用 `&mut Running`。ServiceSession 清理开始即撤销主动探测目标，失败保留相同 Running、steps、binary pins 和原有脱敏上下文；真实清理成功才移除。Windows Running 的 active session 只消费一次，失败重试直接恢复保留的 steps。TUN steps 不再因旧 running 标记提前清除而跳过失败的 sidecar 停止；sidecar 的 Child 和 profile 路径也只在对应步骤确认成功后清除。

cleanup pending 是内部状态，不增加 v2 字段。Status / Check 统一显示 effective Idle；守卫阻断时复用既有 Blocked / ConnectFailed，绝不显示健康 Protected，首次进入该状态推进 revision。没有有效会话时不执行出口探测、LAN reapply，阻断下订阅仍为 blocked_no_session，不打开 WFP 例外。

为保留 UI 可用的原有重试入口，**显式 Retry** 先读取原参数并完整授权，再真实重试 pending cleanup。失败保持阻断，不启动新连接；成功后才按原参数连接。此清理分支不执行 unlock_on_exit，也不自动重连。原参数带 unlock_on_exit 时标准用户和未提权管理员在任何清理前即被拒；重新连接后的参数保留原值。新 Connect 在 cleanup pending 时固定拒绝。

Disconnect 的提权要求、显式 Unlock 的确认 / 已提权管理员 / DisconnectFirst 契约保持。on_stop 在内部 Connected 或仍有 pending owner 时均实际尝试清理，重复失败不返回空成功，仍不解除守卫。A2a 的停止流程会按清理错误报告非零退出，不据此声称系统已恢复。

## 验证

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets `-D warnings` | 通过 |
| workspace build | 通过 |
| 相关 lib 测试 | dataplane 70 通过 / 3 忽略；session 36 通过；service 196 通过 / 14 忽略；UI 66 通过 |
| `cargo test -p nextfo-cli --bins` | 23 通过 |

新增回归覆盖：同一 owner 连续两次清理失败后成功；pins 成功前保留、原脱敏上下文跨失败保留；真实 ServiceSession + FakeHost 串接 ServiceCore 的显式 Retry 顺序；pending Status / Check 一致、revision 变化、无主动 HTTP / 订阅 / refresh；Retry 在任何恢复前执行完整提权检查；Repeated on_stop 在内部 Idle 仍真实重试；显式 Unlock 权限及 DisconnectFirst 不绕过。profile 路径用合成临时文件强制删除失败，随后修复 fixture，再次 stop 确认真实清理而不是空成功；未启动真实 sidecar。

相关库默认测试含既有临时目录 ACL / 合成 profile icacls，用既定精确 sandbox 外测试权限运行。没有执行真实生产管道、服务安装 / 停止、连接、WFP、路由或 DNS 操作；没有替换安装文件或操作 Clash Verge。未重复未修改的离线 PowerShell / 原生管道负载测试。首轮 clippy 的一个 needless_borrow 已在同分支修正，最终检查通过。

## 尚未解决

- 这里只留存**已成功建立会话后**的失败 cleanup owner。connect / start 失败中的局部 guard / steps 仍可能在返回后丢失；本 PR 仅删除无条件「TUN / 路由 / DNS 已恢复」文案，不声称修复该路径。
- 留存是同一服务实例内的内存所有权，不是跨进程 / 重启 journal；进程结束后的恢复仍不由本 PR 保证。
- helper、DNS、WinHTTP 和 Child.wait 的期限与取消仍未改变，不宣称整体停止及时或有硬实时上限。sidecar stop 现在在无法确认子进程退出时返回错误并保留 owner；start 回滚仍有旧的尽力终止路径。
- 实际 SCM、隧道、物理 DNS / 路由恢复和 UI 固定窗口仍须 D 当场授权及已验证恢复任务；fake 与临时文件测试不替代现场。
- 无新增依赖 / features / 协议字段 / 错误枚举 / 常驻状态，不改变 WFP 策略、两跳默认值或产品方向。主审及最终 head CI 待主代理核对后再合并。
