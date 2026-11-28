# Rust 核心加固 A1：客户端可靠性

日期：2026-11-28。基线：main `4acf0be`，分支：`fix/pipe-client-reliability`。状态：A1 已经主代理审查并在 CI 双绿后合并；不代表整个 A 阶段通过。

合并证据：[#29](https://github.com/oops11111/nextfo/pull/29)，最终 head `e7520b1`，squash 为 `074e9ab`；[CI 46145811507](https://github.com/oops11111/nextfo/actions/runs/46145811507)，Windows job `140981542593` 和 Ubuntu job `140981542774` 均成功。首轮 CI 失败与修复见文末。

## 变化与边界

原客户端直接打开单实例管道，未区分实例忙与不可达，读写没有客户端总期限；UI 轮询将各种失败都折叠为无状态。K93 曾出现一次并行检查失败，历史根因仍未确认，本次不将它认定为连接泄漏。

A1 增加 open / hello / write / flush / read / decode 固定阶段及 busy / unreachable / timeout / protocol 分类。客户端只在尚未发送时有限等待 busy；请求开始写入后，控制请求的 EOF、部分写入、超时、错 ID、错响应类型或解码失败均表示结果未知，不自动重放。失败流失效，晚到回复不能被下一请求使用。hello 版本单独校验，握手失败不冒充业务执行结果。

短本地读取采用 open、hello、首个请求共用的两秒绝对期限，分块读取不续期。连接、重试、导入、断开、解除、订阅更新和主动出口检查采用独立的 120 秒客户端等待上限；业务已有的就绪、HTTP 等超时保持不变。客户端到期不代表服务端业务已取消。

Windows 传输使用已有 windows-sys 的 overlapped I/O，不新增 crate、第三方包或 features。到期对该操作调用 CancelIoEx，并用 GetOverlappedResult 等待完成后才释放缓冲、OVERLAPPED 和事件。取消不是完成证明；取消与完成竞态同样走完成回收。依据：[CancelIoEx](https://learn.microsoft.com/en-us/windows/win32/api/ioapiset/nf-ioapiset-cancelioex)、[WaitNamedPipeW](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-waitnamedpipew)。安全回收必须等驱动完成，不能据此承诺任意异常驱动下的硬实时上限。

CLI / UI 对未知结果只复查状态，最多三次、总计六秒，每次传入剩余预算。新状态不证明之前控制命令的结果；提示不被状态刷新清除，也不据此补发命令。UI 争用轮询按一、二、四秒退避，成功后恢复；失联或新连接尝试清掉旧出口结果与国家码。已知可能仍有守卫时，保留原有人工紧急解除入口及确认 / 提权要求，不自动解除。

服务端管道、服务停止、核心锁、WFP、DNS、sidecar、协议 v2 报文和授权策略未在 A1 修改。服务停止取消留在 A2；不会把客户端取消等同于服务端停止有界。

## 本地验证

| 检查 | 结果 |
| --- | --- |
| `cargo fmt --all -- --check` | 通过 |
| `cargo clippy --workspace --all-targets -- -D warnings` | 通过 |
| `cargo test -p nextfo-service --lib` | 184 通过；6 个显式测试默认忽略 |
| `cargo test -p nextfo-ui --lib` | 66 通过 |
| `cargo test -p nextfo-cli --bins` | 23 通过 |
| `cargo build --workspace` | 通过 |
| `cargo test -p nextfo-service --lib isolated_pipe_ -- --ignored --test-threads=1` | 5 通过，见下表 |

默认 fake 覆盖部分写入、flush 失败、握手失败、EOF、错 ID / 类型、无效报文和已执行但回复丢失；后者确认服务副作用执行一次，失效连接不会再发送请求。UI fake 覆盖固定分类、退避、三次只读复查、状态成功不能确认控制结果、失联及重新连接清空出口证据。CLI fake 确认最多三次只读复查。

| 显式 Windows 隔离用例 | 证据 |
| --- | --- |
| busy-open | 被占用的单实例在短预算内返回 busy，无无限等待 |
| hello + status | hello 消耗部分预算后，status 仍在原绝对期限到期 |
| 读取消 | 8 次等待不回复的私有管道，超时后完成回收并关闭线程及句柄 |
| 写取消 | 4 次写入超过私有管道缓冲区、服务端不读的合成报文，write 阶段超时且结果未知，完成回收 |
| 并发传输冒烟 | 两客户端同步屏障 100 轮、200 次状态读取成功 |

取消用例前后检查当前进程句柄数量，未见逐轮累积。隔离管道使用 `NextfoTest` 前缀、进程 ID 和时间戳唯一后缀，并断言不同于生产管道名。所有辅助线程在用例结束前 join。本地 sandbox 首次对管道打开和既有临时目录 ACL 测试返回 code 5；仅将上述库 / 私有管道测试按精确授权在 sandbox 外重跑后通过，没有安装或操作真实服务。

本轮没有运行会触及已安装服务管道的 CLI help 集成测试。没有替换安装文件，没有运行产品连接或安装提权流程，没有阻断或更改系统 DNS，也没有操作 Clash Verge。

## 剩余验收

- A2：同步服务管道停止取消、FlushFileBuffers 等待和长核心操作持锁的边界；必要调整独立提交。
- A1 的两客户端屏障用例仅是传输冒烟。后续 A2a 已补两个 CLI 各 100 次 / 100 毫秒和一秒 UI 节奏的隔离 fixture，证据见 [A2a 记录](rust-hardening-a2a.md)；实际 UI 与安装服务的组合仍留 D。
- D：安装后的真实并发、四态提示、未知结果文案及固定窗口布局仍须当场授权和已验证恢复任务；本次未执行真机验收。
- A1 主审与 CI 已完成；A2a、A2b 和 D 各自需要独立证据，不能由 A1 合并推断通过。

首轮 [CI 46145549069](https://github.com/oops11111/nextfo/actions/runs/46145549069) 的 Ubuntu 集成测试发现固定错误提示缺少服务名：`via_service_without_a_service_fails_cleanly` 要求 stderr 可识别 NextfoGuard。已恢复固定服务名、分类和只读查询提示：`service status` 只查询服务安装 / 运行，`guard status --via-service` 才查询守卫状态；服务运行不等于守卫已保护。保留阶段及未知结果语义，不恢复 OS 原文，也不弱化原有断言。修复提交为 `6f27ea9`、`e7520b1`。K93 仅运行对应纯函数回归，没有执行依赖「服务未安装」前置的集成测试；最终 CI 已复核通过。
