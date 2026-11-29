# D：真实 F1 UI 与两个 CLI-helper 的唯一并发 corpus

本报告基于 main 49d51682535a4ee1c389706c60d690c96b171f80。日期为 2026-11-29，时间均为 UTC。记录一次实际只读 corpus、独立算术复核与安全收尾，不重跑样本、不实施性能修复。结论是 **100 组严格请求区间交集覆盖达标，但 78 次 ReadTimeout，可用性未验收**；D 仍 pending。

## 来源与现场边界

采集入口 [#65](https://github.com/oops11111/nextfo/pull/65) 的批准 head 024114879731a3b619bf02812ef79d0219705fae 经主审及 [CI 46273439908](https://github.com/oops11111/nextfo/actions/runs/46273439908) Windows / Ubuntu 双绿后，pin 合并为上述实际 main。按实际 main 重新编译的 helper SHA 为 DBEC3B2754F2F87D0D849000CBCF675850825EC21DB69F9E4012D0294FD1240C，长度 1581568 字节；Cargo.lock 未变。

两个独立 OS **CLI-helper** 进程调用与生产 CLI 相同的 `client::call_pipe(Status)`；不是已安装 CLI 04D 的 parser / 字节产物，不是两个 fixture 线程。区间从调用生产 connect 路径前至 typed reply / failure return 后，排除启动、IPC、屏障与 cooldown。原始整数 QPC 比较严格交集，±1 tick 歧义单列。

主代理在沙箱外以普通交互用户执行唯一 corpus。实际安装 F1 UI 在前后均由主代理观察为中文 Promises 页，期间没有操作 UI；该页面与 resident 共用已在 first_run 构造前启动的 production PipeBackend / worker。正常周期是独立连接的 Diagnose → Status 后等待一秒，不声称含 I/O 耗时的精确 1Hz。实际 UI cycle_count=null / not_measured，没有用模拟 UI 或隔离 fixture 次数替代。

本组没有 Connect、守卫控制、安装或订阅操作，因此没有为此只读组建立新的阻断恢复定时器，也不声称验证了新的 watchdog。受限环境与沙箱外读取的差异不能直接归因网络、ACL、token 或服务。

## 固定计数与完整分类

唯一运行区间为 14:41:06.2983468–14:44:20.6990218，helper exit 0，父进程与两个子进程均已实际退出。结果文件 SHA 为 2E7157DDC41408F86950E3E3D412431CDC1522862D827475D0B83C9C23CCEEF8；原文件及本地记录冻结保留。

| 测量合同 | 实际结果 |
| --- | --- |
| 每个 CLI-helper / rounds | A 100，B 100；offered=100、paired=100 |
| 严格 / certified 交集 | strict=100、certified=100、ambiguous=0 |
| 实际 cooldown | 最小 gap=1001846 ticks，frequency=10000000，即 100.1846ms；非仅依据 sleep 源码 |
| 分类覆盖 | unknown=0、unclassified=0；所有 Timeout 为 Read / Timeout、outcome_unknown=false |
| 合同结果 | transport_ok=true、children_exited_ok=true、measurement_accepted=true；availability_all_ok=false |

| Role / 分类 | Count | p50 µs | p95 µs | max µs |
| --- | ---: | ---: | ---: | ---: |
| A / Ok | 64 | 1490548 | 1637779 | 1728933 |
| A / ReadTimeout | 36 | 2000488 | 2001156 | 2001530 |
| B / Ok | 58 | 1502981 | 1704541 | 1922817 |
| B / ReadTimeout | 42 | 2000613 | 2001414 | 2001975 |

合计 122 个合法 Status reply、78 个 ReadTimeout。A / B 的 Busy、Unreachable、Protocol、Rejected、Unknown 均为零。交集时长 p50=1514887µs、p95=1671586µs、max=1728915µs。14:48:31.9204406 主代理独立重算 200 行、100 对、严格 / certified / cooldown / 分类均一致，并明确 read_only_availability_accepted=false / whole_d_accepted=false。

measurement_accepted 仅接受这次测量合同，不代表所有请求成功、服务端并行或长期稳定。78 次超时不能因 unknown=0、重叠 100 或最终安全收尾而隐藏；没有再次运行 200 次筛选较好结果。

## 安全收尾与 UI 局部观察

14:47:33.4391077 postflight 成功：Status Idle / Clean，Diag Current Idle / 无待清理 / Clean、同网卡 DHCP、原全表 IPv4 路由 hash 相等、服务同 PID / creation、四个安装文件及 helper hash 未变、github.com:443 可达。UI / sidecar / TUN / watchdog / helper / guardian 六类资源均零，该原快照没有单列 CLI session；原父 / 子进程已退出。没有配置或控制更改。安全收尾被接受，不将可用性改判通过。

14:53:49.1422339 另一次独立新进程只读终核 success=true：Idle / Clean、Current Idle / 无待清理、同网卡 DHCP、原全表 IPv4 路由 hash 相等、服务同 PID / creation、四个安装文件及 helper hash 匹配、github.com:443 可达，七类资源（含 CLI session）均零，没有系统更改。这是新终核事实，不补写到 14:47 原快照。

此前 14:10:02 的 F1 只读 UI 局部观察单独保留：已有服务进入 Promises，Promises / Exit 双语主要文字和操作可见；系统文件对话框初次取消点击因工具 coordinate_input_geometry_unavailable 失败，对话框仍存在，随后 Escape 取消，仍为 Step 3、Continue 禁用。没有导入配置、连接、订阅或安装；UI 自有进程已收尾。未独立测量 client rect / DPI，也未复核该小组全表路由，不能扩写为完整 UI、尺寸或恢复验收。

## 定位边界与后续依赖

客户端首个短 Status 共享 open + hello 的两秒绝对期限；Hello 失败会被标为 Hello，所以本组 Read 指 Status 阶段，但不证明 WFP 本身耗时两秒，也不能断言服务已完成该次 Status。串行 pipe、core lock、真实 WFP 查询 / 全量 filter 枚举、response 写入等目前只有源码上的可验证候选解释，未确认产品根因。A 隔离基线使用真实 native pipe 与 FakeGuard / FakeSession，不覆盖本组 RealGuard / BFE 的实际成本；不能用隔离全 Ok 清洗现场失败。

下一步先审最小只读分段时长 / 剩余预算诊断 Plan，区分 open、hello、Status 等待；必要的服务侧固定时长采证也须另行限定。不得简单增加预算、把缓存状态称为 Current、添加业务延迟或重复 corpus 挑绿。本 PR 仅交付本报告与计划引用，做链接、隐私和 diff 检查，不修改工具 / 产品或再次实机；主代理审查、Windows / Ubuntu 双 CI 与 pin 合并后再决定下一 Plan。

安装 UI 保持实际 b8 / F1，CLI 04D、clash 35FB、Wintun E5DA 不变。此前真实 UI 安装接受链仍为回归基线，真实 UAC 取消、完整 UI / 隔离订阅与长列表、控制交错、网络变化等未覆盖项保留；睡眠硬件未覆盖，不能写成通过。D pending，E / F 等待 D，公开分发许可证门槛不变。
