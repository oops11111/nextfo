# R4 来源审计：第八批 parser → derive → facade

日期：2026-12-04（Perth）；基线 main `2d2145d5914681bffecf6459a6fa6934f24dd9bb`。
**依赖/范围：** [固定 selected 图](../../tools/msi-source-audit/expected-packages.json)、[工具材料说明](../../tools/msi-source-audit/README.md)及[前批](release-r4-source-audit-batch-7.md)；仅 syn、thiserror-impl、thiserror 三包整包范围。交付为单报告；R4/R2 保持 HOLD，不是法律意见、项目完成或发行授权。

## 精确输入与选中代码

三份既有缓存 archive SHA-256 均匹配 current expected/锁；成员前缀/路径检查无越界、符号链接或硬链接。没有下载或以其他版本/上游分支替代。

| 固定发布源码 | archive SHA-256 | selected features / 范围 |
| --- | --- | --- |
| [syn 3.0.10](https://docs.rs/crate/syn/3.0.10/source/) | `4ae9ccbea3a7b0b09443036490c8f34a8b1b760fd345e5c0dae0aac718faea79` | clone-impls/default/derive/extra-traits/full/parsing/printing/proc-macro/visit/visit-mut；55 个 src 文件，解析 AST、token、打印/访问与声明宏；fold/test 未选。normal 依赖 proc-macro2/quote/unicode-ident；无 build.rs/proc-macro target |
| [thiserror-impl 2.0.21](https://docs.rs/crate/thiserror-impl/2.0.21/source/) | `fe5197923287db20a58125f0bc85c062f7f2c892de97b18c356f9efb14b28524` | []；11 个 src 文件：AST/属性/验证、表达式扫描、格式与展开；真实 proc-macro target，依赖 syn/proc-macro2/quote；无 build.rs |
| [thiserror 2.0.21](https://docs.rs/crate/thiserror/2.0.21/source/) | `09e52cb86a36cede5cb101bf8908837b3e4c6e5e59fe7fd85c23fb56200d189e` | default/std；6 个 src 文件为 facade/private/显示与 source/provider 辅助；普通 library，normal 精确依赖 thiserror-impl =2.0.21；有 build.rs |

三包均无 build dependencies；syn 的 cfg(not(miri)) reqwest/tar/rayon 等是 dev 依赖，不属于 selected normal/build 图。其 tests/repo 有获取/写入/删除测试源码目录的逻辑，bench/doc 示例也有文件读取；**本轮全部未执行**，不能把它们当 normal 包已联网或将 dev 图混入审计图。
归档资源包括 syn src/gen/token.css（文档 CSS）与 thiserror UI *.stderr、rust-toolchain.toml；不是 MSI payload 或本轮执行过的工具链。源码清单保守包含 cfg(test)/未选模块，不冒充精确编译裁剪或逐函数正确性证明。

## 生成、宏输出及 build 边界

syn src/gen 的 clone/debug/eq/hash/visit/visit_mut/fold 七文件均标注由 syn-internal-codegen 生成；fold 未选，其余按各既定 feature 使用。当前包 build=false，不代表提交的生成代码不存在；本轮没有取得/执行原 generator 及输入以重建历史结果。
精确生成文件摘要：clone.rs `342704f87c06f11b4b6b60689df5f55e7a9a67d656b9286cc23a364f485c135f`；debug.rs `29782ea05d86b95e98bb664d6688c413c871dc78f5dc9ee81f584aaa63e85558`；eq.rs `15f2b5070ea8fccf07dbff6bf2fdc027c6d913599b5c1a8e8a5bc9e39e601133`；hash.rs `ac638e8b56722dd890bd06297a2902b9015cf85e2c50432258b050e43cc1d4cf`；visit.rs `32414282294ae0d0fbbe863c51cf26c2fc3fb6843dbf715d96f5ad69f3048c2c`；visit_mut.rs `1d76d69baddc4f1354399cab7309a5a2738b3850ad249f793b596fc854c4e8d1`；fold.rs `4804ee04ce6ed8437a9e5d2a54a3ca91f711098034f95ac7102ca0928783dc3e`。

[thiserror-impl src/lib.rs](https://docs.rs/crate/thiserror-impl/2.0.21/source/src/lib.rs) 声明 derive(Error)，接受 backtrace/error/from/source 属性；用 syn 解析 DeriveInput 后调用 expand::derive 输出 TokenStream。private 名用 CARGO_PKG_VERSION_PATCH 构造，与 facade 生成模块配对，不是任意外部脚本；源 SHA `c1ba27791c3c9124517c3df66da113a7b6c5e1292c6bb05847223343000647b1`。
[facade build.rs](https://docs.rs/crate/thiserror/2.0.21/source/build.rs)及 build/probe.rs 延用[既审 build-entry 合同](release-r4-published-source-followup.md)：写固定 private.rs 模板，读包 patch/OUT_DIR/RUSTC/wrapper/RUSTFLAGS/TARGET/BOOTSTRAP 等，运行编译器 probe/版本命令、创建/清理 OUT_DIR/probe 并输出 cfg；src/lib.rs include private.rs。不能把构建动作称纯数据或推断任意 wrapper 安全。
build.rs SHA `ccc38283604f99237ad2333bbe395259e29fdf2ff4e04a60a95de9e4499c09a3`；build/probe.rs SHA `8df55471d6b75623d423b17ebbf493335ee66140d1ddd232c88db3e59f61298c`。本轮没有执行宏、probe 或模板生成，也没有重审该 build entry 充当新测试；最终构建环境/输出另验。

## 实际许可与通知材料

三包各有 LICENSE-APACHE 和 LICENSE-MIT，共六份根材料；6/6 原始字节 SHA-256 与既有 artifact 15750515056 audit.json 相符，无换行规范化。完整 LICENSE/NOTICE/COPYRIGHT 命名枚举未见独立 NOTICE/COPYRIGHT 文件。
每包 LICENSE-APACHE 均为 `62c7a1e35f56406896d7aa7ca52d0cc0d272ac022b5d2796e7d6905db8a3636a`；LICENSE-MIT 均为 `23f18e03dc49df91622fe2a76176497404e46ced8a715d9d2b67a7446571cca3`；manifest/实际材料为 MIT OR Apache-2.0。MIT 文件本身无另列版权行，不从 David Tolnay 作者 metadata 发明另一授权文本。
这些材料对应固定发布包，包括其提交的生成模块；材料存在不证明全部历史代码来源/生成输入独立闭合。选用路径的许可、版权、免责声明及适用通知仍须留存；无独立 NOTICE 不意味着可忽略通知义务。

## 实际检查、接受与下一门

只读命令 exit 0：3/3 archive identity、6/6 材料摘要、成员路径、manifest/features、源/资源/宏/build 边界及关键文件摘要核对；引用、隐私与空白另验。
无 Cargo、crate/build script/proc-macro/test/generator 执行或下载；仅读取归档/已有 JSON、计算摘要。API 隔离分支仅新增本报告，未触碰 dirty 主工作区、依赖、产品或现场；不复制第三方源码/许可全文。
至此 41 个 registry 包均有来源范围清单，另 embala writer 有专案记录；这只是覆盖对账，**不是 42 包全部历史来源/法律兼容性清除**。既有 generated-data/port、最终 tool/stub/payload、R2 TUN、质量 P0/N、实机/签名/发行门仍未通过。
下一步可独立补 flate2 历史来源追踪和 cfb/ICU 等实际证据；不能用当前许可或相似性猜关闭缺口。明确不兼容停止 MSI，未知 HOLD，不自动换路线或启动实现/发行。
