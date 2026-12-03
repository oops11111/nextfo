# R4 来源审计：selected graph 第一批五包

日期：2026-12-04（Perth）；基线 main `26e84fd6b98cbee5792c8d3a4bdf01c6606fc5e2`。
**仅关闭本批归档身份与材料/源码范围核对；完整 R4 继续 HOLD，R2 不变，不是法律意见或发行许可。**
依赖[固定 selected 图](../../tools/msi-source-audit/expected-packages.json)、[审计工具说明](../../tools/msi-source-audit/README.md)及[先前来源报告](release-r4-published-source-followup.md)。目标为 Windows x64 normal/build；不扩大为整个 workspace/dev 图。

## 精确归档与选中范围

下列五份既有 Cargo 缓存归档均逐字节重算 SHA-256，与当前 expected checksum 一致；没有下载，也没有以 GitHub 主分支替代发布物。固定发布源码入口可复查归档中的 manifest、src 和许可材料。

| 包 / 发布源码 | 归档 SHA-256 | 实际 selected features / 来源范围 |
| --- | --- | --- |
| [adler2 2.0.1](https://docs.rs/crate/adler2/2.0.1/source/) | `320119579fcad9c21884f5c4861d16174d0e06250625266f50fe6898340abefa` | []；src/lib.rs、algo.rs；std 默认特性和可选 core 均未选。manifest 的 clean-room 描述仅是作者声明 |
| [block-buffer 0.10.4](https://docs.rs/crate/block-buffer/0.10.4/source/) | `3078c7629b62d3f0439517fa394996acacc5cbc91c5a20d8c658e77abd503a71` | []；src/lib.rs、sealed.rs；generic-array 是既有图依赖；存在 unsafe 缓冲区操作，本轮不是内存安全验证 |
| [cfg-if 1.0.5](https://docs.rs/crate/cfg-if/1.0.5/source/) | `4e7648175b45a9a48536d676f68d918270699102aa8dab5496df06904c914600` | []；src/lib.rs 的声明宏展开 cfg 分支，不是 proc-macro；可选 core 未选 |
| [core_detect 1.0.0](https://docs.rs/crate/core_detect/1.0.0/source/) | `7f8f80099a98041a3d1622845c271458a2d73e688351bf3cb999266764b81d48` | default（空）；五个 src 文件涵盖 arch/x86、os/x86、cache、macros、lib；assume_has_cpuid / unstable_has_cpuid 未选 |
| [cpufeatures 0.2.17](https://docs.rs/crate/cpufeatures/0.2.17/source/) | `59ed5838eebb26a2bb2e58f6d5b5316989ae9d08bab10e0e6d103e656d1b0280` | []；五个 src 文件含 x86、aarch64、loongarch64、Miri 分支；当前 x64 为 CPUID/XGETBV，非目标 libc 分支未选 |

五包均无 build.rs、build dependencies 或 proc-macro target。15 个 src Rust 文件没有 include!/include_bytes! 外部资源入口；声明宏展开和 CPU intrinsic 不等于运行过生成器或执行过 CPU 探测。归档成员前缀/路径检查没有发现越界、符号链接或硬链接；没有执行其中代码。该清单不替代逐函数正确性/安全审计。

## 实际许可材料与归属

每个路径均相对各自发布归档根；完整列举 LICENSE/NOTICE/COPYRIGHT 命名材料仅得到以下 11 份，未发现独立 NOTICE 文件。11/11 内容摘要与既有成功审计 artifact 15750515056 的 audit.json 材料记录一致。

| 包 | 实际许可材料 SHA-256 / 归属 |
| --- | --- |
| adler2 | LICENSE-0BSD `861399f8c21c042b110517e76dc6b63a2b334276c8cf17412fc3c8908ca8dc17`；LICENSE-APACHE `8ada45cd9f843acf64e4722ae262c622a2b3b3007c7310ef36ac1061a30f6adb`；LICENSE-MIT `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3`。manifest 为 0BSD OR MIT OR Apache-2.0；0BSD 文本署 Jonas Schievink |
| block-buffer | LICENSE-APACHE `a9040321c3712d8fd0b09cf52b17445de04a23a10165049ae187cd39e5c86be5`；LICENSE-MIT `d5c22aa3118d240e877ad41c5d9fa232f9c77d757d4aac0c2f943afc0a95e0ef`。MIT OR Apache-2.0；MIT 署 2018–2019 RustCrypto Project Developers |
| cfg-if | LICENSE-APACHE `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2`；LICENSE-MIT `378f5840b258e2779c39418f3f2d7b2ba96f1c7917dd6be0713f88305dbda397`。MIT OR Apache-2.0；MIT 署 2014 Alex Crichton |
| core_detect | LICENSE-APACHE `769f80b5bcb42ed0af4e4d2fd74e1ac9bf843cb80c5a29219d1ef3544428a6bb`；LICENSE-MIT `8569ebf6bf52937b961d9c9c934d8400a2bb6b09651a9afacbb3fc18fe5c09b1`。manifest 保留原拼写 MIT/Apache-2.0；README 明示双许可及大量代码取自 stdarch；MIT 署 2017–2020 Rust Project Developers，不作独立实现认定 |
| cpufeatures | LICENSE-APACHE `a9040321c3712d8fd0b09cf52b17445de04a23a10165049ae187cd39e5c86be5`；LICENSE-MIT `ae9baa7beea910273c2f384c2a6b721fb7bd02bda3436074a1072e4ee689f985`。MIT OR Apache-2.0；MIT 署 2020–2025 RustCrypto Project Developers |

选用许可路径与最终分发对象须留存实际适用的版权、许可和免责声明；Apache 路径的适用通知义务也不能因无独立 NOTICE 而省略。根材料不是给未知第三方来源自动授权；core_detect 的明确 stdarch 归属应随材料保留。

## 验收、限制与下一门

本批接受 5/5 archive checksum、11/11 材料摘要、manifest/selected feature 和源码/平台资源范围的只读核对；未发现足以认定本批存在不兼容许可的新证据，不等于完整来源或法律兼容性结论。
本轮没有执行 Cargo、build script、生成器、crate 代码或测试；校验工具只读取归档/既有 JSON 并计算摘要。没有改变依赖、产品、dirty checkout、现场或安装状态，没有复制第三方源码/许可全文入库。
[cfb/ICU 及 Deno revision 缺证](release-r4-open-lineage-checkpoint.md)、其余 selected 包逐包审查、最终 tool/stub/embedded/generated payload 清单及适用许可/notice 仍是后续门；不重做既有五包和八个 build entry，不选择新 payload。
下一步仅可继续下一批固定来源材料审查；明确不兼容即停止 MSI 路线，来源未知继续 HOLD。不得以本批结果启动安装器实施、发布或用 metadata 无 GPL 字符串清除 R2/R4。
