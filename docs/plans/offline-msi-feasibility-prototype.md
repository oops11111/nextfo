# 单阶段计划：embala-msi 离线可行性原型

对账基线 main `cdc0947a40c98b6a8e165833ff8d0c1524083b7b`（#140 合并）；状态：**约定离线原型已实现并通过限定验证，不是发行安装验收**。
原计划及修订基线为 `9429ae7d3ee37f6ccbc9861c58435a51ef5cd36a`；实现按 `27fd5573f26bd973a26374d3ea8b2643c349ad74` 开发，执行记录见末节。本文不授权运行安装器或发布。

## 依赖与范围

- 依赖 [R4 比较](release-r4-packaging-options.md)与[独立锁定审计根](../../tools/msi-source-audit/README.md)：embala-msi 0.17.1，固定 commit `a9da33563504e8b9848b8159d95e817aa5cb18d5`，根 default features 关闭。
- PR #136 已合并；Root 已审 Windows x64 normal/build 图及原始许可材料，未见 GPL-family 许可，保留 MIT/Apache/BSD-3/Unicode-3.0 等适用声明。这仅支持本次工具原型，不是整个产品包许可放行。
- 只用全新工作目录中的已知合成 payload，不读取或装包真实 UI/CLI/sidecar/DLL、用户配置、证书或密钥；不产生可发布候选。
- 固定 `service=None`、关闭 PATH 修改、无自定义 registry/脚本动作；只研究 x86_64 MSI 的文件、ProgramFiles 目录及 ARP/启动入口元数据。
- 保持全 Rust，不引入 Lua、WiX、外部可执行工具或未经审查的新依赖；必要的 MSI 读取/表编辑使用已审图内现有 crate，直接依赖声明须与锁定版本一致。

## 约定交付物（已由 #140 交付）

1. 在现有独立工具根内新增小型库/测试，以明确命名的原型模式与 audit-only 入口分离；不改变产品 workspace 或根 Cargo.toml/Cargo.lock。
2. 复用已提交的工具 Cargo.lock；任何新增 direct dependency/feature 必须先证明无新增包/版本/feature，否则停止回审，不悄悄更新锁。
3. 固定合成 manifest，精确约束允许的文件名、相对目录、文件数/大小/摘要和输出位置；无任意产品路径或命令参数入口。
4. 生成只存在于自有测试目录的 MSI，然后用 Rust MSI reader 解析实际数据库、CAB/文件内容及属性；文件存在或 build 返回成功不作通过依据。
5. 保留产物摘要、固定输入、命令/退出及表检查结果；仅合成材料可留测试输出，MSI 不入仓库、不发布、不执行。

## 修订：精确移除上游快捷方式关联组（未放宽 registry 合同）

修订依赖：main `9429ae7d3ee37f6ccbc9861c58435a51ef5cd36a` 的本计划及固定 embala commit；该修订已合并，#140 按下述四项关联组实现。
上游 [`tables.rs:363–375`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L363-L375)无条件写 `ShortcutRegistry`：HKCU、`Software\\<publisher>\\<name>`、`installed`、DWORD 1、`ShortcutComponent`。即使 `registry=[]` 仍存在，不能当作 ARP 标准 Property 豁免。
[`Component:249–258`](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L249-L258)以该行作为 Registry KeyPath；仅删除行可能留下失效引用，不能只数 Registry 行就声称一致。

- 范围/交付：在自有合成 MSI authoring 后，以 Rust MSI 表编辑精确识别并删除完整固定关联组：`Shortcut.AppShortcut` 行、`FeatureComponents` 中 MainFeature→ShortcutComponent 行、`Component.ShortcutComponent` 行及匹配的 `Registry.ShortcutRegistry` 行；不改上游源码、不批量删除未知行、不新增 MSI 动作。
- 删除前验证四项全字段、关联及唯一性；任一缺失、重复、篡改、外部引用或额外 Registry 行即拒绝，保留失败输出、不安装。文件组件、其 feature 关系与 ARP Property 必须原样保留。
- 删除后重新打开最终 MSI：Registry 表必须零行，Shortcut 无行；ServiceInstall/ServiceControl/CustomAction 仍不存在。文件/CAB/ProgramFiles 与 ARP 属性符合原固定预期，所有 FeatureComponents/Component/KeyPath 外键无孤立引用。
- 本可行性原型**明确不包含 Start Menu shortcut**；不是发行版启动入口决策。不能只删 Registry 行、遗留失效 KeyPath，不能换成额外 Registry 写入或擅自改属性规避一致性。
- 测试增加实际 writer→固定四项删除→重新解析的正向证据，以及四项缺失/重复/篡改/额外引用拒绝。若 writer/表 API 无法安全编辑完整关联组或不能证明一致性，立即停止并报告，不把“可解析”冒充“可安装”。
- 合成 manifest 与输出保持 **SHA-256** 完整性要求，不以 CRC/SHA-1 替代。若实现需新增包/版本/feature，先更新计划/审计记录、锁定并审清扩展图原始许可/NOTICE，再开始使用；不兼容或未知即停，产品 Cargo.lock 不改。

