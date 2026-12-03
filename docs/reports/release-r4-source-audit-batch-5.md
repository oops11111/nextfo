# R4 来源审计：selected graph 第五批及覆盖对账

日期：2026-12-04（Perth）；基线 main `7fef67e17e153dd43fb9998d1bf93c3fbf61be26`。
**有限来源清单，不是法律意见或完整项目/发行验收；R4/R2 继续 HOLD。** 依赖[固定 selected 图](../../tools/msi-source-audit/expected-packages.json)及[工具说明](../../tools/msi-source-audit/README.md)。

## 先对账，再选择

[早期五包及八个 build entry](release-r4-published-source-followup.md)与[批次 1](release-r4-source-audit-batch-1.md)、[2](release-r4-source-audit-batch-2.md)、[3](release-r4-source-audit-batch-3.md)、[4](release-r4-source-audit-batch-4.md)合计记录 25 个 registry 包；八个 build-entry 的正文审查不等于其整包来源审清。
本批选五个不重复包。之后仍需整包范围核对 crc32fast、encoding_rs、generic-array、proc-macro2、quote、rustversion、serde_core、syn、thiserror、thiserror-impl、version_check；不得把已读 build.rs 重算成新完成。embala writer/port 另有[专案证据](release-r4-msi-source-material-audit.md)，也不是最终 tool/stub/payload 全部来源闭合。

## 精确缓存与 selected 路径

五份既有 archive SHA-256 均匹配当前 expected/锁；成员路径在精确包名前缀，无越界、符号链接/硬链接。无下载、分支源码替代或包代码执行。

