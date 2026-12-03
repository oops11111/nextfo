# R4 来源审计：selected graph 第四批五包

日期：2026-12-04（Perth）；基线 main `812e29f9d390ce52cfe9ec6bc1fc1c387c72f434`。
**仅归档/材料/代码范围的有限只读核对；完整 R4、R2 保持 HOLD，不是法律意见、发行许可或项目完成。**
依赖[固定图](../../tools/msi-source-audit/expected-packages.json)与[工具说明](../../tools/msi-source-audit/README.md)。为避免重复既有 byteorder/cab 等与 build entry 审查，本批选择以下五包；[前三批](release-r4-source-audit-batch-3.md)结论不变，flate2 历史追踪另案。

## 身份与 selected 范围

五份既有缓存 registry archive SHA-256 均匹配 expected/固定锁；成员均在精确包名前缀，无越界、符号链接或硬链接。没有下载或以分支源码替代发布物。

| 固定发布源码 | archive SHA-256 | selected features / 代码及平台范围 |
| --- | --- | --- |
| [sha2 0.10.9](https://docs.rs/crate/sha2/0.10.9/source/) | `a7507d819769d01a365ab707794a4084392c824f54a7a6a7862f8c3d0892b283` | std；15 个 src 文件含常量、core API、软件与各架构实现；x64 使用 cpufeatures 与 core intrinsic 条件路径。asm/sha2-asm、loongarch64_asm、oid、force-soft 未选，不把 Rust intrinsic 当选中了外部汇编包 |
| [simd-adler32 0.3.10](https://docs.rs/crate/simd-adler32/0.3.10/source/) | `3a219298ac11a56ea9a6d2120044824d6f01aeb034955e7af7bc16858527deea` | []；10 个 src 文件列 scalar/AVX/SSE/NEON/WASM；std/const-generics/nightly 默认特性未选，实际入口按编译 target_feature 条件取得实现或标量 fallback，不能从文件存在声称全部 SIMD 运行过 |
| [simdutf8 0.1.5](https://docs.rs/crate/simdutf8/0.1.5/source/) | `e3a9fe34e3e7a50316060351f37187a3f546bce95496156754b601a5fa71b76e` | aarch64_neon/public_imp；13 个 src 文件含 basic/compat、算法宏、x86/ARM/WASM。当前 x64 不因选 aarch64_neon 而走 ARM；std 未选，x86 由 target_feature 选 AVX2/SSE4.2 或 fallback，不使用 std 自动探测路径 |
| [time 0.3.55](https://docs.rs/crate/time/0.3.55/source/) | `cdb87b95ec50ddfa440816d227a17b2ccbdda963a316a727fda0fc4334f7d134` | alloc/default/std；102 个 src 文件清单覆盖含未选功能的完整归档。local-offset、macros、serde、rand、formatting/parsing 未选；sys/mod.rs 将本地时区系统调用模块置于 local-offset 门内，Windows/Unix/JS 实现文件存在不等于当前选中 |
| [time-core 0.1.9](https://docs.rs/crate/time-core/0.1.9/source/) | `9e1c906769ad99c88eaa54e728060edef082f8e358ff32030cb7c7d315e81109` | []；四个 src 文件 hint/lib/unit/util；large-dates 未选，无 normal dependency |

五包均 build=false、无 build dependencies/proc-macro target/build.rs；sha2 有按架构依赖表，time 有 optional Unix/wasm 和 dev target 表，不能把这些未选分支并入 Windows selected 图。
资源清单含 sha2 tests/data/*.blb 与 time compile-fail *.stderr；都是归档测试材料，不是当前 normal/build 入口自动执行的输入。本轮没有执行测试，time 测试入口中的 Cargo 子命令亦未执行。其余非源码主要为文档/格式配置，没有运行生成器或复制资源入库。

## 实际材料与归属

完整 LICENSE/NOTICE/COPYRIGHT 命名枚举得到九份根材料，9/9 摘要匹配既有 artifact 15750515056 audit.json；未发现独立 NOTICE。路径相对各发布归档根。

| 包 | 材料 SHA-256 / 文本归属 |
| --- | --- |
| sha2 | LICENSE-APACHE `a9040321c3712d8fd0b09cf52b17445de04a23a10165049ae187cd39e5c86be5`；LICENSE-MIT `b4eb00df6e2a4d22518fcaa6a2b4646f249b3a3c9814509b22bd2091f1392ff1`；Graydon Hoare 2006–2009、Mozilla Foundation 2009–2013、Artyom Pavlov 2016；MIT OR Apache-2.0 |
| simd-adler32 | LICENSE.md `42a35170233e83e18856792e748de4c1ce4a63b2afce9a370c89ef3fe23f9f2d`；MIT，文本署 Marvin Countryman（2021），保留原文的括号形式，不自行补写授权 |
| simdutf8 | LICENSE-Apache `0cec06e0e55fbc3dc5cee4fca9b607f66cb8f4e4dbcf3b3c013594dd156732e9`；LICENSE-MIT `1847e0e0698142ed4347c1441a9fa81c8fbddd44b1d8bbcd5e3647f991759d7f`；manifest/README 为 MIT OR Apache-2.0，另有下述 port 归属 |
| time | LICENSE-Apache `0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594`；LICENSE-MIT `2537228d9a1b44a5dc595241349cae7090b326c8de165aaf89bfddef4a00d0fc`；Jacob Pratt et al.，MIT OR Apache-2.0 |
| time-core | LICENSE-Apache `0d542e0c8804e39aa7f37eb00da5a762149dc682d7829451287e11b938e94594`；LICENSE-MIT `2537228d9a1b44a5dc595241349cae7090b326c8de165aaf89bfddef4a00d0fc`；Jacob Pratt et al.，MIT OR Apache-2.0 |

[simdutf8 README](https://docs.rs/crate/simdutf8/0.1.5/source/README.md) 的 License/Acknowledgments 明示：基于 simd-json.rs 的 Rust port，称该 port 为 MIT/Apache 双许可、simdjson 为 Apache-2.0，并致谢原作者；src/lib.rs 也声明这一来源。该发布物没有在这些声明中绑定实际 upstream revision/改写范围；**归属已找到，不等于完整历史来源/适用 NOTICE 已闭合**，不能仅用根 metadata 清除该门。须保留这些声明，另核与实际来源相连的材料，不从当前 upstream 许可反推历史版本。
所有最终选用路径仍需保留实际版权、许可、免责声明及适用通知；无独立 NOTICE 不是可省略通知的结论。

## 有限接受与停止条件

只读校验最终 exit 0；5/5 archive 与 9/9 材料摘要、manifest/features、源码/资源/平台条件范围核对。首次大输出被截断，后续有界读取补核；一次只读输出因 GBK 无法打印 README emoji 而 exit 1，显式 UTF-8 后 exit 0，未执行包代码，失败不抹除。
本报告不冒充逐函数功能/安全审计。没有 Cargo、crate/build script、生成器、测试执行，没有二进制下载、依赖/产品/dirty 工作区或现场修改；文档链接、隐私、空白另验，没有第三方源码/许可全文入库。
本批未发现足以认定明确不兼容许可的新证据；simdutf8 port revision/通知、[cfb/ICU 与 Deno 缺证](release-r4-open-lineage-checkpoint.md)、其它包及最终 tool/stub/payload 清单仍 HOLD。R2、质量 P0/N、实机/签名与发行门不变；明确不兼容停止 MSI，未知不准筛绿或自动换路线。
