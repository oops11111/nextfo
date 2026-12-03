# R1：供审核的发行基线建议

日期：2026-12-04（Perth）；依据公开 main `639257cb77911d98cd7338c935307cc2f1ebcce4`。
**这是受托形成的具体建议，不是既成产品决定、支持承诺、许可结论或发布授权。** 本 PR 只新增本文，不改历史报告或安全合同。每项建议均可逐项接受/拒绝；未获明确审定前，依赖该项的实施仍 HOLD。

## 依据与建议方法

[现有冻结提案](release-r1-freeze-proposal.md)、[总发行计划](release-and-installer.md)、[R4 比较](release-r4-packaging-options.md)及[R1 清单](../reports/release-r1-evidence-checklist.md)是本基线的来源。它们保留相互不同的质量首发措辞；本文提出处理冲突的选择，不声称原文已一致或已被追认。
A–F 接受、旧有限现场、离线 CI/合成原型分别沿原证据等级，不重标为当前发行候选通过。目标是完整收尾，不能把未完成质量功能延期来当作完成。

## 逐项建议基线与停止门

| 字段 | 具体建议（待审核） | 理由 / 精确来源 | 接受后的交付与停止门 |
| --- | --- | --- | --- |
| 首发功能 | A–F 已接受范围加完整质量 P0-1、P0-2、N1–N4，全部作为首发必需；保留实验两跳默认关闭、无自动切点/重连策略 | [R1 scope](release-r1-scope-proposal.md)与 R4 已提出完整范围；[冻结提案](release-r1-freeze-proposal.md#质量首发范围现文冲突待确认)记录与总发行计划冲突。选完整范围符合完成剩余任务的目标 | 审定后另作最小规格同步 PR；P0 原失败不变，N 阶段仍受 D/P0 和单独释放门，不能跳过实现/验收 |
| 首轮 OS 验证目标 / 最低版本候选 | Windows 11 26H2 Pro、x64，作为首轮 clean-VM 验证目标；实际镜像/build/补丁和工具链另行固定。暂不声明最低支持版本或用户已有该 VM | [Microsoft 发布表](https://learn.microsoft.com/en-us/windows/release-health/windows11-release-information)在本次核对列 26H2 GA 为 2026-09-29；[24H2 状态](https://learn.microsoft.com/en-us/windows/release-health/status-windows-11-24h2)确认 Home/Pro 于 2026-10-13 结束更新，不选其作初始基线。[R1 盘点](../reports/release-r1-inventory.md#os--架构观察事实不是支持承诺)仍只有旧 Windows x64 有限证据 | 官方版本可用不证明 Nextfo 支持或 VM 已存在；R3/R5 必须对具体镜像验收。镜像/许可/维护条件或依赖要求不满足即 HOLD，不下载、不自动升级用户 OS；最低支持线须看验证结果再明确审定 |
| 其它 OS / 架构 | 首发不宣称 Windows 10、其它 Windows build、x86/ARM64 或 Linux 的发行支持；作为明确未验证范围，不写“已不适用且通过” | 同一 R1 盘点：Ubuntu CI 与官方 DLL 多架构不等于产品支持；这是建议的支持声明边界，不删除已有实现或阻止后续支持工作 | 如要纳入任一目标，先补该目标精确构建/许可/DLL/签名及 clean-VM 矩阵；不得把本建议写成兼容性失败事实 |
| M6 与环境必测 | 首发候选必须完成真实新装 constructor、安装/UAC 接受与取消、picker 取消/导入、订阅与 Skip None、Connect/完成标记和实际 owner 退出/独立安全闭合；380×520 双语与目标 DPI 适用性核验。另补睡眠/唤醒与可用 IPv6 环境的既有安全合同验证 | [R3 表](../reports/release-r3-first-run-gaps.md)逐项缺候选证据；[D 索引](../reports/rust-hardening-d-acceptance-index.md)保留硬件睡眠、IPv6 N/A、UAC-off 缺口 | 不重跑无关旧布局矩阵；无法提供环境则该必需门 HOLD，不伪造 No 或 IPv6 pass。正常 tray Exit 不倒加为原 D 硬门，发行候选实际退出能力按 R3 核验，工具边界如实记录 |
| 包技术 | 有条件优先评估 Rust embala-msi 0.17.1 / `a9da33563504e8b9848b8159d95e817aa5cb18d5` authoring 路线，输出 x64 MSI；不采用 Lua setup、WiX Burn 或另造自解压路线作为本建议基线 | [MSI 报告](../reports/offline-msi-feasibility.md)的 #140 仅证明合成 authoring 技术可行性（SHA-256、表/CAB 四测试）；已有工具根锁图审查不等于发行 MSI 完整 normal/build/tool/stub 依赖及生成/嵌入 payload 许可审计，该完整范围仍未审。**与 R4“先评窄 Rust bootstrapper”推荐不同**：本提案将已实测的 MSI authoring 优先，减少第二套解包/ARP 工具链；代价是 MSI 生命周期/表编辑约束和 guard-aware 补偿仍未证明。若此取舍不获审定，沿 R4 先做 bootstrapper 合同评估，不把本建议当既定选型 | **不得据 #140 直接实施发行 installer 或发布**：先固定实际选中 normal/build/tool/stub 图、生成/嵌入 payload 与完整原始许可/NOTICE，逐项审计且全部兼容后才可另释放实现；任一不兼容许可即停止该路线，未知则 HOLD。服务/guard/journal/权限合同仍须另审，表/API 不足也停止；不添加未经审计 custom action |
| 布局 / 安装范围 / 入口 | per-machine 保护的版本目录，UI 与对应 CLI 相邻；服务固定指向已核验版本的 CLI 服务入口，普通 UI 与提权控制分离；ARP 卸载项和 Start Menu UI 入口，不加 PATH、开机自启、计划任务常驻或后台自动联网 | [R4 共用合同](release-r4-packaging-options.md#所有路线共用的合同不能交给默认安装动作猜测)、[R1 盘点组件表](../reports/release-r1-inventory.md#二进制--源码组件来源) | 具体目录/产品标识/升级标识在布局设计中固定并审查，不能 SYSTEM 执行用户可写产物。原型无快捷方式不证明该入口已完成；生产入口若需 registry/component 关联须单独设计审核，不能复用“原型零 Registry”冒安装已验收 |
| sidecar 供应 | 倾向随最终包提供精确固定 clash-rs v0.10.12 / `2f62452678211746348b97e72fee0e78b8dc1b40` 的 Nextfo no-process 补丁产物；features 仅既定 `shadowsocks,aws-lc-rs,tun`、关闭默认 features；不采用用户任意二进制或自动在线下载 | [补丁配方](../../patches/clash-rs/README.md)、[R2](../reports/release-r2-license-evidence.md)：sock2proc 只在该补丁图移除，不能外推到旧二进制 | **R2 HOLD 下不得打包/分发**。只有 helper 来源澄清或另审合法等价替代、全图/材料/行为证据闭合后才可形成候选；此建议不选择替代库、不授权复制 GPL 实现、不作法律归类 |
| Wintun / 字体与声明 | 建议最终包提供官方 Wintun 0.14.1 amd64 原始 DLL及未修改的适用预编译许可；字体保留既有 OFL；每项独立 license/版权/NOTICE/补丁说明与 manifest 绑定 | [M3](../m3-wintun.md)、[R2](../reports/release-r2-license-evidence.md)、R1 盘点：Rust wrapper metadata 不覆盖附带 DLL，公开头 grant 不覆盖 helper | 实际 DLL 字节/来源/架构/签名与条款、其它独立依赖逐项验件；不下载/复制本地 DLL 进行此 PR。任一未知即 HOLD，不借外部供应绕过授权 |
| 升级 / 数据 | 版本目录先完整校验，实际旧 owner 停止/Wait 后切服务 image；保护的持久 journal 记录每步。新装/升级/默认卸载保留原 per-caller landing、订阅/journal/tmp、Meta/marker 的存在性/字节/AOG；不提供隐式用户数据清除 | [R4](release-r4-packaging-options.md#所有路线共用的合同不能交给默认安装动作猜测)、[M5](../policy/m5-service.md)，既有数据保留与 fail-closed 合同 | 迁移必须有版本化合同与原始保护封存，未知 journal/owner/schema 不覆盖、不盲回滚或降级。文件/SCM/网络不是单一事务；每步故障补偿和重启恢复须验证，不假称已有原子升级 |
| 卸载 / 活动 guard | 不因 UI 退出、服务 stop/crash、安装失败或 marked deletion 解锁；仅依既有 SCM 真删除成功后的 uninstall 合同清 guard；失败保持阻断与明确恢复说明 | [M5](../policy/m5-service.md)及 R4；[R1 清单](../reports/release-r1-evidence-checklist.md)分列 ignored 测试与真实验收 | 实现前后核对实际 owner/清理与未知结果不重放；clean-VM 覆盖 Running/Stopped/marked/拒绝/中断/补偿失败，不把 MSI 默认 ServiceControl 当合同等价证明 |
| 签名策略 / 身份 | 建议所有自制发行 EXE 与最终 MSI 使用 Authenticode SHA-256 和受信 RFC3161 时间戳；外部 DLL 保持官方原字节/签名，sidecar 的签名权限/修改声明另核。密钥留隔离签名设施，不进仓库/日志 | R4 与[总发行计划 R4](release-and-installer.md#r4包形态签名与产物方案)要求分别核来源/签名及顺序 | **未提供/不猜发布者、证书主体、OV/EV、CA、时间戳服务或密钥位置**。这些实际值及工具许可/来源、信任验证由负责人指定；缺任一项发布 HOLD，未签开发件不冒正式包 |
| 发布 / 验收责任 | 建议只以精确签名候选、完整声明、支持/限制说明及 clean-VM 新装/升级/卸载/故障证据进入 R6，由 Root 审 pin head/全部必需 CI 后另行明确放行 | [总发行计划 R5–R6](release-and-installer.md#r5离线安装实现与干净-vm-验收)；合成原型/源码/旧现场证据各有边界 | 本文接受只审建议可行性，不是发布、安装、网络、签名动作或任何现场授权。所有原失败仍保留 |

## 审核方式与后继顺序

1. 审核者逐项标接受/修改/拒绝，明确范围决定日期及待填实际值；不能以沉默、合并文档或 CI 成功替代签名身份、许可证或现场授权。
2. 若建议获采纳，先单独同步总发行计划/旧提案中冲突的状态，保留历史；再按 P0/N、R2、R3、R4/R5 独立门推进，不扩大安全合同。
3. R2 来源 HOLD、P0 未验收或必需 clean-VM 项缺证时不得发布。可以继续不依赖未决实施的离线方案/证据工作，不改变产品默认行为。
4. 本 PR 验证只含公开 main 文档引用、隐私、空白和内容一致性；没有本地 workspace 改动、代码/依赖、构建、字段测试、上游联系或二进制发布。
