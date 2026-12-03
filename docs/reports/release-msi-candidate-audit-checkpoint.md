# Rust MSI 候选：依赖审计 HOLD 检查点

基线 main `d6cf7476256c541868175df98e80b94e053f5fa1`；2026-12-03（Perth）。
**未引入依赖、未实现 MSI 原型、未验收或分发安装包。** 本轮不改产品、锁、安装目录或用户脏工作区。
候选仅为[R4](../plans/release-r4-packaging-options.md)中的 embala-msi；没有替换为另一安装器。

## 可核实输入与输出边界

- 上游[固定提交](https://github.com/hurricanehrndz/embala/tree/a9da33563504e8b9848b8159d95e817aa5cb18d5)的 workspace 版本为 0.17.1，根 MIT 许可；隔离源码 checkout 精确匹配该 commit。
- [embala-msi manifest](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/Cargo.toml)无自身 feature 表；其普通依赖仍可有默认/target/可选 feature，不能推成依赖全图确定。
- [writer 源码](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/crates/embala-msi/src/lib.rs)生成 MSI 表及嵌入 CAB；所查 crate 源未发现 Lua、进程启动或嵌入执行 stub/custom action。此结论不涵盖 embala setup/CLI 路线，也不证明 Nextfo 生命周期兼容。
- 原型若获释放必须 `service=None`，不生成服务控制、自启或任意 registry 动作，只检查合成文件和固定 manifest；此限制尚未编码或测试，不是已完成产品能力。

## 固定锁的保守联合（不是精确 Windows 图）

从[上游 Cargo.lock](https://github.com/hurricanehrndz/embala/blob/a9da33563504e8b9848b8159d95e817aa5cb18d5/Cargo.lock)以 embala-msi 为根递归 dependency 条目，按 name/version 消歧、去重得到 **48 包**（含根）。
锁不记录 target、dependency kind 和完整 feature 边；下列集合可能含 workspace feature 联合的非 Windows 包，不能称 normal/build 精确解析。
已读精确缓存 manifest 的具体例子：web-time 的 js-sys/wasm-bindgen 是 wasm target 依赖，uuid 的 v5→sha1 与默认 std 不启用 v4/rng；cab 明确关闭 flate2 默认项并选 rust_backend，不能据锁中 zlib-rs 存在就称它被选中。仍需完整解析交叉验证，不能用手工删包替代。

| 保守联合的包及精确版本 | 当前证据边界 |
| --- | --- |
| embala-msi 0.17.1 | 固定 Git 源/MIT；没有 crates.io archive checksum，不伪造 registry 身份 |
| cab 0.6.0 | 本地缺源码；[发布 manifest](https://docs.rs/crate/cab/0.6.0/source/Cargo.toml)与[MIT 原文](https://docs.rs/crate/cab/0.6.0/source/LICENSE)在线可读；不能据此省略归档内来源/资源核对 |
| msi 0.11.1; cfb 0.16.0 | docs.rs 访问失败保留，但官方 GitHub API 已补证：msi [v0.11.1 manifest](https://github.com/mdsteele/rust-msi/blob/v0.11.1/Cargo.toml)/[LICENSE](https://github.com/mdsteele/rust-msi/blob/v0.11.1/LICENSE)，cfb [v0.16.0 manifest](https://github.com/mdsteele/rust-cfb/blob/v0.16.0/Cargo.toml)/[LICENSE](https://github.com/mdsteele/rust-cfb/blob/v0.16.0/LICENSE)均为 MIT。两份 manifest 的普通依赖已读取；msi workspace 的 ffi 成员不等于本路径依赖会编入 FFI |
| crc32fast 1.5.5; lzxd 0.2.7; zlib-rs 0.6.8 | Root 已补齐精确发布源：crc32fast [manifest](https://docs.rs/crate/crc32fast/1.5.5/source/Cargo.toml)/[MIT](https://docs.rs/crate/crc32fast/1.5.5/source/LICENSE-MIT)/[Apache](https://docs.rs/crate/crc32fast/1.5.5/source/LICENSE-APACHE)，lzxd [manifest](https://docs.rs/crate/lzxd/0.2.7/source/Cargo.toml)/[MIT](https://docs.rs/crate/lzxd/0.2.7/source/LICENSE-MIT)/[Apache](https://docs.rs/crate/lzxd/0.2.7/source/LICENSE-APACHE)，均为 Apache-2.0 OR MIT；zlib-rs [manifest](https://docs.rs/crate/zlib-rs/0.6.8/source/Cargo.toml)/[原始 Zlib 许可](https://docs.rs/crate/zlib-rs/0.6.8/source/LICENSE)。这些源/许可证据已恢复，不再作为缺失阻塞；完整 selected graph/资源归属仍需单独建立 |
| adler2 2.0.1; bumpalo 3.20.4; byteorder 1.5.0; cfg-if 1.0.5; core_detect 1.0.0; deranged 0.5.9; encoding_rs 0.8.44; flate2 1.1.11; fnv 1.0.7; miniz_oxide 0.9.1; multiversion_no_op 1.0.0 | 有精确本地包 manifest/许可文件；仅完成存在性与表达式盘点，不冒称每个源片段/构建资源已审完。encoding_rs 额外 BSD/WHATWG 条款不能遗漏 |
| num-conv 0.2.2; pin-project-lite 0.2.18; powerfmt 0.2.1; proc-macro2 1.0.107; quote 1.0.47; rustversion 1.0.23; scopeguard 1.2.0; serde_core 1.0.229; serde_derive 1.0.229; sha1_smol 1.0.1; simd-adler32 0.3.10; simdutf8 0.1.5; slab 0.4.12; syn 3.0.10; thiserror 2.0.21; thiserror-impl 2.0.21; time 0.3.55; time-core 0.1.9; time-macros 0.2.32; unicode-ident 1.0.27; uuid 1.29.3 | 同上；sha1_smol 声明 BSD-3-Clause，unicode-ident 还需 Unicode-3.0 原文，不能只归为 MIT |
| futures-core/futures-task/futures-util 0.3.34; js-sys 0.3.107; wasm-bindgen/wasm-bindgen-macro/wasm-bindgen-macro-support/wasm-bindgen-shared 0.2.130; web-time 1.1.0 | 同上；锁中可达不证明 Windows 会选中，也不能未经 manifest/feature 核对就删出审计 |

## 实际解析失败与停止依据

1. 独立 probe 仅依赖上述固定本地 crate、关闭根 default features。首次 metadata **exit 101**：环境 offline，缺 cab；未生成 probe lock。
2. 显式 `net.offline=false` 的唯一后继 metadata **exit 101**：crates.io config.json 的 Schannel `SEC_E_NO_CREDENTIALS`。实际进程已终态；未换 TLS、未重试或绕权限。
3. 此后只读固定锁/源码及官方网页；未重跑 Cargo。Root 已补齐原六个缺本地包的源/许可证据，不能继续把页面访问失败当源码缺失。精确 `x86_64-pc-windows-msvc` normal/build features、归档身份/资源归属的最终核对尚未建立，故 **HOLD，不能开始原型**。
4. 未发现新的已证明不兼容许可；“未证明不兼容”不等于完整图授权通过。根 MIT、源码下载或可生成 MSI 均不能代替该门。

## 下一有界步骤

不替换安装器、不运行 MSI：先逐项处理 target/feature manifest 边，由可审环境给出锁定解析和每包来源/checksum/许可/资源材料。六包来源补证不是图已清除；全图清楚后才恢复离线原型及表/文件验证。
等待期间可独立整理不依赖生成器的固定 payload manifest/路径拒绝测试合同；这不放行原型、服务/WFP lifecycle 或现场安装。
R2 TUN 来源、实际 DLL 条款、质量 P0/N、签名及干净 VM 验收保持原门槛。本报告没有 Cargo.lock/依赖/行为变更，没有安装、服务、WFP、网络运行或二进制分发。
