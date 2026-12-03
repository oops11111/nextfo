# MSI 合成 manifest SHA-256：扩图审计待审

基线 main `cde6ddf94956ff0ddefb6757f7d3fd8c27db6ae3`；2026-12-03（Perth）。
本阶段仅在[独立审计根](../../tools/msi-source-audit/README.md)加入 `sha2 = 0.10.9`，关闭默认 feature、显式 `std`；产品 Cargo/锁不改。
依照[已合并原型计划](../plans/offline-msi-feasibility-prototype.md)，SHA-256 不降级为 CRC 或 SHA-1，扩图未审前不使用它，也不开始原型。

审计 CI 先由 Cargo metadata 生成新增依赖的锁，再保存精确版本/checksum/source/features、normal/build 边、原始许可/NOTICE 和 feature tree。
该次生成锁必须原字节提交，再恢复 metadata/tree 双 `--locked` 并取得后继 CI；不手工编辑锁或把旧图结论套在新包上。
## 实际扩图与 Root 源/许可复核

源码解析 run `47144459827` 成功，artifact `15742939826`；相对原 artifact `15740297212`，Windows x64 normal/build 精确新增以下八包：

| 包及精确版本 | artifact 中的原始许可材料 / Root 复核 |
| --- | --- |
| sha2 0.10.9; digest 0.10.7; crypto-common 0.1.7; block-buffer 0.10.4; cpufeatures 0.2.17; typenum 1.20.1 | 各为 MIT OR Apache-2.0，原始许可材料均存在并已核摘要 |
| generic-array 0.14.7 | MIT，原始许可材料已核 |
| version_check 0.9.5 | MIT/Apache-2.0，原始许可材料已核 |

Root 未发现这八包中的 GPL-family 或不兼容许可证；结论仅适用该固定工具图，须保留适用版权/声明，不延伸为产品包分发许可。
sha2 仅选择 std，x64 选择 cpufeatures，未选择 asm；`libc 0.2.191` 仅在锁中，不在过滤后的 Windows metadata/tree，不算本 target active 包。
新增八包只有 generic-array 有 custom-build target；Root 核对其[精确 build.rs](https://docs.rs/crate/generic-array/0.14.7/source/build.rs)只查询 `version_check::is_min_version("1.41.0")` 并输出 `cargo:rustc-cfg=relaxed_coherence`，无网络、外部命令或文件写操作。其余七包无 build target；本审计未执行任何 build.rs。

由该次 Cargo 实际生成的锁已原字节复制并提交，SHA-256 为 `CF47F9974B5C22C2B1ED60B74320DA629E23E2BBE72652F9601FF512E867679A`，与 artifact audit.json 一致；未手改或重新解析生成。
metadata/tree 已恢复双 `--locked`；锁定审计 run `47147385076` / artifact `15748760127` 已实际通过。Root 核对 artifact audit.json、提交锁的 SHA-256 均为上述 CF47…，八个新增包许可材料摘要与前次一致，Windows tree 包含 sha2/std、不含 asm。
本次文档更新后的最终 head 仍须重新通过审计与全部必需 CI，PR 保持 draft 待 Root 审查。**没有 MSI 原型实现，本 PR 合并前不开始使用该依赖。**

不编译或执行第三方构建脚本，不生成 MSI，不触及真实产品二进制、Program Files、服务、WFP、网络运行、签名或 K93。
