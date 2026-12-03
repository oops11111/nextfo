# R4 来源审计：selected graph 第六批五包

日期：2026-12-04（Perth）；基线 main `57b81045e1e23148b44157ab946a9c888efb3fbc`。
**完整包范围补记，不是法律意见、功能/发行验收；R4/R2 保持 HOLD。**
依赖[固定图](../../tools/msi-source-audit/expected-packages.json)、[工具说明](../../tools/msi-source-audit/README.md)和[上批覆盖对账](release-r4-source-audit-batch-5.md)。五包的 build entry 已有[静态记录](release-r4-published-source-followup.md)；本批不执行或重算该子项为新测试。

## 固定身份、特性与源码范围

五份既有缓存 .crate 的 SHA-256 与 current expected/固定锁一致；成员前缀/路径检查无越界、符号链接或硬链接。没有下载或用上游分支替代。

| 固定发布源码 | archive SHA-256 | selected features / 范围 |
| --- | --- | --- |
| [crc32fast 1.5.6](https://docs.rs/crate/crc32fast/1.5.6/source/) | `fd9ae8fcb3ea71b0b26338b4ffb13006bb175de8fd07921089a906ce7e5e6945` | []；7 个 src 文件：baseline/表及 specialized x86 PCLMULQDQ、ARM 条件实现；std/nightly 未选，不能从文件存在声称 CPU 路径实际运行 |
| [encoding_rs 0.8.44](https://docs.rs/crate/encoding_rs/0.8.44/source/) | `89253175e704ab869b04f9db224d38630e0211a53841a79181deae0889e169f5` | alloc/default；22 个 src 文件含编解码器、WHATWG 生成表及 UTF/SIMD 条件路径；std/multiversion、simd-accel、serde 未选；固定图仍含 multiversion_no_op、x64 core_detect/simdutf8 及 build rustversion |
| [generic-array 0.14.7](https://docs.rs/crate/generic-array/0.14.7/source/) | `85649ca51fd72272d7821adaf274ad91c288277713d9c18820d8499a7ff69e9a` | more_lengths；9 个 src 文件含 array/iter/sequence 与可选 impl；typenum normal、version_check build，serde/zeroize 未选；数组初始化/转换有 unsafe，不作内存安全结论 |
| [proc-macro2 1.0.107](https://docs.rs/crate/proc-macro2/1.0.107/source/) | `985e7ec9bb745e6ce6535b544d84d6cd6f7ad8bd711c398938ae983b91a766d9` | default/proc-macro；15 个 src 文件含 compiler wrapper、fallback、parse/token/span；unicode-ident 按原图。nightly/span-locations 未选；此 feature **不等于库声明 proc-macro target** |
| [quote 1.0.47](https://docs.rs/crate/quote/1.0.47/source/) | `1fbf4db142a473a8d80c26bbf18454ed458bf8d26c8219c331daecfdbd079001` | default/proc-macro；7 个 src 文件含声明 quote 宏、ToTokens、format/iterator 扩展，产出 TokenStream 而非自身 proc-macro target；依赖 proc-macro2，未新增图边 |

五包有实际 build.rs；manifest 未声明 proc-macro library target。crc32fast/quote 查询 RUSTC 版本；generic-array 经 version_check 输出 cfg；encoding_rs 经 rustversion 输出 cfg；proc-macro2 会调用编译器/wrapper、创建/清理 OUT_DIR probe。以上复用已审行为，不说“无副作用”，本轮均未执行。
proc-macro2/quote 的 rust-toolchain.toml 是包内开发资料，不把它当本轮执行过的工具链。quote UI *.stderr 是测试材料；清单无额外运行时二进制资源入口。正常 Rust 源文件总数含 cfg(test)/未选分支保守超集，不冒充编译器精确裁剪或逐函数正确性审定。

## 实际材料摘要与版权

完整 LICENSE/NOTICE/COPYRIGHT 命名枚举 11 份，11/11 摘要匹配既有 artifact 15750515056 audit.json；没有独立 NOTICE。路径相对发布包根，原始字节摘要不做换行规范化。

| 包 | 材料 SHA-256 / 归属 |
| --- | --- |
| crc32fast | LICENSE-APACHE `c6596eb7be8581c18be736c846fb9173b69eccf6ef94c5135893ec56bd92ba08`；LICENSE-MIT `61d383b05b87d78f94d2937e2580cce47226d17823c0430fbcad09596537efcf`；Sam Rijs、Alex Crichton 与 contributors 2018；MIT OR Apache-2.0 |
| encoding_rs | COPYRIGHT `11789f45bb180841cd362a5eee6789c68ddb573a11105e30768c308a6add0190`；LICENSE-APACHE `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`；LICENSE-MIT `3fa4ca83dcc9237839b1bdeb2e6d16bdfb5ec0c5ce42b24694d8bbf0dcbef72c`；LICENSE-WHATWG `838118388fe5c2e7f1dbbaeed13e1c7f3ebf88be91319c7c1d77c18e987d1a50`；Mozilla Foundation 与 WHATWG（Apple/Google/Mozilla/Microsoft）；**(Apache-2.0 OR MIT) AND BSD-3-Clause** |
| generic-array | LICENSE `c09aae9d3c77b531f56351a9947bc7446511d6b025b3255312d3e3442a9a7583`；MIT，Bartłomiej Kamiński 2015 |
| proc-macro2 | LICENSE-APACHE `62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a`；LICENSE-MIT `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3`；MIT OR Apache-2.0，MIT 文件本身没有另列版权行，不自行补写 |
| quote | LICENSE-APACHE `62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a`；LICENSE-MIT `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3`；MIT OR Apache-2.0，同样不从作者 metadata 发明版权文本 |

## encoding_rs 数据归属不被根许可覆盖

[发布 COPYRIGHT](https://docs.rs/crate/encoding_rs/0.8.44/source/COPYRIGHT)明确 WHATWG 数据条款；[data.rs](https://docs.rs/crate/encoding_rs/0.8.44/source/src/data.rs) 的代码/数据头分别说明 Mozilla 代码双许可及 indexes.json 派生数据 BSD-3，[lib.rs](https://docs.rs/crate/encoding_rs/0.8.44/source/src/lib.rs)对 encodings.json label 数据作同样区分；gb18030_2022.rs 也带 WHATWG BSD 条件。
[README Licensing](https://docs.rs/crate/encoding_rs/0.8.44/source/README.md)说明历史上 WHATWG 的嵌入代码许可从 CC0 转为 BSD-3，并按变更部分更新源内声明；不能据此把整包测试/数据一概称 CC0。明确标记的 test-code 段与正常数据分开保留。
包声明的 /data include 项不代表发布归档实际含该目录；本轮 tar 清单 data/ 成员为 0。当前 build.rs 仅借 rustversion 判断并输出 cfg，不生成 WHATWG 表；历史原始 JSON/生成输入的缺失是另一来源限制，不能用 build.rs 的存在填补。
这些是实际发布声明及适用材料，不是完整生成器/WHATWG 历史 revision/输入摘要的独立重建。本轮未取数据、运行生成器或证明每次历史变更；最终通知映射须保留 COPYRIGHT、BSD 源码/二进制条件、免责声明和不背书限制，不能只留 MIT。
simdutf8 的独立历史 port 缺证仍按[批次 4](release-r4-source-audit-batch-4.md)保留；此处没有因为调用它而清除其来源门。

## 有限验收与下一门

只读命令均 exit 0：5/5 归档身份、11/11 许可材料、manifest/features、源码/资源/平台/build 边界清单。文档链接、隐私、空白另验；没有 Cargo、build script、proc-macro、crate/test 或生成器执行，没有下载、依赖/产品/dirty 工作区/现场修改或第三方源码入库。
本批无新增明确不兼容许可认定；不作完整历史来源、法律或功能通过结论。剩余六个 registry 整包为 rustversion、serde_core、syn、thiserror、thiserror-impl、version_check；既有生成数据/port 与最终 tool/stub/payload 门仍未清。
R2、质量 P0/N、实机/签名/发行门均不变；flate2 固定历史线索之后另记。明确不兼容停止 MSI，未知 HOLD，不自动换路线或启动实现/发行。
