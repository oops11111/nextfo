# R2：Windows TUN helper 与 DLL 的证据矩阵

日期：2026-12-04（Perth）；基线 main `30f7823bae27fd7b21ba1f0be2dd7930d8998df2`。
**依赖/范围/交付：** [M2 §2.7](../m2-clash-rs-license.md)、[M3](../m3-wintun.md)、[固定 patch manifest](../../patches/clash-rs/manifest.json)及[既有 lineage](release-r2-adapter-lineage-evidence.md)；仅新增本来源/编译/许可/DLL 验件矩阵。
**结论仍 R2 HOLD。** 未取得足以认定选中 Rust helper 是 GPL 派生或独立实现的新证据；不作法律归类。不兼容一旦确证即停止相关组件实施/分发，不自行移除/改写/替换。

## 固定身份与编译证据

[既有 locked/offline 图记录](release-r2-license-evidence.md)对应 clash-rs `2f62452678211746348b97e72fee0e78b8dc1b40`、no-default-features 与 shadowsocks/aws-lc-rs/tun；patched lock SHA `2f069fe0ac442650a4c28e10a3ce7572b407ce59e1f013ab5926e3859da346dc`。图含 505 包、无 sock2proc、元数据 GPL 字符串为零，不是源码授权证明，本轮不运行 Cargo。
选中 crates.io tun-rs **2.8.16**，checksum `280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`、VCS `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`。既有图经 clash-lib 引入，含 default/address-management/async/async_framed/async_tokio/blocking/futures/futures-core/tokio；不把 Nextfo 自身 Cargo.lock 当 sidecar 锁。
[固定 tun-rs manifest](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/Cargo.toml#L6)声明 Apache-2.0，[根 LICENSE](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/LICENSE)为 Apache 原文；这是包声明，不能自行覆盖未澄清的第三方来源。

| 精确文件 / 调用 | 本轮直接源码证据 / 编译及许可边界 |
| --- | --- |
| [windows/device.rs:57–70](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/device.rs#L57-L70) | Windows Device 创建遇既有名称时先 orphan 检查，再选择 Open/Create；不是死代码注释。address-management 只门控另些地址方法，不能据此推 helper 被剔除 |
| [tun/mod.rs:17–22](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/mod.rs#L17-L22) | 声明 adapter 与 adapter_win7、导出检查函数，两个 mod 行无 feature 条件；Windows 目标进入该模块。证明源编译/调用链，不宣称每个 OS 分支在最终机器上执行或逐字节存在于优化 EXE |
| [tun/adapter.rs](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter.rs) | 直接从 use 开始，无独立许可/来源头；SetupAPI 枚举、CM 状态、私有 Name/OwningProcess 属性，旧系统转 adapter_win7。包 Apache metadata 不能单独闭合该来源 |
| [tun/adapter_win7.rs](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter_win7.rs) | 同样无独立许可/来源头；OwningProcess 含 PID/FILETIME，读取属性并 OpenProcess/GetProcessTimes；这是 Rust 实现逻辑，不是 DLL 导出声明 |
| [windows/ffi.rs](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/ffi.rs) | Windows SetupAPI/字符串/地址等辅助，不能把这些都称 Wintun DLL API。逐段来源/通知材料仍须独立于包声明核定 |
| [tun/wintun.h](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/wintun.h) | 实际首行 GPL-2.0 OR MIT，WireGuard 版权；可选 MIT 不构成 GPL-only 认定，也不扩至 adapter 实现 |
| [wintun_raw.rs](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/wintun_raw.rs) / [bindings_x86_64.rs](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/bindings_x86_64.rs#L320-L388) | 既有 M3 记录为预生成声明/libloading 的 14 个公共导出；bindgen 非选中路径。API wrapper、公共头、Rust helper、驱动实现四者不能合成一个许可结论 |

## 实现对应：明确事实，不跳到法律结论

| 固定来源 | 可确认 / 不能据此推导 |
| --- | --- |
| [helper 引入 319409c / PR #34](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)及[PR](https://github.com/tun-rs/tun-rs/pull/34) | 引入两个 helper；[issue #33](https://github.com/tun-rs/tun-rs/issues/33)讨论 orphan/OpenAdapter 边界、提出自行检查。语境不指定实现源/额外授权，不证明独立或派生 |
| [Wintun adapter.c 固定 bfef136](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter.c) | 实际首行 SPDX GPL-2.0。Name 私有属性 GUID 常量与 Rust 相同，现代检查都有枚举→CM_Get_DevNode_Status/DN_HAS_PROBLEM→Name 属性路径。API 名与标识符是事实，不把它们本身当可版权表达复制证明 |
| [同 commit adapter_win7.h](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h) | 实际 GPL-2.0；OwningProcess 私有属性、PID/FILETIME 结构、OpenProcess/GetProcessTimes stale 检查对应明确。但 Rust 当前 process_is_stale 末尾为 FILETIME 相等判据，C ProcessIsStale 为比较不等判据，不声称逐段/行为完全相同，也不据差异证明独立 |
| [6af568d 许可变更](https://github.com/WireGuard/wintun/commit/6af568d1e0edaa6809d99e7be5e13825c5e8bee6) | 实际 diff 只改 api/wintun.h 的双许可；不授权 adapter.c/adapter_win7.h 或 Rust helper。既有快速 normalized-line 未命中非平凡精确行不是独立实现证明，本轮不把该算法当法律测试 |

上述是具体来源疑点，尚不足以确认选中 helper 法律上适用 GPL。**既不能认定已获 Apache 清除，也不能把上游 C 的 GPL 头直接移植为 Rust 的法律分类。** 完整 TUN 发行停止在 HOLD，不用升级相同 helper、补 NOTICE 或元数据无 GPL 字符串绕行。

## 官方 DLL：独立二进制条款及未完成验件

[0.14.1 Prebuilt Binaries License](https://github.com/WireGuard/wintun/blob/0.14.1/prebuilt-binaries-license.txt)限定官方 ZIP 内精确 DLL；不是任意自行构建的驱动二进制。第 2 条为有限、非独占/不可转让使用权；第 3 条禁止逆向/修改/删除原标签与版权，并限制转让，仅对使用 Permitted API 的随软件分发有特定例外；不得背书。wintun.h API 例外不能拿来复制实现。第 4–5 条免责声明、第 6 条终止条件须保留语境。
[官方 wintun.proj](https://github.com/WireGuard/wintun/blob/0.14.1/wintun.proj#L87-L93)说明包内架构 DLL/材料安排；源码 GPL、公共头双许可与此特殊二进制许可各自核定。
[M3/校验源码](../m3-wintun.md)已记录官方 ZIP SHA `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51`、amd64 DLL SHA `e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce`；这些常量/历史身份不是本轮实际最终 DLL 原字节、架构、Authenticode 签名或供应验件。
[最终库存](release-r4-final-payload-inventory.md)仍缺真实 payload manifest、实际 DLL/sidecar 字节与签名、随包条款/版权/独立 wrapper/header/helper 材料的位置及完整依赖通知；仓库无 DLL 不代表将来包供应自动合规。本轮不下载/检验 DLL，也不声称可分发。

## 检查、接受、停止与后继

实际检查仅固定 GitHub main/文件/历史读取与文档对照；相对链接、固定 SHA/路径、隐私、空白另验。一次只读查询误用报告路径、一次正则预检语法失败均未写文件/运行源；已用正确主源继续，不把它们当材料不存在证明。
没有 Cargo、构建/测试/脚本/宏/EXE 执行、依赖变更、二进制下载、Program Files/现场访问或上游联系；API 隔离分支只新增本报告，不碰 dirty 工作区，不复制第三方代码/许可全文。
本报告只接受元数据/源码头/选中调用链/具体对应与 DLL 条款的证据分层；没有新法律清除。明确不兼容一旦确证即停止组件实施/分发并报告，未知保持 R2/R4 HOLD；不在本阶段修复、替换或实施产品。
