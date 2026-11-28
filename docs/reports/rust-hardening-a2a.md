# Rust 核心加固 A2a：服务管道停止取消

日期：2026-11-28。基线：main `074e9ab`，分支：`fix/pipe-server-stop-cancellation`。状态：A2a 已经主代理审查并在 CI 双绿后合并。A 阶段保持 active；A2b 和 D 未完成。

合并证据：[#30](https://github.com/oops11111/nextfo/pull/30)，最终 head `5a7c6b0`，squash 为 `0a8b652`；[CI 46147206189](https://github.com/oops11111/nextfo/actions/runs/46147206189)，Windows job `140985780682` 和 Ubuntu job `140985780901` 均成功。

前置 A1 已经主代理审查并合并 [#29](https://github.com/oops11111/nextfo/pull/29)，最终 head `e7520b1`，main `074e9ab`；[CI 46145811507](https://github.com/oops11111/nextfo/actions/runs/46145811507) Windows / Ubuntu 均成功。首轮错误提示兼容失败及追加修复见 [A1 记录](rust-hardening-a1.md)。

## 实现与停止边界

原服务使用同步 accept / 读写和 FlushFileBuffers，停止时尝试连接生产管道唤醒，等五秒后不论线程是否退出均继续清理。客户端不发送完整帧或不读回复时，管道线程可能一直等待；业务持锁则又会拖住后续清理。

A2a 改为服务端 overlapped I/O，等待操作完成事件或保持触发的 manual-reset stop event。停止请求先设置准入标记并触发事件，即使 stop 发生在检查后、I/O 发起前也不会丢失。取消只针对当前操作；CancelIoEx 后等待完成，再释放缓冲、OVERLAPPED 和事件。PipeServer 继续唯一持有管道句柄，I/O 只借用；工作线程真实 join 后才进入最终清理，不以超时 detach 或强制结束线程伪造停止。

每帧读取后和取得 core 锁后再次检查停止，网络刷新复用相同准入检查。停止前已准入的业务允许收尾；停止后的缓冲帧及等锁请求不得再进入业务。DACL、单实例、首实例标志、远程拒绝、客户端模拟及提权授权链路保留。

移除同步 FlushFileBuffers。正常的拒绝并关闭场景在回复写完成后提供两秒可取消的 peer-close drain，让遵守协议的客户端读取明确拒绝；期间只丢弃输入，不解析或派发。两秒是整个 drain 的绝对期限，持续输入不续期，stop 优先取消。超过宽限仍不读取的客户端不保证收到拒绝回复，不能为其保留无期限等待。

control handler 收到停止即发布 StopPending，不等待 core 锁。轻量状态报告线程在等待期间重复同一 checkpoint：1 表示等待管道工作线程 / 已准入业务，2 表示线程已 join、等待会话清理，3 表示清理调用已返回。只有真实阶段变化推进 checkpoint；重复报告不声称长业务取得进展。报告线程自身也会 join，最后才发布 Stopped；清理错误、工作线程 panic 或状态报告失败以固定非零服务退出码表示，不假称成功恢复。

**尚未解决的 A2b 边界：** 同步 helper 的 Command.output、域名解析、子进程退出等待等仍可能拖住已准入业务，长业务期间 StopPending 会保持相同 checkpoint。A2a 不承诺整体停止的硬实时上限，不强行终止业务线程、不跳过 DNS / 路由恢复，也不将等待中的 SCM 状态写成已停止。下一步先对这些具体等待引入可验证的取消和期限，不默认搬迁整个核心或增加并行命令策略。

## 本地验收

默认 fake 验证读取后停止不再解析身份、等待核心锁时停止不再准入，以及 StopPending 的状态字段 / 固定阶段 checkpoint。相关默认测试不创建生产管道、不调用 SCM。显式测试使用 `NextfoTestStop` 前缀、进程 ID、时间戳及进程内计数构成唯一名称，并断言不同于生产名；服务核心、守卫和会话均为 fake。

| 检查 | 结果 |
| --- | --- |
| fmt / service clippy all-targets `-D warnings` | 通过 |
| workspace clippy all-targets `-D warnings` | 通过；最后的 service 增量复核也通过 |
| workspace build / 最终相关 service、CLI、UI 增量构建 | 通过 |
| `cargo test -p nextfo-service --lib` | 188 通过；14 个显式测试默认忽略 |
| `cargo test -p nextfo-service --lib isolated_server_ -- --ignored --test-threads=1 --nocapture` | 8 项通过；下述管道组及生命周期所有权用例 |

管道组覆盖：8 次空闲 accept 停止及句柄回收、半帧读取、4 次客户端不读的大回复写入、强制 check → issue 间 stop 竞态、版本不符及超长报文拒绝可读、持续输入不能延长两秒 drain。生命周期用例确认 worker 尚未收尾时 owner 不会 detach，解除 fake 等待后真实 join。没有运行已安装服务的停止或安装操作。

### 并发基线 fixture

两个 CLI 节奏客户端各 100 次状态请求，完成后间隔 100 毫秒，以屏障配对同步发起，共 100 轮并发需求；另一个客户端按一秒周期模拟 UI 只读轮询。未记录每对 open / read 的实际起止交集，不能据此证明每一对传输重叠，服务端单实例仍串行执行。使用 A1 真正的 named-pipe 客户端和本次服务端，但不启动 UI renderer 或已安装服务。下表是本机这次短时隔离 fixture 的结果，不是性能保证或现场验收；D 还须记录真实 UI / CLI 请求时间。

| 客户端 | 成功 | busy / unreachable / timeout / protocol / unknown | p95 / 最大耗时 |
| --- | --- | --- | --- |
| CLI 0 | 100 | 全部为 0 | 1 / 1 毫秒 |
| CLI 1 | 100 | 全部为 0 | 1 / 1 毫秒 |
| UI 轮询节奏 fixture | 11 | 全部为 0 | 1 / 1 毫秒 |

首轮 7 项管道测试总耗时 12.33 秒，包含约十秒负载与两秒 drain。后续单独运行新增生命周期用例，未重复把同一轮负载当多轮稳定性证据。测试进程的句柄计数未见逐次累积，辅助线程均 join。

## 后续与未覆盖

- A2a 主审及 Windows / Ubuntu CI 已完成；A2b 各子阶段仍需独立交付，不由本次合并推断通过。
- A2b 的业务取消 / 有界 helper / 解析与恢复失败路径仍待实现和验证；A 保持 active，B 尚未开始。
- 实际 UI 一秒轮询、安装服务、SCM StopPending 显示、真实连接及 DNS / 路由恢复仍属于 D 的现场项目；须操作员当场同意和已验证十分钟恢复任务。
- 没有更改依赖、许可证、WFP 策略、DNS、sidecar、安装目录或 Clash Verge，没有运行真实 connect / guard / 安装提权流程。
