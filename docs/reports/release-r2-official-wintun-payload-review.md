# R2/R4：tun-rs 撤回与官方 Wintun 候选材料复核

日期：2026-12-07（Perth）；Nextfo 基线 `19f95c7f50de1567923f07f85220f4114c7dcc5c`。
**本报告记录候选来源路径与官方文件的复核证据，不接受 R2 overall 或 R4，不授权分发、安装或运行。**

## 阶段合同与证据来源

- 依赖：[M2](../m2-clash-rs-license.md)、[M3](../m3-wintun.md)、[预编译 DLL 条款](release-r2-wintun-binary-terms.md)、[选中 API 映射](release-r2-wintun-selected-api-map.md)及[当前候选配方](../../patches/clash-rs/README.md)。历史报告的失败、未观察项和当时的候选身份保留，不倒改为本轮成功。
- 范围/交付：仅本文及发行计划的最小状态链接；固定 fork 源码观察、Root 本轮官方 ZIP/DLL/许可材料与消费端构建记录分列。无产品 Cargo/lock 集成、依赖或二进制提交。
- 方法：本文作者只读固定 GitHub 源码/tree，并核对 Root 在本轮交付的实际下载、摘要、签名与 Cargo 结果；未重复下载、读取本机 payload、构建或运行。Root 的原始本地日志/文件留在 ignored target，不随本文公开。
- 验证/接受：固定来源与摘要准确、源码事实和操作员实测来源明确、文档链接/隐私/空白检查通过，Root 审查及必需 CI 通过。文档 CI 不独立验证签名、原始日志、构建复现或安装行为。
- 停止：来源/摘要/签名身份不符或材料不明时保持对应 HOLD；不能以构建成功、公共头 MIT 选项或本报告代替全部许可/通知与 payload 审查。

## 固定 fork：移除被质疑 helper 的候选来源路径

