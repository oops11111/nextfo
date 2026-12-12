# R4：41项活动工具图与既有来源材料覆盖对账

2026-12-04；基线 main `62aa4fa9a03f86166c88c071a1b91403f4bbe86d`。
依赖[R4d活动选择](release-r4d-active-graph-gate.md)、[R4a边界](release-r4a-msi-tool-surface.md)
及既有批次报告。本轮仅对账，不重新读取包归档/执行Cargo或补作许可证审查。
**R2/R4 HOLD；材料覆盖不是最终NOTICE适用性或发行许可通过。**

## 固定输入和逐字段方法

| 仓库输入 | SHA-256 |
| --- | --- |
| [active-packages.json](../../tools/msi-source-audit/active-packages.json) | `49812d8d89083422be2d466cb74867d82f9295a118e59c12ebbca9e9ddb009bb` |
| [legacy expected](../../tools/msi-source-audit/expected-packages.json) | `cdc198a2dd55649c479434fb1e3b86e0926ec66c1171b8b2182f5baf0f4357b5` |
| [工具锁](../../tools/msi-source-audit/Cargo.lock) | `5efeafffea3bf242879b3c9eb4237c43d7bdb6e417556fdcf3d387ba5322a71f` |

标准库JSON解析后以(name,version,source)为唯一键，逐字段比较checksum，features按集合
排序比较；不依赖JSON对象键序或序列化结果。活动41唯一项、legacy42唯一项；
41项交集的name/version/source/checksum相同，仅syn features不同；无新增包。
40个活动registry checksum均可逐字定位到下表对应既有源审报告；Git包由R4a固定commit绑定。
这证明报告引用覆盖，不是本轮再次验证归档字节或其许可证内容。

## 完整活动覆盖（每项只在下表列一次）

| 活动包 / 版本 | 既有archive/source/material证据；边界 |
| --- | --- |
| adler2 2.0.1、block-buffer 0.10.4、cfg-if 1.0.5、core_detect 1.0.0、cpufeatures 0.2.17 | [批1](release-r4-source-audit-batch-1.md)：5归档、11材料及平台/src范围；stdarch归属仍按原记录 |
| crypto-common 0.1.7、deranged 0.5.9、digest 0.10.7、flate2 1.1.11、fnv 1.0.7 | [批2](release-r4-source-audit-batch-2.md)：5归档、10根材料；flate2文件头/COPYRIGHT缺口另按四链 |
| multiversion_no_op 1.0.0、num-conv 0.2.2、powerfmt 0.2.1、scopeguard 1.2.0、sha1_smol 1.0.1 | [批3](release-r4-source-audit-batch-3.md)：完整包/材料；真实proc-macro与sha1_smol文件级MIT/AUTHORS不能由根许可抹去 |
| sha2 0.10.9、simd-adler32 0.3.10、simdutf8 0.1.5、time 0.3.55、time-core 0.1.9 | [批4](release-r4-source-audit-batch-4.md)：包/生成或平台范围；simdutf8来源/通知仍按四链 |
| miniz_oxide 0.9.1、typenum 1.20.1、unicode-ident 1.0.27、uuid 1.29.3、web-time 1.1.0 | [批5](release-r4-source-audit-batch-5.md)：生成文件、Unicode/第三方材料边界仍保留 |
| crc32fast 1.5.6、encoding_rs 0.8.44、generic-array 0.14.7、proc-macro2 1.0.107、quote 1.0.47 | [批6](release-r4-source-audit-batch-6.md)：五个build入口/原始数据缺口；proc-macro feature不等于proc-macro target |
| rustversion 1.0.23、version_check 0.9.5 | [批7](release-r4-source-audit-batch-7.md)：版本查询/build/proc-macro及环境副作用；serde_core改为下文历史项 |
| syn 3.0.10、thiserror 2.0.21、thiserror-impl 2.0.21 | [批8](release-r4-source-audit-batch-8.md)：同归档/根材料/生成文件及build/derive范围；syn较窄活动选择见下文 |
| byteorder 1.5.1、cab 0.6.0、cfb 0.16.0、lzxd 0.2.7、msi 0.11.1 | [发布源补核](release-r4-published-source-followup.md)：精确归档/源清单；cfb生成数据限制不随图门通过而解除 |
| embala-msi 0.17.1 | [R4a固定Git源码](release-r4a-msi-tool-surface.md)：a9da33563504e8b9848b8159d95e817aa5cb18d5；library与CLI/setup/runtime分离，Deno归属/实际revision门保留 |

