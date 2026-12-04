# R4d：活动包/feature 审计门修复

2026-12-04（Perth）；基线 main `f15732d33cb1b61fba0252e3ea59b30f2de03cd0`。
依赖[R4c paired证据](release-r4c-paired-metadata-tree.md)及固定工具锁/缓存。
**仅审计工具修复；不改变产品、依赖、锁、installer或来源结论，R2/R4继续HOLD。**

## 变更与身份边界

新增[active parser](../../tools/msi-source-audit/active-graph.ps1)及
[活动基线](../../tools/msi-source-audit/active-packages.json)，仅使用下列固定formatter：

~~~text
cargo tree --locked --offline --manifest-path tools/msi-source-audit/Cargo.toml --target x86_64-pc-windows-msvc -e normal,build --prefix none --no-dedupe --format '{p}|{f}'
~~~

包/feature只来自树；metadata仅映射包身份与声明的feature名称，锁提供source/checksum。
不遍历metadata optional/dev/其它target边来决定活动成员，不复制metadata node.features。
重复依赖只归并树实际打印的feature，结果是包/feature union，不声称完整编译unit/活动边图。

映射须唯一：registry未显示source时，同name/version多source立即拒绝；
Git须精确URL/rev及唯一commit前缀匹配；root仅允许匹配root身份的路径或省略qualifier。
其余path source、未知formatter、缺source/锁身份/checksum、未声明feature、重复feature、
过界/缺换行文本均fail-closed，不降格按名字猜。
每份审计记录写Cargo/rustc、target、edge kinds、formatter、锁及原始tree/metadata摘要。

旧[expected-packages.json](../../tools/msi-source-audit/expected-packages.json)字节不变，
SHA-256仍为 `cdc198a2dd55649c479434fb1e3b86e0926ec66c1171b8b2182f5baf0f4357b5`。
它保留为42项legacy metadata projection及材料审查历史，**不再作release活动图门**。
新基线41外部包，SHA-256 `49812d8d89083422be2d466cb74867d82f9295a118e59c12ebbca9e9ddb009bb`：
不包含inactive serde_core，syn保留树实际默认6features。不是删除包材料或宣告旧artifact错误。

## 实际验证与保留失败

同一R4b私有CARGO_HOME、Cargo/rustc1.98.0；41个registry原档checksum再核匹配，
Git source固定 `a9da33563504e8b9848b8159d95e817aa5cb18d5`。
本地仅offline/locked metadata和上述tree查询，均exit0，锁不变；没有Cargo build/test。
私有raw输出不提交；ledger摘要
`73c0ab84ff07911a2ce2e6ad7ff985702dea97152a0b17c09283051eae9ac4a6`绑定输入、命令及输出。

[纯fixtures](../../tools/msi-source-audit/test-active-graph.ps1) **22项通过，exit0**：
qualified/unqualified root、registry/Git、optional inactive/active、dev/target-only、
metadata宽union隔离、重复行feature归并、Git前缀/多source歧义、缺锁checksum、
畸形/缺换行/越界feature及比较器source/checksum/feature拒绝。
这些只用合成文本/JSON，不读取Cargo源或执行crate代码。
真实固定formatter输出通过parser并与41项活动基线一致；旧R4c features-tree格式被明确拒绝。
比较器对真实解析记录通过；这项是文本解析检查，不是第三方构建。

初次真实记录比较因OrderedDictionary与PSCustomObject排序行为不同失败，
语义JSON相同；修复为显式字段排序并增加混合表示/乱序fixture，没有改包或features筛绿。
其余历史失败、42/41范围差异及根因未知记录保留。

## CI与验收边界

source-audit与prototype workflow均采用固定active formatter、纯fixtures及活动比较器；
正常source-audit仍不编译。既有已授权synthetic prototype的format/clippy/test步骤原样保留，
不跳过、不标假绿；其CI只生成固定合成TXT/MSI并读取，不安装或运行installer。
本地未手工运行这些Cargo build/test步骤，Windows/Ubuntu必需CI及原型CI须审最终head结果。

接受仅限活动包/feature比较方法：源码身份、版本/source/checksum/实际features完整唯一映射，
metadata投影不再污染活动门，legacy逐字节保留。真实源码通知适用性、最终工具/stub/payload、
生命周期、R2 TUN来源及clean-VM/签名/发布门均未因此通过。
任何未知身份、格式漂移、活动图变化或不兼容来源仍停止；不自动更新基线。
