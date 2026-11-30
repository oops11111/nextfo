# D：原服务与新客户端的有限控制 / 只读交错

文档基线 main `f5c7ff0f57950a82501af64d9047f77ac9ab0d85`；时间为 **2026-11-30 UTC**。本轮接受一个有限的原服务客户端交错组及独立安全收尾，**不是最新服务native验收或整体D通过；D pending，E / F等待**。[手工入口](rust-hardening-d-control-interleave-entry.md)由[PR89](https://github.com/oops11111/nextfo/pull/89)合并；旧[只读100轮](rust-hardening-d-combined-snapshot-acceptance.md)、原78+2Timeout及其他失败的范围不变。

## 来源与离线准备

实际服务 / 原CLI保持04D，产品来源 `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`；新手工客户端例程实际构建来源为上述f5c。默认features、fresh target构建目标只指定该example，SHA256 `A8ED333143000C5A8C58001555989034556362083EB1AB74E0B84BC5F7539B49` / 553472B；manifest `1B212D47B9D1F33F3FF38F329E722801D3BB02B3B4F05022ADF36A01445FE91A`及Root review `D99E5CDAFF2E016B9AA72BFE784B427BADE00269C2E382AB9C2BF6D5A2D97216`核对241 tracked inputs前后 / 当前一致、toolchain与实际default fingerprints / 空rustflags、两副本hash / length相等。

首次构建前置gate因未知环境key拒绝、未启动compiler，原证据 `0C145ABD41266E3175E3C4745AE4353251789287299A316DF7A2949CE4FD9BC7`保留；首次parent exit未保留，不补造。Root随后仅在fresh invocation的进程环境清除CARGO_NET_OFFLINE，全局不改；相同recipe的 `--frozen`仍禁止联网构建。raw manifest的WinPS5数组wrapper未改，Root直接fingerprint规范化复核是依据。原tokenE259历史build linkage仍unknown。

冻结profile20FE保留16源、9个whole-byte依赖、原state完整前缀及资产副本。源审纠正了pending apply / role全部实际退出后才final unlock、catch在安全proof等待前完成独立解除 / 排空、PRE-GO及实际GO写前fresh360s、单CR严格解析和PowerShell自动变量冲突；正常功能路径还必须在本次阻断后的直接救援或第二callback介入之前确认Unlock后的Clean / Idle。唯一授权纯run实际28断言 / exit0，共26个源与元数据文件前后哈希一致、stderr0；receipt `806F1C1BB12BD006DD6A7D9AE207CC2C1CFE73A7DA2D720E9D4D0387B701A5C6`。这些managed-fake / AST检查不代替native证明，harmless preflight另行通过。既有generic Capture-Owned仍保留其历史ReadToEndAsync行为，不能把新role的固定块排空上限泛称为所有历史捕获路径的精确内存上限。

## 唯一实际pair与救援前证据

第一自然proof完整通过后，第二arm保留原420 / 360s余量，再使用固定合成guard-only fixture。普通supervisor与提权parent分别持有一个真实Status / Unlock worker；固定角色HELLO、一个本地commonGO及各一次GO，不依赖Root外网往返、不自动重放。新worker临时受保护escrow及限定ACL不涉及安装目录或共享祖先权限扩张。原服务全程Running，安装04D / F1 / Clash / Wintun及配置未替换，无SCM Stop / Start。

两个客户端均为预期typed回复、exit0、owner实际退出、streams完整；Status保持原绝对2s，Unlock保持原business预算。相同10MHz QPC的whole-call区间：Status **1.0278673s**，Unlock **0.5509020s**，严格交集 **4967668 ticks = 0.4967668s**，大于一tick。它们包住production call_pipe的open / Hello / 请求回复，不是服务端并行、原生guard耗时或全部前置间隔都是queue的证明。

**11:47:53.5901428**已取得受保护、绑定本次GO / invocation的pre-rescue快照：guard Clean、Idle / 无pending、原服务同实例；在本次阻断后的直接救援或第二callback介入之前确认，不用救援后的Clean倒推Unlock生效。parent最终data_complete / success / functional / pre-rescue accepted、normal / final unlock均true，首错null、secondary空、cleanup_failed=false、gap=false、task_removed=true；receipt `622DAEB1ED99E81D840259C4AB41477F84C91B492F1BD42290CC029FEED7C1E2`。supervisor / parent / launcher全部实际终态exit0，临时owner退出且排空完成。publisher589 logical、自然1175为0、journal完整 / 无gap；不宣称本轮验证了1175恢复分支。

## 两自然proof与独立安全收尾

自然SYSTEM入口 / 结束分别为 **11:47:07.2335025–11:47:21.9121184**、**11:57:35.2329512–11:57:49.5954752**；均not_early、quiescent、success / safeRecovered，无SCM fallback或DNS compensation，held已退出、native / unknown零，新worker零。父正常精确退役，不把失败callback改为成功。

独立frozen verifier实际exit0，receipt `BB7242B6D99F5E3BC65408C8AD02C5047FF31347BB4CC753A161C2967D5474B2`于 **11:59:24.8104424**记录safety / measurement complete / accepted / functional / two natural proofs均true。11:59:22.2868267完整基线确认原文件hash / 服务配置、同原服务实例Running、guard Clean / CurrentIdleNoPending、同NIC DHCP、全表routes及网络可达；旧12类资源全零，另有新worker matching / foreign / unknown全零，task absent、secondary空、system_changes=false。

Root有限验收receipt `4422DEB870B351B586FF96F29EC34A8BC6A80EEEAD22D9D41EEB359C174E7A91`明确finiteOriginalServiceClientInterleave=true、latestServiceNative=false、wholeD=false。

## 版本边界及剩余项

源码425→f5c中，Unlock arm、client call_pipe / request_budget、CLI via_unlock及pipe serial serve body相同；standalone Status仍一次guard.status，f5c将相同结果映射提取为status_report。只有在相同状态及guard Result条件下，session / guard / guard_error / audit_degraded / ui / revision的映射可作条件源码等价说明；server新增timing hooks / handler完成后的显式core释放，ReadSnapshot / diagnose_capture另有新路径，不能称whole server等价。

本轮**原04D/425服务 + 新f5c客户端**不验收最新服务的native执行、combined snapshot / UI currentness、FIFO、性能或总体可靠性。旧1175失败、原Timeout、[UAC关闭环境的真实取消缺口](rust-hardening-d-uac-cancel-live.md)及订阅 / 隔离 / 网络变化等原D剩余项均保留。若要闭合最新服务交错证据，须另审fresh default build、已有可逆service-swap / restore及安装目录当场授权；本报告不启动后继实现或复测。报告只用Root脱敏结论和已审源码，未额外读取protected、配置、原始日志或现场数据。
