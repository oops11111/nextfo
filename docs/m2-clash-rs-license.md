# M2 PR-a：clash-rs 钉版、许可证审计与集成尝试

记录日期：2026-11-27（Australia/Perth）。本文只针对 M2 冒烟所用的 clash-rs，不涉及 WFP / TUN / 服务 / UI。本 PR 不连接任何真实网络。

审查跟进后更新：库模式已评估、不采用；`clashrs` feature、`clashrs_lib.rs`、可选 `clash-lib` 依赖与根 `[patch.crates-io]` 已从本仓库移除。下文第 3 节保留当时的试验记录。

## 1. 钉死的版本

| 项 | 值 |
|---|---|
| 仓库 | `https://github.com/ibigbug/clash-rs`（GitHub 会重定向到 `https://github.com/Watfaq/clash-rs`，同一仓库） |
| tag | `v0.10.12`（实施时仓库最新稳定 tag；另有滚动 tag `latest`，不使用） |
| 提交 | `2f62452678211746348b97e72fee0e78b8dc1b40`（2026-11-15 00:31 Australia/Perth） |
| 代码中的常量 | `nextfo_dataplane::clashrs_config::{CLASH_RS_GIT_URL, CLASH_RS_TAG, CLASH_RS_COMMIT}` |
| 本仓库依赖 | 不引入 `clash-lib`。配置生成器与 sidecar 离线校验（`#[ignore]`）只依赖本仓库代码；sidecar 二进制在仓库外按同一 tag 构建。库模式曾作为可选 feature 试验，已评估、不采用，相关依赖与 `[patch.crates-io]` 已从本仓移除。 |

链式字段按该 tag 核实：`clash-lib/src/config/internal/proxy.rs` 中 `CommonConfigOptions.connect_via`（YAML 键 `connect-via`，另接受别名 `dialer-proxy`）。生成器使用 `connect-via`。

## 2. 许可证结论

**结论：在下述 feature 约束下，未发现 GPL / LGPL / AGPL / MPL 等需要本仓改许可证的依赖；有一个待处理缺口（`sock2proc` 无许可证声明），需协调方决定。**

**发行现况（2026-12-07，更新原 2026-12-03 摘要）：上句及下文早期统计是历史依赖元数据结论，不是逐段源码授权证明。旧 registry tun-rs 2.8.16 曾发现 helper 来源风险；§2.8 的当前固定 fork 已完整撤回并移除这两个 helper，另有公开 API 映射、完整 PBL 材料及本地 tree/build 证据。这只更新当前候选的存在性/来源路径，不作版权法律 clearance。PR #121 仍只影响固定补丁构建的 sock2proc，不改变未打补丁源码或既有二进制；最终 manifest、通知/payload、签名/现场及完整 TUN package 的 R2/R4 继续 HOLD。**

### 2.1 clash-rs 本身

- 仓库根 `LICENSE` 为 Apache License 2.0。`clash-lib` / `clash-rs` 的 `Cargo.toml` 没有 `license` 字段，以仓库 `LICENSE` 为准。
- 仓库 `NOTICE.md` 写明：**启用 `tuic` feature 编译时以 GPL-3.0 分发**，否则为 Apache-2.0。
  - `clash-rs` 二进制的默认 feature（`standard`）包含 `tuic`，所以 **不能用默认 feature 构建 sidecar**。
  - 库模式试验与 sidecar 构建一律 `default-features = false` / `--no-default-features`，只开 `shadowsocks` + `aws-lc-rs`。用 `cargo tree` 核对，实际构建图中 **没有** `wind-tuic` / `wind-quic` / `shadowquic`。
  - 试验期间的 `Cargo.lock` 会列出 `clash-lib` 的全部可选依赖（包括 `wind-tuic`），那是 Cargo 解析行为，不代表会编译它们。审查后已去掉 `clash-lib`，当前锁文件不再包含这些条目。
