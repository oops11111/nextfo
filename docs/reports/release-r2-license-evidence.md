# R2：候选来源与许可证据检查点

2026-12-03（Perth）；Nextfo main `9b8613e29b1d1237498e9b9989b347928dedf7de`。
**候选审计，未完成发行许可验收；完整 Windows TUN 包继续 HOLD。**
本文不作法律兼容性认定，不授权构建、替换依赖或分发。未联系维护者、下载 DLL 或进行现场操作。
Root 本轮页面观察：旧 Watfaq 地址重定向到 Watfaq-legacy/clash-rs，并标为 forked from ibigbug/clash-rs；tun-rs 上游为 tun-rs/tun-rs。
这是当前 URL/页面观察，不等于固定提交的历史控制权或许可授权；本报告以精确 commit 内容作来源锚点。

## 固定输入与可核实范围

| 项目 | 本轮核对及一手来源 | 状态 / 明确门槛 |
| --- | --- | --- |
| clash-rs | v0.10.12 / `2f62452678211746348b97e72fee0e78b8dc1b40`；[LICENSE](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/LICENSE)及[NOTICE](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/NOTICE.md)分别规定 Apache-2.0 与启用 TUIC 时 GPL3 的分支 | 条件明确；只允许既定 `--no-default-features --features shadowsocks,aws-lc-rs,tun` 配方，不能把根许可赋给所有外部依赖 |
| sock2proc | [PR #121 配方与 manifest](../../patches/clash-rs/README.md)移除该包及进程规则；本地既有 patched lock 搜索无该包 | 仅补丁构建解决；未补丁源码/既有二进制不能继承此结论 |
| TUN 精确解析 | 同一既有 patched lock 解析 crates.io tun-rs 2.8.16，checksum `280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`；锁文件本地 SHA256 `2f069fe0ac442650a4c28e10a3ce7572b407ce59e1f013ab5926e3859da346dc` | 锁条目身份可核实；不等于逐文件授权或本轮重新核验整个构建图。Nextfo 自身锁无 tun-rs/sock2proc，不可拿它替代 sidecar 的锁 |
| tun-rs 声明与来源 | 固定包 VCS `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`，包声明 Apache-2.0；[helper 引入提交](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)及[PR #34](https://github.com/tun-rs/tun-rs/pull/34)见既有[M2 逐段证据](../m2-clash-rs-license.md) | 已核对引入提交的本地 Git 对象；没有可核实的 helper 来源/额外授权，仍 HOLD。没有新证据可把结构对应升级成法律结论 |
| Wintun 实现与公共头 | 官方固定 [adapter.c](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter.c#L1-L3)明确 GPL-2.0；[MIT grant 提交](https://github.com/WireGuard/wintun/commit/6af568d1e0edaa6809d99e7be5e13825c5e8bee6)的实际 diff 只改 `api/wintun.h` | GPL 实现不得复制；选中 helper 的来源仍 HOLD；公共头双许可不能证明 helper 授权，也不自动覆盖实现文件。未证明选中 Rust helper 本身适用 GPL，不猜其法律归类 |
| 官方 DLL | 0.14.1 固定提交的[Prebuilt Binaries License](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/prebuilt-binaries-license.txt) | 有条件的 DLL 使用/随软件分发路径；不是任意 Wintun 构建或整个 Nextfo 包放行。实际候选字节/架构/签名未在本轮重新验件 |

DLL 条款限官方 ZIP 中精确 DLL；保留专有声明，禁止修改/逆向，随软件分发的例外限定使用公共 API，不得借名称背书。
实际包须附未修改预编译许可并核对适用材料；[M3](../m3-wintun.md)记录既有官方 amd64 摘要及 API/辅助实现边界。
候选 wintun 0.5.1 未接入 main；其 Rust MIT 声明不能覆盖包内独立许可 DLL，不能借替代研究解除当前 HOLD。

### 2026-12-04 只读来源证据补记

本次在 main `4290a55f6701033a5dedb0f8b00834c5ffcd8fad` 对照固定源码及上列一手链接：
PR #34 / `319409c70675d889505d067b840036d3bc852166` 的 patch 将 `adapter.rs`、
`adapter_win7.rs` 标为新增；2.8.16 固定 VCS 中的 helper 使用与固定 Wintun
`adapter.c` 相同的 Wintun Name property key，以及 SetupAPI 枚举、
`CM_Get_DevNode_Status` / `DN_HAS_PROBLEM` 状态流程。已核对 Rust 实现未发现逐字复制证据；
这只是来源相似性证据，既不能据此下法律结论，也不能据此认定独立实现。
固定 `adapter.c` 首行明确 GPL-2.0；`6af568…` 的实际 diff 仅把 `wintun.h` 改为双许可，
不能外推为 helper 的授权。**发行 HOLD 不变**；没有联系上游、修改依赖或构建。

### 2026-12-04 固定补丁图的离线元数据补记

Root 将精确上游提交 `2f62452678211746348b97e72fee0e78b8dc1b40` 归档到隔离本地审计副本，
仅在该生成副本应用固定 Nextfo patch；原 clash-rs 工作树/仓库未改变。patch SHA-256 `3f4933e642c02dc2d0b73a01b0f40e1fa677b57f09d467ca5c053d74a0c4f18f`，
patched Cargo.lock SHA-256 为 `2f069fe0ac442650a4c28e10a3ce7572b407ce59e1f013ab5926e3859da346dc`。
本补记的公开 main 基线是 `3fc930fbd2483072befcdbe5c3d32c1cd3e490f0`；
这些身份与[补丁 manifest](../../patches/clash-rs/manifest.json)及[README](../../patches/clash-rs/README.md)相符。
下列结果来自 Root 的本次独立核验；文档代理没有重跑命令：

```text
cargo tree --locked --offline -p clash-rs --target x86_64-pc-windows-msvc --no-default-features --features shadowsocks,aws-lc-rs,tun -e normal,build --prefix none --format '{p} | {l}'
```

去重后 **505 个包**；`sock2proc` 为 **0**，声明许可元数据中 GPL/AGPL/LGPL 字符串为 **0**。
仅 **2** 行 license 元数据为空：本地 path workspace `clash-lib@0.10.12` /
`clash-rs@0.10.12`，对应同一固定仓库 LICENSE/NOTICE，依据及限制见补丁 README；
不把仓库根许可赋给无来源的外部包。Root 的反向 feature tree 另确认
`tun-rs@2.8.16` 经 `clash-lib@0.10.12` 引入，启用集合含 `default` /
`address-management`、`async`、`async_framed`、`async_tokio`、`blocking`、
`futures`、`futures-core`、`tokio`。这是选中图证据，不是替代 helper 的实现。

命令均为 `--locked --offline`；仅生成的本地审计副本被写入，patch/lock 摘要与上述固定值相符；
未修改产品依赖，未构建、测试、联网、下载/执行 DLL 或进行安装。
**许可表达式/字符串扫描不等于源码文件授权或法律兼容性放行**；tun-rs helper attribution、
完整源码/版权/NOTICE 审计及实际候选材料仍未闭合，**R2 / 完整 Windows TUN 包发行 HOLD 不变**。
不能由元数据零命中推定 Rust helper 独立实现、判定其适用或不适用 GPL，或放行既有未补丁二进制。

## 不能核实与发行停止条件

1. tun-rs 两个 Windows adapter helper 与 GPL 实现的结构对应需要来源澄清；现有包声明、补 NOTICE 或升级到相同文件的 2.8.20 均不足以关闭门槛。
2. 既有 normal/build 图审计见 M2；上述固定补丁图补记已用 locked/offline Cargo tree 复核选中图元数据，但完整逐包源码、许可文件及 NOTICE 审计仍未完成，不据此宣称发行许可闭合。
3. 最终发行图、每个独立依赖版权/许可、上游 NOTICE、补丁修改说明、字体 OFL、DLL 原字节/签名及适用条款须绑定实际包；缺任一项不得分发。
4. 若后续发现选中实现明确适用不符合发行方案的许可证，停止集成并交 Root 审查，不以 metadata、删声明或外部供应绕行。
5. 来源澄清或合法等价替代必须另审；本报告不选替代方案、不联系上游，也不授权二进制发布。

## 检查与证据限制

早期检查点仅文件/锁读取、已有只读 Git 对象核对、官方文本访问及文档检查；没有构建、测试、依赖变更或 DLL 下载。
后续固定补丁图补记另包含 Root 创建/打补丁的隔离审计副本与 locked/offline Cargo tree 核验；副本写入范围见该补记，不改变原仓库或产品依赖。
官方固定 DLL 许可与 adapter.c 文本可在线读取；部分 GitHub commit/blob 网页访问失败，未把失败写成链接已在线通过。
对应 commit/path 已与现有固定源码和本地 Git 对象核对；PR 讨论范围沿用 M2 的既有审计，不声称本轮重新取得全部评论。
本报告是[发行 R2](../plans/release-and-installer.md)的 HOLD 检查点，不能作为 R2 accepted 或完整包授权。
