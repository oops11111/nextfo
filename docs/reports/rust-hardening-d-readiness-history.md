# D：TUN readiness 历史摘要与 helper 错误分类

日期：2026-11-29。依赖：#51 final a3ed9388a1ae8bba8ebf553ef15db0f97eea46ab，run 46209645776 Windows 141180250649 / Ubuntu 141180250362 双绿，pin squash 为 main cf03118c782ee8a295435348b2bb44df87ad8c5e。D / M6 尚未通过，M4 / M5 后续真实组未开始，E / F pending。

## 新现场证据与收尾

主代理审查后，经操作员本轮 UAC 安装 CLI-only UDP 预留修复，UI / clash 未更换。首个有限 M3 样本（UTC 01:14:34）失败后停止，没有执行 sample2：

- guardian exit 1 / dataplane_start；固定 readiness reason=timeout、probes=6、elapsed_ms=15028、helper=io_failure、late=true、最新四布尔全 unknown，stdout 0 / stderr 224 字节。
- 这次明确证明生产 TUN readiness 阶段到期；**不能证明四个实际条件为 false**，更不能从 unknown 还原前五次 probe。最后一次 helper 结果不可用已覆盖先前事实。
- recovery.success=false / graceful_exit=false，但 safe_recovered=true：守卫解除、DHCP 无补偿、路由回基线、资源 0、网络正常。独立原 receipt 留本地 m3-udp-reservation-first-failure.json。
- UTC 01:17:04，主代理经 UAC 只移除该精确任务，实时 guard / DHCP / route / network 全 true，Nextfo child / guardian / adapter / watchdog 四计数均 0；目录 / 备份保留。

没有在本 PR 代码验证中安装产物、真实重连或扩大现场范围。

## 一次预定的 native 只读合同对照

经批准以非 sandbox、非提权 Medium token，通过 production windows_helper.run 和完全相同 PS_UTF8 / ps_args 运行三个预定脚本；没有 connect / guard / 配置更改，也未输出任何原文或地址。统计仅留本地 readiness-json-contract-result.jsonl。

| case | 耗时 / 状态 | 合同结果 |
| --- | --- | --- |
| 固定四 bool JSON | 415ms / exit 0，stdout 68 / stderr 0 | UTF-8 valid，无 BOM，serde snapshot parse 成功，四 false |
| production readiness 脚本，无 TUN 基线 | 2036ms / exit 0，stdout 68 / stderr 0 | UTF-8 valid，无 BOM，serde parse 成功，四 false |
| 物理网卡可用性只读 | 1800ms / exit 0，stdout 32 / stderr 0 | query / hardware 均 true，避免把一般查询权限失败当成无 TUN |

现 preflight 的 decode_console → trim → serde 及 route receipt 的直接 from_slice 未发现 stripBOM，静态四字段 camelCase / bool 也一致。此数据否定本 Medium / 无 TUN 环境必现 BOM 或 JSON 契约错误，**不能外推先前 HighIL / 有 TUN 时的情况**。约两秒 helper 成本是观测事实，不能据此认定前五次慢或 partial，也不构成增大 timeout 的依据。

## 最小诊断变更

windows_helper 原 failure 统一 io::Error::other，连 context Deadline 和单 helper deadline 都为 Other，因而旧 io_failure 不能代表独立 OS I/O 故障。现在只把已知 context Deadline / helper deadline 映射 TimedOut，Cancelled 映射 Interrupted；固定消息完全不变，其余原 Other 分类不变，无自动重试。

readiness 私有进度只增加六类饱和计数，以及最后一次可解析 snapshot 的明确 Recorded 副本：采样 probe index、阶段 elapsed、当前 age、该次 late 与四布尔。最新 probe 失败后最新四布尔仍 unknown；Recorded 仅历史说明，不贴成当前健康，不参与 current_ready。该方法只是最新 payload 四布尔谓词；完整准入仍由生产调用路径原有 deadline / child 前后检查保证，迟到全 true 仍拒绝。

