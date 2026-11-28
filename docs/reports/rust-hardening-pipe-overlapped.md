# Rust 核心加固：管道异步存储所有权

日期：2026-11-28。基线：main `aae2369`，分支：`fix/pipe-overlapped-ownership`。状态：主代理审查后已合并 [#36](https://github.com/oops11111/nextfo/pull/36)，最终 head `5909ae8`，main `477672a`；[CI 46155206310](https://github.com/oops11111/nextfo/actions/runs/46155206310) Windows / Ubuntu 均成功；A 保持 active。

前置 [#35](https://github.com/oops11111/nextfo/pull/35) 已主审合并，最终 head `311bd780`，main `aae2369`；[CI 46154287362](https://github.com/oops11111/nextfo/actions/runs/46154287362) Windows / Ubuntu 均成功。

## 触发与修复

原 client 栈上 OVERLAPPED、server Operation.overlapped 在 OS 可能写入期间仍通过普通 Rust 引用传入后续 API；稳定地址本身不足以证明外部异步修改符合 Rust aliasing 规则。异步 ReadFile / WriteFile 同时传了栈上字节数输出指针，也未统一立即成功后的计数读取契约。

新增内部 pipe_operation 模块，client / server 共用同步 borrowed-buffer facade。Active 在 issue 前登记 pending，持有 BorrowedHandle、私有事件和 raw-owned OVERLAPPED allocation；pending 期间不构造该存储的普通 Rust 引用。完成或 CancelIoEx 后 drain 才重建 Box 释放；GetOverlappedResult 的同步计数输出不被异步保存。事件在存储释放之后关闭，handle 借用覆盖整个 drain。

facade 只接收 BorrowedHandle 与 Read(&mut [u8]) / Write(&[u8])；不暴露可安全调用的 raw-pointer issuing API。内部借用使 caller 缓冲存活到 Active 完成和 Drop；读缓冲在 pending 时不进行 Rust 访问，写缓冲只被 OS 读取。任何 post-issue 早退或 panic 都由同一个 Active.Drop 取消并确认完成，不依赖 caller 手动清理。

异步 ReadFile / WriteFile 的 lpNumberOfBytesRead/Written 均为 NULL；包括立即成功也通过 GetOverlappedResult 取得实际字节数。ConnectNamedPipe 的立即成功和 ERROR_PIPE_CONNECTED 不留下 pending，也不把无请求路径拿去等待完成；ERROR_IO_PENDING 才走等待。Stop 信号优先级、绝对 deadline、取消 / 完成竞争、读 EOF 和 mutation unknown / 不重放保持原语义。CancelIoEx 的 ERROR_NOT_FOUND 不是完成证明，仍 drain。

异常 OS 无法确认完成时继续持有当前栈、handle 借用、事件和缓冲等待；不声称硬实时返回或提前释放。没有新依赖、协议 / 状态 / 权限 / WFP 行为变更。

## 验证

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets -D warnings | 通过 |
| workspace build | 通过 |
| service lib 默认 | 205 通过 / 15 忽略 |
| CLI --bins / UI lib | 23 / 66 通过 |
| 显式 isolated_ 套件 | 14 通过，14.25 秒 |

显式入口：`cargo test -p nextfo-service --lib isolated_ -- --ignored --test-threads=1`。包含 client 原 5 项、server 原 7 项、admitted worker owner join 1 项及本次新增 owner unwind 1 项。保留原两 CLI / 一秒 UI polling fixture 基线含义，不将 barrier 配对的并发需求误称服务端并行执行或真实产品 UI 验收。

新增 native 用同一生产 exchange 在实际 ERROR_IO_PENDING 后注入 panic，accept / read / write 各 4 轮；pending 观测存 Cell 并在 catch_unwind 外断言，避免把 fixture 的断言 panic 当作成功证据。accept / read 取消后复用同一管道成功；已排队的四字节按两次两字节读取，并断言至少一次实际立即完成。write 的 peer 不读取，完成取消后才释放端点。最终进程 handle 数量不超过基线加二的既有容差，排除每轮 operation / event 残留。运行只使用 PID / 时间戳唯一 NextfoTest 前缀，断言不同于生产管道。

首次未提升测试权限的 service 默认测试仅既有 protected_dir_in_temp 遇 sandbox code5；按精确临时目录 ACL 测试权限复核后全部通过。首轮新增 native 误用缺少 windows 模块前缀的 --exact 筛选得到零项，不计入验收；最终显式 filter 确认执行上述 14 项。

fake 和 native 测试验证行为 / 生命周期，不作为 Rust aliasing 规则本身的证明；raw-owned 存储、引用和 Drop 顺序另经代码审查。相关依据：[Rust aliasing / 未定义行为规则](https://doc.rust-lang.org/reference/behavior-considered-undefined.html)、[异步 ReadFile 参数](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-readfile)、[异步 WriteFile 参数](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-writefile)。

没有连接生产管道、操作服务 / SCM / WFP / DNS / 路由、提权修改安装目录或操作 Clash Verge。sandbox 外测试权限只供合成临时 ACL / 隔离管道 fixture；未运行 CLI help 集成测试。

## 下一步

主代理审查最终 head 并等待 CI 双绿后合并。之后继续 b4b2 的 readiness 绝对总期限、sidecar 有界停止与最终 Drop 回收；b4c 的进行中 HTTP 取消及 D 现场验收仍待完成，A 不提前标 accepted。
