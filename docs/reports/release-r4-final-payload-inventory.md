# R4：最终 MSI payload / tool / stub / notice 库存检查点

日期：2026-12-04（Perth）；基线 main `e06ab1cab9bbd6a26a3c18a1a7fec77c9cc816bf`。
**依赖：** [已采纳 R1](../plans/release-r1-adopted-planning-baseline.md)、[发行阶段门](../plans/release-and-installer.md)、[固定工具图](../../tools/msi-source-audit/expected-packages.json)及[来源链报告](release-r4-four-lineage-followup.md)。
**范围/交付：** 仅当前仓库/既有公开证据的组件与材料清单，不选择新 payload 或实现安装器。**R4/R2 HOLD；没有最终发行 payload manifest 是缺口，不是通过。**

## 库存分层：不能互相替代

| 类别 / 主源 | 当前可以确认 | 尚缺 / 接受门 |
| --- | --- | --- |
| 合成 MSI：[prototype.rs](../../tools/msi-source-audit/src/prototype.rs)、[计划执行记录](../plans/offline-msi-feasibility-prototype.md) | 固定两 TXT、固定 SHA-256/长度、service=None；移除完整 shortcut tuple 后实读表/CAB。既有合成 MSI SHA `06e539dddd228fae5638092eb821cf906ca71a60667194da4c2795d5d728b862` 是历史技术证据 | 不是实际安装文件清单；不含 UI/CLI/sidecar/DLL。未安装、未签名、不能充当发行候选或新装/升级/卸载通过 |
| Nextfo UI/CLI 源：[UI manifest](../../crates/nextfo-ui/Cargo.toml)、[CLI manifest](../../crates/nextfo-cli/Cargo.toml)、[根 LICENSE](../../LICENSE) | 当前 main 可固定源码；既定规划要求二者相邻、受保护安装目录及明确服务角色 | 本轮没有一份绑定最终 UI/CLI EXE 字节、target/features/toolchain、嵌入物、签名与完整 product normal/build 图的发行 manifest；旧离线/现场 EXE 不自动成为本次最终候选 |
| sidecar 供应：[patch manifest](../../patches/clash-rs/manifest.json)、[recipe](../../patches/clash-rs/README.md) | clash-rs v0.10.12 / `2f62452678211746348b97e72fee0e78b8dc1b40`；补丁 SHA `3f4933e642c02dc2d0b73a01b0f40e1fa677b57f09d467ca5c053d74a0c4f18f`；补丁后锁 SHA `2f069fe0ac442650a4c28e10a3ce7572b407ce59e1f013ab5926e3859da346dc`，固定 shadowsocks/aws-lc-rs/tun 且关闭默认特性 | 仅 recipe/源身份，不是最终 EXE 摘要/签名/嵌入凭据；未打补丁的旧二进制不继承移除 sock2proc 的结论。R2 tun-rs helper 归属仍 HOLD；默认/TUIC GPL 路径禁止纳入，不作移除/替换实现 |
| sidecar 运行集成：[clashrs_sidecar.rs](../../crates/nextfo-dataplane/src/clashrs_sidecar.rs) | 接受 sidecar 路径并启动子进程；TUN 要求外置 DLL 验证，复制到运行 workdir。源码有供应接口不等于最终 MSI 已包含文件 | 不据此声称 sidecar/DLL 已编入 UI/CLI 或实际包；最终嵌入/外置供应、精确路径/ACL/摘要/架构与版本关系须 manifest 明确绑定 |
| Wintun：[m3](../m3-wintun.md)、[校验源码](../../crates/nextfo-dataplane/src/wintun.rs) | 文档/常量绑定官方 0.14.1 amd64，DLL SHA `e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce`；仓库不提交 DLL/ZIP。官方预制二进制条款与驱动源码 GPL 分开 | 本轮没有下载/检查实际 DLL、签名或拷贝发行物；常量不是实际入包验件。不得重编/修改 DLL 后沿用原许可结论；原字节、许可/通知保留与真实供应必须另验，R2 不变 |
| UI 字体：[assets README](../../crates/nextfo-ui/assets/README.md)、[fonts.rs](../../crates/nextfo-ui/src/fonts.rs)、[OFL](../../crates/nextfo-ui/assets/OFL-1.1-Noto-Sans-CJK.txt) | 正常 UI 通过 include_bytes! 嵌入 noto-sans-cjk-sc-subset.ttf；README 记录 Noto Sans CJK SC 来源、subset cmap 和 name-table OFL 版权，材料在仓库 | 最终 EXE/包须绑定实际字体字节 SHA、修改/子集说明、OFL 与版权放置；本轮未执行子集脚本、读取本机字体或生成新字体，不把根 Nextfo LICENSE 覆盖字体 |
| authoring tool：[tool manifest](../../tools/msi-source-audit/Cargo.toml)、[README](../../tools/msi-source-audit/README.md) | embala-msi 0.17.1 固定 a9da335，sha2=0.10.9/std、msi=0.11.1、cab=0.6.0；工具锁 SHA `5EFEAFFFEA3BF242879B3C9EB4237C43D7BDB6E417556FDCF3D387BA5322A71F`，42 外部 selected 包 | 现有审计根/合成工具不等于最终 installer 完整 tool/stub 图；工具依赖不必然都作为 MSI 文件分发，实际 license/notice 适用对象须逐一映射，不从 metadata 推法律放行 |
| stub/actions/resources：[合成计划](../plans/offline-msi-feasibility-prototype.md) | 合成最终包要求无 Binary stub、CustomAction、ServiceInstall/ServiceControl、Lua/PATH/自定义 registry；既有原型对此有表级证据 | 真实 guard-aware SCM/升级/journal/rollback/uninstall 尚未实现/验收，最终是否含自制 action/stub、其源/锁/输入/签名与 payload 均未固定；不能默认为“最终也没有”或擅自选入 Lua/setup 路线 |
| 签名/最终构建：[R1 决定](../plans/release-r1-adopted-planning-baseline.md) | Authenticode SHA-256/RFC3161 是规划方向，外部 DLL 保持原字节 | 发布者/证书主体/CA/OV-EV/时间戳工具与服务/密钥来源及实际签名均未确定；CI/build 成功不证明签名或 OS 支持，不能猜身份。无当前 clean-VM 声称 |

