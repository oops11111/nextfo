# R4：四条历史来源链的独立补记

日期：2026-12-04（Perth）；main `587fab165c56538e22b94f24d1a770e4920b4be6`。
依赖[既有 lineage 检查点](release-r4-open-lineage-checkpoint.md)、[完整范围对账](release-r4-source-audit-batch-8.md)及[固定工具图](../../tools/msi-source-audit/expected-packages.json)。范围仅四链来源/原许可/通知材料，不改变任何代码、依赖或历史结论。
**R4/R2 仍 HOLD。** 以下确认、候选和缺证分别记录；源码对应/相似度不是法律意见、实际 port revision 或通知义务已清除的证明。

## cfb uppercase → ICU4X：范围不是解析锁

| 固定证据 | 确认 / 限制 |
| --- | --- |
| [cfb d48a87a](https://github.com/mdsteele/rust-cfb/commit/d48a87a0d3aad015e620f2f09c91a79d892ee372) | 首次添加 uppercase.txt；API author 时间 2025-09-09T13:51:38Z（Perth 同日），不沿用未标时区的 09-10。注释声明从 icu_casemap 提取，ignored 测试提示可切回 ICU API 生成 |
| [父 manifest 26e8599](https://github.com/mdsteele/rust-cfb/blob/26e8599a8cda92455e3038cd76727d83925f4eec/Cargo.toml) | cfb 0.11.0，icu_casemap = "1.5"；没有与实际生成关联的根 Cargo.lock 证据，不把 semver 范围当精确 patch |
| [固定 registry casemap](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap) / [data](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap_data) | 两包都存在 1.5.0、1.5.1。casemap checksum 分别 a7701c9f…、9ff0c8ae…；data 分别 4d57966d…、02bd9f62…，只是可选发布身份，不证明实际生成解析结果 |
| [ICU4X icu@1.5.0 manifest](https://github.com/unicode-org/icu4x/blob/icu%401.5.0/Cargo.toml) / [LICENSE](https://github.com/unicode-org/icu4x/blob/icu%401.5.0/LICENSE) | 固定 tag workspace version=1.5.0、license=Unicode-3.0，实际 Unicode License V3 署 Unicode Inc. 2020–2024；不借当前 main LICENSE 反推历史，也不把该 tag 当 1.5.1 发布材料 |
| [cfb 0.16.0 发布 VCS 文件](https://github.com/mdsteele/rust-cfb/blob/70992603d1c8fe34098e078ae139f68e6b69d0e9/src/internal/uppercase.txt) | 既有 archive/table 摘要仍按前报告绑定；本轮没有运行生成器或获取 ICU 发布 archive，不虚构新的发布字节核验 |

Unicode V3 对适用数据/软件的版权/许可通知有保留条件；若本表派生自受其约束输入，最终通知映射必须处理该条件。当前尚未唯一绑定实际 crate patch、数据版本/输入、生成工具链（含 Rust Unicode 行为）及 notice 传递范围，**不能因根 MIT 或候选 1.5.0 许可存在而清除数据门**。
本轮尝试 icu@1.5.1 同名 tag 的 manifest/LICENSE 路径未取到；固定 registry 已证明发布版本存在，不能把路径失败说成该包无材料/不存在。

## flate2 BufReader → Rust std：历史 trace 已找到，通知仍待映射

[flate2 b91748a](https://github.com/rust-lang/flate2-rs/commit/b91748acd93c023c2bf374094afb7fca7c55aea5)（2016-02-07T01:20:02Z）新增 src/bufreader.rs，提交说明为 reset() vendored 本地 BufReader；新增文件保留 Rust Project Developers 2013 的双许可头。
[Rust cb343c33 的 buffered.rs](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/src/libstd/io/buffered.rs)提供同期 std 实现；同 commit [COPYRIGHT](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/COPYRIGHT)、[MIT](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/LICENSE-MIT)与[Apache](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/LICENSE-APACHE)可核：Rust Project 双许可，同时 COPYRIGHT 另列第三方组件，不能把整份第三方清单当 BufReader 都使用。
本机已绑定 flate2 1.1.11 archive 的 src/bufreader.rs SHA-256 独立复算为 `20ffc9cb16f0b01ae50be49aaf33f3592e2805b7d6bd76b7ea04da72c428d281`；.cargo_vcs_info 指向 [cd065291](https://github.com/rust-lang/flate2-rs/blob/cd06529164c5447958f309e649ffe6c9d6329865/src/bufreader.rs)。当前文件仍署 Rust Project 并引用 COPYRIGHT，而 archive 根只有 APACHE/MIT。
因此将开放项精确化为 **historical source trace located；最终保留何种历史头/许可/版权材料、当前改写范围与通知映射仍 HOLD**。不是实际采用 cb343c33 revision 已被作者声明，也不以历史 trace 自动认定法律门关闭。

## simdutf8 → simd-json/simdjson：强候选不是实际 port revision

[simdutf8 首提交 de96b4d](https://github.com/rusticstuff/simdutf8/commit/de96b4df3741c8c5c32d5c6551b2f670b2919ae6)（2021-04-10）新增 AVX2/SSE4.2/common UTF8 validator；[simd-json ce7ef5e](https://github.com/simd-lite/simd-json/commit/ce7ef5e614363c9fca9e38ab954842d09e75263f)（2021-03-29）提供更早对应文件。
本轮独立只读比较两 commit 的 src/avx2/utf8check.rs、src/sse42/utf8check.rs、src/utf8check.rs：逐行 trim，移除空行与整行 // 注释，LCS/较长序列分别 **249/253（98.42%）、182/185（98.38%）、48/48（100%）**。这是明确有限算法，非法律相似性鉴定、不代表完整仓库/全部改写链。
候选 simd-json commit 的 [LICENSE-MIT](https://github.com/simd-lite/simd-json/blob/ce7ef5e614363c9fca9e38ab954842d09e75263f/LICENSE-MIT) / [LICENSE-APACHE](https://github.com/simd-lite/simd-json/blob/ce7ef5e614363c9fca9e38ab954842d09e75263f/LICENSE-APACHE)均可核；MIT 头仍是 year/fullname 占位符，不替其虚构版权人或认定材料已完整。
simdutf8 0.1.5 已绑定 archive 的 README SHA `b18ebf5fe19bbf67999aebac62f7498c033090873136314c20696340621d8e6d`，VCS [87ee8d9d](https://github.com/rusticstuff/simdutf8/tree/87ee8d9d20b849eae1974a82b248ee6fe7491bcc)；README 明示源自 simd-json.rs，说明该 port 双许可及 simdjson Apache 来源。发布物[许可材料](release-r4-source-audit-batch-4.md)已绑定，但不包含实际 import commit 的明确 revision 声明。
**候选的时间/文件/高对应度进一步缩小 trace，未证明 ce7ef5e 是实际 port revision**；仍需对应上游原版权/许可/通知及实际改写范围，尤其 simdjson 更早来源，不以根双许可替代全部历史链。

## embala MSI → Deno：作者归属明确，revision 未定

[embala port 3bf6830](https://github.com/hurricanehrndz/embala/commit/3bf6830dda4230506a8fa031730df18276198abc)日期为 2026-07-05T04:35:22Z；固定 [a9da335 的 lib 头](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs#L12-L14)与 cabinet/guids/resort/summary/tables 六文件保留 Deno authors/MIT 归属。不得只附 Carlos 根 MIT。
[Deno 222d30dd / #35378](https://github.com/denoland/deno/commit/222d30dd731c14c836b453347e02587bcd9ca7d5)（2026-06-21）引入 MSI 是更早 history candidate，**不是实际 port revision**；[1d0ea858 desktop.rs](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/cli/tools/desktop.rs)也是比较候选，其[LICENSE.md](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/LICENSE.md)有 Deno authors 2018–2026 的 MIT 文本。
已确认 attribution，不确认实际采用的 Deno revision/完整范围；最终材料必须覆盖适用 MIT 版权、许可、免责声明及实际保留头。不得公开 commit 中私人 session 元数据，本文没有复制它或第三方源码/许可全文。

## 验收与下一门

交付仅本报告；实际检查为公开固定 commit/tag/文件读取、既有发布文件摘要重算及三文件 LCS，未运行 Cargo、生成器、build script、宏或测试。相对链接/隐私/空白另验；无依赖/产品/dirty 工作区/现场改变、二进制下载或上游联系。
一个默认 Cargo cache 下 cfb archive 路径读取 FileNotFound/exit 1 保留，不据此推断先前隔离 archive/证据不存在；不下载补齐。flate2/simdutf8 缓存摘要读取 exit 0，历史源码匹配统计来自本轮独立内存比较。
只接受上列新的来源线索/材料读取和候选对应度；不接受全部历史输入、法律归类或 notice 放行。后继须按实际缺证逐项核材料/通知映射；明确不兼容停止 MSI，未知 HOLD，不自动换路线。最终 tool/stub/payload、R2 TUN、质量 P0/N、实机/签名与发行门全部保持。

## cfb/ICU 来源补核：固定表未变不等于生成输入已锁定

补核日期：2026-12-04；本补记基线 main `59cebcd1e66fef6c7f68ab10f94e2c1cfbfd3dce`。
仅补充本链的来源/材料边界，不重做其余三链或固定依赖图。

- [首次生成表提交](https://github.com/mdsteele/rust-cfb/commit/d48a87a0d3aad015e620f2f09c91a79d892ee372)
  与 [0.16.0 发布 VCS 的表](https://github.com/mdsteele/rust-cfb/blob/70992603d1c8fe34098e078ae139f68e6b69d0e9/src/internal/uppercase.txt)
  返回同一 Git blob `6f91c67c658cede3d2146f24ca5e7f93196e1380`。
  这闭合了这两个固定 tree 之间的表内容延续，不证明实际生成所用 ICU patch/data。
- 首次提交的 path.rs diff 保留了 icu_casemap 来源注释及 ignored 生成测试：
  它比较 ICU simple_uppercase 与 Rust char::to_uppercase 的结果，输出差异表。
  因而实际 ICU 数据和 Rust Unicode 行为/工具链均属于待绑定输入；本轮只读，
  没有执行该测试或写出生成数据。父 manifest 的 `"1.5"` 仍是范围。
- 首次提交根 tree 没有 Cargo.lock；[发布 VCS 的 Cargo.lock](https://github.com/mdsteele/rust-cfb/blob/70992603d1c8fe34098e078ae139f68e6b69d0e9/Cargo.lock)
  虽存在，但已不含 icu_casemap。不能用该较晚锁反推先前生成时解析到 1.5.0
  还是 1.5.1，也不能据此锁定 CLDR/ICU 数据版本。
- 发布 VCS [manifest](https://github.com/mdsteele/rust-cfb/blob/70992603d1c8fe34098e078ae139f68e6b69d0e9/Cargo.toml)
  为 0.16.0/MIT；根 [LICENSE](https://github.com/mdsteele/rust-cfb/blob/70992603d1c8fe34098e078ae139f68e6b69d0e9/LICENSE)
  为 Matthew D. Steele 的 MIT 材料。根 tree 未列单独 Unicode LICENSE/NOTICE。
  这是固定源码 tree 的观察，**不是本轮重新核验发布归档全部材料**，也不能由
  根 MIT 覆盖派生数据可能适用的通知条件。

本轮标准缓存未找到 cfb 0.16.0、icu_casemap 1.5.x 或 icu_casemap_data 1.5.x；
未下载补齐，因此没有新增发布归档 checksum/材料摘要证明。
精确 1.5.1 的 docs.rs manifest、data README 与 LICENSE 页面读取均失败，
不能将其记为材料不存在或核验通过。既有固定 1.5.0 Unicode License V3
证据保留，但仍不能证明它是实际生成输入；精确 patch/data、原始版权与 Unicode
通知在发布物/最终材料中的传递映射继续 **HOLD**。

验证限于 GitHub 固定文件/tree/blob/提交 diff 只读核对及文档链接、隐私、空白检查。
无 Cargo、crate/生成器/构建/测试执行，无依赖/锁/产品变更、上游联系或二进制下载。
**R2/R4 HOLD 不变；此补核不是法律意见或 MSI/发行放行。**

## ICU 1.5 发布身份与通知材料补记

日期：2026-12-04；基线 main `df3728775606d0299138cb250dad6b687df9d0b7`。
只读取固定 registry/官方源码及文本页面，不下载发布归档或执行代码。

下表为[固定 crates.io index 的 casemap](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap)
和[data](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap_data)
给出的发布归档 SHA-256 身份；**本轮未取得归档字节，未独立复算这些 checksum**。

| 包 | 版本 | registry checksum |
| --- | --- | --- |
| icu_casemap | 1.5.0 | a7701c9ff229dae365623cfb1b24c86552fe3a8e82877f9a75400b95452a9c02 |
| icu_casemap | 1.5.1 | 9ff0c8ae9f8d31b12e27fc385ff9ab1f3cd9b17417c665c49e4ec958c37da75f |
| icu_casemap_data | 1.5.0 | 4d57966d5ab748f74513be4046867f9a20e801e2775d41f91d04a0f560b61f08 |
| icu_casemap_data | 1.5.1 | 02bd9f6276270c85a5cd54611adbbf94e993ec464a2a86a452a6c565b7ded5d9 |

两个 casemap 发布记录的 optional normal data 依赖均为 `~1.5.0`，关闭其
default_features；因此即使算法包精确版本已知，也不能只由该范围唯一推定
实际选中的 data patch。cfb 生成环境缺锁，问题仍未解决。

官方 [icu@1.5.0 LICENSE](https://github.com/unicode-org/icu4x/blob/599f3366f901eb0cc0af9de6c9de99998734bb8a/LICENSE)
的固定 blob 为 `c9be6012c53792604f970ffa54350c31fcbd4b3f`：
Unicode License V3、Unicode Inc. 2020–2024 版权及其保留条件之外，
末尾另保留可能改编自 ICU4C/ICU4J 的说明和 IBM 等 1995–2016 历史署名。
对适用材料，许可要求版权/许可通知随副本或关联文档保留；最终应映射完整适用
材料，不能只写 SPDX 名称或省略历史署名。此处是固定 tag 文本证据，
不是四个发布归档中的实际 LICENSE/NOTICE 清单，也不判定其对 cfb 表的法律适用。

[精确 data 1.5.1 发布页](https://docs.rs/crate/icu_casemap_data/1.5.1)
的搜索可读正文声明 CLDR 46.0.0-BETA2、ICU icu4x/2024-05-16/75.x 和
LSTM v0.1.0；这是该候选包的自述，不证明 cfb 实际使用它。
直接页面、精确 VCS/许可文本读取仍失败；1.5.0 data 页面也未读取成功。
官方 `icu@1.5` matching-refs 本轮只返回 1.5.0，不能据此否定1.5.1 registry
发布存在。未用当前主分支许可替代缺失的精确发布材料。

新增证据仅发布身份、范围关系和固定历史通知的组成。四归档字节/原材料摘要、
实际生成算法/data patch、Rust工具链及最终通知映射仍缺证；**R2/R4 HOLD**。
无 Cargo、依赖/锁/产品变更、构建/生成器/测试、二进制下载或上游联系。

## flate2 1.1.11：缓存归档与实际通知材料对账

日期：2026-12-04；基线 main `3bafc0b711c401a5928b30551e2ccbc3370161ba`。
依赖既有批次/四链证据；本轮仅只读核验缓存归档、固定图/锁及历史文本，不执行
Cargo、crate、构建、测试或生成器，不下载、联系上游或改变产品依赖。

独立复算缓存 .crate SHA-256 为
`626d4928326b646e70f65ed36fc7cf9f206bdb68a0019ee7c6b4709da4e084c4`，
与固定 [expected 图](../../tools/msi-source-audit/expected-packages.json)及
[工具 Cargo.lock](../../tools/msi-source-audit/Cargo.lock)的 flate2 1.1.11 一致。
选中 features 为 any_impl、miniz_oxide、rust_backend；不是 zlib-rs 后端。
只在内存读取 gzip-tar 成员，没有解包或执行成员。

| 归档内实际材料 | SHA-256 / 观察 |
| --- | --- |
| LICENSE-APACHE | a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2 |
| LICENSE-MIT | 025436edff4cfcdde17a5811fdea78892d8482efd1abdec5a17872d07a4f2112；署 Alex Crichton 2014–2026 |
| src/bufreader.rs | 20ffc9cb16f0b01ae50be49aaf33f3592e2805b7d6bd76b7ea04da72c428d281 |
| .cargo_vcs_info.json | 7c920633a29403ef5bc20bb95212ec413a95e4f6b5471b7ab20c63421fa37c64；VCS cd06529164c5447958f309e649ffe6c9d6329865 |

根目录许可材料只有上述 LICENSE-APACHE / LICENSE-MIT；归档成员名未发现
COPYRIGHT 或 NOTICE。解压缓存中这三份源码/许可材料的摘要亦一致。
BufReader 头仍署 Rust Project Developers 2013，并指向本发行根 COPYRIGHT
及 Rust HEAD/COPYRIGHT，再声明 Apache/MIT 选择；该归档没有它引用的COPYRIGHT。
这是一项实际材料映射缺口，不据缺文件认定无授权或必然不兼容。

固定 [flate2 b91748a BufReader](https://github.com/rust-lang/flate2-rs/blob/b91748acd93c023c2bf374094afb7fca7c55aea5/src/bufreader.rs)
与 [Rust cb343c33 buffered.rs](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/src/libstd/io/buffered.rs)
均保留相同的 Rust Project 2013 头部/材料引用。
同一历史 Rust [COPYRIGHT](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/COPYRIGHT)
说明项目Apache/MIT双许可，且另列第三方材料；[MIT](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/LICENSE-MIT)
署 Rust Project Developers 2016，[Apache](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/LICENSE-APACHE)
文本可读取。不能把整个历史COPYRIGHT列出的所有第三方组件都归到BufReader，
也不能用当前flate2的Alex署名替代BufReader已保留的Rust署名。

本轮闭合归档身份、实际材料库存及明确头部引用；**实际port revision、历史改写
范围和最终应保留的适用通知映射仍HOLD**。历史源候选可读不等于作者确认取用
该revision；不以此作法律判断或发行放行。原失败和其他链缺口不改，R2/R4 HOLD。

## flate2 BufReader：固定单路径演化与通知引用补核

日期：2026-12-04；基线 main `aac267ec7bd26a76ec961a48cd7b4f1157fae04a`。
仅补固定文件历史，不重新核验归档，也不改变既有材料/许可结论。

[发布 VCS 的路径历史](https://api.github.com/repos/rust-lang/flate2-rs/commits?sha=cd06529164c5447958f309e649ffe6c9d6329865&path=src/bufreader.rs&per_page=100&page=1)
返回14项，page=2为空。逐项读取提交的该文件变更：引入提交为 added，其余返回
modified，未返回 renamed/previous_filename；这是该固定路径查询的覆盖，不冒称
追踪了所有可能的旧路径、分支或合并父历史。

- [引入文件](https://github.com/rust-lang/flate2-rs/blob/b91748acd93c023c2bf374094afb7fca7c55aea5/src/bufreader.rs)
  blob `6919f1affaa7cde9869dae6271271cb61d080d68`；
  [发布 VCS 文件](https://github.com/rust-lang/flate2-rs/blob/cd06529164c5447958f309e649ffe6c9d6329865/src/bufreader.rs)
  blob `bf2c2dea6be22aaad4991c6f164d712143fd7b91`。
  两者不同，不把发布文件当成未修改的历史 Rust 文件。
- [6a8352e](https://github.com/rust-lang/flate2-rs/commit/6a8352edb05d095ea67c4f715b553a03f3ada131)
  将该头部的材料 URL 改为 HTTPS；文件 blob
  `1bc79e64969c61b6168aa75f91cc37d7b0d81323`。
  [c4d7ed7](https://github.com/rust-lang/flate2-rs/commit/c4d7ed7c5537327769994c54a3c517ca597c5ad3)
  再将 Rust COPYRIGHT 链接改指 GitHub HEAD；文件 blob
  `7e6f89d6881003f7e224a12503470f450edade2a`。
  两项均保留 Rust Project Developers 2013 署名及双许可头；移动链接不是
  固定实际采用 revision，也不补出归档中缺失的 COPYRIGHT。
- 后续历史包含访问器、泛型约束/Debug、格式化、try! 替换及 std/core 导入调整；
  固定末次 [3fe1126](https://github.com/rust-lang/flate2-rs/commit/3fe11268ccbb777e22a8352aa95307af72fa8ee9)
  的该文件 blob 与上述发布 VCS 相同。这只绑定文件演化终点，不是完整行为等价审计。

Rust 候选 [cb343c33 buffered.rs](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/src/libstd/io/buffered.rs)
blob 为 `ccebf3682c217c2683dc2a6450566d59915cc531`，包含超出 flate2
单文件的标准库实现；不与引入文件构成整文件字节相等绑定。其前10项路径历史
仅用作紧邻上下文，未继续分页，不宣称完整 Rust 历史或唯一来源版本。

新增接受范围仅上述固定文件/blob及通知引用演化；实际取用 Rust revision、
完整改写范围和最终适用通知映射仍 **HOLD**。没有新增独立来源/法律兼容结论，
R2/R4 HOLD 不变；无 Cargo、构建、测试、生成器、归档下载、代码复制或上游联系。

## simdutf8 common validator：精确 blob 对应与路径边界

日期：2026-12-04；基线 main `b614c1ef9acfb824f4eedcd7a6ee2e62ec9c8405`。
仅核两仓对应三文件的固定历史，不重算LCS、不延伸至第三仓。

[simdutf8 首提交的 src/utf8check.rs](https://github.com/rusticstuff/simdutf8/blob/de96b4df3741c8c5c32d5c6551b2f670b2919ae6/src/utf8check.rs)
与 [simd-json 候选同路径](https://github.com/simd-lite/simd-json/blob/ce7ef5e614363c9fca9e38ab954842d09e75263f/src/utf8check.rs)
返回同一 Git blob `3c8a99c8113087a2aeddf68bbf6fb87fb59d5bdd`。
这是完整文件内容相同的绑定，比既有剥注释LCS更精确；**不证明作者实际从
ce7ef5e 取用**，也不排除其他包含同一文件的revision或共同来源。
SSE候选文件可读，blob `fc186913a196a4acb787d778ac8aebb5980fbed0`，
不同于simdutf8首提交的 `2d2ec1303941b5d42f403fabdad62ee1f7fe6b7d`；
前轮AVX文件正文读取未获得可核对象；随后仅用固定Git tree补核：
[simdutf8首提交root tree](https://api.github.com/repos/rusticstuff/simdutf8/git/trees/dfd801c63a4d057a9a7a5f3db506fbf12c394bcc?recursive=1)
和[simd-json候选root tree](https://api.github.com/repos/simd-lite/simd-json/git/trees/3deeafb863d4af3ef188ac3bf77a6fc298c161a4?recursive=1)
均完整返回 `truncated=false`，同路径 src/avx2/utf8check.rs 均为100644 blob，
分别是 `23919eb3ea66ceb63d47e8ca8183f9cee279bce1`（11891 bytes）与
`fbb40cb627c3582553d93238398ee7401bdec59f`（11910 bytes）。
不同blob及大小证明这两个固定文件对象字节不同；未读取候选正文或重算LCS，
不证明来源独立、实际import revision或许可兼容。
[明确rename提交root tree](https://api.github.com/repos/rusticstuff/simdutf8/git/trees/e05c32fddb7c50b8f1449eb35231a137ff3fed26?recursive=1)
同样未截断，AVX implementation.rs 为下文的 `260bcbc…` blob；
[发布VCS root tree](https://api.github.com/repos/rusticstuff/simdutf8/git/trees/f23af5f35ee7b55def803c2507fe40262e87a535?recursive=1)
未截断，但两个限定AVX路径均不在其中，不猜后续路径或声称发布文件已绑定。
本补核基线 main `248e493e6a9831b5f4d0104918d9cb6b35ab62bc`，R2/R4 HOLD不变。

以发布VCS `87ee8d9d20b849eae1974a82b248ee6fe7491bcc` 查询原三路径历史，
AVX/SSE/common分别返回5/5/4项，每页上限100，三个第二页均为空。
[重构 df0adc4](https://github.com/rusticstuff/simdutf8/commit/df0adc4fcd7809df9c98a7e91e8a9013c931f053)
明确将AVX/SSE路径改名为各自 implementation.rs；AVX改名结果blob
`260bcbc15ef44468d8606c1b30e6c259a6f5f9cd` 与前次修改相同，
SSE改名结果为 `94d0d4c297397b513a5b336ab87cd567177ba94f`，不宣称纯改名。
[6df2d1c](https://github.com/rusticstuff/simdutf8/commit/6df2d1ced2092e68ded2cef8e2ff16c8771eb955)
将common移为 src/implementation/utf8check.rs，结果blob
`8228357fe53c73d47bec01448431fcd6290f6b92` 与前次修改相同。

上述三个移动后路径在发布VCS下的路径历史查询均返回空；不能据此认为文件
未继续变化、已删除或证明一直延续至发布物。本轮未重建后续全路径迁移链。
simd-json候选common路径历史第一页返回9项，未取第二页，不冒称其完整历史；
未得到明确点名实际import revision的新增声明。新证据仅为common精确内容对应
及上述明确路径变更，不关闭实际取用revision、完整改写范围或适用通知映射。

无源码/许可全文复制、归档下载、Cargo/构建/测试/代码执行或上游联系。
**R2/R4 HOLD 不变；相同blob不是法律归类或最终分发许可清除。**

## simdutf8 AVX：后续 rename 与发布路径绑定

2026-12-06；固定范围为已记录 df0adc4 到发布 VCS `87ee8d9d20b849eae1974a82b248ee6fe7491bcc` 的 AVX 路径演化。本次补充前轮未覆盖的移动后路径，不倒改此前空查询或有限历史记录，不展开 simd-json。

| 固定提交 / 文件状态 | 可复核内容绑定 |
| --- | --- |
| [df0adc4](https://github.com/rusticstuff/simdutf8/commit/df0adc4fcd7809df9c98a7e91e8a9013c931f053) | `src/avx2/utf8check.rs` → `src/avx2/implementation.rs`，GitHub 明确 renamed；父提交旧路径与结果同 blob `260bcbc15ef44468d8606c1b30e6c259a6f5f9cd`，延续前轮证据。 |
| [4299e00](https://github.com/rusticstuff/simdutf8/commit/4299e00f7d5f892630d114d105aa272fd59fa095) | 明确 renamed：`src/avx2/implementation.rs` → `src/implementation/avx2.rs`；父提交 `b765efb1b9056f0f50769208df9244f97f43411c` 的旧路径与结果同 blob `b915b2c43621a8ed65ee3583d73b111b297781b4`。 |
| [ed30ffc](https://github.com/rusticstuff/simdutf8/commit/ed30ffc035ba253d7ccd80a205bec0258eff54af) | 明确 renamed 并修改：`src/implementation/avx2.rs` → `src/implementation/x86/avx2.rs`；父提交 `0743fcc3d1ba8e4d803659479c9cdd3d8b1dabbc` 旧路径 blob `6387adecbed2676d48eb3a20d48a950f820a0ef9`，结果为 `4fad847ee944b76fc341dbb9fbbbc8d37004d807`，不称纯改名。 |
| [15a3e572](https://github.com/rusticstuff/simdutf8/commit/15a3e5726984fc73e24b46c693d14104a2c2b8f3) / [发布 root tree](https://api.github.com/repos/rusticstuff/simdutf8/git/trees/f23af5f35ee7b55def803c2507fe40262e87a535?recursive=1) | 该新路径的末次返回修改与发布 VCS 都是 blob `14483efdac891794477f9f9f269ce03e8315a79a`；发布条目为100644、7,088 bytes。同 blob 仅证明这两个文件对象完整字节相同。 |

三段路径历史均设置 per_page=100：旧 implementation 路径在上述 b765efb1 父锚点查询返回2项，中间路径在0743fcc3父锚点返回12项，发布新路径在87ee8d9 VCS返回26项；各第二页均为空。共40个返回的路径提交逐项核 parents/files（单提交最多23个返回文件），并用 commit 指向的真实 root tree 核父端/发布端，相关 recursive tree 均 `truncated=false`。这是这些路径/锚点的有界覆盖，不冒称全仓、所有分支或全部合并父历史完整，也不把在发布锚点下旧路径的空查询解释为无历史。

本次仅补足明确 rename 链及发布文件终点，不认定实际 import revision、内容相似度、作者归属或许可清权；既有完整来源/适用通知缺口及 **R2/R4 HOLD** 保持。仅读公开固定 GitHub 对象；无下载、代码执行、相似度重算、上游联系或产品/依赖/manifest 修改。

## 2026-12-07：flate2 引入提交的明示 vendoring 与保留署名

基线 main `4e0135afa1e67f06e9b426f70a085c51a48c9dae`；仅补明示来源证据，不改前述历史结论。
[引入提交 b91748a](https://github.com/rust-lang/flate2-rs/commit/b91748acd93c023c2bf374094afb7fca7c55aea5)
（2016-02-07）的公开提交说明明确称本地 BufReader implementation 为支持 `reset()` 而 vendored；
[新增文件](https://github.com/rust-lang/flate2-rs/blob/b91748acd93c023c2bf374094afb7fca7c55aea5/src/bufreader.rs)
blob `6919f1affaa7cde9869dae6271271cb61d080d68` 保留 Rust Project Developers 2013 版权署名及
Apache-2.0 OR MIT 许可头。这里确认作者明示 vendoring 与实际保留的来源提示，不仅是内容相关性。

[Rust 标准库候选 cb343c33](https://github.com/rust-lang/rust/blob/cb343c33acf0f9833d8d6eb637234acf4321976b/src/libstd/io/buffered.rs)
blob `ccebf3682c217c2683dc2a6450566d59915cc531` 与该初始 flate2 blob 不同；
内容相关不能证明它是实际采用的精确 Rust revision，也不能确定完整改写范围。
实际 revision 与最终适用通知/版权材料映射仍 **HOLD**；本文不作法律结论，不接受 R2/R4。
本次仅官方公开固定对象与文档核对、链接/隐私/空白检查；无源码或许可全文复制、归档下载、
Cargo/代码执行、产品/依赖修改或上游联系。

## 2026-12-07：ICU 默认解析候选与 Deno MSI 函数演化边界

依赖 main `222858bd6d05d9fa17222b7b2602ded48679141e`、既有开放来源门及下列固定对象；交付仅本报告的增补。以下新增历史范围/LCS结果为 Root 本轮独立公开来源核查，本文不重新运行生成器、解析依赖或计算相似度；既有历史失败记录保留。

| 公开来源事实 | 候选与证明边界 |
| --- | --- |
| [cfb d48a87a](https://github.com/mdsteele/rust-cfb/commit/d48a87a0d3aad015e620f2f09c91a79d892ee372)明示 exceptional cases 从 icu_casemap 生成/提取；[父 manifest](https://github.com/mdsteele/rust-cfb/blob/26e8599a8cda92455e3038cd76727d83925f4eec/Cargo.toml)要求 `icu_casemap = "1.5"`。[固定 casemap index](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap)与[data index](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap_data)均有1.5.0/1.5.1，data依赖 `~1.5.0` 容许两者；固定发布记录为casemap 1.5.0/1.5.1分别2024-05-28/2024-06-24，data 1.5.0/1.5.1分别2024-05-28/2025-03-26；均早于d48。 | 在该范围、可用发布及默认解析假设下，1.5.1是较强的默认解析候选；d48根没有Cargo.lock，**不是实际 resolved version、实际生成运行或所用数据版本的证明**。不从“最新兼容”推定作者当时缓存、锁或命令。 |
| [docs.rs 1.5.1 包页面](https://docs.rs/crate/icu_casemap_data/1.5.1)自述数据来自CLDR `46.0.0-BETA2`、ICU `icu4x/2024-05-16/75.x`、LSTM `v0.1.0`；[候选发布材料核验](release-r4-icu-casemap-data-151-material.md)另有归档/VCS/README绑定。 | 这是候选包的数据声明，不是cfb实际输入。Root已核该页面的公开搜索结果（亦列1.5.1发布于2025-03-26）；本次编写时web工具对该页面及crates.io版本页面返回不可访问，不将此误报为材料不存在。 |
| 官方ICU4X [icu@1.5.0 workspace](https://github.com/unicode-org/icu4x/blob/icu%401.5.0/Cargo.toml)声明Unicode-3.0，[LICENSE](https://github.com/unicode-org/icu4x/blob/icu%401.5.0/LICENSE)提供Unicode V3候选材料。 | 不能仅由该tag确定data包的精确历史材料，更不能证明cfb表的实际适用NOTICE。精确生成来源/工具链/通知传递仍HOLD。 |

Deno补核限于[既有固定路径历史窗口](release-r4-deno-port-state-evidence.md)：2026-06-21至2026-07-03共18个返回的路径提交，包含[222d30dd引入MSI函数](https://github.com/denoland/deno/commit/222d30dd731c14c836b453347e02587bcd9ca7d5)。其后17项中，仅[101ef287](https://github.com/denoland/deno/commit/101ef2872b847ab1e1f6da06e1f2930ddef2622a)的该路径diff hunk context命中 `fn create_windows_msi`，修改launcher target/arguments；其余16项未命中该函数的hunk context。这是固定窗口/返回diff的有界检查，不等于穷尽全部分支或证明所有非命中改动无间接影响。

Root对初始222与后来[1d0ea858候选](https://github.com/denoland/deno/blob/1d0ea85880cbaff6ceb5dfc1cd7f8ad5c9921af5/cli/tools/desktop.rs)的MSI函数范围逐行LCS对照记录为562个共同行、578行比较基准，差异集中在launcher块；不是此前整个desktop.rs文件的1190新增/199删除统计，也不是字节相等或作者取用记录。这加强MSI功能起源及后续局部演化trace，**不证明Embala实际检出的snapshot，亦不界定完整复制/改写scope**。Deno MIT署名、许可/免责声明及适用材料保留要求不变，实际revision与最终通知映射仍HOLD。

验收仅固定引用、候选/直证区分及上述有界核查记录；任何来源身份不符或不能确定的输入均不提升为已闭合。验证限相对链接、隐私、空白与仓库离线证据完整性检查；无代码、依赖、Cargo、归档/二进制下载、payload、生成器、运行或上游联系。**不作法律判断，R2/R4 HOLD保持。**

## 2026-12-07：ICU 1.5.0/1.5.1 候选的固定对象等同性

基线 main `f2dc7a1aaf15a86a5ab1ed71d0e74fc5b87e2d89`；依赖前述候选范围及Root独立非递归Git tree核查。本次仅追加固定对象/代码路径边界，历史解析与材料缺口不改。编写时又以两个固定commit的目录API独立核对下列tree/blob及provider六项成员，不运行候选代码。

| 固定范围 | 两端对象与限制 |
| --- | --- |
| ICU4X `icu@1.5.0` commit [599f3366](https://github.com/unicode-org/icu4x/tree/599f3366f901eb0cc0af9de6c9de99998734bb8a/provider/baked/casemap/data)与1.5.1候选VCS [044c9659](https://github.com/unicode-org/icu4x/tree/044c9659f217ad1e197fb778701829e4f597646c/provider/baked/casemap/data) | `provider/baked/casemap/data` 同tree `65ffef074367561b814cdf77b26ae244e61408f3`，证明该子树完整Git内容对象相同，不是仅由版本名推测。 |
| 两端 `components/casemap/src/casemapper.rs`：[1.5.0](https://github.com/unicode-org/icu4x/blob/599f3366f901eb0cc0af9de6c9de99998734bb8a/components/casemap/src/casemapper.rs) / [1.5.1候选](https://github.com/unicode-org/icu4x/blob/044c9659f217ad1e197fb778701829e4f597646c/components/casemap/src/casemapper.rs) | 同blob `751b79429f3dae9d59c7d2891f6400beab6ca766`；Root源码核对确认 `CaseMapper::simple_uppercase` 实现相同并调用 `CaseMapV1::simple_upper`。 |
| `components/casemap/src/provider` 六个文件 | `data.rs`、`exception_helpers.rs`、`exceptions.rs`、`mod.rs`、`unfold.rs` 两端blob均不变；仅 `exceptions_builder.rs` 从 `80c5c8f1e48b5db896d828282d641ef9d316c6a9` 变为 `133f92b99259daecce0ba25972c66fc528cfca29`。Root核对的相关变化为 `repr(packed)` → `repr(C, packed)`；这是构建辅助表示变化，不把整个provider子树说成字节不变。 |

[docs.rs 1.5.0](https://docs.rs/crate/icu_casemap_data/1.5.0)与[1.5.1](https://docs.rs/crate/icu_casemap_data/1.5.1)候选元数据分别声明CLDR45.0与46.0.0-BETA2；该声明差异不改变上述已观察到的数据子树/调用入口对象等同性。结论限于**这两个源码候选的ICU case-map数据与所查代码路径相同**，不是证明cfb实际resolved/run了哪一版本，也不是完整工具链、特性或运行输出等价试验。

cfb生成测试还比较Rust `char::to_uppercase`；其Unicode版本/工具链与真实generator execution仍未绑定。相同ICU候选对象不能代替实际生成记录，更不解决通知义务：Unicode-3.0候选文本仍须与最终适用材料映射。验收仅固定对象/路径及候选边界，未知保持HOLD；文档链接/隐私/空白及仓库离线证据检查不构成法律或发行判断。**R2/R4 HOLD保持**；无Cargo、生成器、工具/二进制下载、runtime/installer、依赖或产品改动。
