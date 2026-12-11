# R1：已采纳的规划基线决定记录

日期：2026-12-04（Perth）；记录基线 main `83bd0ec5f100b46464782dd4fa51ad5d0fecc8f2`。
**状态：12 项作为工作规划基线采纳；不是发行验收、实施释放或发布授权。**
依据用户“无需询问，你自己引入后审核”的委托，Root 在审查并合并 [PR #150](https://github.com/oops11111/nextfo/pull/150) 后明确采纳其 12 项建议作为工作基线。#150 的合并和原 COMMENT 本身只审提案；本记录依据的是之后的明确采纳指令，不把 CI 或沉默解释为决定。

## 已采纳范围与仍未解决的实际门

[原建议全文](release-r1-reviewed-baseline-proposal.md)保留理由、来源及取舍；[中性清单](../reports/release-r1-evidence-checklist.md)保留当时的证据/待决状态。这里记录后续规划决定，不改历史报告，不新增测试结果。

| 决定 | 工作基线 | 继续保持的停止门 |
| --- | --- | --- |
| 1 首发功能 | A–F 已接受范围加完整质量 P0-1、P0-2、N1–N4，全部必需；不改实验默认值或增加自动切点/重连 | P0 未验收，N 阶段须依次满足设计及独立释放门；不能靠延期功能缩小完成范围 |
| 2 首轮 OS 目标 | Windows 11 26H2 Pro x64 仅作首轮 clean-VM 验证目标 | 无当前 VM/镜像可用声明；实际 edition/build/补丁/工具链及许可须另核。不是最低支持版本承诺，最低支持线待真实证据审定 |
| 3 其它目标 | 不宣称其它 Windows build、Windows 10、x86/ARM64 或 Linux 的首发支持 | 不删除既有实现；纳入前另补构建/许可/功能/签名及 VM 证据。未验证不是已失败或已通过 |
| 4 M6/环境必测 | 真实新装 constructor、UAC 接受/取消、picker 取消/导入、订阅与 Skip None、Connect/marker、owner 退出/独立安全闭合、380×520 双语/目标 DPI；睡眠/唤醒与可用 IPv6 环境安全合同仍必需 | 缺环境/候选证据即 HOLD，不伪造 UAC No/IPv6 pass；不重复无关旧组，不倒加正常 tray Exit 为原 D 硬门 |
| 5 包技术取舍 | 有条件优先 Rust embala-msi 0.17.1 固定 authoring 路线，目标 x64 MSI；不走 Lua、WiX Burn 或自解压基线 | #140 仅合成技术可行性；**完整发行 normal/build/tool/stub 图及生成/嵌入 payload 许可审计仍未完成，exact selected 图/材料审计全部兼容前不得实施发行 installer 或发布；不兼容即停止该路线，未知 HOLD**。不能从工具根许可审查外推 |
| 6 布局/入口 | per-machine 保护版本目录、相邻 UI/CLI、固定服务入口，普通 UI/提权控制分离，ARP 与 Start Menu UI 入口；无 PATH/开机自启/常驻任务/自动联网 | 具体布局/标识另审；不能 SYSTEM 运行用户可写产物；原型无快捷方式不是入口已实现 |
| 7 sidecar | R2 闭合后才考虑随包固定 v0.10.12 / `2f62452678211746348b97e72fee0e78b8dc1b40` no-process 补丁，既定 features、关闭默认 features；无任意用户二进制或在线自动下载 | **R2 HOLD**：helper 来源/合法等价替代、全图材料/行为证据不清不得打包分发；不作法律归类，不以外供绕行 |
| 8 DLL/声明 | 候选分发方向：官方 Wintun 0.14.1 amd64 原字节 DLL 作为与实际加载它的程序相邻的独立文件（side-by-side），不嵌入 Nextfo EXE；运行时仅经许可的 wintun.h 公共 API，随安装包提供完整 PBL；保留字体 OFL、独立版权/NOTICE/修改声明，绑定 manifest | 已有候选验件/API/PBL 证据不等于具体 MSI/最终 package manifest、完整通知/payload、签名/安装与法律整体审查已完成；wrapper/header 许可不能替代 DLL 条款，完整 TUN 包及 R2/R4 继续 HOLD |
| 9 升级/数据 | 版本目录校验、实际旧 owner 停止/Wait 后切服务 image，保护 journal；保留 per-caller 数据/Meta/marker 存在性/字节/AOG，默认卸载不清用户数据 | 迁移 schema/恢复/补偿须另实现审验；未知 owner/journal 不覆盖、降级或盲回滚；不宣称跨文件/SCM/网络整体原子 |
| 10 卸载/guard | UI 退出、stop/crash、安装失败或 marked deletion 不解锁；只有既有 SCM 真删除成功后的 uninstall 合同才清 guard | 活动/Stopped/marked/拒绝/中断/补偿失败须独立 VM 验证；未知结果不重放，不能用 MSI 默认动作替代安全合同 |
| 11 签名 | 自制发行 EXE/最终 MSI 采用 Authenticode SHA-256 与受信 RFC3161 时间戳作为设计方向；外部 DLL 保持原字节，密钥隔离 | 发布者、证书主体、OV/EV、CA、时间戳服务、工具来源及密钥位置**仍未指定**；不猜这些值，缺任一实际身份/签名证据则发布阻塞 |
| 12 发布责任 | 最终签名候选、完整声明、支持/限制说明和 clean-VM 新装/升级/卸载/故障证据进入 R6，Root 审 pin head/全部必需 CI 后另行明确放行 | 本规划决定不授权发布、签名、安装、联网或现场；所有原失败及未覆盖证据不改写 |

**2026-12-07 第8项方向补记：** 固定 fork `670271e3302e735089ac867912d8747be8ca3c67` 的
[manifest](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/Cargo.toml)
无 wintun-embed、使用 libloading；[x64 binding](https://github.com/oops11111/tun-rs/blob/670271e3302e735089ac867912d8747be8ca3c67/src/platform/windows/tun/bindings_x86_64.rs#L347-L378)
从文件加载 DLL。相邻对象是实际加载它的程序（当前候选为 sidecar），不是把 DLL 编入 Nextfo UI/CLI EXE。
[来源/官方 payload 复核](../reports/release-r2-official-wintun-payload-review.md)保留原字节、签名、14项公共 API 对应及适用边界；
[完整 PBL](../../licenses/wintun-prebuilt-binaries-license.txt)已入库，仍须落实随包及 recipient-facing 材料交付。
候选 MSI 若以 CAB 存放该独立 DLL 安装文件，容器存储不等于将 DLL 代码编入 Nextfo EXE；
这不认定“MSI 内 CAB 完全无许可问题”。实际 MSI/最终 package manifest 仍未绑定 DLL 与许可字节/路径，
完整法律、通知、安装与签名审查及 R2/R4 HOLD 保持；本方向不授权实现、安装或发布。

包技术优先级采用 #150 的显式取舍：相对[早期 R4](release-r4-packaging-options.md)先评窄 bootstrapper 的建议，优先利用后来 MSI authoring 证据；这不是安全/许可合同变更。若 API/生命周期不能满足合同或发现不兼容许可，停止 MSI 路线并另审方案，不能自动启用另一安装器。

## 状态、依赖与执行边界

- R1 的工作范围选择已记录；候选身份、OS 实测支持线、签名实际值、R2 及安装生命周期验收仍未完成。不能把“规划已采纳”写成“R1–R6 已验收”。
- [总发行计划](release-and-installer.md)据此同步 R1 依赖与质量首发范围；原提案/R4/历史报告保留当时措辞，由本记录明确后续优先级，不追改证据。
- 下一步仅可按具体阶段另行释放：先固定并审计 MSI exact selected 图/生成物许可，推进质量 P0 的已审离线合同与 R2 来源门；不因本记录执行产品、collector、网络、服务/WFP、安装或新现场。
- 代码阶段仍须 fmt/strict clippy/相关测试、Root pinned review 与必需 CI；文档阶段只核链接/隐私/空白/一致性。真实 VM/网络、签名及最终发布分别另获明确释放。

## 2026-12-11 当前证据政策补记

按用户当日指示，[R4 许可证据政策](release-r4-license-evidence-policy.md)区分
历史审计证据与分发义务：精确历史生成/导入 commit 或旧 lockfile 是优先审计材料，
但不是唯一可接受的证据形式。该政策所列三种许可文本未将该历史标识列为明示分发条件；本项目不再
仅因缺少历史标识而自动 HOLD。该调整不降低第 5 项要求的
精确当前 MSI authoring 图、实际源码/产物身份、适用许可兼容性和最终生成/嵌入 payload
的许可及 NOTICE 审计。历史细节未知只有在其他可靠证据已明确当前包含范围、肯定性授权
及所有适用版权/归属/许可/NOTICE 条件时才不单独阻塞；授权适用性未知、强制通知未映射
或发现不兼容仍阻塞相关组件与路径。最终 payload/recipient-facing notice、签名、安装和
R2/R4 整体门不变。本补记不作法律结论，不追改此前报告或解除任何发行 HOLD。