## 必需材料映射：现在已有材料，不等于随包完成

| 适用对象 | 当前来源 / 下一 gate |
| --- | --- |
| Nextfo 自制源码/EXE/将来 installer | 根 LICENSE、固定源码/构建记录；最终 EXE/MSI 与第三方链接/嵌入清单逐项映射，生成独立随包通知并审实际字节/位置；本轮不创建占位“完整 NOTICE” |
| patched sidecar | [修改 NOTICE](../../patches/clash-rs/NOTICE.md)、固定上游 LICENSE/NOTICE、补丁声明与全部实际依赖许可；不得只留 Nextfo 或工具根许可。含 tun-rs 辅助来源的 R2 HOLD 不能靠多附 NOTICE 消除 |
| Wintun DLL | 官方精确预制二进制条款、原版权/标签、适用 header/wrapper 独立声明，核原始 DLL/架构/摘要/签名及实际许可副本；Rust wrapper metadata 或公共头 MIT 不覆盖驱动/实现，也不独自授权包内 DLL |
| 嵌入字体 | OFL 1.1、Noto 版权及 subset/修改来源说明；最终 UI 已嵌入字体，因此必须进入实际材料盘点，而不是按“没有单独 TTF 安装文件”省略 |
| MSI tool / 输出中的实际第三方内容 | 既有[逐包范围](release-r4-source-audit-batch-8.md)与[四链缺证](release-r4-four-lineage-followup.md)；encoding_rs WHATWG BSD、unicode-ident Unicode-3.0、sha1_smol 文件 MIT/BSD、Deno port 等实际条件不能被工具总体 MIT 掩盖。cfb/ICU、生成数据/port revision 与最终 notices mapping 未闭合 |

**最终 manifest 至少需：** 每个安装/嵌入/随包材料对象的固定名称/相对目的路径、角色/架构/版本、源 commit/archive/checksum、补丁/锁/toolchain/features、原文件 SHA-256/长度、签名前后摘要与签名验证、license/notice/修改声明位置、是否真正分发；拒绝秘密/用户配置/私有日志/测试收据。当前没有一份满足这些字段并对应真实最终包的清单，因此不接受 payload/source/signature 或 installer ready。

## 实际检查、接受与停止条件

