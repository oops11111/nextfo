# R4：icu_casemap_data 1.5.1 候选发布材料核验

2026-12-07（Perth）；基线 main `9fdda7cb3d93c01da864d55c79c9889d4bcfe095`。
**只绑定一个候选发布包及材料，不证明 cfb 实际采用；R2/R4 HOLD 不变。**

## 阶段合同

- 依赖：[四链报告](release-r4-four-lineage-followup.md)、[开放来源门](release-r4-open-lineage-checkpoint.md)及官方固定 registry 记录。既有报告对1.5.1精确VCS/许可读取失败的历史保留，不倒改为当时已取得。
- 范围/交付：一个报告，仅归档身份、VCS/manifest、README数据声明及根许可材料；不改变图、锁、依赖、表或算法。
- 方法/验证：先查官方在线来源及同名本地cache（未取得），再单次内存读官方源码归档；checksum通过后只读tar成员，固定GitHub对象另核原字节/长度/Git blob。没有解包落盘或运行包代码。
- 接受/停止：只接受候选身份和材料事实；checksum不等、成员歧义或来源不符即停，不换版本。文档链接/隐私/空白及Root审查/CI不替代生成记录、法律适用或发行验收。
- 禁止/未覆盖：无Cargo、构建、生成器、测试、二进制下载/执行、上游联系或产品/现场操作；以下明确保留build入口和真实生成输入缺口。

## 官方发布身份及成员边界

[固定 crates.io index](https://github.com/rust-lang/crates.io-index/blob/e8aab19476fead14641ae22e68ded691a7a19b88/ic/u_/icu_casemap_data)
记录 `icu_casemap_data 1.5.1`，checksum
`02bd9f6276270c85a5cd54611adbbf94e993ec464a2a86a452a6c565b7ded5d9`。
[官方精确源码归档](https://static.crates.io/crates/icu_casemap_data/icu_casemap_data-1.5.1.crate)
实读14,806 bytes，SHA-256与该记录完全相等；tar为10个唯一成员，无越界、符号链接或硬链接。
读取限定元数据/材料，不执行其Rust或生成数据。根命名许可材料仅 `LICENSE`，根未见独立 `NOTICE`/`COPYRIGHT`；没有以“未见独立文件”推定无通知义务。

`.cargo_vcs_info.json` 指完整 commit `044c9659f217ad1e197fb778701829e4f597646c`，
path为 `provider/baked/casemap`。对照[同commit包目录](https://github.com/unicode-org/icu4x/tree/044c9659f217ad1e197fb778701829e4f597646c/provider/baked/casemap)，
以下Git对应只覆盖所列材料/元数据，不声称整个发布包与VCS tree已逐字重建。

| 归档内相对路径 | 原字节长度 / SHA-256 | 固定Git对应 |
| --- | --- | --- |
| .cargo_vcs_info.json | 116；`a48f908c43763c2e6eb46998c22547641f87bbba9dfd054142d452fd79fa9b18` | 发布附带的VCS声明；不是该声明本身存在于上游tree的证明 |
| Cargo.toml | 1,185；`909d4e84061c6dfbaccccc02a81bbc6f6057f2986eb2834a54d9f403c3322606` | 规范化发布manifest，不冒称与原manifest同字节 |
| Cargo.toml.orig | 664；`fa6c813aed9bbfb79577e4603f07295978b314405efd777f9c1137d89eff06da` | 包目录Cargo.toml blob `c69f0755fd979a9d11848c9126a83a3820549d63`；长度/原字节摘要/Git blob计算相符 |
| README.md | 501；`ab6fbe7c565b012868344fc8b50073947fc6ceb3be2f233fde233e2e31fe6bf3` | 包目录README blob `f76e771fd6bf0d798a78ce52037c55336556e98b`；三项比对相符 |
| LICENSE | 2,195；`f367c1b8e1aa262435251e442901da4607b4650e0e63a026f5044473ecfb90f2` | 包目录LICENSE及[仓库根LICENSE](https://github.com/unicode-org/icu4x/blob/044c9659f217ad1e197fb778701829e4f597646c/LICENSE)同blob `c9be6012c53792604f970ffa54350c31fcbd4b3f`；根文件实读长度/原字节摘要/Git blob相符 |

## 声明、候选数据与明确未覆盖项

发布manifest声明包名/版本如上、`license = Unicode-3.0`、Rust 1.67；没有dependency/feature表，
与该固定registry记录的deps/features为空一致。SPDX是发布声明，不是本报告的法律判断。
LICENSE实际含Unicode License V3版权/许可通知及末尾ICU4C/ICU4J历史说明；最终适用通知须按实际来源/分发对象审阅，不能只保留SPDX。

README的**候选包自述**为CLDR `46.0.0-BETA2`、ICU `icu4x/2024-05-16/75.x`、LSTM segmenter `v0.1.0`。
本轮只绑定该声明文件，没有独立验证这些输入归档/生成器或其数据/许可传递，也不把通用README声明当每项casemap数据的精确生成收据。

归档和固定包目录均有 `build.rs`；本阶段只观察其成员存在，**未读/未审/未执行该入口**，
不能因manifest未显式build字段或deps/features为空而称包没有build script或环境副作用。
包内生成数据本体、完整generator/data输入与实际生成工具链/标准库Unicode行为均不在本轮核验范围。

尤其没有与cfb固定 `uppercase.txt` 关联的解析锁或执行记录：本包发布物身份/许可材料已取得，
仍不能证明cfb生成时实际选择1.5.1、采用了这些数据或完成最终NOTICE映射。
下一门仍为表关联的真实生成来源记录；不能用候选许可、当前解析或重生相同输出代替。
无法律清权、installer实施/运行或发行释放；R2/R4及其它既定门保持。
