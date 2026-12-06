# R4a：MSI library 与 CLI/setup 构建面边界

2026-12-04（Perth）；Nextfo main `ac41f01b7815a977a50d1fe2ec239193a9042a8b`。
**只接受本次静态范围区分和缓存身份观察；最终 selected 图未解析，R4/R2 HOLD。**
没有构建、生成 MSI/EXE、执行脚本/测试/安装、签名或下载二进制，也不作法律清权结论。

## 依赖、范围与本次结果

依赖[发行计划 R4](../plans/release-and-installer.md#r4包形态签名与产物方案)、
[已采纳的条件 MSI 优先级](../plans/release-r1-adopted-planning-baseline.md)、
[既有材料审计](release-r4-msi-source-material-audit.md)和[最终库存缺口](release-r4-final-payload-inventory.md)。
固定上游 `hurricanehrndz/embala@a9da33563504e8b9848b8159d95e817aa5cb18d5`；
版本0.17.1来自该commit的workspace manifest及本地工具Git pin；本轮没有独立核验同名crates.io发布归档或其checksum，不采用搜索索引版本信息。
只读 GitHub 固定文本/tree及本地既有发布归档，工作在独立干净 worktree。
本报告不重开已接受的合成原型或逐包审计，不把历史工具图变成最终发行图。

实际运行的唯一 Cargo 查询为：

~~~text
cargo tree --manifest-path tools/msi-source-audit/Cargo.toml --locked --offline --target x86_64-pc-windows-msvc -e normal,build --prefix none --format '{p} | {l}'
~~~

**exit 101**：无法在 offline 模式 checkout 固定 embala Git 依赖，本地缺可用 Git checkout。
原错误阶段为 failed to get/load source for embala-msi，随后提示 can't checkout / offline。
私有保留完整错误，不公开其中绝对路径；没有放宽 offline、fetch 依赖或改 TLS。
这不是 selected 图成功，更没有完成 CLI/setup/runtime 的 normal/build/dev/target 图解析。
早先本地 clone 也因 Git signal-pipe error 5 失败；随后在干净 clone fetch main并新建独立 worktree成功，
该仓库准备动作不代表依赖下载或 Cargo 查询成功。

## 三层图与材料证据

| 层次 | 可核验事实 | 不可外推 / 下一门 |
| --- | --- | --- |
| 既有 library 审计根 | [manifest](../../tools/msi-source-audit/Cargo.toml)只选 embala-msi 固定 rev/default-features=false，另有已审 sha2/std、cab/msi；[expected](../../tools/msi-source-audit/expected-packages.json)为历史 Windows normal/build 的42外部包 | 不是完整 embala CLI、dev union、其它 target 或最终 installer 图；本次未重现 feature/edge 解析 |
| 固定锁对应 | Git对象内工具锁 SHA-256 `5efeafffea3bf242879b3c9eb4237c43d7bdb6e417556fdcf3d387ba5322a71f`；expected JSON SHA-256 `cdc198a2dd55649c479434fb1e3b86e0926ec66c1171b8b2182f5baf0f4357b5`；42项 name/version及适用registry checksum与锁逐一一致 | 锁身份匹配不证明 target/features 精确选中；上游 workspace 锁也不能替代 Cargo 解析 |
| 当前 registry cache | 对expected中的41 registry包逐个查找原 .crate，36个SHA-256与expected一致，无已检查归档checksum不符；读取这些归档实际manifest及根命名材料，计算78项摘要 | 此为名称扫描/内容摘要，不是78项适用性或完整源级授权审查，不包括所有子目录/源码内通知 |
| 当前缺失 | byteorder 1.5.1、cab 0.6.0、cfb 0.16.0、lzxd 0.2.7、msi 0.11.1的原归档在本轮规范cache缺失；另有固定Git包无法offline checkout | 不是没有许可证或不兼容结论；[既有发布源报告](release-r4-published-source-followup.md)及历史artifact证据仍保留，但不能称本轮从cache重验了缺失包 |
| 原始材料 | 私有逐项记录包含包/version/expected与actual checksum、根材料相对名/字节数/SHA、manifest声明；33906 bytes，SHA-256 `f4bb457ebbe65bd30e669e642f9f208ad61201c244751c1482fa6025079ea19f` | 不公开许可全文/源代码或本机路径，不生成最终NOTICE；材料是否存在与可分发是不同问题 |

36包中实际manifest声明分组如下，仅供材料定位，不作兼容性推论：

| 包 / 精确版本 | 实际声明 |
| --- | --- |
| adler2 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| block-buffer 0.10.4、cfg-if 1.0.5、cpufeatures 0.2.17、crc32fast 1.5.6、crypto-common 0.1.7、deranged 0.5.9、digest 0.10.7、flate2 1.1.11 | MIT OR Apache-2.0 |
| num-conv 0.2.2、powerfmt 0.2.1、proc-macro2 1.0.107、quote 1.0.47、rustversion 1.0.23、scopeguard 1.2.0、serde_core 1.0.229、sha2 0.10.9、simdutf8 0.1.5、syn 3.0.10、thiserror 2.0.21、thiserror-impl 2.0.21、time 0.3.55、time-core 0.1.9、typenum 1.20.1、web-time 1.1.0 | MIT OR Apache-2.0 |
| core_detect 1.0.0、version_check 0.9.5；fnv 1.0.7 | 分别原样为 MIT/Apache-2.0；Apache-2.0 / MIT |
| multiversion_no_op 1.0.0、uuid 1.29.3 | Apache-2.0 OR MIT |
| generic-array 0.14.7、simd-adler32 0.3.10；sha1_smol 1.0.1 | 分别为MIT；BSD-3-Clause |
| miniz_oxide 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| encoding_rs 0.8.44；unicode-ident 1.0.27 | 分别为 (Apache-2.0 OR MIT) AND BSD-3-Clause；(MIT OR Apache-2.0) AND Unicode-3.0 |

版权、文件级不同许可和生成数据通知仍以[逐包源审查](release-r4-source-audit-batch-8.md)及其链接、
[四链报告](release-r4-four-lineage-followup.md)为限；不能用上表覆盖sha1_smol文件级MIT、
encoding_rs数据BSD、Unicode或Deno等独立材料。cfb/ICU等来源/notice映射未知继续HOLD。

## 固定源码：library-only 不等于完整工具链

所有上游链接均固定同一commit；完整tree响应未截断。

| 对象 / 固定主源 | 实际静态观察 | 分发/审计边界 |
| --- | --- | --- |
| [embala-msi manifest](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/Cargo.toml) | 只有cab/cfb/msi/thiserror/time/uuid正常依赖，无自己的build.rs、feature或dev-dependencies声明；tests/build.rs是集成测试源 | 无声明不等于已解析host/proc-macro/dev feature图；其传递依赖仍有build targets |
| [library build](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs#L190-L221) / [cabinet](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/cabinet.rs) | 核七个正常src模块：读取调用者staged文件，生成内部MSZIP CAB并写MSI数据库；未见include_bytes/include_str/Command或setup stub引用 | 此library路径不要求嵌入setup EXE；工具Rust代码不自动成为MSI安装文件，但输出表/数据的通知适用范围不能据此全部豁免 |
| [tables](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs) | 创建File/Media/Component/Feature、ARP属性、Shortcut/Registry/Upgrade等；可选ServiceInstall/ServiceControl，未见Binary/CustomAction表 | 通用writer会写shortcut marker；#140只对固定合成例删除四元组。原生service表不证明Nextfo guard/journal/rollback合同 |
| [embala CLI manifest](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala/Cargo.toml) | 普通依赖同时包含embala-msi/nupkg/pkg/setup及其它工具包；dev另有overlay/apple-xar/flate2/zip | 仅选择MSI命令不能据manifest声称CLI构建排除了setup；尚无完整CLI精确图/全部原始许可审查 |
| [setup manifest](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup/Cargo.toml) / [source](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup/src/lib.rs#L35-L38) | compile-time include_bytes两架构setup-stub.exe，输出可含payload ZIP、Lua及卸载stub overlay；[build.rs](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup/build.rs)要求预制stub存在 | 固定Git tree无这两EXE；build说明其为生成物，源码注释却称committed，以实际tree/build门为准。本轮不生成/下载stub，缺实际字节/源/构建/声明即HOLD |
| [runtime manifest](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/Cargo.toml) / [build.rs](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-setup-runtime/build.rs) | 正常mlua lua54+vendored及serde/overlay，Windows另有winsafe/zip/sha2/windows-sys；build调用zig处理资源 | 不是library的42包图；涉及vendored C/Lua、GNU/gnullvm stub及外部工具。没有完整工具/生成物许可审查，不接入或沿用Rust-only放行 |
| [包LICENSE](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/LICENSE) / [根LICENSE](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/LICENSE) | 同blob `8dde1c3eba41e2d4e0537bff1944d763620e70f7`，MIT/Carlos Hernandez；六src另声明Deno authors/MIT | 不能抹去第三方归属；固定tree命名扫描无NOTICE/COPYRIGHT对象也不证明没有源码内义务，Deno确切port revision仍按四链HOLD |

## 实际进入 MSI 的对象与停止门

library把调用者文件清单打入CAB，另生成表、summary及可选图标/入口等数据；
它不自动提供Nextfo UI/CLI/sidecar/DLL或随包声明。实际“哪些文件被安装”必须由最终
MsiSpec/staged files、实际File/Media/CAB及目的目录绑定后核对，本轮没有这样的最终候选，
也没有新生成MSI。setup EXE分支的stub、Lua、overlay不能混称MSI library输出。
历史两TXT合成包与真实产品包、构建工具和会被分发的stub三者严格分离。

本次可接受：固定源码分支/嵌入边界、36归档身份与78根材料摘要、离线解析失败的精确限制。
不能接受：最终normal/build/dev/target全图、全部源码/版权/NOTICE适用性、stub/payload字节、
生命周期/API、签名、clean-VM或发行就绪。**R4/R2仍HOLD，不释放installer实施。**
下一门先补齐可审的固定Git source/index缓存后另行offline locked解析（不执行build scripts），
分别固定library与任何拟选tool/stub的图；再逐包/生成物映射完整许可及最终payload。
不兼容即停止路线；未知保留，不自动换installer，不下载受限服务材料或二进制绕门。

本PR只新增本文；链接、隐私、空白和必需CI仅验证文档，不将CI写成安装/法律验收。

## 固定 library API 与 Nextfo 服务/生命周期合同的静态矩阵

日期：2026-12-04；本补记基线 main `539708e02091c5705b64e684bbc4cebda76dcc33`。
依赖[发行门](../plans/release-and-installer.md)、[R4生命周期合同](../plans/release-r4-packaging-options.md)
及[M5服务策略](../policy/m5-service.md)。仅技术可表达性，不生成MSI或执行安装。

固定writer [ServiceSpec/API](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs#L51-L80)
blob `d8538ead171a968f77fa631a37aca912a31bdf96`；
[tables.rs](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs)
blob `7dbb496613fc40868397f8abd92f1c52d36b233d`。
当前[SCM注册合同](../../crates/nextfo-service/src/windows/scm.rs#L34-L47)可与下表交叉核对。

| Nextfo合同 | 固定writer事实 | 静态判定/调用方差额 |
| --- | --- | --- |
| 固定名称、own-process、LocalSystem、自启 | ServiceSpec含name/start/executable/arguments；write_service写ServiceType=16、Auto=2、StartName=NULL | 可表达这些字段；不证明实际注册/权限或可执行文件信任通过 |
| BFE启动依赖 | tables.rs L649无条件Dependencies=NULL；ServiceSpec无依赖输入 | **现API不能表达现有BFE依赖**。不得把默认服务表等同当前SCM合同；不在本阶段改writer/后处理表 |
| 服务exe与UI分离 | service.executable可选独立payload，服务关联该文件component | 可表达文件选择；固定image、参数、ACL/可信路径及升级时owner校验仍须另审 |
| stop/卸载的实际终态及guard保留 | ServiceControl安装时start/stop、卸载时stop/delete，Wait=1；没有Nextfo guard/journal调用 | 标准动作不证明session/child实际Wait、SCM真删除或marked-for-deletion区分；不能替代M5显式卸载/guard合同 |
| MajorUpgrade/回滚 | Upgrade与降级LaunchCondition存在；RemoveExistingProducts=1401，在InstallInitialize=1500前 | 是先移除旧产品的固定排序，不证明新版本失败时旧部署/SCM/WFP恢复；无Nextfo持久journal、旧owner退出及版本目录切换协议 |
| ProgramData/用户数据/ACL | 本次API及write路径未提供Nextfo配置/journal/ACL生命周期输入 | 缺实现合同映射；不能从“未把用户数据列入payload”推定保留/权限/恢复通过，调用方仍须精确清单及独立验证 |
| 无CustomAction边界 | 固定library写标准service/upgrade表，既有R4a未见Binary/CustomAction表；未接CLI/setup/runtime | 可记录此源码范围的未见；缺失的guard/依赖/journal工作不因此自动完成，也未证明必须增加CustomAction |

标准语义仅以 Microsoft [ServiceInstall](https://learn.microsoft.com/en-us/windows/win32/msi/serviceinstall-table)、
[ServiceControl](https://learn.microsoft.com/en-us/windows/win32/msi/servicecontrol-table)及
[RemoveExistingProducts](https://learn.microsoft.com/en-us/windows/win32/msi/removeexistingproducts-action)
为准：StartName空对应LocalSystem；Wait=1最多等30秒；旧产品移除位于
InstallValidate与InstallInitialize之间时先移除旧应用。writer注释不能把这些
提升为Nextfo有界停止、完整owner终态或跨SCM/WFP/网络事务的证明。

新增接受仅此API/表/合同差额矩阵。BFE依赖为具体可表达性缺口，其余生命周期、
权限/数据保留和实际回滚仍未证明；**不是选型否决、实现授权或运行时验收**。
无Cargo、构建、测试、MSI生成、系统/服务操作、产品/依赖/锁变更。
R2/R4来源许可、生成数据、最终tool/stub/payload、签名及clean-VM门均继续HOLD。

## BFE Dependencies：已锁定 msi API 的静态补表达边界

日期：2026-12-04；基线 main `a8d131ea9d7940895d3d9eb3ea6a2153745ffa17`。
[工具锁](../../tools/msi-source-audit/Cargo.lock)与[活动基线](../../tools/msi-source-audit/active-packages.json)
均选中 msi 0.11.1、features为空，registry checksum
`d152e3015f63c656d51617047e0516ffa055874fc11e7bdbda83b7a96cb84354`。
现有缓存原归档SHA-256独立复算匹配；仅内存读取gzip-tar，不展开或执行。
归档VCS指向 `d9d54af0a1682de73052e115b7729122a8bbf4b2`；
下列三个固定上游文件blob与归档原始文件Git摘要相同：

| 源文件/API | 固定blob / 静态事实 |
| --- | --- |
| [src/lib.rs L37–44](https://github.com/mdsteele/rust-msi/blob/d9d54af0a1682de73052e115b7729122a8bbf4b2/src/lib.rs#L37-L44) | `21013b26f5be4a92864430d6060b178e4d1ce53a`；open_rw以read/write打开既有文件，不create |
| [package.rs update/flush](https://github.com/mdsteele/rust-msi/blob/d9d54af0a1682de73052e115b7729122a8bbf4b2/src/internal/package.rs#L740-L810) | `a6f23bb0c448d9e4d6f7b039863584b67d156a67`；update_rows接受Update，flush返回错误；Drop会忽略finisher错误，不能只依赖Drop验收持久化 |
| [query.rs Update](https://github.com/mdsteele/rust-msi/blob/d9d54af0a1682de73052e115b7729122a8bbf4b2/src/internal/query.rs#L611-L731) | `d1b8949c80c62af3ba9d24d0ed7b1776001b0389`；table/set/with可限定列和条件；无条件会更新所有行，返回值不提供影响行数；源码明确尚未验证外键 |

Microsoft [Dependencies格式](https://learn.microsoft.com/en-us/windows/win32/msi/serviceinstall-table#dependencies)
规定服务列表的Null分隔及Formatted `[~]`表示法。故BFE值可以作为该字符串列的
authoring输入表达；不是把原始NUL随意写入字符串，也未实测格式展开/SCM结果。

现有API提供“重开后只设Dependencies”的技术机制，但调用方必须先读出唯一固定
AppService行并校验名称、全部原列及component关系，缺失/重复/变异即拒绝；
不能只靠Update成功推断只改一行。必须显式flush、关闭并重新读取验证，
以及比较所有其他表/流、CAB/payload和summary；本轮未编写或执行这些验证。

固定embala在flush/drop后调用[resort::finalize](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/resort.rs#L115-L117)
修表行string-id排序及时间戳，但该函数是pub(crate)，模块亦非公开API。
因此不能假定外部工具可调用它；reopen/update后的string pool、表排序/可读性和
可重复字节仍须另审合成验证，不能由列API存在就认定writer输出不受破坏。

本轮增量仅为checksum绑定的API机制及具体安全验证差额。**不是获批补丁设计、
实现授权或BFE实际注册证明**；没有代码/依赖/feature/锁变更、Cargo、构建、测试、
MSI生成、下载或系统操作。原BFE缺口尚未实现，输出正确性、生命周期与R2/R4
来源/许可/payload门继续HOLD。

## 后续活动覆盖状态索引

[Deno port固定文件状态补核](release-r4-deno-port-state-evidence.md)绑定3bf6830、
port前最近desktop.rs状态1d0ea858及六模块blob延续，并记录101ef287的MSI shortcut变化；
最近状态不证明实际复制revision，来源/通知及R2/R4 HOLD不变。

[R4d后41项覆盖对账](release-r4-active-source-coverage.md)区分当前活动图与本报告历史
42项metadata范围：serde_core inactive、syn feature收窄，其余身份不变。原exit101/
36归档等本轮历史结果不改写；后续缓存/解析证据见R4b–R4d，材料与最终通知/发行门仍HOLD。

## R1 布局与入口：固定 authoring API 补核（2026-12-07）

**阶段合同：** 依赖 main `e0bb2f39e24d881745324db31096270d027052ee`、
[R1 第6/9/10项](../plans/release-r1-adopted-planning-baseline.md)、
[合成原型边界](../plans/offline-msi-feasibility-prototype.md)及
[最终 payload 库存](release-r4-final-payload-inventory.md)。
范围仅固定 embala-msi 0.17.1 的布局/入口表达；交付下表，不选择产品路径、
服务镜像切换方案或安装动作。既有服务/生命周期矩阵、BFE 后处理和合成验证不重做。
验证只读固定对象、完整源码/API 搜索与文档链接/隐私/空白；验收仅可复核静态事实。
对象/搜索覆盖不足即标 `NOT_ESTABLISHED`，若需运行或产品裁定则停止该子项；
不生成、下载或执行 MSI/EXE，不运行 Cargo/Nix/生成器或系统操作。

**覆盖证据：** 固定 commit `a9da33563504e8b9848b8159d95e817aa5cb18d5` 的
[root tree](https://github.com/hurricanehrndz/embala/tree/a9da33563504e8b9848b8159d95e817aa5cb18d5)
为 `00f05a24b538844faf9b173f56c13450effdc0d5`，recursive 响应 `truncated=false`。
读取 crate 的完整 `Cargo.toml`、README 和全部七个正常源模块：
`lib.rs`、`tables.rs`、`cabinet.rs`、`guids.rs`、`version.rs`、
`summary.rs`、`resort.rs`；manifest 未声明额外 lib 路径/feature/build target。
上述九个文本对象的 UTF-8 字节数和 Git blob SHA-1 均独立复算，与固定 tree 一致。
未把 `tests/build.rs` 当作 build script；本轮不重跑或外推测试。
完整正常源搜索 `pub`/模块声明及
`journal|rollback|LockPermissions|MsiLockPermissionsEx|SecureObjects|security_descriptor|ACL`，
后组未匹配；同时核对实际 `build → stage/write/finalize` 调用和所有 MsiSpec 字段。
这只界定本固定 crate 的公开输入/实现观察，不排除调用方后处理、标准 MSI 机制或
传递依赖的能力；本追加不据此作 crate 整体 `API_ABSENT` 断言。

| R1 合同 / 状态 | 固定源码证据 | 仍需的合同或证据 |
| --- | --- | --- |
| per-machine 根：`SOURCE_CONFIRMED`；保护 ACL：`NOT_ESTABLISHED` | [Directory L194–230](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L194-L230)写 ProgramFiles64Folder→INSTALLDIR/display_name；[Property L432–435](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L432-L435)写 ALLUSERS=1 | 表值不证明实际目录解析、继承/最终 ACL、链接或 SYSTEM 可信文件边界；未观察安装 |
| 版本子目录与相邻 UI/CLI 表达：`SOURCE_CONFIRMED`；版本切换协议：`NOT_ESTABLISHED` | [FileSpec/MsiSpec L111–150](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs#L111-L150)接受各 dest；[stage L98–155](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L98-L155)按 dest 祖先建目录、分配文件父目录。目录路径推导使用 dest/display_name，并不自动把 spec.version 加入路径 | 调用方须明确每个版本目录及相邻文件；不证明真实文件存在、受保护、服务已停止或切换可恢复 |
| 固定服务入口与 UI 文件分离：`SOURCE_CONFIRMED`；安全升级：`NOT_ESTABLISHED` | [ServiceSpec L67–78](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs#L67-L78)可指定与 main_executable 不同的 payload dest；[write_service L627–654](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L627-L654)把服务绑定到该文件 component | 不自动提供固定 launcher/版本指针、镜像校验、真实旧 owner Wait 或 journal。既有服务/guard/回滚矩阵的缺口保持 |
| ARP 元数据：`SOURCE_CONFIRMED`；系统注册结果：`NOT_ESTABLISHED` | [Property L407–455](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L407-L455)写产品/发布者/版本/描述及可选 homepage | 不证明 ARP 实际显示、卸载权限或产品身份/签名接受 |
| Start Menu 指向 UI 的 authoring：`SOURCE_CONFIRMED`；跨用户行为：`NOT_ESTABLISHED` | [stage L160–169](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L160-L169)把 main_executable 映射为文件 key；[Shortcut L347–374](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L347-L374)目标为该 key、WkDir=INSTALLDIR，并无条件写 HKCU shortcut marker | [Component L232–258](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/tables.rs#L232-L258)以该 registry 行为 KeyPath。不能从 ALLUSERS 或快捷方式表推定所有用户的创建、修复、启动/卸载行为；原型删除关联四元组不证明发行入口 |
| journal/rollback、默认卸载保留配置：`NOT_ESTABLISHED` | 本次完整输入/实现核对未新增 Nextfo 专用合同证据；沿用上文生命周期矩阵及 R1 第9/10项 | 未将配置放入 payload 不等于已证明保留其存在性/字节/AOG；标准 RemoveFiles/ServiceControl 不证明 guard-safe 真删除、跨版本恢复或独立 owner 终态 |

本轮只补齐布局/入口的精确源码映射。没有更改产品、依赖、锁或实际包，
没有把表能力、源码搜索或旧合成原型提升为 Windows 安装行为。
实际 payload/ACL/服务/用户数据/journal/回滚/签名、源与 NOTICE 适用性仍须独立绑定和验收；
**R2/R4 HOLD 不变，不释放 installer 实施或发行，也不作法律结论。**
