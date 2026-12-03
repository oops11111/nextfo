# D 原六项验收证据索引

文档基线 main `4a3585f109948b9088b9f7f1cc68f21507c4cffe`。本索引只整理[原 D 六条清单](../plans/rust-core-hardening.md#d-m6-与并发实机补验)的最新有限证据，不执行产品或现场操作，不改历史失败。**按 pidan 于 2026-12-03 的明确决定，D 验收状态记为通过；E / F 可继续。** 这是验收决定记录，不扩写测试覆盖结论：以下每项仍准确标出已验证范围和未覆盖边界，未测项目不记为实测通过。各组历史许可、恢复任务或清理快照不是下一组许可或当前 OS 基线。

下文按原报告保留各 checkpoint 当时的状态用语（包括当时的“D pending”）；这些是历史记录，不代表当前阶段状态。当前状态以本段决定及[计划阶段表](../plans/rust-core-hardening.md#执行状态)为准。

## 1. UI 断开、重试 / 原因与解除确认

- **有限接受：** [服务与 UI checkpoint](rust-hardening-d-service-checkpoint.md)的 U1b-v3：实际 UI 发起断开后，在救援前取得 Idle / Blocking、Current Idle / 无 pending、同网卡 DHCP / 全表路由与 sidecar / TUN 零；操作员目击已阻断（Root未截图该页，不是截图几何证据），08:46:04.649 独立安全核验后由主代理接受有限 UI–服务断开 / 恢复组。40 次只读调用不是并发100轮；独立 verifier 的功能字段为 null，不改写为其自行证明功能。
- **有限接受：** [确认层 R2](rust-hardening-d-ui-confirmation-live.md)为真实 production Pipe UI、本机操作员一次 PASS 报告：默认 Cancel 焦点、未勾禁用、勾选启用、取消勾选禁用、Cancel 返回 Blocked；机器另核救援前 post-Cancel Blocking / Idle / UI1及实际 owned exit。不是逐帧 RootObserved，也没有解除提交。独立 A5C 清理仅证明该组当时闭合。
- **有限接受解除提交：** [e9c own-window组](rust-hardening-d-ui-confirmation-live.md#2026-12-01own-window确认解除submit有限验收)在真实普通token UI / production worker / Pipe与固定相邻CLI runas路径中完成一次Submit，1 pass / 0 fail；Root恢复后审阅四张实际viewport图，保留未勾图处于淡入帧的视觉限制。救援前Clean / Idle、首自然恢复及正常精确退役、22:16独立完整原基线通过。此前03b尝试未Submit / callback路由失败不改；后验3FA恢复不洗历史失败，不把两组快照拼接。
- **仍缺：** 完整生产constructor / 首次运行 / 正常tray退出、其余阻断原因来源及环境边界不能由布局或局部组替代；重连 / Retry的后续有限接受见下，不另造每种控制×每种状态穷举要求。
- **冷启动协调离线修复：** [FoundAtStartup显式Connect](rust-hardening-d-startup-reconnect-offline.md)修正「重新连接」误发无缓存Retry；其他原因Retry / 服务缓存 / 鉴权不变。两项实际red后UI两配置各129 pass / 2 ignored；该离线报告本身不证明真实重连，后续有限组另列。
- **重连有限证据，整组失败：** [5f6固定UI四动作组](rust-hardening-d-reconnect-native-checkpoint.md)唯一native退出101，仅三图支持冷启动显式Connect成功及首次断开后Kept页面；typed audit另有Retry / Connected，不能归为服务Retry失败。Retry后Protected确认及最终UI断开未闭环，首因未证；Root显式回调、安全专用精确退役与00:13:59独立安全核验通过，不洗功能失败。首自然成功、twoNatural=false；test-owned空metadata窗口不覆盖生产constructor / 托盘 / 完整首次运行。
- **后续固定期限组仍失败：** [bfad阶段摘要组](rust-hardening-d-reconnect-deadline-checkpoint.md)native101，首错为原60 s窗口的deadline；Retry Done但后续新Status / 诊断未记录、第四动作未准备，仅三capture。显式回调因session helper旧候选pin在barrier拒绝而退出1，不是callback safe；Root单次显式Disconnect0、manual safety-only退役0及01:08:12独立完整安全0另列。首自然成功、twoNatural=false；不推定产品Timeout / 慢段，不洗失败或接受完整重连。
- **冷启动连接与Retry有限接受：** [35c四动作实测](rust-hardening-d-reconnect-finite-live.md)唯一native1 pass / 0 fail，Connect → Disconnect → Retry → Disconnect各有实际pending / Done / 新Status与Current诊断，四图经恢复后Root审阅。救援前IdleBlocking / noPending / 同实例与DHCP路由、正常精确退役及02:08:05独立完整安全通过；首自然成功、twoNatural=false，业务段无回调介入、forced abort、fallback或手动清理。本组使用120 s fixture及510 s有限余量，业务预算未改；不推断50.23 s加速原因，不覆盖全部阻断原因、constructor / 托盘 / 完整首次运行，不洗前两轮失败。
- **环境边界：** [UAC 取消组](rust-hardening-d-uac-cancel-live.md)失败保留；用户更正为没有点击 UAC，且 UAC 已关闭。真实 No 未覆盖，exit1原因未知；不改 Windows 设置、不模拟拒绝、不把 RunAs 成功当用户点 Yes。
- **独立代理报告补充：** [旧F1生产首次运行报告](rust-hardening-d-acceptance-2026-12-02.md)转录五步 / picker取消 / Skip None / 连接与Kept观察，但旧F1不含PR100，其权限拒绝不能归因新runas或UAC；原时区未明，不与其他组拼接。[dev75C6 + CLI611 + 原04D组](rust-hardening-d-unlock-100-live.md)仅支持报告有限确认解除，前两次timer介入仍未证实。Root另核既有12行日志：UI/helper父子关联与解除后状态存在，同时保留一次状态读取rc1；无token / fullcmd / helper ExitStatus / pending或Root完整安全验收，不据此关闭完整首次运行 / tray门槛。

## 2. 订阅成功、失败保留、阻断拒绝与 stale ref

- **有限接受：** [BlockedNoSession 组](rust-hardening-d-blocked-no-session-live.md)在原04D / source `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`上，用一次非法 Some sentinel 请求取得固定拒绝；正常解除、两自然 proof及独立安全通过。原 verifier2455的 functional / measurement=false保留，新 C6CE 离线补充验收另列，不冒称原 verifier通过。该实机组未执行 None入口，未记录实测fetch/store计数；现有离线用例不替代这一实机证据。
- **离线修复已合并：** [失败保留报告](rust-hardening-d-subscription-retention.md)及 PR95 / main `e5de7bf20ff26667b93a063941be2d33025e0096`：真实 ConfigStore TEMP journal故障测试与 Core/framing证明失败旧视图 / URL保留、成功刷新旧ref拒绝；UI读取 Failed保留已有选择。它们不证明真实 WinHTTP、生产 protected ACL或修复已部署。
- **固定HTTPS / TEMP有限功能通过：** PR96 / source `8fe0a334610df48739f2f40b0f928c2ee4bdd78c`的[唯一三GET实测](rust-hardening-d-subscription-native-live.md)取得真实成功、HTTP200无效内容后保留、None稳定刷新及旧seed ref拒绝，1 pass / 0 fail、TEMP清理通过；13:50:35独立最终安全复核通过。普通 TEMP / synthetic caller不替代 SYSTEM、protected ACL、实际 pipe身份、UI或传输失败证据。

- **K93 v8、v9，2026-12-03（Perth）：** v8 实际 UI 观察到首次更新加载 4 个合成节点、坏订阅保留列表与选择、空输入用已保存链接刷新且保持选择。正常退出与收尾超出余量，由 watchdog 结束测试。v9 复验前两项，第三步在许可检查时低于 360 秒，未发起第三次更新。两轮异常收尾均通过独立核验，原服务和配置一致，恢复任务、UI、数据面及 TUN 无残留。此处保留两轮整组未通过及其当时未取得正常退出证据的结论；后续 v10 另列。

- **K93 v10 功能范围与安全收尾通过，2026-12-03（Perth）：** 三次订阅操作和测试窗口正常退出通过。连续会话三道许可以实际 Wait 和退出码 0 完成。三次更新分别观察到 4 个合成节点、无效订阅后的列表及选择保留、空输入刷新成功且选择保持。隔离测试窗口显式关闭，实际退出码 0，受保护回执回读成功；这不验证默认生产窗口的关闭到托盘行为或正常托盘 Exit，[测试入口说明](../ui-subscription-input-harness.md)单独列明限制。原收尾在 360 秒余量门槛退出 1，保留该工具失败；到期后固定脚本只读检查确认安全回调成功、任务结果 0、原服务 / 网络 / 配置基线一致、无活动 actor / TUN。随后仅退役本轮精确 watchdog；新的独立观察确认任务及恢复任务均为零、原基线仍完整。此安全收尾不改写原收尾退出码，也不扩展上述功能测试范围。

## 3. 150节点、长名 / 文件名、错误及双语固定窗口

- **有限接受：** [固定窗口报告](rust-hardening-d-fixed-window-layout.md)保留原9个失败视图；修复后26视图 principal actions、150项列表滚至尾部、长节点名、双语120字符文件名 / 无分隔长文件名、错误反馈均有对应生产绘制与有限 native布局证据。尺寸 logical380×520、native/effective scale1.25；源码合并为 `b8e3d4ccc627ac5b6bc8073510942134ac8dde69`。
- 该次Root源码核对的 `crates/nextfo-ui/src/app.rs`、`native_layout_fixture.rs`与 b8 blob相同，只说明当时绘制 / fixture源适用，不宣称后续main完整blob始终未变。无需为进度重开已接受的26视图或另加所有DPI要求；不据此宣称当前安装产物、真实配置I/O、实际UAC或完整UI流程已通过。

## 4. A 并发只读与状态穿插控制

- **有限接受：** [combined snapshot 只读100轮](rust-hardening-d-combined-snapshot-acceptance.md)：实际 clean default source `622c9becd2dbd3f8cb7ba4569f3c13b2140bbe0e`，真实 UI生产worker / 两逻辑视图与两OS helper各100次生产 Status调用，原绝对2s / cooldown≥100ms；strict / certified100、200Ok / 0other，独立17C1 measurement / availability / functional及安全通过。实际UI poll次数未测，不称精确1Hz或长期保证。
- **有限接受：** [当前服务 GO准入组](rust-hardening-d-go-admission-live.md)：实际 default服务 source `cd58ae18e9ab685a7b520cf8be9df1b214323209`、worker source `f5c7ff0f57950a82501af64d9047f77ac9ab0d85`；一次 Status / acknowledged Unlock均 typed Ok，严格客户端区间交集0.5071034s，救援前候选 Clean及独立B6E安全 / 功能通过。不是FIFO、服务端并行、UI currentness或所有性能保证；这些也不额外变成原 D 门槛。
- **历史失败不改：** [原122Ok / 78ReadTimeout](rust-hardening-d-real-overlap.md)、[后续4Ok / 2ReadTimeout](rust-hardening-d-client-phases-live.md)、[guard spans / 关闭失败](rust-hardening-d-service-guard-spans.md)及[当前服务初次无交集](rust-hardening-d-current-service-interleave.md)保留各自失败与独立收尾。不能以有限后继成功删除旧失败，也不能仅因旧失败重跑已接受100轮或猜测WFP / 排队根因。
- 该次源码审计的十文件（service core/server、Windows real/pipe/pipe_client/pipe_operation、diagnostic_client/client、UI backend、guard wfp_windows）以当时main为基线匹配622及cd58；不宣称后续main完整blob始终相同。其结论为Status / Diagnose各采一次guard，ReadSnapshot同一次capture派生两视图，正常poll不再追加Status；只在兼容 / 失败fallback可能额外读取。此为当时源码适用性，不是重标旧artifact或宣称当前已安装服务更新；该审计未发现需新codefix的直接证据。

## 5. 换网、睡眠 / 唤醒、服务停止与恢复识别

- [既有服务 checkpoint](rust-hardening-d-service-checkpoint.md)分别接受 M5b1精确数据面退出后的 CleanupPending / no_session与显式清理，以及 M5b2正常Stop / 实际旧owner退出 / 新服务启动后 FoundAtStartup + Blocking识别有限组；05:09:59、05:27:58独立清理与原失败 / SCM fallback分列。不将进程退出、正常停启或断开组等同全部网络变化场景。
- 网络变化及相应恢复真机组仍按原清单待验。睡眠 / 唤醒为报告记录的 `not_covered_hardware`，不擅改电源 / 休眠设置。无全局IPv6只记适用性 N/A，不证明IPv6泄漏项目通过；不为关闭环境缺口扩展Windows策略。
- [新增独立代理报告](rust-hardening-d-acceptance-2026-12-02.md)的第二物理接口上线 / connected / 出口匹配，不证明实际换出口或无泄漏；未附探测方法。其安全汇总及配置 / ACL摘要也不是Root独立完整原基线认证。

## 6. 各组独立安全收尾

上述报告各自保存当时守卫 / DNS / 路由 / 网络 / 服务 / 子进程 / 适配器 / task和owned资源的独立receipt及边界，例如17C1、B6E、A5C。安全通过不洗功能失败；fallback / safety-only退役不冒称正常双proof。没有把不同组快照拼成一个新的当前OS基线，也没有因此跳过下一组恢复准入。所有机密仍留受保护配置；本索引只引用既有脱敏报告。

## 剩余未覆盖范围与独立工作

第2条固定匿名HTTPS + TEMP单组已完成唯一native执行及正常精确退役，13:50:35独立最终安全复核通过，详见[有限报告](rust-hardening-d-subscription-native-live.md)。其他UI与网络场景仍是未覆盖范围；若另行安排，每组仍须限定入口、真实owner与收尾门槛，未知即停，不扩大账号、配置、默认加速选择或产品范围。这些覆盖缺口保留在证据索引中，不改变 pidan 已明确作出的 D 验收状态决定。

质量分档L1文档与其未来L2/L3、P0 / N阶段独立于A–F，不倒加为原D完成条件。本索引仅纠正对有限read/control已覆盖范围的理解；剩余原D项和环境边界保持明确。pidan 于 2026-12-03 明确决定 D 验收状态记为通过；这项状态决定不把未覆盖项目改写为实测通过，也不删除本索引保留的历史失败记录。
