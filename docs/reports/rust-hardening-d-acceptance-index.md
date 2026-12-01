# D 原六项验收证据索引

文档基线 main `115db55c5cd4aac7e8e6697ee6dccf5aae8a4225`。本索引只整理[原 D 六条清单](../plans/rust-core-hardening.md#d-m6-与并发实机补验)的最新有限证据，不执行产品或现场操作，不改历史失败。**D 整体 pending，E / F 仍等 D。** 当前选择继续离线工作；历史在场许可、恢复任务或清理快照不是本轮新许可或当前 OS 基线。

## 1. UI 断开、重试 / 原因与解除确认

- **有限接受：** [服务与 UI checkpoint](rust-hardening-d-service-checkpoint.md)的 U1b-v3：实际 UI 发起断开后，在救援前取得 Idle / Blocking、Current Idle / 无 pending、同网卡 DHCP / 全表路由与 sidecar / TUN 零；操作员目击已阻断（Root未截图该页，不是截图几何证据），08:46:04.649 独立安全核验后由主代理接受有限 UI–服务断开 / 恢复组。40 次只读调用不是并发100轮；独立 verifier 的功能字段为 null，不改写为其自行证明功能。
- **有限接受：** [确认层 R2](rust-hardening-d-ui-confirmation-live.md)为真实 production Pipe UI、本机操作员一次 PASS 报告：默认 Cancel 焦点、未勾禁用、勾选启用、取消勾选禁用、Cancel 返回 Blocked；机器另核救援前 post-Cancel Blocking / Idle / UI1及实际 owned exit。不是逐帧 RootObserved，也没有解除提交。独立 A5C 清理仅证明该组当时闭合。
- **仍缺：** 原清单要求的重连 / Retry、阻断原因区分、UI确认层的解除提交及完整业务流程不能由上述 Cancel-only 或布局替代。完整首次运行没有因此通过；不另造每种控制×每种状态穷举要求。
- **环境边界：** [UAC 取消组](rust-hardening-d-uac-cancel-live.md)失败保留；用户更正为没有点击 UAC，且 UAC 已关闭。真实 No 未覆盖，exit1原因未知；不改 Windows 设置、不模拟拒绝、不把 RunAs 成功当用户点 Yes。

## 2. 订阅成功、失败保留、阻断拒绝与 stale ref

- **有限接受：** [BlockedNoSession 组](rust-hardening-d-blocked-no-session-live.md)在原04D / source `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`上，用一次非法 Some sentinel 请求取得固定拒绝；正常解除、两自然 proof及独立安全通过。原 verifier2455的 functional / measurement=false保留，新 C6CE 离线补充验收另列，不冒称原 verifier通过。该实机组未执行 None入口，未记录实测fetch/store计数；现有离线用例不替代这一实机证据。
- **离线修复已合并：** [失败保留报告](rust-hardening-d-subscription-retention.md)及 PR95 / main `e5de7bf20ff26667b93a063941be2d33025e0096`：真实 ConfigStore TEMP journal故障测试与 Core/framing证明失败旧视图 / URL保留、成功刷新旧ref拒绝；UI读取 Failed保留已有选择。它们不证明真实 WinHTTP、生产 protected ACL或修复已部署。
- **source / offline入口已合并：** PR96 / main `8fe0a334610df48739f2f40b0f928c2ee4bdd78c`的[隔离订阅入口](../subscription-native-isolation.md)：固定公开 anytls / broken，真实 Core / framing + TEMP ConfigStore，默认 fakeHTTP，三次固定GET设计及无任意数据面的 hard-deny。**ignored native入口 NOT EXECUTED**；真实成功、HTTP200无效内容后保留、None稳定刷新、旧seed ref拒绝仍需该组单独验收。普通 TEMP / synthetic caller不替代 SYSTEM、protected ACL、实际 pipe身份或 UI反映。

## 3. 150节点、长名 / 文件名、错误及双语固定窗口

- **有限接受：** [固定窗口报告](rust-hardening-d-fixed-window-layout.md)保留原9个失败视图；修复后26视图 principal actions、150项列表滚至尾部、长节点名、双语120字符文件名 / 无分隔长文件名、错误反馈均有对应生产绘制与有限 native布局证据。尺寸 logical380×520、native/effective scale1.25；源码合并为 `b8e3d4ccc627ac5b6bc8073510942134ac8dde69`。
- Root源码核对当前 `crates/nextfo-ui/src/app.rs`、`native_layout_fixture.rs`与该 b8 blob相同，只说明这套绘制 / fixture源仍适用。无需为进度重开已接受的26视图或另加所有DPI要求；不据此宣称当前安装产物、真实配置I/O、实际UAC或完整UI流程已通过。

## 4. A 并发只读与状态穿插控制

- **有限接受：** [combined snapshot 只读100轮](rust-hardening-d-combined-snapshot-acceptance.md)：实际 clean default source `622c9becd2dbd3f8cb7ba4569f3c13b2140bbe0e`，真实 UI生产worker / 两逻辑视图与两OS helper各100次生产 Status调用，原绝对2s / cooldown≥100ms；strict / certified100、200Ok / 0other，独立17C1 measurement / availability / functional及安全通过。实际UI poll次数未测，不称精确1Hz或长期保证。
- **有限接受：** [当前服务 GO准入组](rust-hardening-d-go-admission-live.md)：实际 default服务 source `cd58ae18e9ab685a7b520cf8be9df1b214323209`、worker source `f5c7ff0f57950a82501af64d9047f77ac9ab0d85`；一次 Status / acknowledged Unlock均 typed Ok，严格客户端区间交集0.5071034s，救援前候选 Clean及独立B6E安全 / 功能通过。不是FIFO、服务端并行、UI currentness或所有性能保证；这些也不额外变成原 D 门槛。
- **历史失败不改：** [原122Ok / 78ReadTimeout](rust-hardening-d-real-overlap.md)、[后续4Ok / 2ReadTimeout](rust-hardening-d-client-phases-live.md)、[guard spans / 关闭失败](rust-hardening-d-service-guard-spans.md)及[当前服务初次无交集](rust-hardening-d-current-service-interleave.md)保留各自失败与独立收尾。不能以有限后继成功删除旧失败，也不能仅因旧失败重跑已接受100轮或猜测WFP / 排队根因。
- 当前源码审计的十文件（service core/server、Windows real/pipe/pipe_client/pipe_operation、diagnostic_client/client、UI backend、guard wfp_windows）blob均与622及cd58相同。Status / Diagnose各采一次guard，ReadSnapshot同一次capture派生两视图，正常poll不再追加Status；只在兼容 / 失败fallback可能额外读取。此为源码适用性，不是重标旧artifact或宣称当前已安装服务更新。本轮未发现需要新codefix的直接证据。

## 5. 换网、睡眠 / 唤醒、服务停止与恢复识别

- [既有服务 checkpoint](rust-hardening-d-service-checkpoint.md)分别接受 M5b1精确数据面退出后的 CleanupPending / no_session与显式清理，以及 M5b2正常Stop / 实际旧owner退出 / 新服务启动后 FoundAtStartup + Blocking识别有限组；05:09:59、05:27:58独立清理与原失败 / SCM fallback分列。不将进程退出、正常停启或断开组等同全部网络变化场景。
- 网络变化及相应恢复真机组仍按原清单待验。睡眠 / 唤醒为报告记录的 `not_covered_hardware`，不擅改电源 / 休眠设置。无全局IPv6只记适用性 N/A，不证明IPv6泄漏项目通过；不为关闭环境缺口扩展Windows策略。

## 6. 各组独立安全收尾

上述报告各自保存当时守卫 / DNS / 路由 / 网络 / 服务 / 子进程 / 适配器 / task和owned资源的独立receipt及边界，例如17C1、B6E、A5C。安全通过不洗功能失败；fallback / safety-only退役不冒称正常双proof。没有把不同组快照拼成一个新的当前OS基线，也没有因此跳过下一组恢复准入。所有机密仍留受保护配置；本索引只引用既有脱敏报告。

## 真正下一步与停止点

最近的具体准备项是第2条固定匿名HTTPS + TEMP订阅单组，不新增benchmark或重跑第4条。PR96已编译no-run的默认测试exe来源8fe；SHA256 `5A68A8B8DE85DE4A3E561A29592E69579618F7D6CC6C3D0B477A2F9E6DAF6980` /8885248B。Root已只读重核该hash相同、8fe至115db Rust / lock diff0；仍不是执行证据或当前安装产物。未来运行前必须再次核实际exe及来源，并按[开发入口门槛](../subscription-native-isolation.md)逐项审查。

本轮用户选择离线；当前onsite授权与该轮已实际验证的十分钟恢复门槛未取得，不以旧A5C、历史在场或本索引替代，不执行原生/HTTP/安装。后续UI与网络组也须各自限定入口、真实owner与收尾门槛；未知即停，不扩大账号、配置、默认加速选择或产品范围。

质量分档L1文档与其未来L2/L3、P0 / N阶段独立于A–F，不倒加为原D完成条件。本索引仅纠正对有限read/control已覆盖范围的理解；剩余原D项和环境边界保持明确，整体D未验收。