- 上游 feature 的一个怪癖：`aws-lc-rs` feature 里写的是 `russh/aws-lc-rs`、`boringtun/aws-lc-rs`（没有 `?`），因此会顺带编进 `russh`（Apache-2.0）和 `boring-noise`（BSD-3-Clause）。二者都是宽松许可证，可接受，但会增加体积。

### 2.2 传递依赖（实际构建图，`x86_64-pc-windows-msvc`）

统计方法：在 DESKTOP-K93N3P8 上用 `cargo tree -e normal,build --target x86_64-pc-windows-msvc` 取实际构建图，再用 `cargo metadata` 的 `license` 字段归类。不含 dev-dependencies。库模式列是试验时的构建图（该 feature 已从本仓移除，数字仅作记录）。

| 许可证表达式 | 库模式（`nextfo-dataplane --features clashrs`，442 个包） | sidecar（`clash-rs --no-default-features --features shadowsocks,aws-lc-rs`，475 个包） |
|---|---|---|
| MIT 和/或 Apache-2.0（各种写法） | 378 | 410 |
| Unicode-3.0（ICU 系列 18 个） | 18 | 18 |
| BSD-3-Clause（dalek 系、`subtle`、`zstd*`、`sha1_smol`、`boring-noise`） | 10 | 10 |
| ISC（`rustls-webpki`、`untrusted`、`maxminddb`） | 4 | 4 |
| `Unlicense OR MIT` / `Unlicense/MIT` | 6 | 6 |
| Zlib（`foldhash`、`zlib-rs`） | 2 | 2 |
| `Apache-2.0 OR ISC OR MIT`（`rustls` 等） | 3 | 3 |
| `ISC AND …`（`aws-lc-rs`、`aws-lc-sys`，含 OpenSSL 派生的 ISC/BSD 条款） | 2 | 2 |
| CC0-1.0（`notify`）及含 CC0 的多选（`blake3`、`constant_time_eq`、`dunce`） | 4 | 4 |
| CDLA-Permissive-2.0（`webpki-roots`，CA 证书数据） | 1 | 1 |
| 其它宽松多选（`ryu` BSL-1.0 可选、`fiat-crypto`、`tinyvec`、`miniz_oxide`、`adler2`、`zerocopy`、`matchit` MIT AND BSD-3、`moka`、`unicode-ident`、`lru_time_cache`、`lru-slab`、`tinyvec_macros`） | 12 | 12 |
| 无 `license` 字段 | 2（`clash-lib`、`sock2proc`） | 3（另加 `clash-rs`） |

（各行之和与包总数一致；Apache/MIT 行合并了 `MIT OR Apache-2.0`、`Apache-2.0 OR MIT`、`MIT/Apache-2.0`、`MIT`、`Apache-2.0` 等写法。）

以上全部可与 Apache-2.0 产品共存。分发二进制时需要附带各依赖的版权与许可证声明（BSD / ISC / Unicode / CDLA 等的署名义务），在后续打包里程碑处理。

### 2.3 待处理：`sock2proc`

- 来源：`https://github.com/Watfaq/sock2proc.git` @ `9f9e630`（仓库已移到 `Watfaq-legacy/sock2proc`）。
- `clash-lib` 在 Linux / macOS / **Windows** 上无条件依赖它（`[target.'cfg(any(target_os="linux", target_os="macos", target_os="windows"))'.dependencies]`），用于按进程匹配规则。库模式试验与 sidecar 二进制都会编进它。
- 该仓库 **没有根 LICENSE 文件，`Cargo.toml` 也没有 `license` 字段**。后续逐文件复核发现 Windows / Linux 平台文件有 MIT SPDX 标记，但公共 `lib.rs` / `utils.rs` 等未发现整包授权声明；不能据平台文件标记认定整个包已获 MIT 授权。
- 这不是「必须整仓改 GPL」那种不兼容，但也不能算已确认兼容。本仓库默认构建不引入它；审查后也不再以可选 feature 引入 `clash-lib`。`cargo tree -p nextfo-dataplane` 只有 `nextfo-core`、`serde_yaml`、`thiserror`。未打补丁的上游 sidecar 构建图仍包含 `sock2proc`。
- 对未打补丁的上游构建，原建议为：(a) 请上游 Watfaq 为 `sock2proc` 补许可证；(b) 分发前用补丁替换或移除该依赖。方案 (b) 的本地移除配方现已按 §2.7 验证，但不构成分发许可；未解除其余许可与打包门槛前，不分发相关二进制。