## 唯一选择差额及证据适用性

- serde_core 1.0.229只在legacy，当前活动图不含它。批7的归档、根许可材料、build.rs/
  private.rs模板及源码审查继续作为历史证据，不计入41项的活动build入口或通知需求；
  不从“inactive”推断可删除任何最终产品材料，最终包图尚须独立绑定。
- syn 3.0.10当前为clone-impls/default/derive/parsing/printing/proc-macro；legacy另有
  extra-traits/full/visit/visit-mut。批8同版本/checksum的55个src文件、根LICENSE-MIT/
  LICENSE-APACHE及生成文件摘要仍是该归档的保守超集证据，不是精确编译裁剪证明。
  clone生成文件证据仍相关；debug/eq/hash对应extra-traits、visit/visit_mut对应已退出
  feature，不再称这些模块因当前选择而启用；fold原本就未选。full退出也不意味着所有
  AST文件都不再参与derive路径，不能按文件名猜裁剪或修改既有材料结论。
- 其余40项features不变。既有build/proc-macro范围按原包/源证据继续适用；从原八个
  build target去掉inactive serde_core后，活动七个为crc32fast、encoding_rs、generic-array、
  proc-macro2、quote、rustversion、thiserror；实际proc-macro target仍为multiversion_no_op、
  rustversion、thiserror-impl。未调用这些入口，不重审其执行安全或任意wrapper环境。

## 接受、验证及剩余门

本轮增量是将历史42项审查范围明确投影到活动41项，而非重跑图或修改历史expected。
实际检查仅固定仓库JSON/锁/报告读取、标准库摘要与字段对照、41项引用覆盖；
无Cargo/build/test/第三方脚本/生成器执行、包下载、依赖/产品/现场变化。
文档相对链接、隐私与空白另验；候选待Root审，不以CI替代源审或安装验收。
[四链](release-r4-four-lineage-followup.md)的cfb/ICU、Deno、flate2与simdutf8通知/
实际输入限制，以及encoding_rs等生成数据来源限制均保留。最终tool/stub/payload库存、
许可证/通知适用性、服务/guard/升级/回滚、签名及clean-VM仍未通过，不自动扩大工具路线。

## 2026-12-11: Exact source-material bundle for the current 41-package authoring graph

The selected current Windows x64 graph has 41 package identities. A projection by exact
name, version, source and checksum matched all 41 against the reviewed material artifact;
selected features were taken from the current `active-packages.json`. The resulting
repository collection contains 83 original named license/copyright materials (403,566
bytes), copied from the artifact without line-ending or whitespace normalization. The
originals include 20 CRLF sequences and no trailing ASCII spaces/tabs; these source bytes
remain unchanged and are individually bound by digest and length. The package-scoped file
and byte mapping is in [`licenses/msi-authoring/index.json`](../../licenses/msi-authoring/index.json),
with preservation rules in [`licenses/msi-authoring/.gitattributes`](../../licenses/msi-authoring/.gitattributes).

The material artifact archive is bound by SHA-256
`065d9cee2e12e39320d66db31794bd7017511f29f83a8138cc6e5d7b680d8c84` (202,409 bytes;
workflow run 47151407955, artifact 15750515056, producer revision
`0ae5019b2c2e75b186922f88e4dba47df5225552`). Its audit lock is recorded separately
from the current tool lock: the artifact audit used
`5efeafffea3bf242879b3c9eb4237c43d7bdb6e417556fdcf3d387ba5322a71f`, while the current
`tools/msi-source-audit/Cargo.lock` is
`df31fc78179a726a3bd49d8fad327f8e66aea4ebf4ab08de41c729a1dc3df1c5`. They are not
asserted equal; the material join is by the 41 exact package identities. The current
`active-packages.json` digest is
`41c5d3323f21bb884c7bd63afba9e6ad17440c09ab2fefd9f82a995ba5469490`.