## 测试与通过条件

| 检查 | 必须取得的证据 / 失败停止 |
| --- | --- |
| 内容与布局 | 实际 MSI File/Component/Directory/CAB 对应预期文件和原始合成字节；x64 ProgramFiles 目录链正确，无额外 payload。ARP 产品名/版本/发布者及卸载可见性相关 Property 与预期一致；如含快捷方式，目标严格为指定合成文件 |
| 禁止能力 | 实际数据库无 ServiceInstall、ServiceControl、CustomAction 表/动作；无嵌入 Binary stub、服务启动/停止/删除序列、自定义 registry/PATH 或 Lua。ARP 所需标准 Property 不误当自定义 registry 许可 |
| manifest / 路径拒绝 | 在写 MSI 前拒绝绝对路径、UNC/盘符、`..`、路径分隔符伪文件名、重复目标、未列入 manifest、摘要/长度不符；拒绝源/目标或其祖先 symlink/reparse。负例证明没有输出文件/副作用 |
| 路径测试边界 | 纯假文件元数据测试所有拒绝谓词；允许时另用自有合成目录验证实际读取。需要提升才能创建 symlink 的环境不提升、不伪称 native 覆盖，记录测试边界；不把词法 containment 称 atomic no-follow |
| 可复现与失败 | 同样合成输入重复 authoring 的表/文件语义一致；若声称字节确定性，必须实际比对摘要。未知 I/O/并发改变立即失败，不覆盖未知文件、不删非自有路径 |
| 离线检查 / CI | 工具根 `cargo fmt -- --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`；实际测试数与退出码留证。CI 对工具根执行定向命令并继续全部必需 Windows/Ubuntu 检查；锁与产品 Cargo 文件不变 |

本次原型的通过只表示固定合成 MSI 的 authoring/解析与拒绝合同成立。
任何必须依赖真实安装、外部工具、新包/feature、提权或不明许可证的步骤均停止，不为凑绿放宽门槛。

## 明确不覆盖与后继门槛

不运行 msiexec，不安装/启动/删除服务，不修改 WFP、网络、Program Files、ARP 注册表或系统设置，不签名、不下载第三方二进制。
本原型**不决定最终安装技术/包格式**，不证明守卫感知的升级/卸载、SCM 实际 Wait、配置/AOG 保留、journal/回滚、中断恢复或 M6 干净 VM 验收。
这些仍按[发行计划](release-and-installer.md)分段审查；TUN 来源/DLL 许可 HOLD、质量 P0/N 必需交付及签名门槛均不改变。
实现后由 Root 审精确 diff/锁/图/测试并待全部必需 CI，通过才讨论下一阶段；不自动进入现场安装或发布。

## 执行记录：#140 的限定离线结果

- 最终实现 head `6430b5983e12bd44b8452bf13cba9b3de82ce34e`，已合并为上述 `cdc0947…`；详见[实现报告](../reports/offline-msi-feasibility.md)。没有修改产品 Cargo 文件或发行默认行为。
- 工具锁 SHA-256 `5EFEAFFFEA3BF242879B3C9EB4237C43D7BDB6E417556FDCF3D387BA5322A71F`；Cargo 实际生成，只增 cab/msi 直接 root 边，42 外部包版本/source/checksum/features 保持已审图。
- 最终 locked source audit run `47153389706` / artifact `15749547040`、原型 run `47153389790` / artifact `15749897070` 均 success；标准必需 CI `47153389891` 的 Windows/Ubuntu 全部成功。fmt、strict clippy 与实际 **4 tests passed / 0 failed / 0 ignored**。
- 四项测试为 `real_authoring_edit_cabinet_tables_and_owned_cleanup`、`manifest_and_path_fail_before_any_msi_output`、`tuple_missing_duplicate_mutated_and_external_reference_refuse_edits`、`symlink_and_windows_reparse_flags_are_rejected`；分别验证真实 writer→四项编辑→重开表/CAB原字节与自有清理、输入完整性/路径拒绝、关联组拒绝、纯链接标志拒绝。
- 最终合成 MSI SHA-256 `06e539dddd228fae5638092eb821cf906ca71a60667194da4c2795d5d728b862`；两次 authoring 最终字节一致。文件未入库、未分发、未运行或安装；输出只有合成 payload。
- 本地 offline test 缺固定 Git 缓存的 exit101，以及首次 resolve 因工具锁未更新的 exit101 均在报告保留；后继锁定通过不删除失败。
- 未覆盖真实 msiexec、新装/M6/升级/卸载、活动 guard、SCM owner、配置/AOG 保留、journal/回滚、签名或干净 VM；Windows 原生 junction/需权限的 symlink 未创建。纯 flag 测试不冒充原生链接覆盖，词法/祖先检查不冒充 atomic no-follow。
- 最终安装技术与 R1/R2/R4 产品决定不由本结果代替；TUN 来源/DLL 许可 HOLD、质量 P0/N 与发行门槛保持。下一阶段须另行规划审查，不自动进入现场。
