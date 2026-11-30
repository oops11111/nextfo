# D：GO准入修正后的当前服务有限交错验收

文档基线 main `f5deb87ecafdc34fc65e7ecf1a53bf4886e3350c`；时间均为 **2026-11-30 UTC**。本轮接受一个**当前默认服务的有限客户端控制 / 只读交错组**及独立安全收尾，不代表FIFO、server parallelism、UI currentness或整体D。D pending，E / F等待。[上一轮无交集失败](rust-hardening-d-current-service-interleave.md)与其独立安全收尾保持不变。

## 来源和有限编排变更

实际candidate默认构建来源仍为 `cd58ae18e9ab685a7b520cf8be9df1b214323209`，CLI / 服务SHA256 `ADB346B60D9DE8F944786D71388534AE5CD374F24A0EC65C05A18094F780C25B` / 3565056B；manifest `C557DAD5E2A9640B52CCF210D8C8D8B5E6853EBED32C6B95BB1BD4235D7E5A5F`，Root build review `BFE297E6B272AB97D544FA639281B397F933FEA1537C63D96878BDD2249A6852`。worker实际构建来源 `f5c7ff0f57950a82501af64d9047f77ac9ab0d85`，SHA256 `A8ED333143000C5A8C58001555989034556362083EB1AB74E0B84BC5F7539B49`。preparation main才是上述f5deb；accepted242项input清单中241个非例外路径hash / length相同，cd58至f5deb仅两份文档变化，未重编或重标旧产物。原04D恢复来源425、tokenE259历史build linkage unknown均保留。

已审Plan SHA256 `B81A63D3D8CFAFABF42BE5B0043379750B6E53D7133D0EEFE44D7FACDC628656`；新冻结bundle `FBAFAD654E521DCD1B1EE6065488AB1F7C58D972C4BC53F8203C46620ABEF27F`仅修测量编排及必要metadata / 夹具。完整phase / 配置 / image / actual native owner及两worker身份校验前移到同一lease中、任一GO可见之前；publicGO之后仍核已持query handle、protected current invocation / source / bundle、abort、非逆行clock / fresh360及实际worker hash，避免重复服务CIM / config / re-hold。query owner先纳入local finally保护，Dispose-only，不作为等待持久服务退出的actor。

这是源码中post-publicGO不对称工作的位置修正，**不是已经测得的旧延迟根因或性能提升证明**。420copy / 360GO余量、Status绝对2s / Unlock原business预算、单pair、两自然10min及所有恢复门槛未改。用户对本轮临时替换和测试作出新的当场同意，不推断任何UAC按钮操作。

唯一最终WinPS5纯run累计69断言（28 / 46为中间累计值，不相加），exit0；51个冻结源 / 资产 / metadata前后hash相同，bounded stdout EOF、stderr0，receipt `321B347E982C7B803FFC70C0ADC428C393867D8641C94A246511C8CE91BBA337`。A6 / 1E63源候选未运行；Root后续仅独立核对并运行harmless preflight，success / noSupervisorStart / noBridge / noGap，receipt `436C501045E35AF5AFD6BEF7FE6E0DC19327134534EED0A8B945D85F719622BE`，全部51文件仍同。这些fake / prefix证据不代替native验收。

## 唯一实际pair与救援前快照

第一自然proof完整通过后，临时运行实际ADB候选，普通supervisor和提权parent各持有一个真实worker；各一次Start、HELLO / GO共两次input write，不依赖Root外网往返，不重放。两个样本均typed Ok、outcome_unknown=false、clock valid、owner实际退出、streams EOF、exit0。

相同 **10MHz QPC** 下，whole production call_pipe区间为：

| 角色 | 时长 | 共同严格交集 |
| --- | ---: | ---: |
| Status | 1.0505871s | 5071034 ticks = 0.5071034s |
| Unlock | 0.5548256s | 同上，大于一tick |

Root独立算术复核上述区间，不用进程lifetimes代替调用区间。Ready SHA256 `986ED514CEEB67E6F7302E082527A4DFCCAACF56D7D88B607C90B8443FF35F10`、GO SHA256 `F01980A712CD32DED2A8C017E2D1338804CD27870248A5ED8CDF9B2B7FF38FDD`绑定本次测量；不据此推服务端同时执行或queue根因。

**15:35:58.3009784**受保护pre-rescue快照已确认candidateADB、同candidate实例、guard Clean / Idle，并在本次阻断后的直接救援或第二callback介入之前取得；不能用救援后的Clean倒推Unlock生效。随后候选精确Stop / 实际退出、原04D恢复新实例，正常及最终unlock完成。

parent receipt `1B538271F9B95B379E48E6B4644C3F0B965348C5ADFF558A7780AB3354855D80`记录complete / data_complete / functional / measurement / pre-rescue accepted、candidate started / stopped、rollback restored / restored new instance、task removed均true，首错null、secondary空、cleanup_failed=false、gap=false。supervisor receipt `72D21093317CD4348713D9838AE71A4F676742692D70797EDB8462EFA17C21D1`与launcher receipt `7670CC4F5C29FCA8B16478F18962FB5CE1FD66BDF30A644731EF31D6561E1C43`均success，所有实际owner终态exit0，streams正常、launcher stdout / stderr0，无gap / secondary。

## 两自然proof及独立完整安全闭合

自然SYSTEM proof分别为 **15:34:44.2298283–15:34:58.9494144**、**15:45:12.2318688–15:45:26.6741822**，均success / safe、无fallback，实际owner已settled。第二proof发生在正常原服务恢复之后，不以回调安全fallback代替干净成功测量。

Root独立verify实际exit0，receipt `B6E4ED7E38EC67F77CE6D4062031E37E911C2DB83F92131B3844CFB52AB016E6`于 **15:47:33.9595382**记录safety / measurement complete / accepted / functional / two natural valid均true；task absent、matching proof=true、native / unknown及新worker matching / foreign / unknown零，secondary空、retired_safety_only=false、system_changes=false。

**15:47:31.4109537**完整快照确认原04D / F1 / Clash / Wintun及服务配置不变，原服务恢复为新Running实例，guard Clean / IdleNoPending、同NIC DHCP、全表routes与网络可达，旧12类资源全零。所有临时actor与独立verifier均已实际终态，无遗留工作。

本轮仅接受这个有限当前默认服务客户端交错gate；不扩为UI currentness、ReadSnapshot、FIFO、服务端并行、性能保证或wholeD。旧3248失败 / `61290AB9B504CAD207711E47093615454DA4F0A868B4C10C14CA20351849F8D1`安全收尾、原78+2Timeout及[UAC关闭环境取消缺口](rust-hardening-d-uac-cancel-live.md)不改。报告仅用Root脱敏汇总及已审workspace来源，未额外读取OS、protected、用户配置或原始日志。本checkpoint不启动后继实现或现场；D pending，E / F等待。
