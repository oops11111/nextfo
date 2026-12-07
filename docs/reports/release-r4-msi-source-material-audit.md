# R4：固定 MSI 工具源码 / 材料审计检查点

日期：2026-12-04（Perth）；公开 main `3b406b37035e11993887ae5e339fa988b4b486ee`。
**结论：只闭合既有工具图的材料身份复核子项；完整发行 MSI 源码/生成物审计仍 HOLD。** MSI 工作首选仍有条件；没有确定不兼容许可的新证据，也不把元数据/材料存在当法律兼容性放行。

## 固定范围及本轮方法

依据[审计根 README](../../tools/msi-source-audit/README.md)、[manifest](../../tools/msi-source-audit/Cargo.toml)、[42 包身份/features 基线](../../tools/msi-source-audit/expected-packages.json)、
[合成原型记录](offline-msi-feasibility.md)和[已采纳 R1 门](../plans/release-r1-adopted-planning-baseline.md)。
工具锁 SHA-256 为 `5EFEAFFFEA3BF242879B3C9EB4237C43D7BDB6E417556FDCF3D387BA5322A71F`。
使用既有 run `47151407955` / artifact `15750515056` 的 audit/metadata/tree/锁，以及早期 SHA2/locked/baseline 已提取材料；未运行 Cargo、第三方 build script、编译或测试。
只读缓存及公开固定 Git tree，未改变本地工作树、审计源或依赖，未下载二进制、安装、联系维护者或进行现场操作。

## 证据与精确限制

