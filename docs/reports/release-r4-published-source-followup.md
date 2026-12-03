# R4：发布源码归档、build target 与归属补充审查

日期：2026-12-04（Perth）；依赖 main `90fa4d19bc7683a4a3fbfb38a4637ecc7ff431a7` / [#153 检查点](release-r4-msi-source-material-audit.md)。
**闭合五包发布归档身份缺口，补充八个 build entry 的静态审查与 Deno 归属证据；完整 MSI/发行仍 HOLD。** 未发现新的明确不兼容许可，但不据此宣称完整源码/生成物法律兼容性已清除。

## 精确输入与方法

图/锁仍是[同一审计根](../../tools/msi-source-audit/README.md)和[42 包 selected 身份/features](../../tools/msi-source-audit/expected-packages.json)，无新增或变更依赖。工具锁 SHA-256 `5EFEAFFFEA3BF242879B3C9EB4237C43D7BDB6E417556FDCF3D387BA5322A71F`。
首个普通 sandbox 请求连接被拒，随后标准工具网络批准只用于五个精确 crates.io **源码归档**，全部校验成功；没有改 TLS、使用替代版本或获取 EXE/DLL。原拒绝保留，不写成首次请求成功。
仅新隔离审计目录存五个 .crate；归档在内存读取，没有提取/执行源码，也没有写产品或 dirty 工作树。五归档均无 .exe/.dll 成员。
遍历全部包 manifest、src/ 下 Rust 与资源及许可材料；其 Rust 文件共 **58** 个（含文件内 cfg(test) 段的保守超集，不伪称是编译器精确裁剪结果），检查归属/许可文本和 include 资源。不是逐行功能正确性或法律来源证明。

| 发布源码 / SHA-256（与锁一致） | 正常源语料与材料 | 静态结果 / 边界 |
| --- | --- | --- |
| [byteorder 1.5.1](https://static.crates.io/crates/byteorder/byteorder-1.5.1.crate) / `34fb07aac3b9f547c7af8dc897dfe73c10847b6c71130c364bdd7891d979c816` | 2 个 src Rust 文件；COPYING 明确 Unlicense/MIT 二选一，LICENSE-MIT 保留 Andrew Gallant 版权/条款 | 无 build target/dependency；可沿 MIT 材料路径审查，不用缺失的 Unlicense 文本冒完整材料 |
| [cab 0.6.0](https://static.crates.io/crates/cab/cab-0.6.0.crate) / `171228650e6721d5acc0868a462cd864f49ac5f64e4a42cde270406e64e404d2` | 12 个 src Rust 文件；Matthew D. Steele MIT 原文 | 无 build script；flate2 rust_backend 及 lzxd 解析路径保留既有 selected 图，未加 feature |
| [cfb 0.16.0](https://static.crates.io/crates/cfb/cfb-0.16.0.crate) / `fef29b910ef2b9dbecc60168d1568d643c633b0518af970c17e83bd5f6e2c94f` | 21 个 src Rust 文件及 uppercase.txt；Matthew D. Steele MIT 原文 | 无 build script；**下节生成数据来源门未闭合**，不能仅凭根 MIT 清除此资源 |
| [lzxd 0.2.7](https://static.crates.io/crates/lzxd/lzxd-0.2.7.crate) / `c17f346186eccb574ba5581acefc514f0c70a642db4f96e245034a0a158a7168` | 5 个 src Rust 文件；原始 MIT/Apache-2.0 文本 | 无 normal/build 依赖或 build script；本轮不执行 decoder、不用未选 testdata 充当已测 |
| [msi 0.11.1](https://static.crates.io/crates/msi/msi-0.11.1.crate) / `d152e3015f63c656d51617047e0516ffa055874fc11e7bdbda83b7a96cb84354` | 18 个 src Rust 文件；Matthew D. Steele MIT 原文 | 无 build script；依赖 byteorder/cfb/encoding_rs/uuid 仍按既有图，不外推它们全部来源已审清 |

### cfb 实际 include 数据：精确 HOLD

发布归档 `src/internal/path.rs:13` 的实际注释为“extracted exceptional uppercase characters from icu_casemap”；第 14 行 `include!("uppercase.txt")` 用于正常大小写比较。第 254–276 行的 ignored 生成测试说明可通过 icu_casemap 重生，但未固定 ICU 版本。
`src/internal/uppercase.txt` 为一行字符映射，没有独立数据来源/版本或许可声明。本轮只记录这些事实：没有据当前 ICU LICENSE 猜测其版本、具体许可或法律兼容性。
**该数据的精确 origin/version 与适用 notice 未绑定，保持 HOLD。** 不新增 ICU 依赖、不执行生成器、不删除数据或擅改算法以绕行。

## 八个选中 build target：只审查，不执行

八个缓存 .crate 均与原 audit 的包 checksum 匹配；其被读取的缓存 src/build 文件与归档逐字节比较一致。先前仅目录可读的限制因此对这些审查文本得到归档绑定；未运行 Cargo 或脚本。构建器从环境选择编译器/wrapper 的行为不是“无副作用”。

| 精确包 / entry | 实际源码行为 |
| --- | --- |
| crc32fast 1.5.6 / build.rs | 调 RUSTC --version，输出 cfg/check-cfg |
| encoding_rs 0.8.44 / build.rs | rustversion cfg 判断并输出 cfg/check-cfg；src/data.rs、gb18030_2022.rs/lib.rs 等含 WHATWG 数据版权/BSD 条件，继续保留原 COPYRIGHT/LICENSE-WHATWG，不能只留 MIT |
| generic-array 0.14.7 / build.rs | 调 version_check 后输出 relaxed_coherence；不能把 helper 的编译器查询说成没有子命令 |
| proc-macro2 1.0.107 / build.rs | 编译器/wrapper 版本及 capability probe，OUT_DIR/probe 创建/清理和 cfg；probe 是自身归档源，不是下载的二进制 |
| quote 1.0.47 / build.rs | 调 RUSTC --version，输出 cfg/check-cfg |
| rustversion 1.0.23 / build/build.rs | 调编译器/wrapper --version，解析并在 OUT_DIR 写 version.expr，正常库 include 此生成文本 |
| serde_core 1.0.229 / build.rs | 写固定模板 private.rs，查询 rustc/target，输出 cfg；正常库 include private.rs |
| thiserror 2.0.21 / build.rs | 写 private.rs，编译器/wrapper probe 和 OUT_DIR/probe 创建/清理；输出 cfg，正常库 include private.rs |

八个 entry 正文已读，连同归档 src/build 语料检查 include/版权/资源；未发现 entry 内显式网络下载。编译器/wrapper 是外部构建环境输入，本轮不执行或推断任意 wrapper 安全；最终受控工具链/环境及完整生成物仍须审计，不由静态 entry 阅读放行构建或发行。

## Deno 归属证据与未闭合边界

官方公开[引入提交 3bf6830dda4230506a8fa031730df18276198abc](https://github.com/hurricanehrndz/embala/commit/3bf6830dda4230506a8fa031730df18276198abc)明确标注 MSI 组件 ported from Deno desktop / MIT，并新增 cabinet/guids/resort/summary/tables，修改 lib；[固定 writer 头](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs#L12-L14)等六文件保留 Deno authors/MIT。
这确认上游声明的第三方归属，不能只套 Carlos 根 MIT；未独立固定所 port 的 Deno revision/完整范围，保留 source lineage 证据限制，不认定独立实现或不兼容许可。本文不复制提交中的私人 session 元数据、第三方源码或许可全文进仓库，也未联系上游。

## 验收与下一门

本阶段只接受 **5/5 发布归档 checksum**、**8/8 build entry 归档绑定/静态行为记录**及上游明确 Deno 归属证据；源码/资源文本扫描不是完整法律来源证明。
下一门优先只读绑定 cfb uppercase 数据的精确 origin/version/notice，并补齐 Deno lineage/适用材料与最终 tool/stub/payload 清单；不能用当前 ICU 许可猜补缺口。完整选中图及生成/嵌入 payload 未审清，不实施发行 installer，不运行 MSI 或脚本。
任一明确不兼容许可停止 MSI 路线；不明保持 HOLD，不自动换 installer。R2 TUN 来源、真实候选/签名/VM/质量门均不变。本轮仅源码获取/读取、摘要/清点及文档验证；没有编译、测试、安装、现场运行或可执行程序下载。