This closes availability of the selected graph's recorded source materials in the
repository collection only. Repository paths in the index are not recipient-facing MSI
destinations. It does not select OR-license branches, decide compatibility,
resolve historical source lineages, create a final NOTICE, identify recipient-facing MSI
members, or prove payload inclusion. The cfb/ICU generated table, Deno port, flate2/Rust
source notice, simdutf8 lineage and other previously listed source/full-package gaps remain
HOLD. The collection is not the final MSI payload or an approval to build or distribute.

## 2026-12-11: bounded Deno source notice mapping

The [Deno notice mapping](release-r4-deno-notice-mapping.md) binds the six current
`embala-msi` library files to their retained Deno authors/MIT headers and the full
MIT text. The license-text retrieval revision is not claimed as the historical
import revision. This closes that bounded current source permission/notice mapping
subject to Root review under the current evidence policy. It does not establish
final MSI payload membership or recipient-facing notice delivery. The cfb/ICU,
flate2/Rust, and simdutf8 lineages remain open; R2/R4 and release remain HOLD.

## 2026-12-11: bounded flate2 `BufReader` source notice mapping

The [flate2 notice mapping](release-r4-flate2-notice-mapping.md) records the
current whole `src/bufreader.rs` file's retained Rust Project 2013 attribution,
its Apache-2.0 OR MIT header, and the exact Rust MIT text as associated material.
The Rust MIT text retrieval revision is not claimed as the historical import
revision. This closes only the bounded current-source permission/notice mapping
under the evidence policy, subject to Root review; it does not establish final
payload membership or recipient-facing notices. The cfb/ICU and simdutf8
lineages remain open; R2/R4 and release remain HOLD.

## 2026-12-11: bounded simdutf8 current-source notice mapping

The [simdutf8 notice mapping](release-r4-simdutf8-notice-mapping.md) binds the
current selected 0.1.5 package and its 13 source-file blobs to the pinned
README/lib license and origin statements, known acknowledgments, package
metadata, and retained Apache-2.0 text. It preserves the README's dual grant
and the separately retained MIT text. The historical simd-json/simdjson import
revision remains unknown and is not claimed; that absence alone does not block
this bounded current-source mapping under the evidence policy. This does not
establish final payload membership, recipient-facing notice delivery, or
overall R4/release clearance. The cfb/ICU lineage and final payload/recipient
notice mapping remain open; R2/R4 and release remain HOLD.

## 2026-12-11: bounded cfb uppercase source notice mapping

The [cfb uppercase notice mapping](release-r4-cfb-uppercase-notice-mapping.md)
binds the current selected cfb 0.16.0 uppercase table and its `icu_casemap`
origin declaration to the retained cfb MIT material and full Unicode-3.0
notice. It closes only this bounded current-source permission/notice mapping
under the evidence policy, subject to Root review. The exact historical ICU
patch/data and Rust generator inputs remain unknown and are not claimed.
Final payload membership, recipient-facing notice delivery, other dependency
reviews, and the broader R2/R4/release gates remain open.

## 2026-12-12: bounded AccessKit and profiling source notice mapping

The [UI dependency notice mapping](release-r4-ui-dependency-notice-mapping.md)
binds the current selected AccessKit 0.25.2 and profiling 1.0.18 archives to
their lock checksums, archived source revisions, source-header review and
retained license texts. The AccessKit mapping keeps its 2021/2023 source
attributions, Chromium 2018 BSD-style license and kurbo 2018 attribution
distinct; profiling's selected MIT text is retained with its stated notice.
This closes only the bounded current-source permission/attribution mapping,
subject to review. It does not establish historical import events, final
binary membership, a complete recipient NOTICE, or overall R2/R4/release
clearance. Other dependency and payload notice work remains open.

## 2026-12-12: bounded ecolor/emath current-source notice mapping

The [ecolor/emath notice mapping](release-r4-ecolor-emath-notice-mapping.md)
binds the selected 0.37.0 archives and all 25 Rust source entries to their lock
checksums and archived VCS metadata. It records the current package MIT OR
Apache-2.0 declarations, the MIT text from the egui 0.37.0 release commit, and
the explicit emath easing reference to AHEasing with its current Unlicense
text source. The AHEasing reference is not asserted to identify the historical
import revision. This closes only the bounded current-source permission and
attribution mapping, subject to review; it does not establish final binary
membership, recipient-facing notice delivery, or overall R2/R4/release
acceptance. Other dependency and payload notice work remains open.

