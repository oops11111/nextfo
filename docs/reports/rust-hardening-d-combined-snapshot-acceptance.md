# D：combined snapshot 只读100轮有限gate验收

时间为 **2026-11-30 UTC**，文档准备基线 main `da3b06219123b5bb87ba4cfe18a74be4266840ca`。本轮唯一fresh case的corpus、编排及独立安全门槛通过，仅接受真实UI与两个CLI-helper只读100轮有限组；**D仍pending，E / F等待**。

## 来源与观察合同

实际默认构建来源保持 main `622c9becd2dbd3f8cb7ba4569f3c13b2140bbe0e`，233项输入与toolchain前后一致，manifest SHA256 `B89549117DDBB2A1D5E08F09F4BF86A1826635504A4F782C81042F212F0E17E5`；不重标为文档main。新包27E8的20脚本 / 8资产与已审CA45逐字节相同，事后复哈希也匹配；变更是已审Root关闭调度，未改产品、预算或测量工作量。临时CLI2D855、workspace UIAA8A、helperE5A16沿用实际fresh构建，安装F1未改；tokenE259历史build linkage仍unknown。

Root前实际中文Promise截图于06:33:58.697结束，独立视觉确认后，ACK child UTC为06:34:14.5786997。后Promise截图于06:37:04.690结束；Root随后一次显式发送OBSERVED_AFTER及TERMINATE_OWNED_UI两个已决定的意图，ACK child UTC为06:37:22.9913061。host仍依序核phase / actors / path / hash / creation，单次精确终止所属UI并等待真实exit，返回OWNED_UI_EXITED；Root此后另一次独立CLOSED，未预排CLOSED或自动视觉ACK。

host于06:37:42.9710637 exit0，launch一次、observed / closed=true、first failure=null、secondary0、gap=false。post观察 / ACK / 终止 / 真实退出 / CLOSED在原共享60s内完成。不是tray Exit、完整首次运行或控制按钮验收。UI真实Pipe生产worker与两个逻辑视图持续运行，实际poll cycle未测；两个OS helper各100次Status、原绝对2s与完成后至少100ms冷却不变。

Root observation trace SHA256 `188A9DE8A6811AF6D005FC4A63EBF2A7D0084C70BB031E375ED96144B1FBFE2D`汇总实际工具输出并绑定本轮来源，不是编排代码逐字节执行见证。

## 独立算术与case结果

Root新checker的8个fixture通过，算术函数与前checker相同，仅更新本轮来源hash及成功gate；唯一实际重算通过。checker SHA256 `7E057E8C0641559EFD7AE423D53E944633B090D5F953BC7CDFCEF07EB453EA73`；独立结果SHA256 `284B1F6FE587278DE09F0CF4B76FD0F30ABDD37347ABC6FF64C03094F655B8F3`，原corpus SHA256 `ACAFACE04C90641AF58FE2EE7FE4EBA35FD6229423D0D15BBE6BA1FBB40791C5`。

| 固定指标 | 本轮结果 |
| --- | --- |
| paired / strict / certified | 100 / 100 / 100 |
| 分类 | 200Ok，其余0 |
| ambiguous / unknown | 0 / 0 |
| frequency / 最小实际冷却 | 10MHz / 1001496 ticks（100.1496ms） |
| A p50 / p95 / max | 1501.414 / 1538.856 / 1552.948ms |
| B p50 / p95 / max | 999.514 / 1532.084 / 1557.067ms |
| 严格交集 p50 / p95 / max | 978.561 / 999.483 / 1011.700ms |

数据完整、coverage及all200Ok分别经验证；本轮case的measurement / availability / functional也通过。whole-call时长不是native leaf成本或总体性能保证，不据此扩展为控制交错、所有执行模型或整体D验收。

## 两自然恢复门槛与独立清理

两次实际SYSTEM自然回调入口 / 结束为06:33:08.2316145–06:33:22.991795、06:43:37.237690–06:43:52.1989343；均not early / success / safeRecovered，SCM fallback=false、DNS compensated=false，held owner真实退出、native / unknown0。parent正常停止candidate并恢复原04D后等待第二proof，再精确移除task。

runtime-result于06:44:13.2955696记录complete、success / functional / measurement / availability=true，first failure=null、secondary空、cleanup_failed=false、gap=false、task removed=true；supervisor全部owners退出，launcher exit0。没有遗留临时actor。

独立冻结verifier于 **06:44:53.1699595** exit0，receipt SHA256 `17C1E829B7384449E8D0611F826B984748190039743E98AAEED678326E1B9CE4`：success / safety / measurement / coverage / availability / functional / two_natural_proofs_valid均true，task absent、native / unknown0、12类资源0，system_changes=false、secondary空。原04D以恢复后的新实例Running；F1 / clash35FB / WintunE5DA与服务配置、IdleClean / CurrentIdleNoPending、同NIC DHCP / 全路由 / github443均通过。

此前[关闭确认超窗及独立收尾](rust-hardening-d-combined-snapshot-live.md)的case保持失败，包括parent cleanup与即时退役确认缺口；更早[122Ok / 78Timeout](rust-hardening-d-real-overlap.md)及六次诊断的两次Timeout不改。本轮是有已审Root调度更正的fresh唯一case，不是重复筛绿。报告整理仅使用Root脱敏摘要与既有工作区来源证据，不读取原始corpus、配置、日志或protected数据。后续D剩余组仍须独立Plan、审查及现场门槛，本checkpoint不启动新操作。