### 2.4 TUN feature 增量审查（2026-11-28）

为修复 sidecar 未编译 TUN 的问题，运行用构建改为显式开启
`shadowsocks,aws-lc-rs,tun`，仍使用 `--no-default-features`，版本与提交不变。
前述 475 包统计保留为旧的非 TUN 构建记录，不能作为当前运行用构建命令。

在钉版源码上，分别运行以下命令，将 `{p}` 包标识去重后比较；仅审查 Windows
normal/build 实际图，不以锁文件中的可选条目判断是否编译：

```text
cargo tree --locked -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs -e normal,build --prefix none --format "{p} | {l}"
cargo tree --locked -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --prefix none --format "{p} | {l}"
```

旧图 475 包，TUN 图 506 包。新增的 31 个包及声明：

| 许可证 | 新增包（版本） |
|---|---|
| Apache-2.0 | tun-rs 2.8.16 |
| 0BSD | managed 0.8.0、smoltcp 0.14.0 |
| ISC | libloading 0.9.0 |
| MIT | netconfig-rs 0.1.6、winreg 0.56.0 |
| (Apache-2.0 OR MIT) AND BSD-3-Clause | encoding_rs 0.8.35 |
| MIT / Apache-2.0 多选 | async-channel 2.5.0、async-task 4.7.1、bitflags 1.3.2、blocking 1.6.2、concurrent-queue 2.5.0、etherparse 0.21.0、event-listener 5.4.1、event-listener-strategy 0.5.4、futures-lite 2.6.1、getifaddrs 0.6.2、hash32 0.3.1、heapless 0.9.3、parking 2.2.1、piper 0.2.5、watfaq-netstack 0.1.4、windows 0.61.3、windows-collections 0.2.0、windows-core 0.61.2、windows-future 0.2.1、windows-link 0.1.3、windows-numerics 0.2.0、windows-result 0.3.4、windows-strings 0.4.2、windows-threading 0.1.0 |

核对了本地 tun-rs 的 Cargo.toml / LICENSE 与 watfaq-netstack 的 Cargo.toml。
新增图未发现 GPL / LGPL / AGPL / MPL 或无许可证声明的新增包，允许本次
feature 增量；仍无 wind-tuic / wind-quic / shadowquic。分发须附带相应声明。
本审查不豁免 §2.3 的 sock2proc 既有授权缺口，也不审定外置 wintun.dll 的分发授权；
tun-rs 在运行时动态加载该 DLL，本次不拷贝或分发 DLL。

### 2.5 Windows TUN 源码来源复核（2026-12-04）

