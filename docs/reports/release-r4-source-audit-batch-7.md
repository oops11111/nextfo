# R4 来源审计：第七批版本探测、宏与序列化核心

日期：2026-12-04（Perth）；基线 main `ad73c618c0011b1c982a3b825a4477fcef1e53b7`。
**依赖/范围：** [固定 selected 图](../../tools/msi-source-audit/expected-packages.json)、[工具锁/材料说明](../../tools/msi-source-audit/README.md)及[覆盖对账](release-r4-source-audit-batch-6.md)；仅 version_check、rustversion、serde_core 的完整包范围，不执行代码，复用既有 build-entry 静态结论。
**交付与状态：** 单份来源/许可/功能边界报告；R4/R2 仍 HOLD，不是功能通过、法律意见或发行授权。

## 固定 archive 与选中语料

三份既有缓存 .crate 的 SHA-256 均与当前 expected/锁一致；成员在精确包名前缀，无越界、符号链接或硬链接。没有下载或用上游分支替代发布物。

| 固定发布源码 | archive SHA-256 | selected features / 实际范围 |
| --- | --- | --- |
| [version_check 0.9.5](https://docs.rs/crate/version_check/0.9.5/source/) | `0b928f33d975fc6ad9f86c8f283853ad26bdd5b10b7f1542aa2fa15e2289105a` | []；四个 src 文件 channel/date/version/lib；无 normal/build dependency、无 build.rs/proc-macro target；但库 API 不是无 I/O，见下 |
| [rustversion 1.0.23](https://docs.rs/crate/rustversion/1.0.23/source/) | `cf54715a573b99ac80df0bc206da022bcd442c974952c7b9720069370852e21f` | []；13 个 src 文件、build/build.rs 与 build/rustc.rs；真实 proc-macro target，提供版本条件属性/cfg 宏；无 normal/build dependency |
| [serde_core 1.0.229](https://docs.rs/crate/serde_core/1.0.229/source/) | `67dca2c9c51e58a4791a4b1ed58308b39c64224d349a935ab5039aa360942a48` | alloc；19 个 src 文件含 ser/de/private、crate_root、声明宏；默认 std/result、rc/unstable 未选。manifest cfg(any()) 下 serde_derive 是永不满足的条件，不在 selected 图，不冒“启用了 derive” |

完整归档还有 rustversion UI 测试与 *.stderr，version_check 测试段含静态输入文件读写；它们不是本轮正常构建执行结果，未运行。没有发现当前源清单中的外部二进制资源；生成 include 是下述受控构建产物，不是第三方预制 stub。

## 实际功能/构建副作用边界

| 入口 / 源码证据 | 只读核实的行为与限制 |
| --- | --- |
| [version_check src/lib.rs](https://docs.rs/crate/version_check/0.9.5/source/src/lib.rs) | get_version_and_date 从 RUSTC 或默认 rustc 启动 --verbose --version，解析 stdout；失败/缺值 API 返回 Option，不伪称无进程。supports_feature 还读取 CARGO_ENCODED_RUSTFLAGS/RUSTFLAGS；cfg(test) 文件操作与正常查询分开 |
| [rustversion build/build.rs](https://docs.rs/crate/rustversion/1.0.23/source/build/build.rs) | 读取 RUSTC/RUSTC_WRAPPER/HOST/OUT_DIR，调用编译器或 wrapper --version，处理已知 driver 情形；写 version.expr 并输出 cfg/check-cfg。外部 wrapper/工具链是环境输入，不由静态审查证明安全 |
| [rustversion src/lib.rs](https://docs.rs/crate/rustversion/1.0.23/source/src/lib.rs)、expand/time 模块 | 实际 proc-macro 解析版本/date/表达式并返回 token，include OUT_DIR/version.expr；src/time.rs 读取包名及 SystemTime，用于日期边界，失败有固定 fallback。不是“所有宏纯 token 无环境输入”，本轮未调用任何宏 |
| [serde_core build.rs](https://docs.rs/crate/serde_core/1.0.229/source/build.rs) / [crate_root.rs](https://docs.rs/crate/serde_core/1.0.229/source/src/crate_root.rs) | 固定 PRIVATE 模板用 CARGO_PKG_VERSION_PATCH 替换后写 OUT_DIR/private.rs，库 include 该文件；查询 RUSTC --version、读取 TARGET 后输出兼容 cfg。serde traits 本身非 proc-macro，无网络下载入口的静态证据不等于任意构建环境无副作用 |
| serde_core src/de/impls.rs:2121 起 | 注释说明 Duration impl 是清理后的 derive 输出，并给原类型形状；本轮不运行 derive、不将这段说明推导成选中了 serde_derive，也不把全部 private 模块“用于 generated code”注释说成外部资源来源 |

关键归档文件摘要：version_check src/lib.rs `01bb86088ba281d511ae002aa939bb30b747f47ace5ea13a46de554a3117806e`；rustversion build/build.rs `4438b108d5b198ca43ef0a78509da89861020674abd05166addd1c3058afbfa6`、src/time.rs `6fcf3a1ed238a97bd7a39b187c88bdcef0246878424e06aa7eb779f841529b34`；serde_core build.rs `7bc6b1eec8913ff4cd8e4b9b92cd04a82a4f38beb30a0b73a64c1e6e49f07b5f`。
本轮只绑定发布文件和静态行为；没有重新生成 version.expr/private.rs 或证明任意工具链、wrapper、时间环境的可重复性；实际生成物与最终构建环境另验。

## 许可、版权与材料

完整 LICENSE/NOTICE/COPYRIGHT 命名清单为六份根材料，6/6 SHA-256 匹配既有 artifact 15750515056 audit.json；未见独立 NOTICE/COPYRIGHT。路径相对发布包根，原始字节没有换行规范化。

| 包 | 材料 SHA-256 / 声明 |
| --- | --- |
| version_check | LICENSE-APACHE `a60eea817514531668d7e00765731449fe14d059d3249e0bc93b36de45f759f2`；LICENSE-MIT `b7e650f3fce5c53249d1cdc608b54df156a97edd636cf9d23498d0cfe7aec63e`；MIT 署 Sergio Benitez 2017–2018，manifest 保留原拼写 MIT/Apache-2.0，实际两份文本在包内 |
| rustversion | LICENSE-APACHE `62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a`；LICENSE-MIT `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3`；MIT OR Apache-2.0，MIT 文件本身无另列版权行，不以作者 metadata 补写授权 |
| serde_core | LICENSE-APACHE `62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a`；LICENSE-MIT `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3`；MIT OR Apache-2.0，同样区分材料正文与作者 metadata |

未发现新的明确不兼容许可证据；不能从材料存在/metadata 无 GPL 字符串认定法律来源完整。最终选用路径仍须保留实际许可、版权、免责声明及适用通知，模板生成代码的分发材料映射不能只靠本报告推定。

## 实际检查、接受与停止条件

实际只读检查命令 exit 0：3/3 archive identity、6/6 材料摘要、成员路径、manifest/features、source/resource/宏/build 边界清单。一次较大读取输出截断后，关键 time/模板等以有界输出补核；未把截断当完整审阅。
文档相对链接、固定版本引用格式、隐私及空白另验。没有 Cargo、build script、宏、crate/test/生成器执行或下载；只读归档/既有 JSON 并计算摘要，没有产品/依赖/dirty 工作区或现场修改，没有第三方源码/许可全文入库。
本报告仅接受上述证据子项；syn、thiserror-impl、thiserror 三包整包范围待下一批。既有 cfb/ICU、Deno、simdutf8、生成数据及通知映射/最终 tool-stub-payload 缺证、R2 TUN、质量 P0/N、实机/签名与发行门均未通过。明确不兼容停止 MSI，未知 HOLD，不启动实现/发布或自动换路线。