| 固定发布源码 | archive SHA-256 | selected features / 源码、资源与平台范围 |
| --- | --- | --- |
| [miniz_oxide 0.9.1](https://docs.rs/crate/miniz_oxide/0.9.1/source/) | `b63fbc4a50860e98e7b2aa7804ded1db5cbc3aff9193adaff57a6931bf7c4b4c` | default/simd/simd-adler32/with-alloc；14 个 Rust 文件含 deflate/inflate/stream 与未选 serde；adler2/simd-adler32 按原图，不选 rustc-dep-of-std 或 serde；无额外资源 |
| [typenum 1.20.1](https://docs.rs/crate/typenum/1.20.1/source/) | `b6f5e870be6c3b371b77fe0ee0bafb859fa4964b4404c27de1d380043c4dda20` | []；14 个 src Rust 文件及一个生成测试文件；类型运算/声明宏，scale-info/const-generics/i128 未选；归档包含生成的 consts/op/mappings，不是本轮运行生成 |
| [unicode-ident 1.0.27](https://docs.rs/crate/unicode-ident/1.0.27/source/) | `a2c754d6c33795a1c324727428e5a7dedb5b06195f9890bdbcba760d3e246563` | []；正常 src/lib.rs/tables.rs，另有 bench/test 与测试 FST 资源；测试 include_bytes! 不在正常库入口，表是正常输入；无 normal dependency |
| [uuid 1.29.3](https://docs.rs/crate/uuid/1.29.3/source/) | `3c14b15dffa2f4bd712103e857140aa04a4f2ff6e955c77d7eb8e53ee02a3b64` | default/sha1/std/v5；23 个 src 文件包含未选 rng/v4/serde/WASM 路径；当前 SHA1 名称型路径，不选 getrandom/rand；未选 rng.rs 内另有 rust-random/Rust MIT 文本，不将其抹去 |
| [web-time 1.1.0](https://docs.rs/crate/web-time/1.1.0/source/) | `5a6580f308b1fad9207618087a65c04e7a10bc77e02c8e84e9b00dd4b12fa0bb` | []；七个 src 文件；当前 Windows 正常入口 reexport std::time；WASM time/js/serde 实现和 js-sys/wasm-bindgen 不是当前 selected 依赖 |

五包无 build.rs/build dependencies/proc-macro target。前三包及 uuid 显式 build=false；web-time 未声明 build，但归档没有默认 build.rs。uuid/web-time 的 target optional/dev 表不能混入当前图。
范围检查不验证压缩解码器、类型算法或 unsafe 操作正确性；也不把归档测试资源说成运行过的 fixture。

## 实际材料摘要与归属

完整 LICENSE/NOTICE/COPYRIGHT 命名清单共 14 份，14/14 SHA 与既有 artifact 15750515056 audit.json 一致；未见独立 NOTICE/COPYRIGHT 文件。路径相对发布归档根；许可表达式不能代替文件级归属。

| 包 | 材料 SHA-256 / 文本 |
| --- | --- |
| miniz_oxide | LICENSE `4108245a1f2df9d4e94df8abed5b4ba0759bb2f9b40a6b939f1be141077ae50b`；LICENSE-MIT.md `799e9ca9d179295ef372f25d3769cdda7d25bb2668add6a6a1e22d1e4c678b8d`；LICENSE-APACHE.md `0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594`；LICENSE-ZLIB.md `0a54e647fe54104658b5e563c04c6f9edf251710e47bce692e0bd990a4ddaa39`。MIT OR Zlib OR Apache-2.0；保留 RAD Game Tools/Valve、Rich Geldreich/Tenacious Software、Frommi、oyvindln 的实际版权及各路径条件 |
| typenum | LICENSE `db11fec9946737df39ca3898d9cd8c10ec6f6c3a884a6802b0ad0b81b4e8f23a`（表达式）；LICENSE-APACHE `516b24e051bf5630880ebbd55c40a25ce9552ebaf8970a53e8976eb70e522406`；LICENSE-MIT `a825bd853ab71619a4923d7b4311221427848070ff44d990da39b0b274c1683f`。MIT OR Apache-2.0；Paho Lurie-Gregg 2014 |
| unicode-ident | LICENSE-APACHE `62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a`；LICENSE-MIT `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3`；LICENSE-UNICODE `f7db81051789b729fea528a63ec4c938fdcb93d9d61d97dc8cc2e9df6d47f2a1`。**(MIT OR Apache-2.0) AND Unicode-3.0**；不能删除后半条件，Unicode 文本署 Unicode Inc. 1991–2023 |
| uuid | LICENSE-APACHE `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2`；LICENSE-MIT `436bc5a105d8e57dcd8778730f3754f7bf39c14d2f530e4cde4bd2d17a83ec3d`。Apache-2.0 OR MIT；Rust Project 2014、Ashley Mannix/Christopher Armstrong/Dylan DPC/Hunar Roop Kahlon 2018；正常文件另署 Rust/Uuid Project 并引用归档未附的 COPYRIGHT，保留该材料映射限制 |
| web-time | LICENSE-APACHE `54a744942eb3fa63a74d8d359989ed6962c04f3f10ff20cfa08ff8aa7efbe4e6`；LICENSE-MIT `f428305bbf2e70fbd807af0f3c7ac1b7acfb95311640f451e9d2e48db6d7e96b`。MIT OR Apache-2.0；dAxpeDDa 2023，另有 std::time 归属，见下 |

## 生成物与历史来源边界

typenum src/gen/consts.rs 与 op.rs 标注生成代码，consts 文档称来自 build script；当前包无该脚本。精确摘要分别为 `9aa17739639f2e3f516cd9136e05beb19492491431df71a1e2aa4e3ec78e176c`、`b91eadcee885bc0ab929b64492f7b04641cde71ddf8e9aa455d324f1723c61de`；本轮只绑定发布字节，不宣称实际生成工具/输入已独立重建。
[unicode-ident tables.rs](https://docs.rs/crate/unicode-ident/1.0.27/source/src/tables.rs) 明示 Unicode 18.0.0、UCD.zip 地址及 generate/Cargo.toml 命令；表 SHA `88cc4f427e7335cda9549cf07e3068a78c53f54804ae3057f184295872eb40a4`。这是比无版本注释更明确的来源声明，仍不是实际 UCD archive checksum/生成锁/输入执行记录；本轮未取原数据或运行生成器，不宣称这些历史证据已闭合。
[web-time lib.rs](https://docs.rs/crate/web-time/1.1.0/source/src/lib.rs) 明示大量代码/文档来自 std::time，指向 [Rust 1.68.1 许可](https://github.com/rust-lang/rust/tree/1.68.1#license)；当前 Windows reexport 与归档 WASM 实现来源应分开。声明提供版本线索，不独自证明全部 port 范围及最终通知映射。
最终材料须保留选用路径的版权、许可、免责声明、Unicode 条款和适用通知；本批不从 metadata 作独立实现或法律兼容性认定。

## 检查与下一门

5/5 cached archive 身份、14/14 材料摘要和 manifest/features/路径资源清单核对；读取工具最终 exit 0。一次只读命令误取未存在 README.md 导致 KeyError/exit 1，随后按实际 LICENSE/源路径读取通过，未修改归档或执行包代码。
无 Cargo、build script、生成器、crate/test 执行、下载、依赖/产品/dirty checkout/现场修改；文档引用、隐私和空白另验，不复制第三方源码或许可全文入库。
后续仍有 11 个 registry 包整包范围、[cfb/ICU/Deno](release-r4-open-lineage-checkpoint.md)、simdutf8/本批生成来源和通知映射、最终 tool/stub/payload 清单；flate2 固定历史线索另作小补记，不能据此宣布 notice 门关闭。R2、质量 P0/N、实机/签名/发行门不变；明确不兼容停止 MSI，未知 HOLD。
