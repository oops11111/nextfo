# Rust 核心加固 A：隔离调用区间测量与验收盘点

日期：2026-11-28。基线：main `b821853`，分支：`test/pipe-overlap-measurement`。状态：主代理审查后已合并 [#40](https://github.com/oops11111/nextfo/pull/40)，head `39828bc`，main `dba7050`；[CI 46159885662](https://github.com/oops11111/nextfo/actions/runs/46159885662) 双绿（Windows `141024628092`、Ubuntu `141024627843`）。主代理已判 A 开发 / 隔离 gate accepted，D 实机仍 pending。

前置 [#39](https://github.com/oops11111/nextfo/pull/39) 首轮 Windows clippy 在 rustc 1.100.1 因 fetch_update deprecated 被 -D warnings 拒绝，Ubuntu 成功。追加 CAS 修复及边界 / 并发分配测试后，最终 head `0d84f77` 的 [CI 46159141334](https://github.com/oops11111/nextfo/actions/runs/46159141334) 双绿，Windows job `141022315325`、Ubuntu job `141022315008`；主代理 pin squash 后 main `b821853`。没有 allow 警告、改 CI 门槛或重写已推送历史。

## 测量定义

只改现有隔离 fixture：每次 CLI 请求在 barrier 返回后、调用 connect_named 之前取 start，完整 hello / status 回复或失败返回后取 end，再记录 round id 与固定结果类别。没有把 barrier 等待纳入窗口，没有加入业务 delay，没有修改生产核心。

按 round id 配对，严格满足 `max(startA,startB) < min(endA,endB)` 才计重叠；相接端点不算。记录两个完整客户端 exchange 调用区间的交集，不声称 OS 字节传输同时进行或服务端并行执行。原 offered-pair 计数另行保留，不再拿它冒充实际交集。

参数保持两个 CLI 各 100 次只读请求、完成后间隔 100ms，同时另一个客户端按 1s 周期模拟 UI 轮询。每样本只保存 round / Instant / 固定类别；输出仅计数与微秒时长，不输出 payload、管道名或绝对时间。

## 本机隔离结果

入口：`cargo test -p nextfo-service --lib windows::pipe::stop_tests::isolated_server_two_cli_and_one_second_ui_polling_baseline -- --ignored --exact --test-threads=1 --nocapture`。

| 客户端 | 成功 | busy / unreachable / timeout / protocol / unknown | p50 / p95 / max（微秒） |
| --- | ---: | --- | --- |
| CLI 0 | 100 | 全部 0 | 526 / 948 / 2633 |
| CLI 1 | 100 | 全部 0 | 901 / 1026 / 2173 |
| UI polling fixture | 11 | 全部 0 | 520 / 1664 / 1664 |

offered 100 组、完整测量 100 组、实际严格交集 **100 组**、不重叠 0 组。交集时长 p50 / p95 / max 为 485 / 563 / 2169 微秒。本次显式测试 1 通过，总耗时 10.16 秒。本机这轮隔离门槛满足，不能据此推导其他机器 / 负载、长时间稳定性或真实 UI 表现。

fixture 不强行 assert 实际交集必须 100。若后续运行不足，输出 `insufficient_coverage` 及实际数量，报告必须记为未达到该项验收；不追加人为延迟或重跑挑选结果。本次是首次按新记录方式执行的固定基线，未挑选多次最佳值。

## A 原验收逐项对应

| 原验收 / 必要边界 | 开发与本地证据 | 真实边界 |
| --- | --- | --- |
| 假传输覆盖连接 / hello / 写 / 读 / EOF / 超时 / ID 不匹配，固定错误不泄露内容 | [A1](rust-hardening-a1.md)、[#29](https://github.com/oops11111/nextfo/pull/29)；Client fault injection，固定 stage / kind，失败流失效；[#36](https://github.com/oops11111/nextfo/pull/36) raw-owned I/O 及字节数契约 | 不把 fake 称为真实异常驱动复现 |
| 已执行而丢回复，控制执行仍一次 | Client execution_with_lost_reply_is_never_replayed；部分写 / EOF / decode / 错 id / 错类型均 unknown；只读有限复查 | status 成功不证明原控制完成，不自动重放 |
| UI / CLI 交错不永久排队；忙不是第五态，不自动解除 | #29：短请求 open+hello+首请求共 2s，长业务客户端 120s；UI 1/2/4s 退避；unknown 最多 3 次 / 总 6s 只读复查；出口旧证据失效测试 | 原四态及提权权限不变，session-generation 诊断仍属 B |
| 两 CLI 各 100 / 100ms + UI 1s，至少 100 组交集且分类完整 | 本报告：200 CLI + 11 UI 成功，100/100 严格调用区间交集，未分类 / unknown 0；纯测试证明 round 配对及端点不算交集 | D 必须同参数测真实 UI / CLI；不是服务器并行执行证据 |
| Stop 准入与 accept / read / write 取消 | [A2a](rust-hardening-a2a.md)、#30、#36；latched stop，派发前 / core 锁后检查，取消 drain、完整 join，显式隔离 pending / panic / stop-race 回归 | 异常 OS 不确认完成时持 owner 等待，非任意硬实时承诺 |
| helper / DNS / HTTP / readiness 等待 | [A2b4a](rust-hardening-a2b4a.md) #34、[DNS](rust-hardening-a2b4b1.md) #35、[readiness](rust-hardening-a2b4b2.md) #37、[HTTP](rust-hardening-a2b4c.md) #39；helper 单次 10s min aggregate、setup 120s、probe 60s、cleanup 独立 30s，stage 不续期 | DNS / HTTP native 只 numeric / 未发送关闭，真实网络 Stop 待 D；文件系统 / WFP / OS API 仍有异常阻塞边界 |
| 失败资源不丢、fail-closed、不假报 Stopped | [恢复所有权](rust-hardening-a2b1.md) #31、[retained cleanup](rust-hardening-a2b2.md) #32、[failed start](rust-hardening-a2b3.md) #33；DNS 写前 dirty、精确路由 / Uncertain、原 owner / pins；[SCM 顺序](rust-hardening-scm-final-drop.md) #38 在真实 final Drop 后才 publication | 无持久 journal；无所有权证据的遗留不乱删；profile 最终删除失败固定报告，不声称已删 |
| 受保护 DACL / 远程拒绝 / 身份 / 授权链不放宽 | pipe_security、authz、core 默认测试；SYSTEM / Administrators full、交互用户 data-only，PIPE_REJECT_REMOTE_CLIENTS / 单实例；Impersonate 后 RAII revert；Unlock / unlock_on_exit / Retry 提权及清理前授权回归 | 真实身份 / UAC / SCM 仍须 D；本 PR 没有改授权或安全参数 |

主代理已依据本逐项盘点、100 严格区间及全链 CI 判定 A 开发 / 隔离 gate accepted；D 现场条目仍未通过。只读盘点未发现另一个已证实、需要扩大生产核心的局部缺陷；不据历史偶发争用重构串行 core。

## 本 PR 检查

fmt、service all-target clippy -D warnings、service build 通过；service lib 220 通过 / 16 忽略；严格交集 / round-id 纯测试 1 通过；上述显式基线 1 通过。首次编译的局部索引 closure lifetime 已改为具备正确借用生命周期的私有函数，最终检查通过。

显式 fixture 使用唯一 NextfoTest 管道，temporary ACL 按精确 sandbox 外测试权限运行。没有生产管道、实际服务 / SCM / WFP / DNS / 路由、真实网络或安装目录操作，也未操作 Clash Verge。无生产逻辑、依赖、feature、lockfile 或 CI 变更。
