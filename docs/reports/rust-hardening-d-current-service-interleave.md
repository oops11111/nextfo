# D：当前默认服务控制交错失败与独立安全收尾

文档基线 main `cd58ae18e9ab685a7b520cf8be9df1b214323209`；时间为 **2026-11-30 UTC**。本轮两个业务调用均返回预期 typed Ok，但客户端区间无交集，**当前服务有限交错组失败**。独立安全收尾已通过；measurement / functional未通过，D pending，E / F等待。此前[原服务有限交错](rust-hardening-d-control-interleave-live.md)与[手工入口](rust-hardening-d-control-interleave-entry.md)的范围不变。

## 来源与准备

候选CLI / 服务实际clean default构建来源为上述cd58，SHA256 `ADB346B60D9DE8F944786D71388534AE5CD374F24A0EC65C05A18094F780C25B` / 3565056B；manifest `C557DAD5E2A9640B52CCF210D8C8D8B5E6853EBED32C6B95BB1BD4235D7E5A5F`，Root review `BFE297E6B272AB97D544FA639281B397F933FEA1537C63D96878BDD2249A6852`核对242 tracked inputs、toolchain、default features / 空flags及产物副本。用户对本轮临时替换与测试作出当场同意；原04D回滚服务来源仍为 `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`。

两个worker沿用实际来源 `f5c7ff0f57950a82501af64d9047f77ac9ab0d85` 的例程，SHA256 `A8ED333143000C5A8C58001555989034556362083EB1AB74E0B84BC5F7539B49`，不重标为cd58构建。F1 / Clash / Wintun未替换，tokenE259历史build linkage仍unknown。

冻结包 `3248AC352834EB4B007F926B67054E240711DBA73DB00F959ADA52E6CE36C26F`含17源、9个whole-byte依赖及5资产；初始7BE源候选未运行。唯一纯测试累计46断言（中间28不累加）/ WinPS5 exit0，32个源、资产与元数据文件前后相同；receipt `286AA8EB6D339F0C9970672C29AD02C5A632A98F441F6F4F6663D1E990DA61E5`。独立harmless preflight通过，receipt `962EA98E7D2AD2DCE5EB6E0D8DB8A82E97CE2BC569A09BD47632597DF2745791`；这些不代替native证明。

## 唯一实际pair：业务Ok，交错不接受

先完成第一自然proof，再按原420s copy / 360s GO余量临时运行候选服务，普通Status与提权 acknowledged Unlock各一次，无重放。两个worker均typed Ok、outcome_unknown=false、exit0、实际owner退出且streams完整；Status仍为原2s逻辑deadline，Unlock为原business预算。

同频10MHz QPC记录：Status **0.5606191s**，Unlock **0.5469015s**；Unlock起点比Status起点晚 **2.4302250s**，比Status结束晚 **1.8696059s**，严格交集不存在。这些是whole production call_pipe区间，不是服务端并行或native leaf耗时。parent首错 `run_control_interleave / interleave_not_accepted / line64`，success=false、data_complete=true、candidate_started / stopped=true；不能以两个Ok替代交错通过。

源码中，public commonGO可见后，parent经Assert-CsControlCurrent继续服务配置 / hash / native identity复核，包含至少7次CIM查询、两次Get-Service及依赖读取，再发送Unlock GO；ordinary Status路径没有这段新增服务复核。旧20FE的同位置只有abort / current control / clock检查。**不对称复核延迟只是一个原因假设**：没有逐段计时或GO发布 / 写入QPC，不能将观察到的差值归给某个检查，也不能宣称服务根因或据此修改预算。

Root固定只读metadata observer仅取得绑定后的脱敏投影、实际child exit0，未发守卫或服务控制；本报告仅使用Root脱敏汇总及源码，不额外读取protected、用户配置或原始日志。

## 回调恢复与独立安全验收

第一自然SYSTEM proof **13:55:52.2332396–13:56:06.7927077** success / safe=true、无fallback。第二 **14:06:19.2343193–14:06:37.7409097** success=false、safeRecovered=true、SCM fallback=true，由callback恢复原服务；不是两个干净成功proof。

parent cleanup_failed=true，secondary为 `safety_observe / runtime / HResult -2146233087 / line94`；normal_unlock=false、final_unlock=true、task_removed=false。其本地rollback=not_needed、restored_original_new_instance=false保留，不能用回调结果改写parent变量。supervisor / parent / launcher全部实际终态exit1，owner已退出，launcher streams正常、stdout / stderr为0、无gap / secondary。

独立frozen verify实际exit0，receipt `61290AB9B504CAD207711E47093615454DA4F0A868B4C10C14CA20351849F8D1`于 **14:08:05.3674213**记录safety_cleanup_success / success=true；measurement_complete / measurement_accepted / functional / two_natural_valid均false。**14:08:05.3514003**快照确认原04D / F1 / Clash / Wintun hash、服务配置、guard Clean / IdleNoPending、同NIC DHCP、全表routes及网络可达。原服务已恢复为新实例，区别于先前实例；旧12类资源和新worker matching / foreign / unknown全零，task absent、matching safety proof=true、native / unknown零、secondary空。retired_safety_only / system_changes=true仅为精确本任务退役。

Root最终有限验收receipt `920DAEA1D81CCFB2EDFAA3F92183B7A0CA9D7FB119C1544FD417A03A411274D1`明确functional=false、safety=true、wholeD=false；32个冻结文件后复哈希仍全部相同。本轮只接受独立安全闭合，保留测量失败与parent清理失败。[原78+2Timeout及后续失败](rust-hardening-d-real-overlap.md)、[UAC关闭环境取消缺口](rust-hardening-d-uac-cancel-live.md)均不变，不宣称当前服务交错、UI currentness、ReadSnapshot或整体D通过。本checkpoint不启动后继实现或现场，不重跑筛绿，不改预算、API或产品方向；D pending，E / F等待。
