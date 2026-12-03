# R4 来源审计：selected graph 第三批五包

日期：2026-12-04（Perth）；基线 main `bfaa7173f899d53e05e28c8a6f9e6701af449d78`。
**固定图的有限来源核对，不是项目完成、法律意见或发行许可；R4/R2 继续 HOLD。**
依赖[精确 selected 图](../../tools/msi-source-audit/expected-packages.json)与[工具说明](../../tools/msi-source-audit/README.md)；本批不重复[批次 1](release-r4-source-audit-batch-1.md)、[批次 2](release-r4-source-audit-batch-2.md)及更早五包/build entry。

## 缓存归档与选中代码范围

下列五份既有 registry archive SHA-256 与当前 expected 逐项一致；selected features 均为 []。成员路径限定精确包名前缀，无越界、符号链接或硬链接；没有下载或使用上游分支替代。

| 固定发布源码 | archive SHA-256 | 源码/特性/副作用边界 |
| --- | --- | --- |
| [multiversion_no_op 1.0.0](https://docs.rs/crate/multiversion_no_op/1.0.0/source/) | `743fb55ba31b18fb1ecef6bdc9aa2743314978ac084044301a7eee33fb99a20d` | 一个 src/lib.rs；在固定 selected 图内的实际 proc-macro attribute，忽略属性参数、原样返回 item TokenStream。无 dependency、文件/进程/网络调用；不是“无编译期执行目标”，本轮没有执行它 |
| [num-conv 0.2.2](https://docs.rs/crate/num-conv/0.2.2/source/) | `521739c6d2bac4aa25192232afe6841231376b2b26d4d9fae5ecf8ca5772e441` | 一个 src/lib.rs；整数转换 traits/内部声明宏，无 dependency/平台 dependency 或外部生成资源 |
| [powerfmt 0.2.1](https://docs.rs/crate/powerfmt/0.2.1/source/) | `4a6394b9e965e73d0a289ee54f589087e2c676aedf60885baf52c76b771e4958` | 五个 src 文件（buf/ext/lib/smart_display/smart_display_impls）；默认 std/macros 未选，alloc 和可选 powerfmt-macros 亦未选；文档中的 metadata 是运行时格式化概念，不是 build 生成文件 |
| [scopeguard 1.2.0](https://docs.rs/crate/scopeguard/1.2.0/source/) | `94143f37725109f92c262ed2cf5e59bce7498c01bcc1502d7b9afe439a4e9f49` | src/lib.rs 及 example；默认 use_std 未选，std panic/unwind 条件分支不在选中路径；声明 defer 宏和 Drop 执行调用方 closure，不是自动运行构建命令 |
| [sha1_smol 1.0.1](https://docs.rs/crate/sha1_smol/1.0.1/source/) | `bbfa15b3dddfee50a0fff136974b3e1bde555604ba463834a7eb7deb6417705d` | src/lib.rs、simd.rs；alloc/std/serde 未选；纯 Rust SHA1/向量辅助代码，不因 simd 文件名假定外部机器码。Makefile 是另行手动 Cargo/watch/doc 入口，本轮未执行 |

五包均无 build.rs、build dependencies 或 target 专属 dependency 表；除 multiversion_no_op 外无 proc-macro target。源码/资源清单未发现 include!/include_bytes!/include_str! 或二进制数据资源；不把词法清单当全部函数正确性/内存安全证明。

## 材料与归属（路径相对发布包根）

LICENSE/NOTICE/COPYRIGHT 完整命名枚举得到 10 份材料，10/10 摘要与既有 artifact 15750515056 audit.json 一致；另核 sha1_smol 的 AUTHORS，旧 collector 未收集它，不能声称其已在该 artifact 内。

| 包 | 实际材料 SHA-256 / 许可与版权 |
| --- | --- |
| multiversion_no_op | COPYRIGHT `d2a809eafabba137f508bea16a1b93d8ff24df7da6f38129d830db9bc118bdfe`；LICENSE-APACHE `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`；LICENSE-MIT `3fa4ca83dcc9237839b1bdeb2e6d16bdfb5ec0c5ce42b24694d8bbf0dcbef72c`；Mozilla Foundation，Apache-2.0 OR MIT |
| num-conv | LICENSE-Apache `0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594`；LICENSE-MIT `e2e245f2b566d0bfafb0f6a04c16b82d710c4e6e7d799e39bb4ef6e541b85b98`；Jacob Pratt，MIT OR Apache-2.0 |
| powerfmt | LICENSE-Apache `155420c6403d4e0fca34105e3c03fdd6939b64c393c7ec6f95f5b72c5474eab0`；LICENSE-MIT `070dbc7dda03a29296f2d58bdb9b7331af90f2abc9f31df22875d1eabaf29852`；2023 Jacob Pratt et al.，MIT OR Apache-2.0 |
| scopeguard | LICENSE-APACHE `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2`；LICENSE-MIT `fb77f0a9c53e473abe5103c8632ef9f0f2874d4fb3f17cb2d8c661aab9cee9d7`；2016–2019 Ulrik Sverdrup/bluss 与 scopeguard developers，MIT OR Apache-2.0 |
| sha1_smol | LICENSE `282a21b0710441c364025461a447362daf18f5798a7b72ae2f801a2aa536da51`；AUTHORS `613ce6df827bdbab4f498700a141548396b6ff26488f263654159ada4b04f78e`；不是仅 metadata BSD-3-Clause，见下 |

[sha1_smol LICENSE](https://docs.rs/crate/sha1_smol/1.0.1/source/LICENSE)的 BSD-3 文本署 2018 respective contributors 并引用 AUTHORS（Armin Ronacher、Koka El Kiwi）；其后另含 src/simd.rs 的 MIT 授权，署 2006–2009 Graydon Hoare、2009–2013 Mozilla Foundation，文件头也保留对应声明。src/simd.rs 的精确 SHA-256 为 `a4c27a48c8c327bc686c27e7df447ca9a04248597d0e5727da07e8367ac5a87f`（3735 bytes）。本报告建议随最终通知材料原样携带 AUTHORS，保全 LICENSE 引用的署名；是否法律上必须以独立文件形式附带，本轮不作结论，不能因旧 collector 漏收就省略该归属。不用根 metadata 覆盖文件授权。
BSD-3 涉及源码/二进制通知、免责声明和不得背书条件；MIT/Apache 路径应保留实际适用材料。没有独立 NOTICE 不意味着无通知义务；最终发布清单仍须确定各材料放置，不能只输出 metadata license 字符串。

## 检查、接受与停止门

只读归档检查实际 exit 0：5/5 archive identity、10/10 旧材料摘要、额外 AUTHORS 摘要及 manifest/宏/条件资源清单；首命令 Python 字符串转义有 SyntaxWarning，未改变读取结果且 exit 0，后续命令无该 warning。没有执行 Cargo、crate、proc-macro、Makefile 或构建脚本。
本报告接受上述有限核对；没有新增明确不兼容许可认定，也不宣称所有历史来源已闭合。链接、隐私与空白检查另验；没有第三方源码、许可全文、本机路径或私有数据入库，dirty 主工作区未改。
完整目标仍受 [cfb/ICU、Deno 来源缺证](release-r4-open-lineage-checkpoint.md)、批次 2 flate2 文件级材料、其余 selected 来源/最终 tool-stub-payload 清单、R2 TUN、质量 P0/N 与实机/签名/发行门约束。继续下一批来源核对不等于完成这些任务；未知 HOLD，明确不兼容停止 MSI，不自动换路线或启动实现/发布。
