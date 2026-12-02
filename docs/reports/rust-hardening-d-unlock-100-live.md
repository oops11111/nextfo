# D：含PR100候选UI确认解除的有限报告（2026-12-02）

本文整理操作员提供的独立代理报告；原文SHA-256为`6D0A1354899353019EBAFCFFD56E26D3C0C144AC79A3CCD480BEB7D6AC1F27C2`，私有原件保留。原报告未附完整证据；后续Root只读核对了下述受限观察日志，但未审截图或完整安全receipt。以下区分**独立代理报告证据**与日志复核，不伪造RootObserved或Root完整安全验收。**时间表为原报告明确的本地UTC+8**，不与时区未明的[旧F1首次运行报告](rust-hardening-d-acceptance-2026-12-02.md)拼接。

## 来源与固定组合

| 角色 | 报告中的产物 / 来源 |
| --- | --- |
| UI-A | main `4a3585f`，包含PR100 / `03b2c8d5`；现场dev构建，`%WORKSPACE%/target/debug/nextfo-ui.exe`，32,762,880 B，SHA-256 `75C6EA5D81292955E3DC43F1B9959D2CC936B984FC7E0592BC9F237D46D10723` |
| 相邻CLI / helper-A | 同目录`nextfo-cli.exe`，7,792,640 B，SHA-256 `611586F25076AE316892DE3FBC8EC63C6C1D3EF86E038AAB3507E35F03B007CE`；报告称cargo up-to-date且相关源码自`8fe0a33`无diff |
| 服务S-A | `%INSTALLDIR%`原04D / source `425c7b0b`，摘要前缀`04D69AA9`，Running；未替换 |
| 旧UI / 非本组候选 | F1 / source b8，不含PR100；其旧普通请求权限拒绝不能归因本候选runas失败 |

报告称四个关键UI源blob与HEAD相同、普通UI未整体提权、安装目录及服务未更新。这里保留来源陈述，不冒称已独立复核完整构建artifact / 当前安装状态；75C6不与其他E8或libtest候选重标同一产物。

源码路径：PR100的production PipeBackend固定调用同目录CLI，`guard unlock --i-understand --via-service`，ShellExecuteExW / runas，失败无ordinary pipe fallback。这是源码依据，**不是helper实采完整命令行或令牌证据**。dev控制台 / 子系统行为也不能代表release产物。

## 三次尝试与恢复界限

| 本地UTC+8 | 原报告事件 / 判定边界 |
| --- | --- |
| 16:16:46 → 16:25:40 | 尝试一阻断后，定时恢复先介入；确认解除效果未证实，记录保留，不作废 / 不计通过 |
| 16:27:52 → 16:38:00 | 尝试二再次被定时恢复先介入；同样未证实，不由第三次结果洗掉 |
| 16:39:00 | 报告rearm显示start=16:48:59、next=16:48:48；未附原始调度字段 / proof，不能独立认证余量 |
| 16:40:36–38 | 管理员shell派生阻断CLI-B；报告守卫安装、UI为Kept / Blocked。仅无会话合成`<EGRESS>` guard组，不是Connect真实保护会话 |
| 16:40:53 | 采样记录helper-A的父进程为UI-A，路径为其相邻CLI；不是上一行管理员shell的CLI-B。角色关联保留，原PID不公示 |
| 16:40:54 | 报告守卫off、UI转Unprotected；旧watchdog proof仍停16:38，计划触发尚未发生 |
| 16:41:24 / 16:42:12 | 报告Idle / clean / service ok、Unprotected截图及配置聚合摘要复核；状态部分另有下述Root日志复核，截图 / 配置仍仅报告陈述 |

### Root只读日志复核及限制

既有12行观察日志SHA-256为`F28C7041A5171578F504B1561826C24A03C34F9FD9923001210A189111425360`；观察器源码用`time.gmtime()`写UTC的HH:mm:ss。08:40:53记录workspace CLI helper-A / 父UI-A关联，08:40:54记录guard off、Idle、UI Unprotected / revision18及状态读取rc0，08:41:24再次读取同类状态rc0，与上表UTC+8对应。

日志还记录**08:41:21状态读取rc1，guard / session / UI字段为空**；原因未知，保留为只读观察失败，不称观察器全绿，也不猜pipe原因。它不抹去此前有限解除证据。上述rc是观察器状态命令返回值，**不是helper-A的ExitStatus**。

日志没有cleanup_pending、helper token、完整命令行或helper ExitStatus。可见watchdog proof只有token / success / time字段，没有network字段；Root未独立验证该proof的完整作用，不能借它认证整组恢复 / 网络通过。原始日志不入库、不改写。

## 有限结论与未测项

在报告的**UI75C6 + 相邻CLI611 + 原服务04D**组合下，第三次尝试支持确认解除的有限成功：UI-A派生相邻helper-A、守卫解除、随后UI为Unprotected，时序早于报告的救援触发。前两次恢复介入仍是未证实尝试；不声称整个D或完整生产首次运行通过。

- helper实际token未采到，不能从成功反推其令牌；完整CommandLine及**实际ExitStatus均未实采**。源码Ok(0) / Unknown映射与状态变化可支持路径解释，不可改写成独立helper exit0。
- 报告1 s状态 / 100 ms进程扫描不是精确Kernel时间或完整进程追踪；父子关联、创建时刻及状态跃迁只保留其有限采样粒度。
- 该时点CLI输出不含pending；Idle和service check clean不替代同时间Diagnose的`cleanup_pending=false`，因此该项缺测。
- Root只读复核范围限上述日志，未审原始截图 / 完整receipt；不制造RootObserved、真人Yes/No或“token已确认”。静默提升环境不验证真实UAC No，也不支持UAC设置与旧F1失败的因果判断。

## 报告的安全收尾

报告16:41–16:42后守卫off、DHCP、GitHub443可达、无TUN、UI经tray Exit正常退出、sidecar零、服务仍Running；管理员删除恢复任务。**正常tray退出仅为本候选的独立代理报告陈述**，不洗其他候选180 s forced能力预检失败，也不代替后续真实owner句柄终态证据。

配置pre2 / post2聚合摘要被报告为相同、两项ACL检查ok。缺比较范围与原始记录，不能认证全部真实配置 / 权限未变或Root完整原始基线通过。报告称Clash Verge / ICS未触碰；本次文档整理不复查机器或执行恢复。

本项接受范围仅上述组合的**报告有限确认解除**，不覆盖release、新服务、真实会话、真实UAC拒绝或完整UI业务流程。其他既有[Root有限Submit证据](rust-hardening-d-ui-confirmation-live.md#2026-12-01own-window确认解除submit有限验收)独立保留；[D整体](rust-hardening-d-acceptance-index.md)仍pending，E / F等待。
