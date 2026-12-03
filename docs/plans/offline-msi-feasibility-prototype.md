# 单阶段计划：embala-msi 离线可行性原型

基线 main `58a966eb507f287d119058614a88ce6b7d1eb5a0`；状态：**计划待审，尚未实现或验收**。
本 PR 只交计划。Root 审查、必需 CI 通过并合并后，另开代码 PR；不据本稿运行安装器。

## 依赖与范围

- 依赖 [R4 比较](release-r4-packaging-options.md)与[独立锁定审计根](../../tools/msi-source-audit/README.md)：embala-msi 0.17.1，固定 commit `a9da33563504e8b9848b8159d95e817aa5cb18d5`，根 default features 关闭。
- PR #136 已合并；Root 已审 Windows x64 normal/build 图及原始许可材料，未见 GPL-family 许可，保留 MIT/Apache/BSD-3/Unicode-3.0 等适用声明。这仅支持本次工具原型，不是整个产品包许可放行。
- 只用全新工作目录中的已知合成 payload，不读取或装包真实 UI/CLI/sidecar/DLL、用户配置、证书或密钥；不产生可发布候选。
- 固定 `service=None`、关闭 PATH 修改、无自定义 registry/脚本动作；只研究 x86_64 MSI 的文件、ProgramFiles 目录及 ARP/启动入口元数据。
- 保持全 Rust，不引入 Lua、WiX、外部可执行工具或新依赖；必要的 MSI 读取使用已审图内现有 crate，直接依赖声明须与锁定版本一致，不改变解析图。

## 交付物（后继单独代码 PR）

1. 在现有独立工具根内新增小型库/测试，以明确命名的原型模式与 audit-only 入口分离；不改变产品 workspace 或根 Cargo.toml/Cargo.lock。
2. 复用已提交的工具 Cargo.lock；任何新增 direct dependency/feature 必须先证明无新增包/版本/feature，否则停止回审，不悄悄更新锁。
3. 固定合成 manifest，精确约束允许的文件名、相对目录、文件数/大小/摘要和输出位置；无任意产品路径或命令参数入口。
4. 生成只存在于自有测试目录的 MSI，然后用 Rust MSI reader 解析实际数据库、CAB/文件内容及属性；文件存在或 build 返回成功不作通过依据。
5. 保留产物摘要、固定输入、命令/退出及表检查结果；仅合成材料可留测试输出，MSI 不入仓库、不发布、不执行。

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
