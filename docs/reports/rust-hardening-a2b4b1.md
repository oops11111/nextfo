# Rust 核心加固 A2b4b1：可取消解析与共同探测预算

日期：2026-11-28。基线：main `09b01dc`，分支：`fix/cancellable-dns`。状态：主代理审查后已合并 [#35](https://github.com/oops11111/nextfo/pull/35)，最终 head `311bd780`，main `aae2369`；[CI 46154287362](https://github.com/oops11111/nextfo/actions/runs/46154287362) Windows / Ubuntu 均成功；A 仍 active。

前置 [#34](https://github.com/oops11111/nextfo/pull/34) 已主审合并，最终 head `5e9e0d7`，main `09b01dc`；[CI 46152966725](https://github.com/oops11111/nextfo/actions/runs/46152966725) Windows / Ubuntu 均成功。

## 变化与预算

两处生产 ToSocketAddrs 改为共同 WinSock resolver：连接准备阶段的 resolve_before_tun、主动探测中的 WindowsHost.resolve_host。字面量先检查取消 / deadline，再直接 parse，不启动 WinSock 或 DNS 查询。域名使用 GetAddrInfoExW 异步解析，DNS 子预算为 10 秒，取当前 aggregate deadline 与子预算的较小值；解析阶段不续期连接原有 120 秒预算。

错误仅 Cancelled / Deadline / Failed 固定类别，Display / Debug 不包含域名、地址或 provider 原文。地址仅用于服务内部原有逻辑，排序、去重保持原行为；出口响应仍只有原枚举和国家码。

no-guard TUN CLI 现在在 preflight 前建立 setup scope，完成启动 / DNS 设置、进入长期等待前释放。guarded CLI 沿用 A2b4a 的相同边界。cleanup 仍使用独立 30 秒 aggregate，不继承旧 setup 的取消或过期状态。

ServiceCore 的有效会话及正在阻断门槛不变。通过门槛进入 ServiceSession.egress_probe 后，HTTP 与后续 landing DNS 共用一次 60 秒 probe scope；生产取消来源仍是 StopSignal。入口无会话 / 无检查 URL 时不建立 probe scope。HTTP 返回后若已取消或预算耗尽，拒绝该结果且不启动 DNS；DNS 后再次检查，避免过期成功。**当前同步 HTTP 尚不能立即取消**，b4c 才处理进行中的 HTTP 和整体网络预算；此处只完成共享 scope 和返回后的期限检查。

## 异步资源生命周期

WSAStartup 成功后建立引用守卫；失败 / 正常 / 取消 / 展开均在请求完成、结果释放和事件关闭之后 WSACleanup。host、hints、ppResult、OVERLAPPED、事件及 opaque cancel token 在发起前全部由当前 owner 持有，存活至 client completion。

Storage 在 issue 前从 Box 转为唯一 raw allocation owner；pending 期间只用 addr_of! / addr_of_mut! 构造 FFI 字段指针，不持有覆盖 OS 异步写入字段的普通 Rust 引用。完成 drain 后先 FreeAddrInfoExW，再重建 Box 销毁输入，随后关闭事件并释放 WinSock 引用。这个别名约束靠存储设计与代码审查，fake 测试不作为 Rust aliasing 正确性的证明。依据：[Rust 未定义行为与别名规则](https://doc.rust-lang.org/reference/behavior-considered-undefined.html)、[UnsafeCell 的外部修改边界](https://doc.rust-lang.org/std/cell/struct.UnsafeCell.html)。

取消只调用 GetAddrInfoExCancel，opaque lookup token 不交给 CloseHandle。等待本次异步请求完成后通过 GetAddrInfoExOverlappedResult 取最终状态，不误用文件 GetOverlappedResult。公共 LookupOwner 的 Drop 也会 cancel / drain，覆盖取消回调 panic 或未来早退；未完成时不释放任何 client buffer。

[官方取消说明](https://learn.microsoft.com/en-us/windows/win32/api/ws2tcpip/nf-ws2tcpip-getaddrinfoexcancel)区分 client completion 和底层 provider：某些同步 namespace provider 可能仍运行并稍后自行释放资源。本 PR 等待的是本次 WinSock client 请求完成，**不保证系统所有 DNS provider 都停止**，也不操作系统 DNS 服务。异常 OS 若不能确认完成，会保留当前栈等待，不声称硬实时上限。

## 许可证与验证

只增加已审 windows-sys 0.61.2 的 Win32_Networking_WinSock feature，隐含 Win32_Networking 父 feature。MIT OR Apache-2.0，兼容项目；`cargo tree -p nextfo-dataplane -e features --prefix none` 仍为 windows-sys 0.61.2 / windows-link 0.2.1，无新 crate，Cargo.lock 无差异。

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets -D warnings | 通过 |
| workspace build | 通过 |
| 相关 lib 默认测试 | core 32；dataplane 82 通过 / 7 忽略；session 37；service 205 通过 / 14 忽略；UI 66 |
| CLI --bins | 23 通过 |
| 显式 AI_NUMERICHOST 本地 WinSock | 1 通过，20 次 IPv4 / IPv6，0.05 秒 |

默认 DNS 5 项覆盖字面量前取消 / 过期检查、注入延迟完成后释放、取消 / 超时后继续 drain、完成竞态、取消回调 panic 的 owner 展开。服务新增 2 项覆盖同一个 deadline 贯穿 fake HTTP / DNS、过期 setup 不污染新 probe、入口取消 / 过期不发 HTTP、HTTP 返回后取消不进入 DNS或报告成功。既有 Core 门槛测试继续验证无会话 / 未保护不主动探测。

显式入口：`cargo test -p nextfo-dataplane --lib windows_dns::tests::native_numeric_only_balances_winsock_and_decodes_both_families -- --ignored --exact`。它只给 AI_NUMERICHOST 提供合成字面量，不解析域名；验证本地 WinSock 结果链解码与重复 owner 生命周期。真实 provider 取消行为没有现场注入，不能把 fake completion 当成真实联网证明。

相关 lib 的既有临时 profile ACL 测试使用精确 sandbox 外测试权限。未执行真实 DNS 查询、生产管道、SCM、WFP、路由 / DNS 修改、真实 sidecar、安装目录或 Clash Verge 操作。

## 剩余阶段

- b4b2：readiness 所有探测耗时计入真实总期限；sidecar wait 在独立 cleanup 预算内轮询，超时保留 Child，最终 Drop 不能虚称已回收。
- b4c：同步 WinHTTP 的进行中取消与总预算，NO_PROXY / blocked_no_session / WFP 门槛不变。
- 既有 pipe OVERLAPPED 的 raw-borrow / 外部写入别名另排窄 PR 复核，不纳入本 DNS 模块变更。
- 文件系统、WFP 等其他系统调用的取消和真实设备 stop / 恢复仍有原边界；D 仍需现场授权。无持久 journal、新状态、权限扩展或自动重连。
