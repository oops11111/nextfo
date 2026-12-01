# D：冷启动阻断后的重新连接协调修复（离线）

基线 `1aa1107883ac3d377a0bda1e6b96d28d1a7b2df7`。本阶段只修UI命令选择，不执行真实连接，不接受D重连实机组；D pending / E-F等待。

## 问题与修复

[M6已认可偏差2](../policy/m6-ui.md#规格偏差实现记录)要求 `found_at_startup` 显示「重新连接」。但冷启动ServiceCore的 `last_params=None`；[M5 Retry合同](../policy/m5-service.md)明确没有历史连接时返回 `nothing_to_retry`。原UI把该按钮映射到Retry，因此主窗和托盘都不能通过此动作发起冷启动连接。

仅将 `FoundAtStartup` 的显式点击映射到现有Connect，标签和样式不变。沿用同一worker / ticket及已有请求构造：只用已导入出口、当前所选opaque front_ref，None仍直连，`unlock_on_exit=false`。不自动连接、不在Retry失败后fallback，不清空节点选择，不新增提权。其余三种阻断原因保持Retry，服务缓存、鉴权、协议与依赖不变。已知cleanup pending时现有Connect门槛也同时禁用该主窗 / 托盘动作。

## 离线证据与边界

两项新回归先实际失败：FoundAtStartup主窗 / 托盘动作与cleanup门槛用例均取得 `Send(Retry) != Send(Connect)`，cargo实际exit101。修复后UI默认与private-native-status-timing两配置各129 pass / 0 fail / 2 ignored；包括这两项回归和已有selected-front / None / worker顺序测试。既有ServiceCore cold Retry拒绝、warm Retry复用参数用例1 pass；默认 / feature严格clippy及fmt通过。

全部外部动作使用既有fake路径；默认绘制测试允许原受限系统字体读取。没有启动真实窗口、服务pipe、Connect、guard、网络、安装或ignored入口。普通caller真实冷启动重连、warm Retry、网络变化与完整首次运行仍须各自恢复方案和实测；本修复不替代这些验收，也不改变此前有限Submit与所有旧失败结论。