保留原 production 15 秒绝对期限、setup aggregate 预算、ready 四条件、child checks、fail-closed、cleanup owner。没有新依赖、公共 API、管道字段、线程或持久 journal；非 deadline 的一般 helper I/O 失败仍沿用原固定 cannot inspect Nextfo TUN readiness 消息。

## 固定文本格式约定

这是错误文本 evidence_version=2，**不是 Nextfo 管道 protocol v2 的改版**，旧 Status / Check wire 不变。格式按如下顺序，以分号加空格分隔；字段值全部由固定 enum / bool / 饱和整数构成，无原输出片段：

```
Nextfo TUN readiness <timeout|cancelled>; probes=<u32>; elapsed_ms=<duration_ms>; helper=<not_run|snapshot|exit_failure|invalid_output|timeout|cancelled|io_failure>; late=<bool>; up=<flag>; address=<flag>; lower_route=<flag>; upper_route=<flag>; evidence_version=2; count_snapshot=<u32>; count_exit_failure=<u32>; count_invalid_output=<u32>; count_timeout=<u32>; count_cancelled=<u32>; count_io_failure=<u32>; recorded=<recorded|none>; recorded_probe=<u32|unknown>; recorded_elapsed_ms=<duration_ms|unknown>; recorded_age_ms=<duration_ms|unknown>; recorded_late=<flag>; recorded_up=<flag>; recorded_address=<flag>; recorded_lower_route=<flag>; recorded_upper_route=<flag>; physical DNS was not changed
```

flag 仅 true / false / unknown；bool 仅 true / false。probes / 六计数上限 u32::MAX，饱和不回绕。duration_ms 来自 Duration.as_millis 的非负十进制；age 来自 saturating_sub 后取毫秒，因亚毫秒舍入不要求打印整数恰好满足 age=elapsed−recorded_elapsed。recorded=none 时其八个关联字段全 unknown；有记录时仍仅 Recorded。late 表示该 helper 返回时绝对期限已到，不把之后 child check 的取消当成该 helper late。

当前本地 guardian 是 512 字节行上限 / 旧九字段 parser，不能用于新格式采样。未来 collector 必须单独升级为有界完整行（完整测试上界 1024 字节，含 CLI 包装 / 换行可取 2048）+严格 version2 顺序 / 数字 / enum 验证；过长、未知版本或不合法值报固定 unconfirmed，禁止截片段凑匹配。当前不改 / 部署现场 collector。纯测试用最大计数与 Duration::MAX 验证未包装正文不超 1024，仍不声称任意日志行都受此上限。

## 验证与验收边界

- 新四项 history fake 组：valid partial→invalid→deadline 保 Recorded / 最新 unknown；all invalid 无历史；late ready 不接受；Interrupted 独立计数；Recorded 全 true 不能让最新失败谓词成功；六计数 / probe 饱和及固定格式上界 / 隐私。
- helper 纯映射回归检查 TimedOut / Interrupted / Other 与原固定 message。既有 explicit native_helper_lifecycle 仅启动隔离合成子进程，真实 timeout / cancel ErrKind 断言通过，完整 1 项用时 1.87s；该 native fixture 没有系统 helper / 真实 sidecar / 网络 / 服务动作。
- dataplane lib 106 默认通过 / 10 ignored，四项既有 profile ACL fixture 因 sandbox icacls code5 失败，精确 unsandbox 补跑通过，合计 110 passed / 10 ignored；service lib 263 默认通过 / 17 ignored，既有 temp logdir ACL fixture code5 单项补跑通过，合计 264 passed / 17 ignored。UI 94、CLI bins 26、workspace fmt / clippy all-targets -D warnings / build 均通过。未跑 CLI help 生产管道集成；CI 双绿后由主代理 pin / review / merge。

这是观测与分类修复，不是已证明的 TUN 时序行为修复。新数据仍需主代理按有限下一组评估；不能靠重复采样、增大期限、接受历史 ready 或绕过 D 来宣布通过。
