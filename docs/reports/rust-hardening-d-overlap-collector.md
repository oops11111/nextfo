# D：真实 UI 与两个 CLI-helper 的手动并发采集入口

本 PR 只提供采集入口和纯合同，不运行真实管道、UI、守卫、服务或任务，不代表 D 并发验收通过。原隔离 `pipe_stop_tests.rs`、日常 CLI 参数、协议、UI backend 与依赖均未修改。

## 客户端与区间定义

手动 example 启动两个独立 OS 子进程，明确称为 **CLI-helper A / B**。每个调用 `nextfo_service::client::call_pipe(Request::Status, name)`，与生产 CLI `guard status --via-service` 的 `service_cmd::call` 使用同一生产 client 路径：open → hello → Status → reply / failure return。不是已安装 04D CLI 的 parser、formatter 或字节产物，也不是把隔离 fixture 的线程改称真实 CLI。`service status` 是 SCM 查询，不是本采集入口。

QPC start 紧邻 `call_pipe` 前，end 紧邻 typed Result 返回后，分类、输出与 100ms cooldown 均在区间外。进程启动、stdin 协调和屏障等待不算请求时间。每 worker 恰好 100 次；每轮同 round id 成对，从实际请求 end 起至少 100ms 后才继续，父分析也核对实际 QPC gap ≥ ceil(frequency / 10)。没有业务 delay、重试、补次数或筛选最好的一组。

跨进程使用同机正频率 QPC，原始整数计算 `max(startA,startB) < min(endA,endB)`，端点相触不算。正交集只有 1 tick 时记 ambiguous，不认证次序；要求 paired / strict / certified 均为 100 且 ambiguous=0，缺轮、重复或同 worker 非单调均拒绝。[Microsoft QPC](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps) 说明跨线程 ±1 tick 次序歧义；QPC 不是外部 UTC 权威。

## 实际 F1 UI 门槛

只有主代理在审查 / CI 通过并另行批准现场后运行。实际安装 F1 UI 必须在场，使用 production PipeBackend，不能用 `--no-service`、fixture 或额外 helper poll 代替。UI 可停在真实首次运行 **Promises** 页：`app.rs` 在构造 first_run 前已启动同一 production worker，不必造完成 marker、导入文件或连接会话来制造负载。

正常 worker 是独立连接的 Diagnose → Status，然后一秒 `POLL_INTERVAL` 等待；不是连同请求耗时在内保证精确 1Hz。安装 F1 不导出逐 poll telemetry，本入口记录 `ui_poll_count=not_measured`，不借用隔离 fixture 的周期数。主代理另留安装 hash、实际 UI 进程 / 页面、无控制操作及正常 backend 的现场证据；collector 本身不认证 UI 是否存在。

真实管道操作仅由主代理在沙箱外以普通交互用户执行；工具 `require_escalated` 不代表 Windows RunAs。仅保留受限环境读取失败、沙箱外同一普通用户成功的环境差异，不推定具体网络 / ACL / token 原因，也不归因服务。入口不自行提权、注册任务、启动 UI、设置守卫或发控制命令。原现场安全恢复规则、同意边界与独立清理仍由主代理负责。

## 构建与唯一手动调用

仅编译和纯测：

```text
cargo test -p nextfo-cli --test overlap_measurement --bins --locked --offline
cargo clippy -p nextfo-cli --example service_read_overlap --test overlap_measurement --bins --locked --offline -- -D warnings
cargo build -p nextfo-cli --example service_read_overlap --locked --offline
```

无参数、错误参数或非 Windows 入口固定拒绝，不发管道请求。默认 cargo test 不进入 live main；纯测试只使用 fake、整数和内存行协议，不启动 example 或已安装 CLI help 集成。

主代理核实际 source / lock / helper artifact hash，在新建的独立结果目录中运行一次绝对路径 helper：

```text
<approved-helper-absolute-path> --run-live-status-baseline
```

这是唯一 parent gate。worker 参数仅供同一 helper 的两个子进程使用，先经有界 stdin token handshake，未握手不发请求；token 只是协调标识，不是新增授权边界。Root 前后钉住 helper / source / lock；Rust helper **不实现自 hash**。不得冒称已安装 CLI 或 F1 内部 instrumentation。

入口先 CreateNew `manual-overlap-result.txt`，存在即拒绝，不覆盖旧结果。逐样本只落固定数值 / enum 并 flush；不保留 StatusReport、guard_error、ProtocolError.message、原始 stdout / stderr、节点或 URL。worker stdout IPC 行解析上限为 256 字节，使用有界 channel；parent SUMMARY 等固定输出行不受此 IPC 行长上限约束；最多正常协议行数，非法 / 额外行使采集失败，仍排空输出。stderr 只排空并计数；出现内容不展示原文、不把子进程异常当成功。

两个 Child handle 从 spawn 后即归属父进程。失败只关闭自有 stdin、释放 reader 阻塞并等实际子进程退出、join drain threads；不 Kill、StopTask、停止服务或脱离未知 owner。若 OS 请求或退出确认挂起，仍持有原 owner 等待，不假报已完成或重新启动 corpus。

## 输出与验收边界

输出保留每个 worker / round 的 start、end、固定 stage / kind / rejection code / outcome_unknown，所有分类数量及分类延时 p50 / p95 / max；另有 offered、paired、strict、certified、ambiguous、cooldown、unknown、QPC frequency 与 overlap 分布。缺数据或 IPC / 退出 / 输出错误保持失败，不删坏样本。

`measurement_accepted` 仅表示区间、轮数、时钟、cooldown、固定分类、transport / owner 收尾等测量合同满足；Busy / Timeout / Rejected 等已分类结果仍可能使它为真。`availability_all_ok` 独立表示 200 次均取得合法 Status reply，不代表守卫健康。主代理必须看完整分类、实际 UI 证据及前后基线决定有限 gate，不能仅看一个 true。

实际重叠少于 100 时只报告覆盖不足，不降低计数、加人为服务延迟或反复挑绿。它不是服务端并行、100 次控制交错、长期稳定性、UI 精确周期或整个 D 的证明。当前尚未运行该入口；后续实测另报，E / F 和许可证分发门槛不变。