| 子项 | 本轮实际核验 | 状态 / 不可外推 |
| --- | --- | --- |
| 工具 selected 图 | 既有 Windows `x86_64-pc-windows-msvc` normal/build 元数据是 42 外部包加审计根；embala-msi 固定 `a9da33563504e8b9848b8159d95e817aa5cb18d5`，根 default features 关闭，sha2 仅既定 std、无 asm；直接 cab/msi 只复用原图 | 沿既有 CI 图，不新解析、不把 upstream workspace 全锁或其它 target 当选中图。它不是最终发行 installer 的全 tool/stub/payload 图 |
| 原始许可材料身份 | 本地合成 artifact 目录只保留一项材料；按该 audit.json 的 SHA-256 跨既有提取 artifact 查找，**85/85** 原始 license/NOTICE/COPYRIGHT 材料均存在且摘要匹配 | 此“材料身份可复核”子项闭合；不是声称这一个提取目录完整，也不是所有源码/嵌入资源都已授权 |
| 精确 writer 来源 | 本地 embala 根 LICENSE、包 manifest 和 7 个正常 src 模块，CRLF→LF 后的 Git blob 与[固定上游 tree](https://github.com/hurricanehrndz/embala/tree/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi)九项相符 | 原始 CRLF 文件直接 blob 比较失败，LF 规范化才相符；未修改文件，不把规范化匹配说成原字节相同。仅这九项，不外推整个 workspace |
| writer 第三方归属 | 固定 [lib.rs:12–14](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs#L12-L14)及 cabinet/guids/resort/summary/tables 共六文件写明 portions ported from Deno desktop、Deno authors、MIT；根 LICENSE 为 Carlos Hernandez MIT | 必须保留并复核第三方归属，不能只附 Carlos 根 MIT 抹掉 Deno。确切 port 来源 revision/范围及完整适用 MIT 材料未在本轮独立闭合；未发现/未判定不兼容，保留此具体门 |
| 正常 writer / stub | 固定 manifest 无自身 custom-build；7 个正常模块未检出 include_bytes/include_str、Command 或预制 setup stub 的引用；[cabinet.rs](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/cabinet.rs)读取调用者 staged payload 并生成 MSZIP CAB | 这是选中 library 的有限静态观察，不是全图无资源证明。`tests/build.rs` 是集成测试源，不是此 library 的 Cargo build script；embala CLI/setup/runtime/Lua 不在此既有工具图，若以后选入须另审，不能继承本结论 |
| registry 完整源可用性 | 41 个选中 registry 包中，本地规范 cache 有 **36** 个完整目录，缺下表 **5** 个；另有 embala Git 包 | cache 目录存在也不等于逐文件审过。既有零散源码/许可阅读及另存 msi 源副本不替代与发布 checksum 绑定的完整源；本轮不 fetch 补齐 |
| 选中 build targets | metadata 列 8 个：crc32fast 1.5.6、encoding_rs 0.8.44、generic-array 0.14.7、proc-macro2 1.0.107、quote 1.0.47、rustversion 1.0.23、serde_core 1.0.229、thiserror 2.0.21；对应脚本均可读（rustversion 是 build/build.rs） | 均未执行。generic-array 既有审查是 version_check 后打印 cfg；其它脚本及其 probe/生成代码/资源必须逐项形成源级记录，不能以“脚本文件存在”或原测试成功当本轮审计完成 |
| 生成/嵌入 payload | #140 的两合成 TXT、实际表/CAB 重读及四项测试只证明技术 authoring；本轮未生成 MSI | 最终 UI/CLI/sidecar/DLL/图标/字体/custom action/stub 清单尚未固定/审计；不能假定工具许可自动覆盖 payload，或反向假定所有生成表必然带同一许可。每项实际来源/字节/声明须另核；R2 HOLD 不变 |

### 缺少与发布 checksum 绑定的完整 registry 源

| 固定包 | 当前可用但不能替代的证据 | 下一门 |
| --- | --- | --- |
| byteorder 1.5.1 | 已捕获原始 COPYING/MIT 材料与图身份 | 补齐精确完整发布源，核 checksum、逐文件/资源/归属 |
| cab 0.6.0 | 已捕获 MIT 材料，旧 source/license 阅读记录 | 同上；另核压缩/解压与所选 feature 的实际资源来源 |
| cfb 0.16.0 | 已捕获 MIT 材料，固定 upstream tag 的既有证据 | 同上，tag 文字不替代 registry 发布源核验 |
| lzxd 0.2.7 | 已捕获 Apache/MIT 材料及旧 exact-version 证据 | 同上，不因 decoder 包名推导实际使用或授权闭合 |
| msi 0.11.1 | 已捕获 MIT 材料及另存上游源码 | 同上，另存源码须绑定固定发布内容/checksum，不默认等价 |

## 接受 / 停止与唯一后继

本轮未新增依赖或执行不可信脚本；既有 license 表达式/材料未出现可证明的不兼容项，但这不是完整兼容性结论。
**不释放发行 installer 实施或发布。** 下一步是另行审查精确源补齐方法：只取上述五包的固定源码/校验材料并绑定 checksum，补齐八个 build target 的源级副作用/生成物记录和 Deno 归属材料；不编译、不执行脚本、不自动选择其它 installer。
随后仍须定义最终完整 tool/stub/payload 图并审全部原始许可/NOTICE及 R2 来源；任一不兼容许可停止 MSI 路线，未知继续 HOLD，不自动改用 bootstrapper/WiX。
文档验收只核引用、隐私、空白与证据范围；本地初次“单一 artifact 材料完整”和“原字节 blob 相同”的断言失败保留，已用跨 artifact SHA 与 LF 规范化准确限定，没有修写材料凑绿。

## 2026-12-07：后续固定源/入口证据对账（保留历史检查点）

基线 main `5dd041e7e0a0aa248bac4a3dceb6230f0169e349`；上文“五包完整源缺失/八入口待审”
是早期检查点，不表示后来仍未补证。本次只读核当前锁/活动清单与已合并报告，不重新下载归档、
运行 Cargo/build.rs/proc-macro/生成器或改变依赖；下列结论来自后续已记录审查，不是本轮重验原档。

| 后续证据 | 已绑定范围及保留限制 |
| --- | --- |
| [发布源补核](release-r4-published-source-followup.md)、[R4b](release-r4b-source-graph-checkpoint.md) | byteorder 1.5.1、cab 0.6.0、cfb 0.16.0、lzxd 0.2.7、msi 0.11.1 的五份精确发布归档 checksum 已核；本轮五项 name/version/checksum 与当前锁及活动清单逐字段一致。发布源补核还记录58个 src Rust 文件的保守超集/资源范围，不是逐函数或全部历史来源证明。 |
| 发布源补核的八入口表及[批6](release-r4-source-audit-batch-6.md)/[批7](release-r4-source-audit-batch-7.md)/[批8](release-r4-source-audit-batch-8.md) | 已记录相应 checksum 归档内 build entry/源码绑定、编译器/wrapper/环境输入、cfg、OUT_DIR probe 与 version.expr/private.rs 等生成输出；未执行脚本，也不证明任意构建环境安全或实际生成物身份。 |
| [活动覆盖对账](release-r4-active-source-coverage.md) | 当前Windows x64 normal/build活动图为41外部包；历史八入口中crc32fast、encoding_rs、generic-array、proc-macro2、quote、rustversion、thiserror为七个活动项，serde_core仅作历史证据，不能称八项均活动。 |

**材料枚举冲突仍未解决：** R4b 的 byteorder 行列出 COPYING、LICENSE-MIT、UNLICENSE，
发布源补核则只以 COPYING/LICENSE-MIT 描述可核材料并说明 Unlicense 文本缺失。
本次不声称 UNLICENSE 文本已在包/材料中，也不声称五包根材料清单已完全对账。
下一独立 source-material verification 必须针对同一锁定 byteorder 归档核成员和材料字节/摘要，
区分 COPYING 的许可选择声明与独立许可文本；在此之前该材料差额保持 **HOLD**。

cfb uppercase 数据的精确生成来源/版本/NOTICE、Deno port 实际 revision/完整范围及通知映射仍按
[开放来源门](release-r4-open-lineage-checkpoint.md)保留，完整 tool/stub/payload、受控构建环境/生成物和
最终分发材料/签名/安装仍待审。本补记不作法律清权、不接受 R2/R4，也不释放 installer 实施。
本轮验收仅为既有证据身份/选择范围对账、历史原文保留及链接/隐私/空白检查。

## 2026-12-07：byteorder 1.5.1 材料枚举冲突的原归档复核

基线 main `d32ebf34324cb69aa87fbb669a6a57129630baec`；仅解决上一补记的三份根材料存在性/字节身份。
先查官方 registry/上游来源；定向既有默认 cache 未取得该归档，随后单次读取
[官方精确发布源码归档](https://static.crates.io/crates/byteorder/byteorder-1.5.1.crate)，
24,765 bytes，SHA-256 `34fb07aac3b9f547c7af8dc897dfe73c10847b6c71130c364bdd7891d979c816`，
先与当前锁/活动基线相等才在内存清点。tar 共16个成员、无重复路径/链接/越界；
下列三项各出现一次，路径均为 `byteorder-1.5.1/` 下对应根文件，没有用其它版本或 master 替代。

| 根材料（均存在） | 原始长度 / SHA-256 | 内容性质及固定 Git blob |
| --- | --- | --- |
| COPYING | 126 bytes；`01c266bced4a434da0051174d6bee16a4c82cf634e2679b6155d40d75012390f` | 双许可选择说明，不是 MIT 或 Unlicense 完整正文；`bb9c20a094e41b7632d63bcff20c0b4b95e80777` |
| LICENSE-MIT | 1,081 bytes；`0f96a83840e146e43c0ec96a22ec1f392e0680e6c1226e6f3ba87e0740af850f` | MIT 版权/许可/免责声明正文；`3b0a5dc09c1e16357459ddc9182a50f360f3cdba` |
| UNLICENSE | 1,211 bytes；`7e12e5df4bae12cb21581ba157ced20e1986a0508dd10d0e8a4ab9a4cf94e85c` | 独立 Unlicense 正文；`68a49daad8ff7e35068f2b7a97d643aab440eaec` |

归档 `.cargo_vcs_info.json` 指向 `26fab7072f690578170fec7dc1563d8a7b0e15a6`、path为空；
[该固定上游 recursive tree](https://api.github.com/repos/BurntSushi/byteorder/git/trees/26fab7072f690578170fec7dc1563d8a7b0e15a6?recursive=1)
为 `truncated=false`，三项 blob/长度如表。另读同revision三份原文件，原字节长度/SHA-256及
Git blob计算全部相符；manifest声明 `Unlicense OR MIT`，不把选择说明充当许可正文。

因此[R4b](release-r4b-source-graph-checkpoint.md)对这三项存在性的列举获本轮原档支持；
[发布源补核](release-r4-published-source-followup.md)的“Unlicense文本缺失”表述由本轮检查纠正。
历史原文和先前未决状态保留，不倒改当时已验范围，也不据此宣布其它包/全部根材料已对账。
本子项仅接受上述精确归档/三材料身份及内容分类；最终适用许可/版权/通知交付仍须按分发对象审阅，
cfb/ICU、Deno及其它来源、tool/stub/payload和R2/R4 HOLD不变，不作法律清权或发行接受。
检查为标准库内存tar读取/摘要、固定公开Git对象和文档链接/隐私/空白；未解包落盘、执行源码或
build.rs/Cargo/测试、下载/运行二进制、改产品依赖或联系上游；没有源码/许可全文或私有路径入库。
