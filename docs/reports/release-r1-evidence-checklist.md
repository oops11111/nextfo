# R1：中性发行证据清单

日期：2026-12-04（Perth）；清单基线 main `8ba5c9f4afefe6e0de207bd1d0104074e4d96a75`。
**仅 inventory/checklist，非 R1 范围冻结或 release-ready 结论。完整 Windows TUN 包发行仍 R2 HOLD。**
依赖是本基线及既有源码/报告；本轮只做文档对账，不运行测试、构建、安装、现场或网络探测，不改变产品决定。

## 证据等级与读法

- **规格/源码**：描述合同或存在的实现，不等于执行证明。
- **离线执行/CI**：仅对记录的 head、输入、平台和目标成立；fake、解析及合成包各有边界。
- **历史有限现场**：记录对应旧候选和当时状态；operator 报告、Root 观察、独立安全核验分开，不拼接成当前候选证据。
- **阶段验收决定**：负责人接受阶段范围，不把未覆盖项变为实测通过。没有给出的原始材料或新候选绑定均标缺证。

## 可用证据与尚未验收项

| 项 / 当前状态 | 主源与证据等级 | 发行适用性 / 未闭合门 |
| --- | --- | --- |
| A–C：阶段已接受 | [核心计划执行状态](../plans/rust-core-hardening.md#执行状态)，阶段决定及其离线/有限现场报告链 | 复用既有结果，不重跑无关组；没有本轮实际默认 release 包、签名或 clean-VM 证据 |
| D：负责人记为接受 | [D 索引](rust-hardening-d-acceptance-index.md)记录 2026-12-03 决定，分列有限现场、operator 报告及各组独立安全收尾 | 原失败、硬件睡眠未覆盖、IPv6 N/A、UAC-off 真实 No 未覆盖保持；不是当前 OS 基线，正常 tray Exit 不新增为原 D 硬门槛 |
| E：#112 已合并 | [能力兼容报告](rust-hardening-e-capability-compatibility.md)，源码提取/离线 golden、节点顺序与 front_ref 兼容；[主计划](../plans/rust-core-hardening.md)记录双平台 CI | 不扩协议支持，不替代新产物/安装测试；历史 ACL 测试失败仍按报告保留，不以阶段接受洗掉 |
| F：#113 已合并 | [不可变计划报告](rust-hardening-f-immutable-plan.md)，源码/离线故障与补偿、固定 sidecar `-t` 解析；主计划记录双平台 CI | 无真实两跳/TUN 或包验收结论；被拒绝的共享 target/零测试证据不重计；跨资源补偿不宣称整体原子性 |
| M5：服务安全合同可用 | [M5](../policy/m5-service.md)规定 stop/crash 不解除、授权/owner、配置、network/cleanup；D 索引含旧候选有限现场 | 合同与旧组不证明 installer 的服务生命周期。当前[service_admin](../../crates/nextfo-cli/tests/service_admin.rs)仍 ignored/disposable VM；已修合同不能写成执行过 ignored 的安装验收 |
| M6：源码/模型/布局及旧有限观察可用，R3 未验收 | [R3 缺口表](release-r3-first-run-gaps.md)、[M6](../policy/m6-ui.md)、[首次运行实现说明](../ui/m6-pr-b-first-run.md) | 当前默认候选的新装 constructor、UAC/Elevator、真实 picker/import、可选订阅/Skip None、matching Connect 与完成标记、退出/独立清理仍逐项绑定候选；旧报告缺 receipt 不补为 RootObserved，全 DPI 不由有限 380×520 视图通过 |
| 生产订阅有限组 | [D 索引第二项](rust-hardening-d-acceptance-index.md#2-订阅成功失败保留阻断拒绝与-stale-ref)、[harness 边界](../ui-subscription-input-harness.md)，历史实际 UI/Pipe 与 test-only 控制分列 | 成功/失败保留/None 的受控组不是默认生产 first-run 全流程；原 Finish 失败与后继独立安全闭合分列，不能推当前发行包部署过 |
| 质量 L1–L3：离线交付可用 | [质量设计](../design/front-quality-ranking.md)、M5/M6；协议含 stale previous_tier，纯排序/轮转/准入逻辑已合并 | dormant 类型/纯逻辑不等于服务/UI 原生接线；不显示毫秒、不自动选择/切点、无新 WFP 例外保持 |
| P0-1：NOT ACCEPTED | [parser](front-quality-p0-1-parser.md)仅解析；[runtime failure](front-quality-p0-1-runtime-failure.md)唯一合成运行失败；[离线诊断](front-quality-p0-1-offline-diagnostics.md)六纯测试/私有 main compile-only | 无数据路径成功；原 cleanup 汇总 false/四端口独立检查缺口不改。私有源码未发布、没有新 runtime，后继可执行验证路径/释放决定仍待审 |
| P0-2：NOT ACCEPTED；N1–N4 gated | [有限快照](front-quality-p0-2-current-state.md)、[阶段计划](../plans/front-quality-p0-2-readonly-detector.md)、[候选合同](../design/front-quality-p0-2-input-contract.md) | 代理布尔不证明实际路径/归属，标签不证明物理身份；Get-NetRoute 拒绝保留。Unknown/UI/retry 等仍待裁定，classifier/collector/现场/绑定未因文档通过 |
| R2：HOLD | [R2 报告](release-r2-license-evidence.md)、[M2](../m2-clash-rs-license.md)、[M3](../m3-wintun.md)，固定来源/许可文件及相似性证据 | tun-rs helper 来源待澄清，不能据相似性认定法律归类或独立实现；公共头 grant 不外推。sock2proc 仅补丁构建移除；实际 DLL、完整图与 NOTICE/修改声明仍须绑定包 |
| 离线 MSI 原型：#140 已完成 | [原型计划/执行记录](../plans/offline-msi-feasibility-prototype.md)、[报告](offline-msi-feasibility.md)，已审锁、四测试、真实合成 MSI 表/CAB/摘要与 CI | 两个合成 payload、service=None、四项快捷方式组移除；未运行 MSI，无 Start Menu shortcut。不是最终格式决定，不证明服务/WFP/升级卸载/journal/签名/clean-VM |

以上表格是报告适用性盘点；未新增对当前候选的运行或安全证明。主计划历史段落保留当时 pending 用语，当前 A–F 状态读其顶端/执行状态及 D 索引决定，不能挑旧句重开阶段。

## 产品负责人待决定项（不在本文选择）

| 决定项 | 当前依据 / 未决时精确停止点 |
| --- | --- |
| 首发质量范围 | [总发行计划](../plans/release-and-installer.md)要求明确选择；[R1 scope](../plans/release-r1-scope-proposal.md)和[R4](../plans/release-r4-packaging-options.md)列完整 P0/N 必需；[冻结提案](../plans/release-r1-freeze-proposal.md)已记录冲突并待确认。不能默认纳入或排除，不凭本文启动依赖该决定的实施 |
| Windows 最低版本/build 与架构 | [现有盘点](release-r1-inventory.md)区分 Windows x64 hosted CI、旧现场与官方 DLL 多架构。需明确支持矩阵及 clean-VM 验收；Ubuntu CI 不证明 Linux 产品支持，不能默认所有 Win10/11 或 ARM/x86 受支持 |
| 首发必测与环境限制 | 依据 R3/D 索引逐项指定新装、UAC、picker、睡眠、IPv6、DPI 等必测/限制；限制必须明示，未测不变成通过，不能默认全豁免 |
| sidecar / DLL 及源码组件供应 | 固定版本/patch/features/架构/哈希/签名与图、版权/许可/NOTICE、字体及 DLL 子许可各自核实；随包或外供待定，任何形式不绕 R2 HOLD，不拿 wrapper 根许可覆盖二进制 |
| 包格式 / 技术 / 布局 / ARP / 启动入口 | R4 比较与合成 MSI 可作候选证据，未选 MSI、bootstrapper 或其它格式；工具输出能力不等于活动 guard 安装合同。待决定后才设计真实包 |
| data upgrade / 卸载 / 原子性与恢复 | [发行计划 R4–R5](../plans/release-and-installer.md)及 M5 合同：须决定数据保留/显式删除策略、迁移版本、服务退出与标记删除、journal/中断/补偿及回滚界限；未知 owner/journal 不盲降级或删除 |
| 签名 / 发布身份 / 供应链 | 发布者、证书/密钥保管、时间戳、工具来源、签名顺序、分发与批准人须明确；没有证书/最终包证据，不把未签产物或 CI 当签名通过 |

## 逐项放行 checklist

1. 负责人记录上述范围/版本/架构/限制决定，并核对既有冲突的规格同步清单；本清单合并不代替决定。
2. 每个必需项标明精确候选 main、锁/工具链/features、产物/包摘要、证据等级与缺口；历史结果不重标，新输入变化退回对应门。
3. R2 来源及完整包材料逐项闭合；未闭合只可继续不依赖该决定/分发的离线准备，不下载或拼装未清组件作发行包。
4. 实现按主题小 PR、相关测试/fmt/strict clippy 与必需 CI；安装/M6/升级/卸载/异常/回滚用单独预审 clean-VM 计划及现场释放，独立验证数据/ACL/guard/网络/owner/资源闭合。
5. 缺来源、缺产品决定、缺候选适用证据或未知副作用即 HOLD；只有最终签名包/声明/说明和全部必需证据经明确放行才可能 release-ready，本轮不作该结论。

本轮交付验收仅为每项有主源或明确缺证、引用/隐私/一致性/空白检查及必需文档 PR CI。未决项不自动触发代码、系统查询、安装、服务、WFP、联网、上游联系或发布。
