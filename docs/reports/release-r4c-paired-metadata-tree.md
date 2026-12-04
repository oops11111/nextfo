# R4c：同次 metadata / tree 配对范围复核

日期：2026-12-04（Perth）；基线 main `e9de0435f31427300718ee54a72b38c5a7338c3d`。
**当前 metadata 衍生记录可复现历史 expected；normal/build tree 仍为不同范围。R2/R4 HOLD。**
本轮解释[R4b](release-r4b-source-graph-checkpoint.md)的41/42差额，不宣称历史artifact根因或发行图/许可已清除。

## 输入、方法与实际命令

依赖[工具manifest/锁](../../tools/msi-source-audit/Cargo.toml)、
[expected](../../tools/msi-source-audit/expected-packages.json)及
[现有workflow](../../.github/workflows/msi-source-audit.yml)。
最新main对象最初本地缺失，另获授权仅fetch main后建立干净独立worktree；
没有fetch依赖或更改旧已推送历史。依赖仅使用R4b同一已验证私有CARGO_HOME。

执行前复算41个registry原档checksum全部一致；固定embala
`a9da33563504e8b9848b8159d95e817aa5cb18d5`及tree
`00f05a24b538844faf9b173f56c13450effdc0d5`匹配，checkout tracked diff为零。
Cargo与rustc均1.98.0（分别build `797e8a9bc`、`88d9e12ae`）。
仅查询版本及以下两条命令；依赖网络关闭，均 **exit0**、stderr为空：

~~~text
cargo metadata --locked --offline --manifest-path tools/msi-source-audit/Cargo.toml --format-version 1 --filter-platform x86_64-pc-windows-msvc
cargo tree --locked --offline --manifest-path tools/msi-source-audit/Cargo.toml --target x86_64-pc-windows-msvc -e normal,build,features
~~~

工具锁前后字节摘要一致，产品/工具Cargo输入、expected及选择器均未修改。
未运行任何第三方build script/宏、PowerShell审计脚本、build或test，也未生成/执行安装产物。
对JSON作标准库只读分析，复刻选择器的遍历规则，不执行仓库summarize/check-packages脚本。

## 配对结果：scope差额可以复现

| 比较面 | 当前配对结果 |
| --- | --- |
| metadata全体 | 43个package/node，含审计根；不是另有未展示的隐藏parent |
| 按summarize规则选取 | 从root沿normal/build dep-kind可达，42 external + root |
| 对历史expected | name/version/source/features逐项零差异；对应41个registry checksum由同锁及原档复核，Git源由固定commit/tree复核 |
| normal/build/features tree | 41 external + root；与R4b normal/build树的包集合和相关feature观察一致 |
| serde_core 1.0.229 | metadata存在time 0.3.55→serde_core的normal/null-target边，serde_core node.features为alloc；tree无此包/边 |
| syn 3.0.10 | metadata thiserror-impl→syn node有extra-traits/full/visit/visit-mut；tree仅显示默认clone-impls/derive/parsing/printing/proc-macro及default，没有这四项 |

fixed manifest仍将time的serde_core声明为optional，time的metadata features仅alloc/default/std；
thiserror-impl的syn声明没有请求额外features。
因此当前workflow summarizer的normal/build BFS没有排除本例未激活的optional边，
并复制metadata的宽feature union；它重现42项expected，却不是严格活跃normal/build树。
这是当前选择/feature比较方法的缺陷，不是新的包或锁漂移。
能确认的是**当前两种Cargo输出本身给出不同的边/feature快照**，
不能据此猜某个dev依赖、host/target切换或具体Cargo内部resolver机制就是原因。

[选择器](../../tools/msi-source-audit/summarize.ps1)只筛dep-kind；
metadata已经提供的time→serde_core normal边会被遍历，syn的node.features则被原样保存。
[比较器](../../tools/msi-source-audit/check-packages.ps1)比较的是这些metadata衍生记录，
不是另存的tree。这足以说明本次为何可同时得到“metadata 42且匹配expected”和“tree 41且syn更窄”：
**两者的输入/投影范围不同，不能把42一律称为已证明的实际normal/build编译图。**

Cargo官方也将[normal/build tree描述为接近build图而非精确编译保证](https://doc.rust-lang.org/cargo/commands/cargo-tree.html#feature-unification)；
[metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html)的resolve/node features和依赖kind须按自身语义解释。
本轮没有编译来证明最终unit graph，更没有更新expected迎合tree。

## 私有证据绑定与历史限制

原始metadata/tree含本机路径，仅私有保留，不提交JSON、源码、许可全文或日志。
以下为本次**实际输出字节**摘要，不声称是路径无关的canonical公开图：

| 私有对象角色 | bytes / SHA-256 |
| --- | --- |
| metadata输出 | 180920 / `6963005c4251b5861ff3b6b65fbcf4ff21d19ea87501ec07dba03be404b06026` |
| features tree输出 | 8769 / `ea431138c55c5b15463174617076888a81384411667c2a54a4f9e8eed363c945` |
| 配对分析v2 | 2376 / `3809efe7f0bf4f0218968c2995f90d6ef00cd248e96586a12d805bb203f2c5a0` |
| 输入/命令/输出ledger | SHA-256 `8015e536e83abb57232c39f6e9974adc7eebac68341ae7b4c49a849f9485ff63` |

历史expected的来源说明仍是工具README记录的artifact15742939826及后续固定锁。
本次没有取得历史原始metadata/tree/toolchain来做字节级重放；
**当前重现相同metadata选择不证明历史产生过程的确切原因，也不宣布历史expected错误。**
R4b的私有调查断言失败记录保留，不倒写为仓库检查/CI失败或现在通过了安装验收。

## 接受与下一门

本子门仅接受当前paired输出可复核、metadata范围的42项可重现及选择器投影解释。
明确区分：源码身份已核、metadata快照一致、tree范围不同、实际编译/许可/生成物尚未放行。
R2 TUN来源、R4完整工具/stub/payload及版权/NOTICE/生命周期门继续HOLD；
既有42包材料审查可以保留为覆盖证据，不能直接当最终产物内容或法律兼容结论。

下一步另开阶段修复审计选择/feature comparison方法及相应基线，须保留历史expected和证据、
先审判定方法与负例，再作代码/基线变更；不得直接删serde_core或收窄syn让本轮筛绿。
本PR不改审计代码、expected、依赖或锁，也不扩大到历史artifact原因调查或installer实施。
文档链接/隐私/空白及必需CI只验证本文；没有现场、网络探测、安装、服务/WFP或发布。
