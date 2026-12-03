# R2/R4：sidecar 固定输入与发行材料绑定差额

日期：2026-12-04（Perth）；基线 main `3b0d2af4c2573d5187b1b8fa989c79d406382379`。**R2/R4 HOLD；没有完整候选或可分发结论。**

## 阶段计划与边界

依赖 [M2](../m2-clash-rs-license.md)、[M3](../m3-wintun.md)、[R2 矩阵](release-r2-tun-evidence-matrix.md)、[既有锁图证据](release-r2-license-evidence.md)、[R4 库存](release-r4-final-payload-inventory.md)和[固定 patch manifest](../../patches/clash-rs/manifest.json)。范围/交付仅将构建元数据、Rust 来源、官方 DLL 条款、最终通知/产物分列；不重跑全图、不作法律意见、不扩大已接受事项。来源不明继续 HOLD；若确证不兼容 GPL 派生实现，立即停止相关组件实施/分发路线，不开实现 PR、不替换或绕过。

## 固定身份与本轮复核

clash-rs v0.10.12 固定 `2f62452678211746348b97e72fee0e78b8dc1b40`；manifest 固定 no-default-features 与 shadowsocks/aws-lc-rs/tun，补丁 SHA-256 `3f4933e642c02dc2d0b73a01b0f40e1fa677b57f09d467ca5c053d74a0c4f18f`，patched lock SHA-256 `2f069fe0ac442650a4c28e10a3ce7572b407ce59e1f013ab5926e3859da346dc`。这些是仓库配方/既有核验记录，本轮未生成或重新计算 patched lock 原字节。

本轮直接读取[上游固定 Cargo.lock](https://github.com/Watfaq-legacy/clash-rs/blob/2f62452678211746348b97e72fee0e78b8dc1b40/Cargo.lock#L11104-L11107)：tun-rs 2.8.16、registry checksum `280a6cc03289f9254d9268eadd5712c476dbd7a47ef51aae86e8b9d0b45dcd43`。固定补丁没有变更 tun-rs 锁条目；它与既有 patched-lock 报告一致，但这不替代对完整 patched lock/发布归档的新字节核验。包 VCS `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`的绑定沿用既有 R2 报告；本轮直接读取该 commit 文件，未重新取得 crate 归档/VCS metadata 来独立证明等同关系。

| 分层 | 本轮直接源码/条款证据 | 仍缺 / 停止门 |
| --- | --- | --- |
| a：补丁与元数据 | [固定补丁](../../patches/clash-rs/2f624526-no-process-rules.patch)删除 sock2proc 的依赖、锁条目和 process 实现；添加显式拒绝直接/嵌套/provider 进程规则的源码及测试。既有 505 包/零 sock2proc 图只作为历史记录，本轮未运行测试或 Cargo | 仅该配方排除 sock2proc，旧未补丁 EXE 不继承；无 GPL metadata 字符串不等于逐文件授权。实际 EXE/构建日志/选中图仍须最终 manifest 绑定 |
| b：Rust helper 与源码许可 | [device.rs:57–74](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/device.rs#L57-L74)实际调用 orphan helper；[mod.rs:17–22](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/mod.rs#L17-L22)声明两个 helper。两个 Rust adapter 无独立来源头，包 manifest 声明 Apache-2.0；私有属性键、状态/拥有进程流程的对应见 R2 矩阵 | Windows cfg/调用链不等于每个分支实际运行或优化 EXE 中逐字节存在。**未证明复制、GPL 派生，也未证明独立实现；不声称来源兼容。** 包 metadata 不能闭合 helper 来源，继续 HOLD |
| b：对应实现与公共头 | 固定 Wintun [adapter.c](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter.c#L1-L3)、[adapter_win7.h](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h#L1-L3)首行明确 GPL-2.0；[6af568 diff](https://github.com/WireGuard/wintun/commit/6af568d1e0edaa6809d99e7be5e13825c5e8bee6)只有 api/wintun.h | 公共头的 GPL-2.0 OR MIT 选择不自动覆盖实现文件；相同 API/标识符/流程与无逐字命中均不能自行决定法律归类。当前没有足以关闭或认定不兼容的新增来源证据 |
| c：官方 DLL 独立条款 | [固定预制二进制条款](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/prebuilt-binaries-license.txt)限官方 ZIP 的精确 DLL 原字节；随其他软件分发例外要求仅经随附 wintun.h 的 Permitted API 使用。保留专有声明，不修改/逆向，不借名称背书；[打包源](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/wintun.proj#L87-L93)放入独立 LICENSE.txt | 与驱动源码 GPL、header 双许可、Rust 包 metadata 是三条不同边界。不能泛化至重编/改动 DLL 或用它清除 helper 来源 HOLD。实际候选字节/架构/签名/供应与 API-only 全集成仍缺最终验件；本轮不下载 |
| d：通知与最终产物 | [补丁 attribution/NOTICE](../../patches/clash-rs/NOTICE.md)区分不启用 TUIC 的上游 Apache 分支与独立依赖；R4 库存区分 UI/CLI、sidecar、DLL、字体、工具及生成/嵌入项 | 无最终 payload manifest 是缺口。完整逐包 source/版权/许可/NOTICE、修改说明、实际摘要/架构/签名与随包位置映射尚未完成；工具图不自动等于随包 payload。cfb/Deno 等既有来源链 HOLD 不被本报告覆盖 |

## 交付、验证与下一门

本轮仅关闭“固定源复核与范围分层已记录”子项，不关闭来源、通知或发行门。后继必须提供实际候选输入/产物 manifest、来源授权证据和完整通知映射；任何缺失保持 HOLD，不以构建/运行成功替代许可。未联系维护者、不选择替代实现、不加入依赖或复制第三方代码/许可全文。

只用 connector 读取固定源并在内存编辑；未写本地、清理磁盘、运行 Cargo/构建脚本/测试/EXE、安装或下载二进制。文档检查为相对链接存在、固定引用、隐私、尾随空白及三类许可边界一致性；Windows/Ubuntu CI 和 Root 最终 head 审查仍是合并门，CI 不构成发行许可。本轮未重新证明整包归档/最终签名，P0/N/M6/VM 等其它接受门不变。
