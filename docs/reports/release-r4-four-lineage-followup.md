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
