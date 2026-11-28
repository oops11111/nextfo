# Rust 核心加固 A2b1：恢复 ledger 与路由所有权

日期：2026-11-28。基线：main `0a8b652`，分支：`fix/tun-recovery-ownership`。状态：A2b1 已经主代理审查并在 CI 双绿后合并；A 仍为 active。

合并证据：[#31](https://github.com/oops11111/nextfo/pull/31)，最终 head `818142f`，squash 为 `3d6e69e`；[CI 46148732611](https://github.com/oops11111/nextfo/actions/runs/46148732611)，Windows job `140990384384` 和 Ubuntu job `140990384615` 均成功。

前置 A2a 已经主代理审查并合并 [#30](https://github.com/oops11111/nextfo/pull/30)，最终 head `5a7c6b0`，main `0a8b652`；[CI 46147206189](https://github.com/oops11111/nextfo/actions/runs/46147206189) Windows / Ubuntu 均成功。管道停止与长业务的边界见 [A2a 记录](rust-hardening-a2a.md)。

## 确认的问题与修复

原实现只在 DNS helper 成功后标记已改 DNS，helper 返回失败时可能漏掉实际已发生的写入。restore 入口就标记恢复完成，路由列表又被 drain 消耗，失败步骤无法在同一 guard 上重试。路由添加将本地化的「already exists」输出当成功并认领；删除只带目的前缀，还会无条件清理两条 split 默认路由，可能影响既有或其他接口的路由。

本 PR 只修改 TUN 恢复与路由 helper，不引入超时、取消 token、命令并行或新业务线程。

- DNS 写前记录 may-have-changed，成功应用另外记录。失败写入仍尝试原快照恢复；恢复成功才清标记。
- restore 每次尝试全部未完成步骤；成功步骤从 ledger 移除，失败步骤保留。仅在全部已知步骤完成后标记 restored，同一 WindowsTunGuard 存活期间可再次调用。
- 路由身份包含地址族、目的前缀、接口和 next hop，限定 ActiveStore。预存的精确路由不认领。本轮创建的路由采用 metric 1 / NetMgmt；清理时再次核对元数据，只向 Remove-NetRoute 传入精确查询得到的 CIM 对象。
- 创建 helper 用固定 JSON receipt 区分 created / preexisting。created 依据 New-NetRoute 成功返回后的 receipt，没有额外创建后 readback。非零退出、I/O 失败或非法回复均保留 uncertain，不凭错误文字、后续存在或相同 CIDR 认领。
- uncertain 清理只检查精确身份：确认不存在才清记录，仍存在则报告所有权未确认，不删除。清理失败及元数据冲突保持待恢复状态。
- 移除按 CIDR 全局删除 split 默认路由的逻辑。没有本轮所有权证据的对象不主动清理，也不冒认为 Nextfo 残留。路由 Debug 隐藏实际身份，helper 失败不回传原始输出。

依照微软 [New-NetRoute](https://learn.microsoft.com/en-us/powershell/module/nettcpip/new-netroute) 的 ActiveStore / NetMgmt 参数，以及 [Remove-NetRoute](https://learn.microsoft.com/en-us/powershell/module/nettcpip/remove-netroute) 的 InputObject 管道参数集实现。查询和删除没有跨 CIM / 路由表的原子事务；若外部程序在两次调用之间用完全相同身份和元数据重建路由，无法仅凭这些字段区分代次。本次不作「永不误删」或持久所有权保证，真实 provider 行为仍须 D 验收。

## 分层验证

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets `-D warnings` | 通过 |
| `cargo test -p nextfo-dataplane -p nextfo-session --lib` | 首轮全库 dataplane 67 通过、3 忽略；session 36 通过 |
| 主审修正后的 `cargo test -p nextfo-dataplane --lib tun_windows::recovery_tests` | 9 通过、2 个离线入口默认忽略 |
| 显式 PowerShell Parser | 1 项通过，解析 IPv4 / IPv6 各三种合成 route 脚本，不执行 cmdlet |
| 显式离线 PowerShell route mocks | 1 项通过，实际执行原生产脚本的六种合成场景 |
| `cargo build --workspace` | 通过 |

显式离线入口（不执行系统路由 / DNS cmdlet）：

```text
cargo test -p nextfo-dataplane --lib route_scripts_parse_offline_without_executing_cmdlets -- --ignored --test-threads=1
cargo test -p nextfo-dataplane --lib production_route_scripts_select_only_the_owned_mock_object -- --ignored --test-threads=1
```

Rust fake 验证：DNS 写入实际发生但回复失败后的恢复；DNS 和路由部分恢复失败、仅重试失败步骤；预存路由、同 CIDR 异接口和未认领 split 路由保留；创建结果未知时不因存在而删除；元数据冲突保留；预存 IPv6 路由不认领；本地化错误文字及非法 receipt 不产生所有权证明。

主审另发现 landing / front 可共用地址、而角色分类仍产生两条例外的回归。已修为同一完整身份的 confirmed-created 记录幂等复用，保留首次用途标签，只创建和清理一次；uncertain 重复仍拒绝，不再次调用 helper。两项新增回归均经 add_exceptions 真实入口，相关恢复 fake 共九项通过；此修正未修改 PowerShell 脚本，离线脚本结果沿用上表。

离线 PowerShell fixture 先定义同名 Get-NetRoute / New-NetRoute / Remove-NetRoute 函数遮蔽系统 cmdlet，再在独立 runspace 中执行原生产 route_script。runspace 外断言与结束标记确保生产脚本的 exit 不跳过验收。六种场景包括：仅有其他接口 / next hop 时正确创建；精确预存时不重建；只删除本轮对象；metric 冲突、protocol 冲突时不删除；uncertain inspection 只读。Remove mock 强校验合成对象身份，所有场景都确认同 CIDR 异接口和同接口异 next hop 的对象保留。它验证真实 PowerShell Where / pipeline 选择行为，不能替代真实 CIM provider。

初轮 dataplane 全库测试有四个既有合成 profile 临时文件的 icacls code 5，原因是 sandbox 权限；精确在 sandbox 外复核相关库测试后通过，没有更改权限实现或测试断言。默认恢复测试只用 fake；显式脚本测试只解析或执行合成函数 mock，没有读写系统路由或 DNS，没有连接生产管道、操作服务、安装目录或 Clash Verge。

## 下一步与剩余边界

- A2b1 主审及 Windows / Ubuntu CI 已完成；后续阶段各自验收，不由本次合并推断通过。
- WindowsTunGuard 内存状态存活时可重试，不是跨服务重启的恢复 journal。begin_tun_session 失败后的局部对象 Drop 仍只有尽力恢复，未建立持久 owner。
- ServiceSession.disconnect 的 running.take 与 SessionHost.stop 按值消费仍可能丢失失败步骤；第二次 disconnect 不能因此被当作真实重试成功。后续小 PR 留存失败 Running / steps，停止主动出口探测，并验证失败恢复不会被空成功掩盖。
- helper、DNS 解析、WinHTTP 与 sidecar 子进程的等待 / 取消仍未改；补偿恢复将使用独立于 setup 停止令牌的预算，不能因 stop 已触发而跳过恢复。
- 未改变 WFP 策略、UDP / IPv6 支持范围、实验两跳、sidecar 钉版或协议。无新 crate、features、lockfile 或 CI 变化。
