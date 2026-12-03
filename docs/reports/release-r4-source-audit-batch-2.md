# R4 来源审计：selected graph 第二批五包

日期：2026-12-04（Perth）；基线 main `81e4e8d2d320db52588be486466bd5818adad702`。
**本批仅接受固定归档/材料与源码范围核对；R4 完整审计继续 HOLD，R2 不变，不是法律意见或发行许可。**
依赖[精确 selected 图](../../tools/msi-source-audit/expected-packages.json)、[工具说明](../../tools/msi-source-audit/README.md)和[批次 1](release-r4-source-audit-batch-1.md)；不重审先前包、cfb/Deno 或八个 build entry。

## 归档身份与实际选中范围

五份既有缓存 archive 的 SHA-256 均与当前 expected/固定锁记录一致。无下载、上游分支替代或归档代码执行；成员路径均在精确包名前缀内，无越界、符号链接或硬链接。

| 固定发布源码 | archive SHA-256 | selected features / 源码范围 |
| --- | --- | --- |
| [crypto-common 0.1.7](https://docs.rs/crate/crypto-common/0.1.7/source/) | `78c8292055d1c1df0cce5d180393dc8cce0abec0a7102adb6c7b1eef6016d60a` | std；src/lib.rs 的通用密码学 traits；generic-array/typenum 已在图，rand_core/getrandom 未选 |
| [deranged 0.5.9](https://docs.rs/crate/deranged/0.5.9/source/) | `9e9de72ce2ad1f90dc62fa25f0f430ef85eb4b0d8fa0be4f30373bc40a21d28e` | default（空）；src/lib.rs、unsafe_wrapper.rs、tests.rs；内部声明宏展开整数类型，不是生成器；可选 macros/proc-macro、serde、rand、num、quickcheck、powerfmt 均未选 |
| [digest 0.10.7](https://docs.rs/crate/digest/0.10.7/source/) | `9ed9a281f7bc9b7576e61468ba615a66a5c8cfdff42420a70aa82701a3b1e292` | alloc/block-buffer/core-api/default/std；14 个 src 文件清单含未选 dev/mac 分支；dev 宏的调用方 data/*.blb include_bytes! 不在选中路径，oid/mac/rand_core 未选 |
| [flate2 1.1.11](https://docs.rs/crate/flate2/1.1.11/source/) | `626d4928326b646e70f65ed36fc7cf9f206bdb68a0019ee7c6b4709da4e084c4` | any_impl/miniz_oxide/rust_backend；21 个 src 文件含 Read/Write、gzip/zlib/deflate 与 backend 条件；未选 default/runtime_detection、C zlib 和 zlib-rs；当前 backend 是 miniz_oxide |
| [fnv 1.0.7](https://docs.rs/crate/fnv/1.0.7/source/) | `3f9eec918d3f24069decb9af1554cad7c880e2da24a9afd88aca000531ab82c1` | default/std；根 lib.rs 的 FNV Hasher 及 std HashMap/HashSet 别名；无 normal dependency |

五包均无 build.rs、build dependencies、proc-macro target 或 target 专属 dependency 表。deranged 的可选整数宽度分支在未选 rand 路径，不据此扩大 Windows x64 图。unsafe wrapper/压缩缓冲区操作存在，本轮不验证其内存安全或功能。
资源清单：flate2 带 examples/tests 的文本及 gzip fixture，未由当前库入口嵌入；src/lib.rs 的 include_str! 仅用于 README 文档。其余包无额外归档数据资源；未执行、解压运行或复制这些 fixture 入库。声明宏和 cfg 展开不等于运行 build script。

## 实际许可证、版权与材料摘要

五包各有两份根许可材料，共 10 份；完整 LICENSE/NOTICE/COPYRIGHT 命名枚举未发现独立 NOTICE/COPYRIGHT 文件。10/10 摘要与既有 artifact 15750515056 的 audit.json 材料记录一致。路径均相对对应发布归档根。

| 包 | 实际材料 SHA-256 / 版权 |
| --- | --- |
| crypto-common | LICENSE-APACHE `a9040321c3712d8fd0b09cf52b17445de04a23a10165049ae187cd39e5c86be5`；LICENSE-MIT `3521672491a3479422d5fe1aca6645dd2984090f85da6e5205abfb18fb7a6897`；2021 RustCrypto Developers |
| deranged | LICENSE-Apache `edd65bdd88957a205c47d53fa499eed8865a70320f0f03f6391668cb304ea376`；LICENSE-MIT `231c837c45eb53f108fb48929e488965bc4fcc14e9ea21d35f50e6b99d98685b`；2024 Jacob Pratt et al. |
| digest | LICENSE-APACHE `a9040321c3712d8fd0b09cf52b17445de04a23a10165049ae187cd39e5c86be5`；LICENSE-MIT `9e0dfd2dd4173a530e238cb6adb37aa78c34c6bc7444e0e10c1ab5d8881f63ba`；2017 Artyom Pavlov |
| flate2 | LICENSE-APACHE `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2`；LICENSE-MIT `025436edff4cfcdde17a5811fdea78892d8482efd1abdec5a17872d07a4f2112`；2014–2026 Alex Crichton，另有下述文件归属 |
| fnv | LICENSE-APACHE `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2`；LICENSE-MIT `65fdb6c76cd61612070c066eec9ecdb30ee74fb27859d0d9af58b9f499fd0c3e`；2017 Contributors |

前四包 manifest 明示 MIT OR Apache-2.0；fnv 保留原 metadata 拼写 Apache-2.0 / MIT，两份实际文本均在归档，不从斜线自行生成额外授权。适用许可选择、版权、许可与免责声明须随最终对象保留；未发现独立 NOTICE 不代表没有通知义务。
[flate2 src/bufreader.rs](https://docs.rs/crate/flate2/1.1.11/source/src/bufreader.rs) 开头另署 2013 Rust Project Developers，明确 Apache/MIT 选择并指向 Rust HEAD/COPYRIGHT。这是实际文件级归属，不能被 Alex 根版权覆盖；动态 HEAD 链接不是精确历史来源，归档未带其所指独立 COPYRIGHT，最终材料收集仍须处理该缺口。本轮不认定其不兼容，也不宣称该引用已完整闭合。

## 验收 / 限制 / 下一门

只读校验命令 exit 0：5/5 archive identity、10/10 材料摘要、manifest/features、路径及源码/资源/条件清单核对；文档链接、隐私与空白检查另验。该清单不冒充逐函数正确性或全部代码来源的法律审定。
没有运行 Cargo、测试、build.rs、生成器或 crate 代码，没有改依赖、产品、dirty 工作树或现场；仅读取归档/既有 JSON 并计算摘要，没有第三方源码/许可全文入库。
本批未发现明确不兼容许可的新证据；flate2 文件级归属材料、其余 selected 包、既有 [cfb/ICU 与 Deno 缺证](release-r4-open-lineage-checkpoint.md)及最终 tool/stub/payload 清单仍待核定。未知 HOLD，明确不兼容即停止 MSI 路线；本报告不授权实现、安装、发布或自动换路线。
