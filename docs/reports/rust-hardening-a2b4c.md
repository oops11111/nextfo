# Rust 核心加固 A2b4c：WinHTTP 取消与总预算

日期：2026-11-28。基线：main `d362f5a`，分支：`fix/winhttp-cancellation-budget`。状态：主代理审查后已合并 [#39](https://github.com/oops11111/nextfo/pull/39)，修复最终 head `0d84f77`，main `b821853`；[CI 46159141334](https://github.com/oops11111/nextfo/actions/runs/46159141334) Windows / Ubuntu 均成功；A 保持 active。

前置 [#38](https://github.com/oops11111/nextfo/pull/38) 已主审合并，最终 head `0db25e5`，main `d362f5a`；[CI 46157135808](https://github.com/oops11111/nextfo/actions/runs/46157135808) Windows / Ubuntu 均成功。

## 范围与业务约束

订阅 GET 没有现有 scope 时，由 WindowsHost 建立 120 秒且关联 StopSignal 的 context；主动 probe 复用原有 60 秒 scope，HTTP 与后续 landing DNS 不重新计时。cleanup scope 拒绝发起 HTTP。Send / Receive / Read 每轮检查同一个绝对 deadline，慢 body 的每个分块不续期。

保留 WINHTTP_ACCESS_TYPE_NO_PROXY、禁 cookies / authentication、原有默认重定向规则、仅状态 200、max_bytes 上限及固定 FetchError。没有添加 WFP permit；Core 的 blocked_no_session 订阅门槛、主动检查的有效会话 / 正在阻断门槛不变。失败不写订阅新副本或 URL。HTTP 完成后还要完成 request 关闭；过期 / 取消结果不回报成功、不继续 DNS。

## 异步与关闭顺序

worker 串行发 API；callback 只发布固定事件，不递归发送下一次读、不解析 / 记录 URL、host、响应内容或 OS 原文。ApiCall RAII 记录函数仍在栈上；即使 callback 早于 API 返回，状态机也不能消费完成或开始下一操作。FALSE 及 REQUEST_ERROR / SECURE_FAILURE 均固定失败、不自动重放。

ReadData 在 async 模式传 NULL 字节数输出，TRUE 也等待 READ_COMPLETE；callback 验证非零长度时 buffer 身份及固定容量，零长度为 EOF。累计长度在复制前检查，非 200 / 超限 / 异常事件关闭请求后失败。

request owner 在任何异步 API 前已存在。取消、期限、错误、早退和 panic 都使用相同 close/drain：先确认 issuing API 已返回，再只关闭实际 request，保留状态直到 HANDLE_CLOSING。开启 HANDLES 通知并设置非零 context；不靠关闭父 handle 取消 request，不清 callback 后立即 free。request 结束后才关闭 connect/session；异常 OS 不能确认关闭时持栈等待，SCM 维持 Pending，不承诺硬实时。

初始化区分 RequestReady、ContextReady、Registered：callback 尚未注册且从未发起 I/O 时，成功关闭无请求 / 未注册请求的路径不等待不可能收到的 closing 事件；完整注册后，即使仍未发送，也通过实际 HANDLE_CLOSING 结束。Native 自身 Drop 与 execute owner 的重复 Drop 由 retired gate 防止二次关闭。

依据：[异步 API 并发边界](https://learn.microsoft.com/en-us/windows/win32/winhttp/concurrency-in-winhttp)、[ReadData 的 async 输出及 completion 契约](https://learn.microsoft.com/en-us/windows/win32/api/winhttp/nf-winhttp-winhttpreaddata)、[CloseHandle 后 callback 与 context 生命周期](https://learn.microsoft.com/en-us/windows/win32/api/winhttp/nf-winhttp-winhttpclosehandle)。

## 内存与别名边界

| 对象 | 所有权与释放条件 |
| --- | --- |
| callback context | 非零单调 token，不是 raw Arc 指针；进程内 registry 持 Arc，callback lookup 后克隆，再释放 registry 锁 |
| 暂停 / 晚到 callback | 自持 Arc；HANDLE_CLOSING 后移除 token，已克隆 callback 仍安全；后续 lookup 无记录则不访问参数内容 |
| Read buffer | 固定 16 KiB UnsafeCell，位于稳定 Arc allocation；WinHTTP pending Read 期间无 Rust 内容引用 |
| body 复制 | completion 及 API 返回均成立、无新操作时才读；复制为独立 Vec 后才开始下一 Read |
| progress | Mutex / Condvar 发布事件，callback 从不触碰 body 内容，两个锁不跨 native API / 等待共同持有 |

State 的 Send / Sync 不意味着 buffer 可任意并发访问；它依赖单 worker、真实 completion 及关闭契约。发布完成的内部 notify 明确为 unsafe：伪造 Read / Closing 可能提前允许访问或释放，安全调用者不能凭空制造完成证明。callback 经过固定形状验证，再通知；所有 FFI 回调包含防止 unwind 跨边界的保护，失败不携 payload。

## 验证

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets -D warnings | 通过 |
| workspace build | 通过 |
| service lib | 218 项全量通过 / 16 忽略；修复后新增分配器 1 项增量通过 |
| CLI --bins / UI lib | 23 / 66 通过 |
| 默认 WinHTTP 子集 | 11 通过 / 2 忽略 |
| 显式未发送 native request | 1 通过，0.02 秒 |

fake 事件与生产状态机共同验证：Send / Receive / Read 在 API 返回后等待期间取消且不重放；callback 早到仍不能跨越 API 返回门；慢 body 总预算；FALSE / callbackFailed / 非 200 / 超限；Close 后晚到事件及最后 closing；issue panic 后 ApiCall 先退出再 close；初始化未注册 / 未发起 I/O 不等待事件。实际线程持 callback Arc 跨 token 移除继续，join 后 Weak 才释放；token 不重复。

另直接调用实际 extern callback，以合成状态验证非法 READ_COMPLETE count / pointer、SECURE_FAILURE、REQUEST_ERROR、零字节 EOF，不创建网络请求。既有订阅网络失败保留旧副本 / URL、隐私与 Core 门槛回归均通过；这些是分层证据，不声称 fake 等于真实网络取消。

显式入口：`cargo test -p nextfo-service --lib windows::winhttp::tests::native_unsent_request_closes_and_retires_callback_context -- --ignored --exact`。直接调用生产 Native::open 和 close_and_drain，合成 .invalid 目标，始终断言未 issue。验证成功关闭及三个初始化阶段各 Err / panic 的 token 移除、Weak 最终释放。**未调用任何 SendRequest / ReceiveResponse / ReadData，未发送 HTTP 请求，未验证真实 DNS / TLS / 网络 Stop。**

原生 fixture 不启动监听器、不请求 localhost，不操作生产管道 / SCM / WFP / 路由 / DNS / 安装目录或 Clash Verge。相关库既有合成临时 ACL 测试使用精确 sandbox 外测试权限。没有新增 crate、feature 或 lockfile 变更；沿用已审 windows-sys 0.61.2 WinHTTP。

## 首轮 CI 失败与修复

首轮 [CI 46158823779](https://github.com/oops11111/nextfo/actions/runs/46158823779) Ubuntu 成功；Windows job 141021325073 的 clippy 在 rustc 1.100.1 将 AtomicUsize::fetch_update 标记 deprecated 后，被既有 -D warnings 正确拒绝。没有降低 CI 门槛、allow 警告或升级本地 toolchain。

追加修复使用 checked_add + compare_exchange_weak CAS 循环分配 token，保留非零、单调不复用和溢出拒绝。私有分配器测试覆盖零值拒绝、末尾合法值、连续溢出不改计数器，以及四个工作者共 400 个唯一值。相关 WinHTTP 子集、workspace clippy / build 均通过；修复后最终 head `0d84f77` 已通过上述双 CI，由主代理 pin 合并；没有放宽门槛。

## 后续验收

主代理核对最终 head 和双 CI 后合并。A 仍需独立盘点：barrier 配对的并发 fixture 是 offered demand，未测每对实际 I/O 起止重叠，不能写成实际 overlap 验收完成。真实 UI / CLI 时间窗口、网络取消 / 关闭延迟、SCM 与设备恢复仍保留 D 当场授权门槛。本 PR 不扩大为并行业务核心或自动重连。
