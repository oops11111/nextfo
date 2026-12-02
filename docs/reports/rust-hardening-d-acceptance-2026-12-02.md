# D：生产首次运行与剩余项的独立代理报告整理（2026-12-02）

本文整理操作员提供的独立验收代理报告。原文未附原始截图、完整日志或逐项receipt；以下“报告”是该代理的观察 / 核验陈述，不伪造RootObserved或Root独立完整安全验收。原文SHA-256为`9901272254ABA2A5BC300B504F2E9CC9CCA6C6AE0E14A5B079B507E63ACA4425`，私有原件保留。**本组时间未明确时区，按原文转录，不转换为UTC，也不与其他组拼接。** 本次整理不执行测试、修改产品或安装；D仍pending，E / F等待。

## 来源与范围

| 对象 | 原报告来源 |
| --- | --- |
| 工作区 | main `4a3585f`；报告称tracked clean，源码包含后续修复，不等于安装件 |
| 本组UI | `%INSTALLDIR%`的F1，source `b8`，SHA前缀`F1AB8807`，6,596,608 B；**不含PR100确认解除协调**，也不含PR104冷启动Connect修复 |
| 已装服务 | 原04D / source `425c7b0b`，CLI摘要前缀`04D69AA9`；报告称同一服务实例S-A持续Running，未替换 |
| 支持产物 | clash-rs摘要前缀`35FBE68D`；报告称wintun及Clash Verge未修改 |

本组不是后续[dev UI确认解除组](rust-hardening-d-unlock-100-live.md)。不把源码分支或`%WORKSPACE%/target/release`当成本组安装UI来源。

## 原D清单对应

| 项目 | 本报告支持的有限事实 | 未闭合边界 |
| --- | --- | --- |
| UI流程 / 确认解除 | 报告五步顺序、已有服务自动通过Guard、Skip None、真实连接及断开后Blocked；旧F1解除收到`forbidden_not_elevated_admin` | F1无PR100，不能归为新runas实现失败、helper未提权或UAC原因；没有本组完整确认解除通过 |
| 订阅 | 本组未执行订阅动作；复用[三GET / TEMP有限接受](rust-hardening-d-subscription-native-live.md)与离线失败保留 | 不升级为生产ACL、真实pipe身份、UI或传输失败覆盖 |
| 布局 | 复用[26视图有限接受](rust-hardening-d-fixed-window-layout.md)，本组未重跑 | 不是新增DPI或完整真实I/O证明 |
| 并发 / 控制交错 | 复用[只读100轮](rust-hardening-d-combined-snapshot-acceptance.md)与[GO交错](rust-hardening-d-go-admission-live.md) | 旧78+2超时不改，不代表长期性能 |
| 网络 / 服务环境 | 报告15:23–15:24第二物理接口上线，其时connected、守卫存在、出口检查匹配落地 | 没有实际换默认出口 / 断链证据；未提供出口检查或泄漏探测方法，**不能宣称换网无泄漏**；睡眠唤醒未覆盖，IPv6按报告环境N/A |
| 收尾 | 报告16:02–16:03守卫、网络、资源及任务清理 | 只是该代理的汇总核验，缺原始receipt，非Root完整安全接受 |

## 报告中的首次运行序列

1. 14:56已有服务应答，Guard自动进入后续步骤，未进行安装；承诺后进入文件导入页。报告称服务实例S-A未变。
2. 15:06实际系统picker取消后仍无文件名、继续禁用。结合源码取消分支支持“未发起Import”的解释，但**实际Import调用计数未测**，Idle / DNS未变本身不能证明零Import。
3. 15:12、15:38分别导入SS-AEAD与VLESS-Reality出口文件；报告UI显示文件 / 协议。15:13可选订阅页显示“可选 · 实验”；跳过加速，15:14摘要为None / 直连。
4. 15:21报告session connected、守卫存在、TUN Up、物理NIC的DNS发生会话设置，出口检查匹配落地；UI为Protected。connected / Protected仅说明对应状态，不独立证明隧道或公网端到端可用。
5. 15:25一次Disconnect点击后未观察到预期变化，原因未知；随后报告点击生效，15:41显示Kept / Blocked。报告未附完整操作与恢复时序，不能以事后页面补齐每次控制的救援前闭环。
6. 旧F1确认解除显示`forbidden_not_elevated_admin`，后由SYSTEM恢复任务解除。F1走旧普通请求路径，**不能称它执行了新PR100的runas后失败**。真实UAC No未发生；静默提升策略不构成因果归因。

## 恢复与安全：与功能分列

原报告列出的即时恢复触发为14:58:19、15:00:23、15:14:09、15:16:01；自然十分钟触发为15:10:30（空闲）、15:29:29（连接 / 阻断）、15:45:28（阻断）及16:00:39（报告称不可达落地会话）。原文还记录16:00:31布防时显示next=16:00:00；缺原始调度记录，不能据此证明有效未来余量或精确自然时序。普通权限操作被拒绝的记录不证明后续准入。此处转录不替代Root对proof / nonce / Task / 实际owner的验证。

16:02–16:03汇总报告守卫off / check clean、DHCP、原会话路由撤除、GitHub443可达、TUN / UI / sidecar零、服务Running、恢复任务不存在。`Idle`不是`cleanup_pending=false`；缺同时点Diagnose，不能补写无pending。

配置汇总摘要被报告为前后一致，另有两项ACL检查ok；但未附快照范围、ACL比较规则或Root原始核验，**不能推出全部真实配置 / AOG ACL完整未改**。原报告还明确全局UI metadata导入时间字段发生变化；不是原profile字节完全保持。未公布原始Meta值、SID、地址或描述符。

## 结论

保留这些新增的**独立代理报告有限证据**：已有服务下的生产五步路径、picker取消观察、Skip None、连接及Kept页面。旧F1权限拒绝属于该旧版本观察，不重判已接受的PR100协调路径；后续候选组另列，不能洗本组的恢复介入或观察缺口。

完整生产constructor / 首次运行 / 正常tray Exit、其余阻断原因与安全保留闭环仍须按[D索引](rust-hardening-d-acceptance-index.md)收口；真实UAC No、网络切换及硬件适用性缺口保持。没有新安装许可、没有本轮现场动作，也不宣称D完成。
