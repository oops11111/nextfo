# D：真实客户端六次分段只读诊断

本报告基于 main `2d332d092d5b34d9bd5d9ff5e28a7f6e0f9b6c18`。日期为 2026-11-29，时间均为 UTC。本组完成一次固定六次尝试的客户端分段诊断及安全收尾，**测量合同通过，但 Status 4 Ok / 2 ReadTimeout，可用性仍未验收**。它不替代[原 200 请求中 78 次超时的并发失败](rust-hardening-d-real-overlap.md)，不确认产品根因，也不完成 D。

## 依赖、来源与范围

[采集入口](rust-hardening-d-client-phases.md)由 [#67](https://github.com/oops11111/nextfo/pull/67) 提供，批准 head `77299a9ec9ab0a70497013f613f8a5bef40fec1b` 经主审及 [CI 46276793314](https://github.com/oops11111/nextfo/actions/runs/46276793314) Windows / Ubuntu 双绿后，pin 合并为上述实际 main。主代理按 main 构建的 helper SHA 为 `42EC5FA0473ED1E5E0DBCDFC0CEACB06CD874316366811FF39CBC4C3A5FCD8DE`，长度 1573376 字节；Cargo.lock 未变。安装 UI 仍为实际 b8 / F1，CLI 04D、clash 35FB、Wintun E5DA 不变，不把 helper 来源当成安装文件来源。

两个独立 OS CLI-helper 各三次 fresh attempt，沿现有公共 `connect_pipe` → `hello` → 首个 `Status`，保留同一两秒绝对期限。不是已安装 CLI parser / formatter 或字节产物，也不是 fixture 线程。QPC 在公共调用前后采样，先取得末端时间再做固定分类；整次尝试完成、连接关闭后才统一输出，没有在阶段之间加入 stdout / IPC / 文件写入或父屏障。

主代理在沙箱外以普通交互用户执行唯一诊断。实际安装 F1 UI 在前后均观察为中文 Promises，期间没有操作 UI；正常 production PipeBackend / poll 路径保持，实际 cycle_count=null，不能声称精确 1Hz 或固定 UI 请求数。本组没有 Connect、守卫控制、安装、订阅或新 watchdog，不把只读收尾当作新的恢复任务验证。

## 一次运行与完整计数

运行区间为 15:24:42.5196199–15:24:48.6178855，exit 0；父进程与两个子进程均已实际退出。固定结果文件 SHA 为 `EEEEBC95A6AA636707224FC3A7F7F1AB9F0A4F8D918DB41759B86835B5163086`，原始固定输出及所有现场证据冻结保留，没有重跑或筛选较好结果。

| 合同 | 实际结果 |
| --- | --- |
| 进程 / 尝试 | 两个独立 OS helper；A 3、B 3 fresh attempts |
| 行数 / 时钟 | 18 phase 行、6 budget 行完整；frequency=10000000，QPC 顺序有效 |
| 实际 cooldown | 最小 gap=1002759 ticks，即 100.2759ms；非仅依据 sleep 源码 |
| 阶段分类 | Open 6 Ok；Hello 6 Ok；Status 4 Ok、2 Read / Timeout |
| 其他 / 未知 | 其他分类、unknown 均零；没有 skipped phase |
| 合同与可用性 | measurement_accepted=true；availability_all_ok=false |

以下均为**客户端公共调用等待时长**，单位 ms。预算列为子进程 Instant 推算的 after-Hello 保守区间，exact=null；并非实际剩余时间的精确测量。

| 尝试 | Open ms | Hello ms | Status ms | Open 至 Status 返回 ms | after-Hello 估计 min–max ms | Status |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| A0 | 548.2949 | 0.4660 | 537.6484 | 1086.4156 | 1451.2353–1999.5308 | ok |
| A1 | 1488.9433 | 0.1267 | 511.6229 | 2000.6958 | 510.9285–1999.8720 | timeout |
| A2 | 1502.6679 | 0.1360 | 497.2967 | 2000.1038 | 497.1947–1999.8627 | timeout |
| B0 | 1086.5900 | 0.2574 | 522.7583 | 1609.6088 | 913.1510–1999.7411 | ok |
| B1 | 960.1909 | 0.1499 | 528.4641 | 1488.8093 | 1039.6563–1999.8475 | ok |
| B2 | 973.5309 | 0.1550 | 528.8159 | 1502.5062 | 1026.3111–1999.8425 | ok |

15:25:35.6873000 主代理独立复核 QPC 顺序、六次尝试 / 行数、时长及 cooldown 一致。预算只核对子进程给出的区间范围，没有独立重算私有 Instant 或真实 deadline。内部 deadline 创建点位于 Open 前后两次本地 Instant 采样之间，因此 min / max 有意保守；后续本地处理还会消耗同一预算。跨进程 ±1 tick 次序歧义仍保留，不将 QPC 当作外部 UTC 权威。

A1 / A2 的 Open 分别为 1488.9433 / 1502.6679ms，Hello 为 0.1267 / 0.1360ms，随后 Status 等待 511.6229 / 497.2967ms，Open 起至 Status 返回合计 2000.6958 / 2000.1038ms。此证据说明本组客户端时间分布及共享期限边界；**不能把 Open 全部称为已证明的排队时间，也不能把 Status 等待称为 WFP 耗时约 0.5s / 2s、服务已完成或精确剩余约 0.5s**。当前没有服务端对应阶段时钟，产品根因仍未知。

## 独立于 collector 的安全收尾

15:27:22.7540600 主代理 postflight success=true：Status Idle / Clean、Diag Current Idle / 无待清理、同网卡 DHCP、原全表 IPv4 路由 hash 相等、服务同 PID / creation、四个安装文件与 helper hash 匹配、github.com:443 可达。UI / sidecar / TUN / watchdog / phase-helper / overlap-helper / guardian / CLI-session 八类资源均零，父子进程均退出，没有系统、配置或控制更改。

这是独立于 collector 的主代理收尾检查；本组没有另造第二份终核文件。安全收尾不改写两次 ReadTimeout，也不将原 100-round 可用性失败倒判通过。

## 下一步与停止边界

本阶段交付本报告及计划引用，仅执行文档链接、空白、隐私和 diff 检查；不重复产品测试或现场诊断。主代理审查最终 head、Windows / Ubuntu 双 CI 并 pin 合并后，下一步仍先只读分析与独立 Plan：核实可精确采集的服务端接收 / core lock / guard 查询 / response 边界，以及 native WFP 调用与 filter 枚举的固定时长 / 数量、权限和 provenance。客户端等待与服务实际执行须分别证明；普通用户独立 WFP 查询不能冒称服务 SYSTEM 上下文，独立 helper / 构建产物不能冒称已安装服务字节。

在确认最小边界、只输出固定 enum / 时长 / 计数、纯测试及现场安全门槛之前，不实施 instrumentation、新服务安装或新实测。没有证据不决定缓存、增加预算、业务延迟或架构改造；不反复重跑 200 次挑绿，不新增协议 / 对外 API。身份、时钟、采集或安全基线不明时保留失败并停止扩展，需主代理另审方案。

已有真实 UI 安装接受链仍是回归基线，真实 UAC 取消、完整 UI / 隔离订阅与长列表、控制交错、网络变化等缺口保留；睡眠 / 唤醒硬件未覆盖，不称通过。D pending，E / F 等待 D，公开分发许可证门槛不变。
