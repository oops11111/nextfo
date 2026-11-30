# D：schema2 候选窗口未获 Root 观察 checkpoint

本报告文档基线 main `01a46d78042246aeceda5b49f74fe7ab47905908`；现场时间均为 **2026-11-30 UTC**。
[PR #80](https://github.com/oops11111/nextfo/pull/80) 与离线工具门槛已接受，但本次 case / measurement / functional 均 false；只接受独立安全收尾。D pending，E / F等待。
报告整理只使用主代理脱敏摘要、固定 progress review 与离线 CALLS，未额外读取配置、原始 bridge或日志；实机核验按受审入口执行。
脱敏摘要 SHA256 `1AC515CF1E8D59B2C9939474DB3CF567928A0AC6DFC2B2F0A9296A16A7BE97BB`；[既有批量比较与回退](rust-hardening-d-enum-batch-comparison.md)及所有旧失败保持原结论。

## 来源与实际触达边界

[Schema2 离线入口](rust-hardening-d-service-native-leaf-entry.md)只用默认关闭的 own feature，既有 schema1 包 / 案例 / observer冻结，不改变预算、业务 Result、WFP 算法或原业务及恢复流程。
本次 candidate 实际源码 main01a46d7、leaf feature + opt1；helper 为同一 clean source 的默认构建，227项 tracked inputs / 工具链前后一致。产物不重标为后继文档 commit，也不复用此前工作树编译验证当部署来源。
candidate SHA256 `95F569589B86824814C72CCE6FFD20C1469D45CA6616CDDE105216B5F3C5204C`；helper `27881FEBA6CF3E8282E8A4925DDD82F0812F748D374817C3F4ED90965CE68899`；build manifest `E3CF3EFDEE27F4FF620184B4A7CBFF34EF0F0B9688DDC0900B4AB56C3EC93995`。
tokenE259 复用此前已审 standalone 字节，原构建命令 / commit linkage 未确认。离线168项 schema纯测、17源及非 schema body反向核对、既有 suite / harmless前检证明工具准备门槛，不替代现场采证；PS5上半u64 JSON被转为Decimal时保持保守拒绝，未放宽成浮点 coercion。

首自然 proof 被接受后，candidate 实际启动，schema2 Ready有效；F1 UI进程实际启动，但 Sky 未返回 Nextfo窗口，Root未伪造或发送 OBSERVED。
不可变首错为 hint_deadline / await_root_ui / line207；host与launcher均exit1。主代理另核实 supervisor所有owned已退出、parent终态receipt存在且exit1、helper_started=false；launcher streams_ok=true、stdout / stderr各0，外层 launcher_unconfirmed / supervisor_owned / line101不覆盖底层首错。
没有 helper请求 corpus、没有 selected leaf样本或 observed-final，未调用 observer或leaf算术；不把这解释成 UI后台没有任何状态轮询。
现场是否见到 Promises的异步事实答复仍 pending / unknown，不能替代本次 Root observation门槛。窗口未获观察的原因未确认，不归因产品、Sky或沙箱。

01:52:36.2218715，Root核对唯一自有UI的路径 / 创建身份 / F1 hash并持有handle后，仅终止该UI一次并确认真实退出；没有碰其他进程。这是失败后的安全清理，不记为成功UI关闭或 CLOSED握手。
parent cleanup_failed=true 与 secondary safety_observe / line94保留；没有用后续恢复成功清除它们。

## 两次自然 SYSTEM 回调与安全退役

| 回调 | entry → end UTC | success | safe_recovered | restored_original | SCM fallback | DNS compensation |
| --- | --- | --- | --- | --- | --- | --- |
| 首次 | 01:48:36.235079 → 01:48:51.0116454 | true | true | false | false | false |
| 第二次 | 01:59:03.2334544 → 01:59:16.5954797 | false | true | true | true | false |

第二次仅安全恢复通过，不能写成两个成功 measurement proof或无 fallback正常 S运行。
初次独立 verifier exit1仅因精确任务仍存在，其余完整基线通过、native / unknown owners均0。随后单独 RetireIfSafe exit0；最终 **02:01:42.00788** receipt SHA256 `5E6635CBE353E42A3B7B68F5A0226D99A0F25C3CBBC0498F2F16D4B076BC9E99`。
该结果 system_changes=true，仅指精确任务退役；不冒称额外一次无修改终核。原04D服务已恢复为新实例，F1 / clash35FB / WintunE5DA与服务配置匹配，guard clean / CurrentIdleNoPending、同 NIC DHCP / 全表路由 / github.com:443均通过，task absent、12类资源及native / unknown owners均0。
所有现场actor已终态，主代理接受安全闭合；本次 S采证仍失败。

## 一次有限 1175 恢复与后续边界

publisher为565次logical publication、native1175一次、complete=true / gap=false / overflow=false、cap16。
logical4 attempt1在01:38:44.4764363记录精确1175，before / wake的 known / names / temp / destination校验均true，reinitiation elapsed=93.747ms，attempt2 resolved；主代理实际PS5 validator通过。
只证明新逻辑发布合同的这一次自然分支，不是同步native调用100ms完成 / 取消保证；locker仍未知，旧fatal案例不倒改。早先PS7日期自动类型转换造成的分析器校验差异另存，原记录未改，不计作publisher失败。

本轮未取得native leaf成本或性能 / 根因证据；原[122 Ok / 78 ReadTimeout](rust-hardening-d-real-overlap.md)与[六次4 Ok / 2 ReadTimeout](rust-hardening-d-client-phases-live.md)的可用性拒绝保持，不以工具准备或安全清理洗掉。
本 PR仅报告与计划链接 / 基线更新，进行相关链接 / 隐私 / diff / fmt检查，不改产品、规格、依赖或任何冻结资产，不重测 / 扩大查询。缺失证据保留unknown；下一步由Root另审，不在本阶段新增实现或现场。
完整 UI / 真实UAC取消 / 订阅keep-old隔离 / 控制交错 / 网络变化 / IPv6 / 硬件与分发许可证等既有门槛不变；D pending，E / F仍等待。主代理审核最终head、Windows / Ubuntu CI全绿后才可pin合并。


## 独立后继案例：outside-host 晚观察（2026-11-30 UTC）

以下是独立失败案例，不重写上述未获窗口观察的记录。本节文档基线 main `1516c9fdaceab12f9c75b10c856945910809e969`；与实际构建源码01a46d7之间仅两份文档有差异，candidate / helper仍复用上述实际01a来源、manifest E3及冻结17源字节，未重标产物来源或修改预算。
唯一已知调用差异是普通UIhost也在沙箱外执行；这不等于Windows提权，不证明它解释或修复了前次窗口问题。原60s UI hint / 120s capture / 2s client与helper_done30s保持。

UI实际启动于 **03:17:45.497821**，Root到 **03:20:13** 才收到buffered UI_LAUNCHED cue；随后一次实际Sky截图看到了真实Pipe模式的 **Step::Promise / 承诺与非承诺**。这是晚观察，不是无窗，也不是在时限内通过。调度 / cue交付原因未知，不归因产品、Sky、沙箱或时钟。
不可变首错为 **03:18:45.3768545，hint_deadline / await_root_ui / line207**。Root没有发送OBSERVED或CLOSED；helper未触达，没有请求corpus、selected native leaf样本或observer算术。不据缺样本声称实际native调用为零。
Root验证唯一自有UI的路径 / 创建身份 / F1 hash并持有handle后，仅终止该UI一次，**03:23:14.6345652**确认真实退出；不是成功UI关闭握手，也没有终止服务 / helper / watchdog owner。

parent仍保留 `cleanup_failed=true`，secondary为 **03:27:54.6682085，safety_observe / HResult -2146233087 / line94**；persistence_gap=false，parent receipt内exact_task_removed=false。不能用后续独立清理倒改这些失败。
公共进度accepted_proofs=2仅记录接受计数，不据此宣称两个干净成功measurement proof或推断未读取的callback / fallback细节。现有自然恢复后，Root独立verifier仅因精确任务仍存在而exit1，其余安全基线通过、native / unknown owners均0。
随后独立精确安全退役于 **03:29:39** 完成，最终receipt SHA256 `2F9AC5DB83E5D41B1350579CB95AE71F8A6D3845D62235F3304FCF0628A37631`：safety_cleanup_success=true、measurement_accepted=false、exact_task_absent=true、retired_safety_only=true、无secondary；guard clean / CurrentIdleNoPending、同NIC DHCP / 全表路由 / 网络、原04D服务运行与配置及四安装hash均通过，12类资源和native / unknown owners均0。安全退休与parent清理失败分列，整个S2测量仍失败。

本次publisher为558次logical publication、native1175=0、complete=true / gap=false / overflow=false；不声称覆盖1175恢复分支。所有旧失败、[原78次Timeout](rust-hardening-d-real-overlap.md)及[后续2次Timeout](rust-hardening-d-client-phases-live.md)的可用性拒绝保持。
下一步仅主审活工具内真实cue→只读Sky唯一窗口截图→交还Root视觉确认→独立ACK的最小调度方案；不自动ACK、不改变时限或协议、不启动新case，不能保证消除buffering或工具延迟。D pending、E / F等待，其他UI / 订阅 / 网络 / 硬件 / 许可证门槛不变。