本轮仅 GitHub 固定 main/tree/文件读取、文档交叉核对与链接/隐私/空白校验；没有运行脚本、EXE、Cargo、测试、构建、生成器或安装器，没有下载二进制、访问 Program Files/现场、修改本地文件/dirty checkout 或联系上游。尝试不存在的 dataplane build.rs/embedded.rs 路径返回不可读，未据此冒全仓“无嵌入”证明；实际字体 include 和 sidecar 外置接口已分别取证。
验收只覆盖上述库存分类/来源强弱与明确缺口，不新增实际包/签名/安装结果。引用的是已有历史合成证据，不是本轮重测。公开报告不包含本机路径、原始收据、密钥/用户地址或第三方源码/许可全文。
R4 仍受最终 manifest、全 product/tool/stub/payload 源/材料及 lifecycle/API 合同阻塞；R2 TUN HOLD、质量 P0/N、M6/睡眠/可用 IPv6、真实候选/干净 VM/签名与发布授权门全部不变。发现明确不兼容来源即停止该组件/路线并报告，未知 HOLD；不自行删除、替换或分发。

## 2026-12-07：Wintun/R2 当前证据增量

以上“本轮未下载/未验 DLL”等文字是 12/4 库存检查点的历史观察，不是对后续证据的否定。
依赖[12/7 官方 Wintun payload 复核及定向测试补记](release-r2-official-wintun-payload-review.md)；
本次只同步已记录子项，不重下载、构建、运行或改变历史清单。

- Root 已核官方 0.14.1 ZIP 摘要、amd64 DLL 原始摘要/427,552 bytes，以及当时环境下
  Authenticode `Valid`、signer `WireGuard LLC`。这不是最终 Nextfo 包的签名或入包验件。
- [完整 PBL](../../licenses/wintun-prebuilt-binaries-license.txt) 已入库：官方 Git LF 文本
  5,347 bytes；ZIP 内同正文 CRLF `LICENSE.txt` 为 5,431 bytes，二者摘要分别见复核报告，不能混用。
- 固定 tun-rs fork `670271e3302e735089ac867912d8747be8ca3c67` 已移除被质疑的两个
  adapter helper；候选通过 libloading 外载 DLL，14/14 加载符号有固定官方头声明对应。
  这只确认当前源码存在性/API 映射，不追溯清除历史来源风险或构成完整 ABI/法律意见。
- 当前候选的 locked/offline tree、detailed-release build 已记录成功；Root 的定向
  no-process integration tests 与 retry fake tests 各 4 passed / 0 failed。
  不是完整测试或真实网络/Wintun/adapter/service/install 验收；EXE 未运行/安装，未产品集成。

这些子项不等于完整 TUN/package 或最终 MSI payload manifest 已绑定：实际 DLL/完整许可文本的
随包字节与目的路径、通知交付、最终签名、安装/升级/卸载和其它现场门仍待审。
本补记不作法律清权，不接受 R2 overall/R4 或 release，也不改变其它来源、P0/N/VM 门。

## 2026-12-11: candidate input byte binding

A new [candidate input record](release-r4-unsigned-candidate-inputs.json) binds the exact UI and CLI executables built from commit `5f6ed160484869fc8ed36511e72e2d9b74ecc7dc`, the reused sidecar candidate covered by its [existing build binding](front-quality-p0-1-sidecar-build-binding.md), and the amd64 Wintun DLL entry from the fixed official 0.14.1 archive. The build used Cargo 1.99.1, the locked offline release command, the `x86_64-pc-windows-msvc` target, and disabled default features for the selected workspace roots. The UI and CLI build exited successfully; no product executable was run, installed, or distributed in this stage.

The UI executable contains bytes matching the repository Noto CJK subset TTF at the recorded offset. This establishes raw byte presence only; it does not establish runtime font use. The codepoint map is associated as source material, without a claim that its string bytes are present in the executable. The repository Wintun PBL and ZIP license entry have matching bodies after CRLF-to-LF normalization; recipient notice delivery is not evaluated here.

The UI, CLI, and sidecar PE security-directory offsets and lengths are zero. This records no embedded PE certificate-table data; it is not a WinVerifyTrust result and does not rule out catalog trust. The Wintun DLL has a nonzero security directory, but this stage did not revalidate its signature. A prior comparison build produced a different digest; this record makes no general reproducibility claim. No final payload placement, MSI, signature chain, or recipient NOTICE inventory was established. These input bindings do not change the R2 or R4 release gates.

## 2026-12-12: selected UI/CLI dependency identity and material crosswalk