## 2026-12-12: bounded egui framework source and asset notice mapping

The [egui framework mapping](release-r4-egui-framework-notice-mapping.md)
binds the current selected eframe, egui, egui-winit, egui_glow, and epaint
0.37.0 archives to their lock checksums, archived VCS metadata, selected
features, and identified source-included icon and shader assets. It reuses
the retained egui MIT text and records the Lyon flattening and cosmic-text
glyph-binning attributions identified by epaint, with their current source
MIT texts. Source-tree comparisons do not replace archive VCS metadata or
prove compiled executable membership. The fragment shader also attributes a
selected noise function to Shadertoy `llVGzG`; its applicable permission/notice
remains unresolved, so this cohort mapping is partial. It does not establish
historical import revisions, final payload membership, recipient-facing
NOTICE, or overall R2/R4/release acceptance; those gates remain open.

## 2026-12-12: bounded Unicode-conditioned source and notice mapping

The [Unicode source/notice mapping](release-r4-ui-cli-unicode-notice-mapping.md)
records bounded current-source permission/notice reviews for 20 selected
UI/CLI package identities. It preserves the two table packages' separate
MIT-plus-Unicode-3.0 conditions and package-specific Unicode text, and records
additional current source attribution for `icu_provider` and the
`icu_properties` data file. Crosswalk counts are now 31 bounded, 2 partial,
1 open, and 142 not reviewed. All recipient payloads remain `NOT_BOUND`; this
does not establish final NOTICE placement, binary membership, or overall
R2/R4/release acceptance.

## 2026-12-12: bounded UI/CLI OpenGL generator and XML source mapping

The [OpenGL source/notice mapping](release-r4-opengl-source-notice-mapping.md)
records bounded current-source mappings for `gl_generator` 0.14.0 and
`khronos_api` 3.1.0. It distinguishes the selected EGL/WGL generator inputs from
all 44 static and build-script-discovered `khronos_api` compile inputs, and
retains the distinct OpenGL Apache, EGL source notice, ANGLE BSD, and WebGL MIT
materials, plus verbatim source-specific attribution excerpts in
[the attribution file](../../licenses/opengl-current-source-attributions.txt).
Thirty of the 36 WebGL extension XML members match the 2019 license-tree
bytes; five have a same-path byte difference and one path was
absent from that tree. The current WebGL repository MIT statement supports the
bounded source mapping without a retroactive-license or historical-byte claim.
All UI/CLI recipients remain `NOT_BOUND`; no generated binary, final NOTICE,
or overall R2/R4/release acceptance is established.

## 2026-12-12: bounded remaining UI/CLI source and notice mapping

The [permissive source/notice mapping](release-r4-ui-cli-permissive-notice-mapping.md)
records a selected license route and current source/notice scope for the 142
remaining UI/CLI package identities. It includes reusable W3C and Adobe
notices, distinct Unicode data attributions, and current Rust/source-derived
attributions. Crosswalk counts are now 175 bounded, 0 partial, 1 open, and 0
not reviewed; the selected `egui_glow` shader remains open. All 176 recipient
payload rows remain `NOT_BOUND`. This is not a final NOTICE, binary membership
record, or overall R2/R4/release acceptance.

### 2026-12-12: selected UI/CLI adaptation and feature-gate notes

The current UI/CLI source/notice report now maps the Vello CPU tiny-skia
BSD-3-Clause and blurrr MIT source notices, records `serde_json`'s unselected
`float_roundtrip` lexical module, and records the selected Windows `muda`
Apache-2.0 route with its retained winit/windows-core references. The selected
package metadata expressions and all recipient `NOT_BOUND` states remain
unchanged. This does not establish final recipient NOTICE placement or release
acceptance.

## 2026-12-12: MSI authoring current source and notice mapping

The [MSI authoring mapping](release-r4-msi-authoring-current-notice-mapping.md) and [crosswalk](release-r4-msi-authoring-current-notice-mapping.json) record the exact 41-package Windows x64 normal/build identity and feature union, current package/source grants, and required source notices. Bounded current-source mappings are recorded for all 41 rows; this does not bind final payload or recipient notices.
