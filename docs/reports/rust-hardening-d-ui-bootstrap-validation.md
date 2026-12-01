# D：UI bootstrap失败与完整入口离线校验

文档基线 main `95870db99aea1b5abf19ec8b9573df490506189b`；下列时间均为 **2026-12-01 UTC**（Perth为UTC+8）。本checkpoint保留真实UI未启动的失败及独立安全闭合，只接受后续离线准备门，**不接受真实确认框取消或整体D**。D pending，E / F等待，[UAC关闭环境缺口](rust-hardening-d-uac-cancel-live.md)不变。

## 071E实机失败与安全收尾

冻结包 `071E426BD01596B7D4E3F5FA4CDCDA38C31405B88884C374C67CBD3890AE3651` 中，普通host在 `prestarted_wait / line172` 的Ready校验失败，固定错误 `cc_ready_unknown`；Start未尝试、launch0、observation0，无GUI样本或观察hint。parent随后于 **00:31:07** 在 `await_root_ui` 记录 `cc_observation_deadline`；cleanup_failed及secondary safety_observe保留，normal_unlock=false、final_unlock=true，parent / supervisor / launcher实际exit1。不能把无窗口样本写成已观察Block或Cancel。

第一自然SYSTEM proof成功；第二仅实际安全恢复原服务，SCM fallback=true、success=false，不算两个干净成功proof。独立verifier于 **00:41:20** 实际exit0，receipt `621EA3E5E5D82DAC9F1EC776165DEBCA4A413782E9AA92A1C4F8B4655AEBB65B`确认safety / exact task absent=true，精确退役后旧12类及新worker资源零、native / unknown零、secondary空；原04D / F1 / Clash / Wintun hash、配置、guard Clean / Idle、同NIC DHCP / routes / 网络完整，原服务恢复为新实例。

该独立核验measurement / functional / two_natural_valid均false；retired_safety_only / system_changes=true仅为本task退役。安全成功不改parent失败或补造GUI证据。

## 真实加载入口的契约缺口

实际candidate为默认构建ADB，来源 `cd58ae18e9ab685a7b520cf8be9df1b214323209`；workspace UI为AA8，实际来源 `622c9becd2dbd3f8cb7ba4569f3c13b2140bbe0e`；preparation main为上述958，未重标编译来源，安装UI仍F1。构建与原服务边界沿用[当前服务有限交错报告](rust-hardening-d-go-admission-live.md)。

源码审计发现：parent加载phase-contract，提供ADB CandidateHash及cd58 CsSource；host实际dot-source列表缺少phase-contract，只留下runtime-state的旧2D默认hash且未定义CsSource。真实 `New-CiReady / New-CcReady` 的生产端与 `Test-CcReady → Test-CiReady` 消费端上下文不同。旧48项pure全局预载phase，且序列夹具只给三字段partial binding，没有经过完整Ready正向入口，所以漏掉此依赖差异。

这定位到测试工具的bootstrap契约，并不证明Rust产品或数据面故障。旧0130夹具非hex G hash首失败、PS7父进程.NET继承模块路径导致的首次前检失败均保留；修正fixture和child-only标准WinPS5模块路径后得到的结果分列，不覆盖旧收据。

## 最小后继与离线准备门

新冻结包 `0E10E3B8F52301BBCE60434B9FD243351597349E4A1625A524F476537B7439B5` 仅给真实host导入列表补phase（control之后、confirmation之前），并更新新目录两处固定路径；validator、产品、产物、预算与恢复流程未改。16个原源文件逐字节相同，7资产hash / length不变；旧071E及其实机失败冻结。未新建通用controller或测试账户 / endpoint。

唯一新增相邻夹具从实际parent、新host及旧071E host的foreach AST加载三个固定隔离script上下文，检查sentinel / globals隔离及native-deny边界；完整实际 `New-CiReady → New-CcReady → WinPS5 JSON roundtrip → Test-CcReady` 正向通过，同一完整payload在旧host上下文返回false，8个有限错误source / hash / parent / frequency / bool / shape / deadline负例被拒。动态测试只锚定已知workspace source根目录，不手写补phase掩盖缺口；允许source / AST读取，不调用OS、真实profile、marker或产品入口。

唯一新pure在 **00:53:52.1286497–00:53:53.4393671** 实际exit0，用时 **1.3107174s**，累计20断言，双EOF / stderr0；receipt `5D894717CBEEEAF46F9AFC3AF25AAFF071A3ADC13FD893B2ADC2FA629E4EB6C7`。原48项结果复用、未重跑，不能相加宣传为68项新测试。新包57项及旧071E外部19项源依赖共76文件前后hash / length相同；旧入口false对照的输入也被固定。

随后唯一harmless preflight于 **00:55:22.7462000–00:55:24.4919457** 实际exit0，launcher receipt `9E24625AFB49AAC7D361F9E518011418B321D279B8988653D75C599DB4B3045C`记录WinPS5 Desktop、prefix child exit0、supervisor_start_attempted / started=false、bridge0，无gap / 首错。只对该child设置标准WinPS5模块路径，父 / 用户 / 机器环境及安全设置不变；未运行RunSupervisor、CLI或GUI。76项仍相同，Root准备门receipt `FA5EAA73799E5740FD3A4EEB38390FEB1E8927A40BFCCFF28CC5479F76C0509A`接受离线准备。

## 流程优化与范围

优化是将完整真实入口契约纳入离线门，按小diff源码审查 → 单次相邻pure → 单次prefix执行；复用已审稳定结果，并把准备工作放在60s GUI观察窗之前。没有总体加速比例承诺，不减少两自然10min、安全收尾、观察60s / closure60s，也不自动ACK或用离线false / true替代真实视觉观察。

本报告仅使用Root脱敏终态、固定workspace证据及已审源码，未额外读取OS、真实profile、原始订阅或日志；无运行身份或真实节点信息发布。后继实机仍须Root审查与新的具体当场授权。本checkpoint不启动现场或产品实现；旧失败和D剩余项不改，D pending / E–F等待。