固定 revision 为 [670271e3302e735089ac867912d8747be8ca3c67](https://github.com/oops11111/tun-rs/commit/670271e3302e735089ac867912d8747be8ca3c67)，
即 [fork PR #1](https://github.com/oops11111/tun-rs/pull/1) 的 squash；其最终 [Actions run 47646313177](https://github.com/oops11111/tun-rs/actions/runs/47646313177) 为 18/18 成功。
它承接对 [319409c](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166) 的完整、冲突解决撤回及后续 bounded retry/Clippy 修订；
不是把固定 2.8.16 之后的其它版本带入候选，也不是要求整个现代文件回到历史字节。

| 固定源码事实 | 绑定及边界 |
| --- | --- |
| 删除 `src/platform/windows/tun/adapter.rs`、`adapter_win7.rs` | [完整 recursive tree](https://api.github.com/repos/oops11111/tun-rs/git/trees/670271e3302e735089ac867912d8747be8ca3c67?recursive=1) 返回 `truncated=false`，两路径均无条目。不存在性只针对该精确候选，不追溯改变历史文件授权。 |
| 撤回原 device/tap/manifest 的 helper 改动与 orphan 分支 | [固定 base 至 merged fork 比较](https://github.com/oops11111/tun-rs/compare/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a...670271e3302e735089ac867912d8747be8ca3c67)；保留后续必要 TAP/SetupAPI、Windows 依赖与日志演进。GUID 回到 TAP iface，不保留原 helper 调用。 |
| 新增 `tun/create_retry.rs` | blob `3411b1e601e80292f548bc0489864b8d5862de4d`；只对 CreateAdapter 返回 NULL 且即时 raw error 183，等待 250/500 ms、最多三次调用；不重试 OpenAdapter，不增加 open-fallback 或 adapter 枚举 helper。 |
| 2.8.16 的 manifest 与加载方式 | [Cargo.toml](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/Cargo.toml) blob `f14c4b8786de45d2cb1074b0c222380b1881d4a0`，声明 Apache-2.0、使用 libloading，无 wintun-embed；[TunDevice](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/src/platform/windows/tun/mod.rs) 外载 DLL。manifest 声明不是全部源码/分发许可证明。 |
| 公共 API header | [wintun.h](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/src/platform/windows/tun/wintun.h) blob `6b7e0da1341cd3f8d17a465db5ffb5174ae58660`，声明 GPL-2.0 OR MIT；此选择不覆盖 GPL 实现文件或替代 DLL 的单独条款。 |

这解决的是被质疑 helper 文件在**当前候选中的存在性/来源路径**，不是 blanket 法律意见，
也不把源码文件的修改/版权提示等同于已满足完整再分发条件。剩余源码材料、Permitted API 条件和最终通知仍需按实际集成核定。

## Root 本轮实测：官方 ZIP、amd64 DLL 与随包许可

下载来源为[官方 0.14.1 ZIP](https://www.wintun.net/builds/wintun-0.14.1.zip)，
Root 记录其存于 ignored target；没有把 ZIP/DLL 纳入 Git、执行 DLL、运行 sidecar 或安装。
以下是 Root 本轮交付的测量值，不是本文作者重新执行工具的结果。

| 对象/检查 | 实际记录 |
| --- | --- |
| 官方 ZIP SHA-256 | `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`，与[官网](https://www.wintun.net/)公布值一致。 |
| ZIP 内 amd64 `wintun.dll` | 427,552 bytes；SHA-256 `e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce`。 |
| Authenticode | Status `Valid`；signer `WireGuard LLC`。该结果属于所检查 DLL 及检查时的环境，不是 Nextfo 最终安装包签名或未来信任状态的保证。 |
| 随包 `LICENSE.txt` | SHA-256 `183adac21e7d96c508c8fd34d394b7b6708bc81564ad1bad61ab66143a008cd2`；保留完整 Wintun Prebuilt Binaries License（PBL），不只保留 SPDX 或摘要。 |

此前条款报告只有公布身份/固定文本、未进行 ZIP member 对账；本轮补上实际官方文件的摘要和签名观察，
不将那些历史限制改写为当时已测。[条件许可的范围](release-r2-wintun-binary-terms.md)仍单独适用。

Root 另比较该 fork checkout 的 `src/platform/windows/tun/wintun.h` 与官方 ZIP 的
`include/wintun.h`：仅换行符不同，CRLF→LF 后均为 10,092 bytes、SHA-256
`1c484d46851582c6800b1c3e608cee231ad4690df3e45d6959d4fb8468b8cf69`。
这是 Root 实测的规范化内容对应，加强公共 Permitted API header 的身份关联；
不把规范化摘要当作两个原始成员的字节摘要，也不单独证明全部调用或分发条件已满足。

## Root 本轮消费端记录与适用限度

Root 报告针对 merged fork 候选的 `cargo fetch --locked` 成功，随后 offline tree 与 build 成功；
构建 EXE SHA-256 为 `21934de8d67d6ef209fc06db08d179b6cb52c23d9a02c01258b9ef1e91734c38`。
Root 本轮 source→build 记录同时绑定下列候选输入；这里的源码补丁身份来自上述固定配方，
构建观察来自 Root，不是本文作者另跑一次编译：

| 输入/环境 | 固定身份 |
| --- | --- |
| clash-rs upstream / tun-rs Git revision | `2f62452678211746348b97e72fee0e78b8dc1b40` / `670271e3302e735089ac867912d8747be8ca3c67` |
| [no-process 补丁](../../patches/clash-rs/2f624526-no-process-rules.patch) SHA-256 | `3f4933e642c02dc2d0b73a01b0f40e1fa677b57f09d467ca5c053d74a0c4f18f` |
| [tun-rs Git 补丁](../../patches/clash-rs/2f624526-tun-rs-git.patch) SHA-256 | `dca57b9ebd495b375fce82257af68ec2316dcbbd6c27fcc76fe31ba9c5fca979` |
| 应用两补丁后的 Cargo.lock SHA-256 | `2e9f66f4097bd4f864c2390d52f2de7c59a1462b270cd44a5404b4fb3626417b`；CRLF→LF canonical 文本摘要，不冒称原始 Windows 文件字节摘要。 |
| 工具/平台/特性 | Cargo 1.99.1、Windows x64；禁用默认 features，仅 `shadowsocks,aws-lc-rs,tun`；使用隔离 target，绝对路径不公开。 |

Root 实际成功的 build 命令为：

```text
cargo +1.99.1 build --locked --offline -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
```

build 没有显式 `--target`，使用 Windows x64 默认 host target；tree 查询则显式指定
`--target x86_64-pc-windows-msvc`。两者不混写；隔离 target 的本机路径和原始日志不公开。

这次记录不同于[既有静态绑定清单](../../patches/clash-rs/tun-rs-git-manifest.json)中的历史 bitrs 缓存阻塞，
但本 docs-only PR 不重生成该清单/锁/图，不将旧失败抹除，也不复用旧构建摘要。
原始命令日志/本机环境路径与 source→artifact 收据不在本文发布；此处保留 Root 报告的观察范围，
不冒称已由本文独立复现或已完成机器可核的最终发行来源链。产物未运行，不是产品依赖已集成或发行候选已验收。

## 完整 PBL 材料入库与窄 API 对应补核

2026-12-07；本补记基线 main `fd8e3d3054e170ae30e8d02fdc7eda863946663f`。
依赖上文官方 payload 观察与固定 fork；范围/交付仅[完整 PBL 文本](../../licenses/wintun-prebuilt-binaries-license.txt)及本补记，
不添加 DLL、不改 Cargo/产品或许可结论。材料来源为 WireGuard 官方固定提交的
[prebuilt-binaries-license.txt](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/prebuilt-binaries-license.txt)。

| 完整材料表示 | 字节身份与核对边界 |
| --- | --- |
| 官方 Git 文本 / 本仓库文件 | LF、5,347 bytes、SHA-256 `9aaf948856ce8845a762121306039ef09d0eeb4d9e4f4c355647d4081e818087`；Git blob `9ed50185ef7703b7af50167293b462ee8f929a8c`。本次从固定官方源读取全文，保留原 Git 行尾；staged blob 须与此对象相同。 |
| 官方 0.14.1 ZIP 的 `LICENSE.txt` | Root scratch 实测为 CRLF、5,431 bytes、SHA-256 `183adac21e7d96c508c8fd34d394b7b6708bc81564ad1bad61ab66143a008cd2`；正文相同，仅行尾不同。本文作者将固定 Git 文本转换成 CRLF 后独立重算到同一摘要，没有重取 ZIP 或替代 Root 的成员观察。 |

初次按 ZIP 摘要核固定 Git 文本时 hash gate 拒绝且未写文件；查明并区分 LF/CRLF 后，
按 Root 审定保留 Git 全文，不改条款或为匹配摘要改变正文。完整材料已在仓库，可供 future distribution 纳入；
实际 MSI/最终 package manifest 尚未绑定其路径、字节及 recipient-facing 交付，不称已完成再分发。

另对固定 fork `670271e3302e735089ac867912d8747be8ca3c67` 做窄源码核对：
[bindings_x86_64.rs:359–378](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/src/platform/windows/tun/bindings_x86_64.rs#L359-L378)
blob `27c87d692fff7440d17501bd979fe7e413c5bac0` 加载14个唯一 DLL 符号：
`WintunCreateAdapter`、`WintunCloseAdapter`、`WintunOpenAdapter`、`WintunGetAdapterLUID`、
`WintunGetRunningDriverVersion`、`WintunDeleteDriver`、`WintunSetLogger`、`WintunStartSession`、
`WintunEndSession`、`WintunGetReadWaitEvent`、`WintunReceivePacket`、`WintunReleaseReceivePacket`、
`WintunAllocateSendPacket`、`WintunSendPacket`。
14/14 均有固定官方 [api/wintun.h](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/wintun.h)
对应的 `WINTUN_*_FUNC` 声明；官方头与 fork 头同 Git blob `6b7e0da1341cd3f8d17a465db5ffb5174ae58660`、10,092 bytes。
[tun/mod.rs](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/src/platform/windows/tun/mod.rs)
blob `5cdc020651c3ba58287cd5e372a604cbf8ecbf17` 直接引用其中13项；SetLogger 经
[wintun_log.rs:9](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/src/platform/windows/tun/wintun_log.rs#L9)
（blob `ea96c994f3219d3d995c98b911de4c7ca5fe8491`）引用。
这里只核符号加载/源码引用与公共声明对应，不是运行覆盖、完整 ABI 审计、法律结论或最终 packaging 审计。

验证/接受限于全文 SHA/blob 身份、14项声明对应、文档链接/隐私/空白、Root 审查与必需 CI；
若原始来源/正文/摘要不符立即停止，不补造材料。未下载 DLL、执行 Cargo/候选或改变系统；
**实际 payload/许可适用与通知交付仍待审，R2/R4 HOLD 不变。**

## 分发材料计划与仍未通过的门

候选分发方案是将该 DLL **原样 side-by-side** 放置于使用它的程序旁，并在 `licenses` 材料中保留完整 PBL；
这是待 payload 落实的材料要求，不是本文生成了安装包或已证明满足所有条款。
实际 MSI payload manifest 必须绑定 DLL 的精确字节、架构、材料路径及上述 LICENSE.txt，
并核对实际 API 集成、修改声明、其它第三方材料和后续安装/签名审查；这些对应子门完成后才可更新相应状态。

**R2 overall、R4 及整个 release 仍未接受。** P0-1/P0-2、N1–N4、clean-VM/首装升级卸载、
守卫安全闭合、签名及其它已采纳发行门仍独立阻塞。本文不作产品依赖集成、不处理安装目录或现场，
不因官方 DLL 的条件许可清除其它 Rust 源码/资源的授权或 NOTICE 缺口。

## 2026-12-07：当前 merged 670 候选的定向离线测试补记

依赖为上文固定 source/patch/canonical lock、Cargo 1.99.1 与 Windows x64；
范围仅补记 Root 实跑结果及同步当前验证字段/摘要链，不改历史 670 static checkpoint、
796 historical results 或 selected graph/material。本文作者未重新执行 Cargo 或候选程序。

| Root 实测 | 精确范围与结果 |
| --- | --- |
| `cargo test --locked --offline -p clash-rs --test nextfo_no_process_rules --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun` | exit 0；4 passed / 0 failed；5m38s。只覆盖该 integration test。 |
| 临时纯 Rust wrapper，`rustc --test` | 固定 fork `670271e3302e735089ac867912d8747be8ca3c67` 的 `src/platform/windows/tun/create_retry.rs`，fake closures：4 passed / 0 failed；不调用 Wintun。 |

Root 确认没有真实网络、Wintun/adapter、service/install 调用，临时源码/target 已清理。
这不改变既有 EXE 摘要或未运行/未安装状态，不声称完整测试、runtime、DLL 法律清权或发行接受。
验收仅为当前计数/命令与来源准确、历史对象保持、JSON/摘要链/负例及文档链接/隐私/空白通过；
若记录或摘要不一致则停止。实际最终 package manifest、通知/payload/签名/现场以及 R2/R4 仍 HOLD。

## Notice follow-up candidate 8b9148b (2026-12-07)

依赖基线 main `5b81da323a08883c86ad94a56a53fcfb1f45134c`、已审[fork PR #2](https://github.com/oops11111/tun-rs/pull/2)
及[当前消费端配方](../../patches/clash-rs/README.md)；范围仅staged candidate pin/lock/图/材料/检查器与本记录，
不改产品依赖。上文670及796实测严格保留为历史，不将旧产物或Root观察改挂新revision。

最终merge为 `8b9148b4891c4b4676c7467d1a265b29b2f42527`，tree为
`21ad9227898f4e060f9175f261862553e14e168c`，与已审PR head tree一致；不把预merge head当pin。
83/83 checkout文件原始LF字节匹配Git blob；其中77个旧blob不变、五个文件新增显著修改通知、
新增NEXTFO-MODIFICATIONS.md。剥离五段通知后原文及TOML语义与670一致；两adapter helper仍缺席。
通知及说明不核实历史audit trailer的作者/权利人，也不构成新许可授予或清权。

以下由implementation agent实际执行，非Root旧实测：独立源码/CARGO_HOME/target只使用公开缓存子目录副本，
不复制用户配置/凭据、禁prompt/credential providers；原no-process与新Git补丁每次apply后均核after-hash。
先target fetch及后续精确无target fetch均exit0，锁原始字节不变；后者新增archive为0，
bitrs/bitrs-macro 0.11.0各一份与锁checksum相等，二者在Windows活动树均未选。
这仅证明scratch缓存，**不声称修改或补齐用户默认/global Cargo cache**。

```text
cargo +1.99.1 fetch --locked
cargo +1.99.1 metadata --locked --offline --manifest-path clash-bin/Cargo.toml --format-version 1 --filter-platform x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun
cargo +1.99.1 tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --prefix none --format '{p} | {l}'
cargo +1.99.1 tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --no-dedupe --prefix depth --format '{p} | {l} | {f}'
cargo +1.99.1 test --locked --offline -p clash-rs --test nextfo_no_process_rules --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
cargo +1.99.1 build --locked --offline -p clash-rs --profile detailed-release --no-default-features --features shadowsocks,aws-lc-rs,tun
```

metadata/tree/test/build均exit0且锁不变；图为真实tree包/feature并集和已观察边，metadata/lock只提供唯一身份、
checksum/许可及观察边的kind，不复制metadata宽feature union。505包/1615边与670仅Git source身份不同；
普通树1635行、详树176792行；493/493活动registry归档SHA匹配。不是编译器精确裁剪或全图法律审定。
新canonical LF锁SHA-256 `6c07a019480ed4829e655b1adcf7c1b6a62e1ccefe0e153319207cf64c32c669`。

no-process integration tests为4 passed/0 failed；Cargo编译阶段5m15s，测试用例0.00s。
实际8b源码的临时纯Rust wrapper另4/4 fake tests、helper-only strict clippy及fork fmt均exit0；
不宣称whole-consumer strict clippy/全测试通过。build为同revision测试编译后的增量复用。
EXE 29,773,824 bytes，SHA-256 `3285be2a097a08a629c4ecf3272ce33ac7a9693babe94ca1334e916e47cb1d6b`，
未运行/安装，scratch证据保留待Root复核。旧EXE摘要未复用；没有真实Wintun/adapter/service或网络流量试验。

准备失败保留：早期临时目录权限失败/未用于验证；图解析初次拒绝proc-macro标记及编码Git URL，
按metadata target和精确URL等价补核后唯一绑定；一次记录更新误假设bitrs属于活动集合而提前拒绝，
旧checker对中间草稿亦拒绝，未将这些轮次算通过或改版本筛绿。最终证据checker与82个内存fixture通过。
上游LINK忽略`/threads:0`警告保留。仅工具进程/纯测试，不运行sidecar或触碰安装/服务/WFP/现场。

验收限精确pin、源/锁/图/材料摘要链、实际定向结果及文档/CI；新来源或身份不符即停。
完整作者/版权/通知、官方DLL实际入包、最终payload/签名/安装及 **R2/R4 HOLD** 均不因本次通过。

## 2026-12-07：官方 DLL 的条件性 PBL 路径与最终交付门

依赖 main `8c1a7aa4f0e62bb211317a83e560c533ffc94f52`、本报告官方0.14.1观察、[当前8b API映射](release-r2-wintun-selected-api-map.md#current-candidate-8b9148b-2026-12-07)与[完整PBL](../../licenses/wintun-prebuilt-binaries-license.txt)。本次仅澄清DLL子门状态，不改历史检查点、源码/依赖/产品或分发路线。

| 子门 | 当前证据与结论边界 |
| --- | --- |
| 源码包与DLL分别审查 | 固定fork `8b9148b4891c4b4676c7467d1a265b29b2f42527` 的[Cargo.toml](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/Cargo.toml)及[根LICENSE](https://github.com/oops11111/tun-rs/blob/8b9148b4891c4b4676c7467d1a265b29b2f42527/LICENSE)为Apache-2.0；这不替代具体源文件、helper历史归属/权利人和通知审查，也不覆盖官方预编译DLL的独立PBL。 |
| 条件性条款路径已核 | [固定官方PBL](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/prebuilt-binaries-license.txt) §3(d)为随其他软件分发、且该软件仅经随附官方 `wintun.h` Permitted API使用DLL的情形规定例外；§3(a)/(c)的不得修改及保留专有提示要求仍适用。按官方未修改0.14.1 DLL side-by-side、仅公共API的既定方案，**满足这些条件时，当前未识别独立PBL条款障碍**；这不是无条件授权或法律清权。 |
| 候选API与材料已核 | 当前8b候选通过libloading外载、没有wintun-embed；14/14解析导出与匹配公共头的源码映射已记录。完整PBL已入库，LF 5,347 bytes、SHA-256 `9aaf948856ce8845a762121306039ef09d0eeb4d9e4f4c355647d4081e818087`。候选源码映射与仓库材料不等于实际最终包已满足条件。 |
| 最终包交付仍HOLD | 尚缺实际最终包内DLL未修改原字节/哈希、签名、架构、相邻路径，以及完整PBL实际随包交付的manifest/收据绑定。此前官方DLL测量不能代替这些最终包证据；不得标记DLL分发验收或R2 overall通过。 |

下一门是对实际最终包逐项绑定上述DLL/PBL证据并核实际调用/交付条件；tun-rs辅助源码/历史作者权利归属、完整通知与R4来源链仍独立HOLD，不能由package-level Apache声明或PBL例外清除。**R2/R4整体HOLD不变**。验收仅固定条款/引用/摘要、历史保留、链接/隐私/空白及离线证据完整性检查；来源冲突即停，不新增Cargo、下载DLL、安装或runtime证据。