The [selected UI/CLI material crosswalk](release-r4-ui-cli-selected-material-crosswalk.md) records the exact 176 external package identities for the Windows x64 normal/build graph, their selected feature unions, matching lock/archive checksums, and root-named archive materials. The companion [JSON index](release-r4-ui-cli-selected-material-crosswalk.json) distinguishes identity, material availability, bounded permission review, and recipient payload status.

The source graph was observed after the candidate build source; the relevant workspace manifests, lock, .cargo configuration, and toolchain files match. This crosswalk reuses exact-scope current-source reviews where recorded, adds 80 missing root-material hashes as original archive bytes, and keeps open or unreviewed permission rows explicit. The egui_glow fragment-shader permission remains unresolved; OpenGL source/material review is partial. All package rows remain NOT_BOUND to a final recipient payload. The index is not a final NOTICE, signature, installer, or release acceptance. The R2/R4 and release gates remain HOLD.

## 2026-12-12: current UI local-source binding

The [current UI source overlay](release-r4-ui-current-source-overlay.json) and [mapping report](release-r4-ui-current-source-binding.md) bind the 175 retained registry rows to their prior exact crosswalk and selected-feature joins, and bind the modified local `egui_glow` component to its 13-file S1 inventory. The old 176-row registry crosswalk remains unchanged; its `egui_glow` row remains historical and does not authorize the local source. The current source graph observation is from revision `052279983171e28c0ae096037dd2c184f82d5a8e`; current manifests/lock match that recorded observation, but no fresh candidate was built.

The local component selects the upstream Apache-2.0 option for the combined modified source, preserves the upstream MIT text, and includes the complete selected Apache-2.0 terms. The prior owned graphics observation is profile-specific (GL 3.3 / GLSL 140) and was not rerun in this stage. Prior recorded candidate inputs predate this local override and are not rebound here, so source-to-binary membership and recipient notice are `NOT_BOUND`. This does not clear the remaining payload, signing, installer, VM, R2/R4, or P0/N release gates.

## 2026-12-12: fresh unsigned UI/CLI candidate inputs

The [candidate input record](release-r4-candidate-inputs-cdb6b12.json) binds fresh UI and CLI bytes built from commit `cdb6b12272a11955d9e9cd67aea8944dd55a1cd7` with Cargo 1.99.1, the locked offline Windows x64 release command, and the selected UI/CLI normal/build tree. The tree matched all 175 retained registry identities, lock checksums and selected feature unions; it is an approximation of compilation, not proof of exact linker membership. The reviewed local `egui_glow` source overlay is recorded separately.

Static PE inspection found both outputs to be AMD64 PE32+ files. Both import `VCRUNTIME140.dll`. The UI bytes contain the reviewed 70,848-byte Noto CJK subset font at the recorded offset and the current 1,838-byte fragment shader at its recorded offset. These matches establish raw byte presence only; they do not establish runtime use, complete notices, or final recipient delivery. The zero PE security-directory fields are not trust-validation results and do not rule out catalog trust.

No product executable was run, installed, packaged, signed, uploaded or distributed. This record does not re-bind the existing sidecar or Wintun inputs, does not establish complete linked third-party permission/notice coverage, and does not resolve CRT deployment, final payload/MSI, signing, clean-VM, R2/R4 or release gates.

## 2026-12-12: Rust standard-library source and notice inputs

The [Rust standard-library materials report](release-r4-rust-std-materials.md)
and [source/material record](release-r4-rust-std-current-materials.json) map
current Rust 1.99.1 x64 MSVC source notices, exact pinned text bodies, and a
separately observed 45-file installed rust-std component inventory. The broad
`COPYRIGHT-library.html` inventory is not the component manifest or an exact
executable link set. Reused terms are byte-identical repository materials;
selected source expressions and specific Unicode/Crossbeam/libm/backtrace
attributions remain distinct in the report.

This is source/material evidence only. The selected rust-std distribution
archive was not downloaded or independently verified; no product executable
or installer was built/run. Final recipient NOTICE/payload, exact linked set,
CRT deployment, signing, clean-VM, P0/N, R2/R4 and release acceptance remain
unbound or untested.

## 2026-12-12: MSI authoring source and notice evidence checkpoint

The [MSI authoring current-source mapping](release-r4-msi-authoring-current-notice-mapping.md) records 41 selected package rows, 83 existing root-material references, and bounded current source/notice decisions. It preserves exact license expressions and source-level grants. This is not final MSI payload membership or recipient-facing NOTICE delivery; all recipient states remain `NOT_BOUND`.
