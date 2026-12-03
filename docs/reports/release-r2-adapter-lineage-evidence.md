# R2：Windows adapter helper 的具体来源链证据

日期：2026-12-04（Perth）；公开 main `6b6baf418062f0a9954a288f0d75077d2a168522`。
**R2 / 完整 Windows TUN 包发行仍 HOLD。** 这是具体 source-lineage concern，不认定 GPL 派生或独立实现；本轮未证明选中 Rust 实现适用不兼容许可，也未放行实现/依赖/发行。

## 固定输入与独立核对范围

依据[M2 §2.7](../m2-clash-rs-license.md#27-windows-tun-辅助实现来源发行-hold2026-12-03)与[R2 既有检查点](release-r2-license-evidence.md)。
选中 tun-rs 2.8.16 VCS 为 `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a`；[引入提交 319409c70675d889505d067b840036d3bc852166](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166)新增两个 Rust helper，关联 [PR #34](https://github.com/tun-rs/tun-rs/pull/34)。
比较对象是 Wintun 固定提交 `bfef136abfa1665c2592be09a7e383d646cdbe6e` 的 api/adapter.c、api/adapter_win7.h；不是当前 upstream 浮动版本或公共头代替实现。
本轮仅读公开固定文本/commit diff并在内存比较；没有 archive/二进制下载、构建、测试、脚本/生成器执行、维护者联系、依赖改变或 dirty 工作树写入。

## 可复核的对应与差异（只引用标识符，不复制源码）

| 主题 | 精确 Rust 路径 / 函数 | 精确 Wintun 路径 / 函数 | 核对结果与限制 |
| --- | --- | --- | --- |
| Wintun Name 私有属性键 | [adapter.rs:24–33](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter.rs#L24-L33)，DEVPKEY_Wintun_Name | [adapter.c:46–49](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter.c#L46-L49)，同名键 | GUID 与 property-id 的数值字段逐项相同；不是仅函数名相似。本报告不复印 GUID 值 |
| OwningProcess 私有属性键 | [adapter.rs:35–43](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter.rs#L35-L43)，DEVPKEY_Wintun_OwningProcess | [adapter_win7.h:6–9](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h#L6-L9)，同名键 | GUID/property-id 数值也逐项相同；Wintun 专属键不是仅凭调用 Microsoft 公共 API 即可解释的来源闭合证明 |
| 现代 orphan 检查 | [adapter.rs:45–142](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter.rs#L45-L142)，check_adapter_if_orphaned_devices、get_device_name；[dev_node_status:165–183](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter.rs#L165-L183) | [adapter.c:129–184](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter.c#L129-L184)，AdapterCleanupOrphanedDevices | SetupAPI 枚举后，CM_Get_DevNode_Status / DN_HAS_PROBLEM 筛选，再读 Name 属性的相关流程对应。Rust 是按名返回 bool，C 有互斥与设备删除动作，不能说完整行为相同 |
| Win7 ownership 数据 | [adapter_win7.rs:19–24](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter_win7.rs#L19-L24)，OwningProcess；[25–94](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter_win7.rs#L25-L94)，check_adapter_if_orphaned_devices_win7 | [adapter_win7.h:11–15](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h#L11-L15)，OWNING_PROCESS；[266–317](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h#L266-L317)，AdapterCleanupOrphanedDevicesWin7 | 同一私有属性承载 PID 与 FILETIME、按 binary property 读取并据持有者状态跳过/处理；Rust 有非对齐读取修正及按名结果，C 执行删除。既有数据布局对应不等于 ABI/功能已验收 |
| 进程 stale 判断 | [adapter_win7.rs:96–124](https://github.com/tun-rs/tun-rs/blob/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a/src/platform/windows/tun/adapter_win7.rs#L96-L124)，process_is_stale | [adapter_win7.h:252–264](https://github.com/WireGuard/wintun/blob/bfef136abfa1665c2592be09a7e383d646cdbe6e/api/adapter_win7.h#L252-L264)，ProcessIsStale | OpenProcess / GetProcessTimes / CloseHandle 与创建时间检查框架对应；末尾时间比较方向存在差异，不能将“同一 stale-process 框架”写成语义等价或正确性证明 |

Windows API 名称、标准 PID/FILETIME 类型或通用状态检查本身不证明受保护表达被复制；同样，语言/表达差异也不能证明独立实现。这里同时存在相同 Wintun 私有键、相关数据布局与流程，故比泛称“API 相似”更具体，需要来源澄清，不跳到法律结论。

## 逐字比较、许可与不能推导的结论

- 在上述两个 Rust / 两个 C 文件范围内，另做一次有界 exact-line 检查：去注释、去空白，仅保留至少 40 个非空白字符的行，跳过预处理/use 行；匹配 **0**。阈值/归一化会漏掉跨行、重排、重命名及改写，故这不是全表达/语义相似性检测，也不是独立实现或非派生证明；Root 的 quick check 结论仅有同样有限意义。
- 两个固定 Wintun 实现文件首行均标 SPDX GPL-2.0。官方[6af568d1e0edaa6809d99e7be5e13825c5e8bee6](https://github.com/WireGuard/wintun/commit/6af568d1e0edaa6809d99e7be5e13825c5e8bee6)的实际 diff 只改 api/wintun.h 的双许可声明，没有修改这些实现文件；公共头 grant 不外推到 Rust helper。
- tun-rs 包声明与实际选中源码/文件来源分别审；不因 metadata 为 Apache-2.0 或 normalized-line 零匹配而清除来源门，也不反向认定这些 Rust helper 已被证明适用 GPL。
- 继续遵守不复制 GPL 实现的约束。若后继证据明确建立不符合发行方案的授权/派生实施，停止该路线并交 Root；当前只交证据报告，不合入任何实现、替换依赖或规避声明。

## 接受与下一门

本轮接受项仅为固定源链接/属性数值相同、流程及关键差异的可复核记录。**来源仍未闭合，R2 HOLD 不变**；需可核验的实际来源/授权材料，或另审不复制相关实现的合法等价方案，不能靠重复文本扫描、补根许可、升级同源码版本或构建通过替代。
报告不复印第三方实现、GUID 字面量、原始本地材料或私人 session 元数据。文档验证只核引用、隐私、空白和声称范围；没有 product/live/安装/联网试验或发布授权，dirty checkout 保持不变。

### issue #33 / PR #34 的同期讨论补记

[issue #33](https://github.com/tun-rs/tun-rs/issues/33)报告异常终止后 orphaned Wintun adapter 使后继创建失败；[维护者评论](https://github.com/tun-rs/tun-rs/issues/33#issuecomment-2951546717)称少数边界情况下 WintunOpenAdapter 不可靠；[贡献者回复](https://github.com/tun-rs/tun-rs/issues/33#issuecomment-2952292765)提出是否自行检查 orphan adapter。[PR #34](https://github.com/tun-rs/tun-rs/pull/34)正文仅写 fixes #33。
这建立当时的问题与方案讨论背景，但讨论没有指出具体实现来源，不能证明独立实现或派生关系，也不清除许可门；上述固定源码证据和 **R2 HOLD** 保持不变。

## 引入至选中版本的逐文件历史覆盖（2026-12-04）

依赖/范围：main `293d5dd02d2b9915a7aefe8b2d0c2c8e4cc320bd` 的既有结论；只核 tun-rs `319409c70675d889505d067b840036d3bc852166` → `97eeaedbb76a9149d7445ec82de96ddbeffc9f9a` 中上述两个 helper 的路径历史、相关提交/PR 与同提交 manifest/许可变更，不重跑图或相似度扫描。

| 固定提交 / 日期（UTC） | 两文件范围的实际记录 / 相关材料 |
| --- | --- |
| [319409c70675d889505d067b840036d3bc852166](https://github.com/tun-rs/tun-rs/commit/319409c70675d889505d067b840036d3bc852166) / 2025-06-06，Proper handling of orphaned adapters | 两 helper 均为 added；同提交 manifest 增 Windows Properties/SystemInformation features，没有 LICENSE 文件变更。#34/问题讨论已由上节覆盖，不重复作为新授权证据 |
| [cc73862c5d4d1ecea53de62c26c96bc95b96b8c9](https://github.com/tun-rs/tun-rs/commit/cc73862c5d4d1ecea53de62c26c96bc95b96b8c9) / 2025-06-09，clippy | 仅 adapter_win7.rs 为 modified：比较借用与尾表达式整理；无 manifest/LICENSE 变更。关联 API 返回 PR #34，无新增来源声明 |
| [8fa58d1d24aeb0b546bb0d46b568830c15c93d6a](https://github.com/tun-rs/tun-rs/commit/8fa58d1d24aeb0b546bb0d46b568830c15c93d6a) / 2025-06-13，update windows-sys (#46) | adapter.rs 为 modified：DEVPROPKEY import 迁移；同提交 windows-sys 0.59→0.60，未改 LICENSE。[PR #46](https://github.com/tun-rs/tun-rs/pull/46)正文为空；本轮读取的 issue-comment 集合为空，不能据此声称所有历史讨论不存在 |
| [24bc81ecd6024b1b2f366f5c5aad0960dacb3541](https://github.com/tun-rs/tun-rs/commit/24bc81ecd6024b1b2f366f5c5aad0960dacb3541) / 2026-07-02，fix: validate bufs/sizes length match in macOS TAP recv_multiple (#156) | adapter_win7.rs 为 modified：以非对齐读取解码 OwningProcess；无 manifest/LICENSE 变更。[PR #156](https://github.com/tun-rs/tun-rs/pull/156)正文及本轮返回的 5 条 issue comments 描述修正/其它平台边界，不提供 helper 来源或新增授权；自动生成评论不作为来源保证 |

固定终点 [97eeaedbb76a9149d7445ec82de96ddbeffc9f9a](https://github.com/tun-rs/tun-rs/tree/97eeaedbb76a9149d7445ec82de96ddbeffc9f9a) 的 tree 为 `e2683a4c21d6f4d8436dd0c11555c14c899599bf`。源数据：GitHub commits API 固定 sha=97eeaed、path=src/platform/windows/tun/adapter.rs 或 adapter_win7.rs、per_page=100；page 1 分别返回 2/3 条（均止于引入 added），page 2 均返回空。相关 commit detail 中后续三项均为 modified，无 previous_filename。此为固定选中祖先/当前路径查询，不宣称 GitHub 路径 API 等同完整 git --follow、覆盖所有分支/删除后重建或未公开历史。

验证：从引入提交的两文件全文，按 commit detail 的 patch 在内存施加上述 import/表达式/非对齐读取的相应变更，结果分别与固定选中 commit 全文逐字一致；这将查询到的变更绑定到选中内容，不证明此前生成过程或实际来源。没有复制实现入库、执行上游代码/构建/生成器、下载二进制或写本地文件。PR review/inline discussions 未作全历史穷举；现有源数据不支持“无其它授权”的绝对结论。

接受项仅为这段历史/端点内容覆盖的增量证据；没有找到能闭合来源的新增材料，**未证明复制/GPL 派生，也未证明独立或兼容，R2 HOLD 不变**。确定不兼容时必须停止组件路线，不自行替换；历史无结论不能升级为许可通过。本文固定引用/相对链接/隐私/空白检查与最终 head Windows/Ubuntu CI、Root 审查是文档门，不是代码/发行授权。
