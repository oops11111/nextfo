# R4b：固定源码补齐与 normal/build 图差异检查点

日期：2026-12-04（Perth）；基线 main `0cd5e67c5565b8ddef8ea3a0f4de317180662304`。
**源码身份补齐可核；本轮树与历史 expected 不一致，R2/R4 继续 HOLD。**
没有构建、执行第三方脚本/宏、生成安装产物、运行测试、安装或签名，不作法律清权结论。

## 依赖、范围与执行边界

依赖[R4a](release-r4a-msi-tool-surface.md)、[发行计划](../plans/release-and-installer.md)、
[工具根](../../tools/msi-source-audit/Cargo.toml)及[历史 expected](../../tools/msi-source-audit/expected-packages.json)。
只在独立干净 worktree 内的私有目录获取固定 Git 源和精确原归档，验证身份、读取 manifest/
许可材料及八个历史 build entry；数据未放入主工作区或作为产品依赖。
没有运行取得的源码。第一次固定 Git 校验因 PowerShell 参数展开失败，修正为显式参数后成功；
该 wrapper 错误不是 hash mismatch，未改源来满足校验。

embala 固定 commit `a9da33563504e8b9848b8159d95e817aa5cb18d5`，
tree `00f05a24b538844faf9b173f56c13450effdc0d5`与
[上游固定对象](https://github.com/hurricanehrndz/embala/tree/a9da33563504e8b9848b8159d95e817aa5cb18d5)一致。
隔离 bare 源与 Cargo 管理 checkout 分别核 commit/tree；版本0.17.1来自固定仓库manifest，
没有将其冒称为已独立核验的 embala-msi registry 发布归档。

## 源身份与材料：补齐不等于授权通过

| 精确原归档 | SHA-256（与工具锁及 expected 一致） | 读取的声明 / 根材料 |
| --- | --- | --- |
| byteorder 1.5.1 | `34fb07aac3b9f547c7af8dc897dfe73c10847b6c71130c364bdd7891d979c816` | Unlicense OR MIT；COPYING、LICENSE-MIT、UNLICENSE |
| cab 0.6.0 | `171228650e6721d5acc0868a462cd864f49ac5f64e4a42cde270406e64e404d2` | MIT；LICENSE |
| cfb 0.16.0 | `fef29b910ef2b9dbecc60168d1568d643c633b0518af970c17e83bd5f6e2c94f` | MIT；LICENSE |
| lzxd 0.2.7 | `c17f346186eccb574ba5581acefc514f0c70a642db4f96e245034a0a158a7168` | MIT OR Apache-2.0；LICENSE-APACHE、LICENSE-MIT |
| msi 0.11.1 | `d152e3015f63c656d51617047e0516ffa055874fc11e7bdbda83b7a96cb84354` | MIT；LICENSE |

五个归档均先验证 checksum，再只读tar成员/manifest；拒绝越界及链接，未执行或安装。
根命名材料合计 **8项**，逐项字节数/摘要私有保留；没有把根许可覆盖所有源码/数据。
Cargo取得的历史expected所列 **41个registry原档全部独立复算匹配**，其中40个出现在本轮树；
另一个serde_core仍在锁/cache中。固定Git源是另一个包，不混入registry checksum计数。
此项解决本轮源可用性/身份缺口，不解决[cfb/ICU及其它来源链](release-r4-four-lineage-followup.md)、
完整版权/NOTICE适用性或最终payload分发依据。

## 实际命令、锁与图差异

为补齐Cargo认识的缓存，另获授权在worktree内部独立 CARGO_HOME 执行：

~~~text
cargo fetch --manifest-path tools/msi-source-audit/Cargo.toml --locked --target x86_64-pc-windows-msvc
cargo tree --manifest-path tools/msi-source-audit/Cargo.toml --locked --offline --target x86_64-pc-windows-msvc -e normal,build --prefix depth --format '{p}|{l}|{f}'
~~~

**fetch exit0，tree exit0**。fetch仅取锁定source/index，不运行build scripts；
随后tree严格offline/locked。两步前后工具锁摘要不变，产品与工具Cargo manifest/lock无diff。
工具锁Git对象内容SHA-256仍为
`5efeafffea3bf242879b3c9eb4237c43d7bdb6e417556fdcf3d387ba5322a71f`；
expected内容SHA-256为
`cdc198a2dd55649c479434fb1e3b86e0926ec66c1171b8b2182f5baf0f4357b5`。

| 比较 | 实际结果 |
| --- | --- |
| 数量 | 本轮 normal/build 树 **41 external + 1 audit root**；历史expected为42 external |
| serde_core 1.0.229 | 本轮树缺席；expected列alloc。不能把锁/cache存在当活动选中 |
| syn 3.0.10 | 本轮为clone-impls/default/derive/parsing/printing/proc-macro；expected另有extra-traits/full/visit/visit-mut |
| 其余 | 其余40项name/version/features一致；无新增包；原归档checksum如上独立核验 |
| 调查guard | 私有分析脚本的“external数量应为42”断言失败，随后保留真实差异。**未执行仓库check-packages.ps1，不是仓库检查或CI失败** |

本轮tree命令成功不等于通过expected，也不等于完整编译图、dev/其它target或CLI/setup/stub图。
原始tree含私有路径，仅私有保留；没有上传raw metadata/日志或改expected筛绿。

## 八个历史 build entry 的只读源审

均绑定相应expected registry checksum，读取entry及manifest，未运行：
crc32fast 1.5.6、encoding_rs 0.8.44、generic-array 0.14.7、
proc-macro2 1.0.107、quote 1.0.47、rustversion 1.0.23、
serde_core 1.0.229、thiserror 2.0.21。**serde_core不在本轮normal/build树，因此不能称八项均活动。**

crc32fast/quote读取RUSTC版本；generic-array经version_check决定cfg；
encoding_rs仅rustversion cfg判断，不是WHATWG数据生成器；
proc-macro2/thiserror包含编译probe、wrapper/环境分支及OUT_DIR操作；
rustversion写version.expr，serde_core生成private.rs并查询版本。
记录这些潜在副作用不表示本轮执行过它们，也不将未执行probe或生成物的来源/通知适用性视为已完成。
读取的manifest声明和材料中未见本轮可证的不兼容许可证事实；
这不是完整源码/第三方权利、生成数据/生成物或法律兼容性放行。

## 历史scope为何仍需核对

固定manifest能解释本轮树：deranged/time/uuid的serde_core依赖是optional，本轮features不启用serde；
thiserror-impl到syn只要求version3，syn四项额外feature不是默认项。
历史[workflow](../../.github/workflows/msi-source-audit.yml)先取得metadata --filter-platform，
再单独保存normal/build/features树；[summarize](../../tools/msi-source-audit/summarize.ps1)
按normal/build依赖边选包，但原样保存metadata node.features，并未按裁剪后的边重新计算features。
[比较器](../../tools/msi-source-audit/check-packages.ps1)比较metadata衍生audit记录，不直接比较独立tree。
本轮树与该历史metadata节点feature快照不能直接视为同一scope；
Cargo也说明[normal/build树仅接近build图，不保证精确编译等价](https://doc.rust-lang.org/cargo/commands/cargo-tree.html#feature-unification)。

工具README将expected绑定历史artifact15742939826、直接cab/msi锁绑定15750515056。
本轮已知的历史metadata提取副本不可用，未重建过去的具体feature启用边与工具链差异；
**尚未证实差异原因，也未宣布历史expected错误。** 本轮未再运行Cargo尝试消除差异。

## 接受、停止与下一门

仅接受：固定Git及五缺失归档补齐、41个锁定registry原档身份、fetch/tree实际exit及锁不变。
**selected图未与expected一致**；源级/版权/NOTICE、完整工具/stub/payload及R2来源门继续HOLD。
下一门先取得可复核的paired metadata/tree及工具链证据，区分正常构建、测试/dev及metadata scope，
再由Root审差异；不自动收窄expected、不删包/feature、不改锁或安装路线。
随后才可另审生成物及实际payload完整材料；图成功或根许可不自动放行实施/分发。

本PR只新增本文；文档引用、隐私及空白检查与必需CI不代表源许可或安装验收。
原失败和历史证据保留，没有执行产品测试、构建、installer、服务/WFP或现场操作。