固定构建图中 `tun-rs` 是 crates.io `2.8.16`，Cargo.lock checksum 为
`280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`；解包源码的
`.cargo_vcs_info.json` 指向上游提交 `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`。
包元数据声明 Apache-2.0，仓库为
[tun-rs/tun-rs](https://github.com/tun-rs/tun-rs)。

本次检查发现 Windows TUN 目录内带有 Wintun `wintun.h`。正式源码仓库为
[`git.zx2c4.com/wintun`](https://git.zx2c4.com/wintun)；GitHub 上的
`WireGuard/wintun` 是镜像。正式头文件明确写
`SPDX-License-Identifier: GPL-2.0 OR MIT`，因此该头文件有 MIT 的独立授权选项；
`bindings_x86_64.rs` 标为 bindgen 自动生成。保留并按 MIT 授权路径处理该接口头及
其生成绑定，不把它误记为 GPL-only。Wintun 官网也区分 GPL 源码和另行授权的预编译
DLL；本项目没有随本轮构建分发该 DLL。

另外，tun-rs 的 `adapter.rs` / `adapter_win7.rs` 提供 Windows adapter 枚举和残留
adapter 处理，功能形态与 Wintun [`api/adapter.c`](https://git.zx2c4.com/wintun/tree/api/adapter.c) /
Win7 实现有重合；该 Wintun C
实现标为 GPL-2.0-only。仅凭相似功能与 API 使用不能证明代码复制，也不能证明
tun-rs Rust 实现独立编写；本次未取得这些 Rust 文件的逐文件来源说明或上游版权
确认。因此结论是 **来源待核，TUN 分发仍 HOLD**，不是认定 tun-rs 或 Nextfo 已违反
许可证。不得以包级 Apache-2.0 声明覆盖上述逐文件来源问题，也不得把该构建产物
对外分发。后续需取得上游关于这两个 Rust 文件来源 / 授权的明确说明，再复核并更新
本节；若确认来自 GPL-only 实现，则停止集成该路径。

证据摘要与哈希见 [tun-rs 来源复核记录](reports/tun-rs-provenance-review-2026-12-04.md)。

补充固定 Win7 静态核对：上述 PR #34 / issue #33 只提供设计背景，不提供独立来源或
宽松授权证明。固定 Rust 与 Wintun Win7 实现具有相同的私有
DEVPKEY_Wintun_OwningProcess 标识、PID + FILETIME 布局和
OpenProcess/GetProcessTimes 检查；Wintun adapter_win7.h 的 SPDX 为 GPL-2.0。
Rust process_is_stale 在创建时间相等时返回 true，Wintun ProcessIsStale 的
memcmp-difference 在时间不同时才为 true；两方调用者均跳过非 stale 条目。
因此 Rust 可能将同一活进程拥有的 Win7 适配器判为 orphan 候选，这是静态推断，
未实机验证，不证明实际删除或当前系统影响。固定源链接及边界见
[Win7 来源比较补记](reports/tun-rs-provenance-review-2026-12-04.md#fixed-win7-source-comparison-supplement-2026-12-04)。
不据此认定 GPL 派生或独立实现；在可核验的独立来源/宽松授权证据出现前，
按本项目“不引入 GPL”策略视为未清权风险，Windows TUN sidecar 对外分发维持
**STOP/HOLD**。

### 2.6 禁止项核对

- 实际构建图与 `Cargo.lock` 中都 **没有** Go、mihomo、sing-box、golang 相关包。
- 没有 `windows-wfp`、leaf、shoes、tun2proxy。

### 2.7 Nextfo 专用无进程规则补丁（本地构建范围）

[钉版补丁与复现说明](../patches/clash-rs/README.md)针对同一 `2f624526…`
源移除 `sock2proc` 及进程规则实现，不引入替代库或复制其代码。
`PROCESS-NAME` / `PROCESS-PATH`（包括嵌套组合及 classical provider）明确
解析失败，不能用恒假 matcher 代替。Nextfo 生成器只产生自身固定规则，
不使用该功能；生成器、协议与默认网络行为不因补丁改变。

本补丁是另行标识的本地 sidecar 构建方案，不是既有二进制已移除依赖的证据，
也不是分发许可。原审计、构建及实机记录仍对应原产物。后继部署须固定补丁、
实际依赖图和新产物哈希；第三方声明、Wintun、签名及现场安装另审。

### 2.8 Windows TUN 辅助实现来源：发行 HOLD（2026-12-03）

**当前notice-follow-up候选（2026-12-07）：** [配方](../patches/clash-rs/README.md)现pin
`8b9148b4891c4b4676c7467d1a265b29b2f42527`；[本轮源/缓存/测试/构建记录](reports/release-r2-official-wintun-payload-review.md#notice-follow-up-candidate-8b9148b-2026-12-07)
仅验证staged consumer及独立scratch cache，不是用户global缓存或产品依赖集成。
文件通知不核实历史audit trailer作者/权利人；完整材料/最终包/签名/现场及R2/R4 HOLD保持。

**670候选检查点（2026-12-07，以下为历史）：** [候选配方与验证记录](../patches/clash-rs/README.md)固定 tun-rs 2.8.16 fork
`670271e3302e735089ac867912d8747be8ca3c67`。对 `319409c` 的完整、冲突解决 revert
已移除 `tun/adapter.rs`、`tun/adapter_win7.rs` 及其 helper/orphan 分支，保留后续必要演进；
另新增 bounded CreateAdapter retry，仅 NULL/即时 raw183 时等待 250/500ms、最多三次调用，
不重试 OpenAdapter、不增加 open-fallback。这里仅确认这些 helper 在当前候选中不存在，
以及通过 libloading 按公共 API 动态加载 DLL，不认定全部源码版权/授权已经 clear。

[已合并复核报告](reports/release-r2-official-wintun-payload-review.md)记录官方 API 14/14 符号声明对应，
以及[完整 PBL 文本](../licenses/wintun-prebuilt-binaries-license.txt)已入库；公共 header 与实现文件许可、
DLL 条款及最终材料适用性仍须分开判断。[PR #267](https://github.com/oops11111/nextfo/pull/267)
与当前配方已记录 Root 的本机默认 Cargo cache 填充、locked fetch、locked/offline tree 和
detailed-release build 成功；仅 scratch target 隔离，tests 仍 NOT_RUN，产物未运行、未安装、未产品集成。
这些不是最终 MSI/package manifest、完整通知/payload、签名或现场验收，**R2/R4 及完整 TUN 包发行继续 HOLD**。

**2026-12-07 定向测试状态澄清（PR #271 后）：** 上述 `tests 仍 NOT_RUN` 是该补记之前的检查点。
[已合并定向测试记录](reports/release-r2-official-wintun-payload-review.md#2026-12-07当前-merged-670-候选的定向离线测试补记)
及[当前配方](../patches/clash-rs/README.md#root-observed-focused-tests-2026-12-07-merged-670-candidate)
记录 Root 对固定 670 候选的 no-process integration tests 4 passed / 0 failed，
以及 create_retry fake tests 4 passed / 0 failed；未调用真实网络/Wintun/adapter/service/install。
仅这些定向用例通过，不称完整测试或 runtime 验收；EXE 未运行/安装，未产品集成，
最终包/通知/签名/现场与发行仍待审，**R2/R4 HOLD 不变**。

原始补充入口：[官方预编译 DLL 条款与当时验件缺口](reports/release-r2-wintun-binary-terms.md)、[固定 fork / 消费端 API 调用映射](reports/release-r2-wintun-selected-api-map.md)。较早候选身份/缺口按其阶段保留，当前状态以上述复核与配方为准。

**2026-12-06 消费端候选补充（历史 796 记录；所链清单以后续状态为准）：** [独立 Git source 补丁](../patches/clash-rs/tun-rs-git-manifest.json)
将固定 clash-rs v0.10.12 的 tun-rs 2.8.16 绑定到公开 fork
`796bc563fb94b683763189f91d03d4db76749a6c`，不是升级至 2.8.20。
两份孤儿 helper 在该 revision 已移除；后续仅对 CreateAdapter 的即时 raw183
作 250/500ms、最多三次调用的有限重试，不重试 open、不 fallback 接管。
新[活动图](../patches/clash-rs/audit/windows-x64-tun-git-selected.json)仍为505包/1615边，
版本及边不变，仅 tun-rs source/checksum 身份改变，windows-sys 0.61.2 的
Win32_Devices_Properties feature 消失。旧 registry 图/材料保留历史范围；
[Git材料差额](../patches/clash-rs/audit/windows-x64-tun-git-material-delta.json)不作法律放行。
352提交完整历史审计及 a34 升级停点见[来源补记](reports/tun-rs-provenance-review-2026-12-04.md#fixed-git-consumer-candidate-2026-12-06)。
候选源码移除不倒改原实现的来源结论，构建通过不等于最终payload、DLL条款、
NOTICE、签名或实际路径/清理验收；R2/R4及外部分发继续 HOLD。

以下保留原 registry 源码风险及旧版本核查，不将其中 helper 描述套用于当前 fork 候选，也不倒改历史来源结论。

固定图中的 crates.io `tun-rs` 为 **2.8.16**，包 checksum 为
`280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`，
VCS 提交为 `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`。包声明 Apache-2.0，
但该元数据不能独立证明所有源码片段的来源或授权。

只读完整文件历史显示，`tun/adapter.rs` 与 `tun/adapter_win7.rs` 均由
luofei 的 [提交 `319409c70675d889505d067b840036d3bc852166`](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)
引入，经 [PR #34](https://github.com/tun-rs/tun-rs/pull/34) 合并。其说明为孤儿
适配器处理；已检查的提交说明、PR 正文及两条评论未给出 Wintun 实现来源说明或
额外许可。到固定包提交的后续修改是 Windows bindings 导入、clippy 和非对齐
读取修正，未发现对这两文件的来源或许可补充。

可核对的结构对应包括：

- Rust [`adapter.rs:24–100`](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter.rs#L24-L100)
  的私有设备属性键及枚举/状态检查，与 Wintun 0.14.1
  [`api/adapter.c:129–184`](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter.c#L129-L184)
  对应；Rust 返回匹配结果，未照搬 C 的互斥锁及删除动作。
- Rust [`adapter_win7.rs:19–124`](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter_win7.rs#L19-L124)
  与 Wintun [`api/adapter_win7.h:253–317`](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h#L253-L317)
  具有相同的 owning-process 数据布局、属性读取及进程时间检查顺序；最终时间比较
  条件存在差异，并非语义完全相同。两份 Wintun 实现文件首行均标 GPL-2.0。

这些对应是需要澄清改写来源的证据，**不是法律认定**；标准 Windows API 调用
本身也不证明复制。Wintun [提交 `6af568d1e0edaa6809d99e7be5e13825c5e8bee6`](https://github.com/WireGuard/wintun/commit/6af568d1e0edaa6809d99e7be5e13825c5e8bee6)
只把 `api/wintun.h` 改为 `GPL-2.0 OR MIT`，没有授予上述实现文件 MIT 许可。
公共头的双许可和官方 DLL 的独立预编译许可不能自动外推到这些 Rust 辅助实现；
DLL 条款及声明要求另见 [M3 审计](m3-wintun.md)。

升级版本本身也不解除该门槛：`tun-rs` **2.8.20** 的 tag 对应提交
[`2214eb2bf07361bc325f007a201e2d75608b358b`](https://github.com/tun-rs/tun-rs/tree/2214eb2bf07361bc325f007a201e2d75608b358b)，
其中 [`adapter.rs`](https://github.com/tun-rs/tun-rs/blob/2214eb2bf07361bc325f007a201e2d75608b358b/src/platform/windows/tun/adapter.rs)
和 [`adapter_win7.rs`](https://github.com/tun-rs/tun-rs/blob/2214eb2bf07361bc325f007a201e2d75608b358b/src/platform/windows/tun/adapter_win7.rs)
分别仍是相同 Git blob `4a05ae81a947fc02d9f978d42d9738aff3b9cf4e`、
`be33ec2f6e91b16a90e5cdbed84fb817006810e0`，与 2.8.16 固定源码逐字节相同。

在取得可核验的来源/授权澄清，或另审合法的移除/替换方案以前，**完整 Windows
TUN 包发行保持 HOLD**。补充 NOTICE 或通过构建/运行不能替代该门槛；本次仅更新
文档，未更换依赖、产物或许可，也未联系上游。

## 3. 两种集成方式的编译尝试（DESKTOP-K93N3P8，Windows 10/11 x64，MSVC）

本机未安装 NASM、CMake、LLVM/libclang 或 protoc。

### (B) sidecar：子进程拉起 clash-rs 二进制 — **成功**

```text
git clone --depth 1 --branch v0.10.12 https://github.com/ibigbug/clash-rs <仓库外目录>
cd <仓库外目录>
cargo build -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
```

- clash-rs 的 `rust-toolchain.toml` 钉 `1.99.1`，rustup 自动安装后构建。
- 不需要 NASM / CMake：`aws-lc-sys 0.47` 在 `x86_64-pc-windows-msvc` 上用自带的预生成产物完成构建。
- 用时约 7 分钟（`detailed-release`：thin LTO、opt-level 1）；产物 `clash-rs.exe` 约 27 MiB。`clash-rs -V` 输出 `clash-rs 0.10.12`。
- 二进制不提交进 git，CI 也不下载它。
- 2026-11-28 的 TUN 构建已成功（3 分 59 秒）；产物留在源码的
  `target/detailed-release/clash-rs.exe`，29,613,056 字节。对应
  `bin-clash-rs.json` 的 features 为 `["aws-lc-rs", "shadowsocks", "tun"]`。
  未运行隧道、未拷入安装目录。上游链接器提示忽略 `/threads:0`，构建退出码 0。
- 离线校验：`crates/nextfo-dataplane/tests/sidecar_profile_check.rs`（`#[ignore]`）用 fixtures 生成三份配置（单跳 VLESS Reality、单跳 SS、两跳 SS 前置 + Reality 落地），逐份执行 `clash-rs -d <临时目录> -t -c <文件>`（只解析配置，不开端口）。本机结果：**3/3 通过**。运行方式：

```text
set NEXTFO_CLASH_BIN=<clash-rs.exe 路径>
cargo test -p nextfo-dataplane --test sidecar_profile_check -- --ignored
```

- 运行时注意（留给 PR-b）：`clash-rs` 的崩溃上报只在 `--help-improve` 时启用，默认关闭；生成的配置不含 `external-controller`。

### (A) 库模式：可选 feature `clashrs` 链接 `clash-lib` — **能编，但需要非常规条件**（试验记录；已评估、不采用，相关代码已移出仓库）

第一次（只加可选依赖）失败，5 个错误，摘要：

```text
error[E0432]: unresolved import `rustls::client::RealityConfig`
error[E0554]: `#![feature]` may not be used on the stable release channel   (clash-lib/src/lib.rs: #![feature(ip)])
error[E0599]: no method named `with_reality` found for struct `ConfigBuilder<Side, State>`
error[E0599]: no method named `connect_with_session_id_generator` found for struct `TlsConnector`
error[E0277]: the size for values of type `[u8]` cannot be known at compilation time   (shadow_tls)
```

原因：

1. REALITY 依赖 clash-rs 自己 fork 的 `rustls` / `tokio-rustls`。clash-rs 用 `[patch.crates-io]` 引入，而 `[patch]` 不会随 git 依赖传递。
2. `clash-lib` 用了 nightly 特性（`#![feature(ip)]`、`#![feature(duration_millis_float)]`）。clash-rs 在自己的 `.cargo/config.toml` 里设置 `RUSTC_BOOTSTRAP=1` 与 `--cfg tokio_unstable` 才能在 stable 上编译。

处理后成功（以下描述试验当时的仓库状态，这些补丁与 feature 审查后已移除）：

- 根 `Cargo.toml` 曾增加与 clash-rs v0.10.12 相同的 `[patch.crates-io]`（`rustls` → `Watfaq/rustls` 分支 `watfaq/0.23.45`，`tokio-rustls` → `Watfaq/tokio-rustls` 分支 `watfaq/0.26.4`）。
- `Cargo.lock` 曾以 clash-rs v0.10.12 的 `Cargo.lock` 为基础重新解析，使 patch 版本（0.23.45）能被选中（否则其它包会把 `rustls` 解析到 0.23.46，patch 不生效）。
- 构建时设置环境变量：`RUSTC_BOOTSTRAP=1`、`RUSTFLAGS=--cfg tokio_unstable`。

```text
set RUSTC_BOOTSTRAP=1
set RUSTFLAGS=--cfg tokio_unstable
cargo clippy -p nextfo-dataplane --features clashrs --all-targets -- -D warnings   # 通过
cargo test   -p nextfo-dataplane --features clashrs --all-targets                  # 13 passed（含 clash-lib 严格解析三份生成配置）
cargo build  -p nextfo-dataplane --features clashrs                                # 通过
```

`clashrs_lib::validate_profile` 用 `clash_lib::Config::Str(..).try_parse_strict()` 解析生成的配置，不启动运行时、不开端口。

### 结论

**库模式已评估、不采用。PR-b 采用 sidecar。**

依据见上文：sidecar 在 Windows 上用 stable 工具链直接构建成功，进程隔离，也不需要在本仓库启用 `RUSTC_BOOTSTRAP`。库模式虽然在补上非常规条件后能编，但代价不可接受作为产品构建方式：

1. 需要 `RUSTC_BOOTSTRAP=1`（在 stable 上启用 nightly 特性）。
2. 根 `Cargo.toml` 需要两条指向 fork **分支** 的 `[patch.crates-io]`；`Cargo.lock` 虽记录具体提交，但上游若强推分支，锁定的提交可能消失。
3. `Cargo.lock` 会从约 47 个包增加到约 665 个（含未编译的可选依赖），默认构建也要先拉取这些 git 源才能完成解析。

审查后已从本仓库移除：`clashrs` feature、`clashrs_lib.rs`、可选 `clash-lib` 依赖、根 `[patch.crates-io]`。当前 `Cargo.lock` 已按默认构建重新生成。CI 不加 `--features clashrs` 步骤；Ubuntu job 的 `-p` 列表不变。

`sock2proc` 无许可证仍是 sidecar 构建图中的缺口；在上游补许可证或打补丁去掉之前，不要分发含 clash-rs 的二进制。

## 4. 生成的配置形状（PR-a）

`nextfo_dataplane::render_clash_rs_config(&ChainConfig) -> Result<String, ConfigGenError>`：

- 顶层只有：`socks-port`、`bind-address: 127.0.0.1`、`allow-lan: false`、`mode: rule`、`log-level: info`、`ipv6: false`、`proxies`、`rules: [MATCH,nextfo-landing]`。
- 无 `proxy-groups`、规则集、`dns`、`tun`、`external-controller`。
- 落地代理名固定为 `nextfo-landing`，前置为 `nextfo-front`，不使用用户提供的名称。
- VLESS Reality：`type: vless`、`tls: true`、`server-name`、`network: tcp`、`flow`、`reality-opts.{public-key, short-id}`、`udp: false`。clash-rs v0.10.12 尚未实现 `client-fingerprint`（uTLS），因此不输出该字段；这可能影响 Reality 握手特征，需在 PR-b 实测时留意。
- SS AEAD：`type: ss`、`cipher`、`password`、`udp: false`，无 `plugin`。
- 两跳：前置在前，落地带 `connect-via: nextfo-front`；`MATCH` 指向落地。
- 拒绝（返回错误，不降级）：`Inbound::Tun`、监听地址不是 `127.0.0.1:<非 0 端口>`、`!landing.enabled_for_connect()`（HY2）、非 SS 前置（VLESS / VMess / Trojan / HY2：当前模型缺传输字段）、不在 clash-rs 支持列表内的 SS cipher。
- 输出含密钥（来自 `Secret::expose()`），只能写到仓库外的临时文件，不得打印或写日志。
