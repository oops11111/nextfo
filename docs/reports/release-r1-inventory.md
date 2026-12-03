# R1：发行范围与来源前置盘点

日期：2026-12-03（Perth）；源码基线 main `5a94a44880fac7995012a104985944004c90cd7e`。
这是[发行计划 R1](../plans/release-and-installer.md#r1冻结发行范围与验收清单)的证据盘点，
不作产品范围决定。**R1 inventory checkpoint：未验收 / 未冻结；完整 Windows TUN 包发行仍 HOLD。**
本轮仅只读源码/既有报告并新增本文；没有构建、实测、部署或当前机器安全核验。

## 已接受功能与证据强弱

| 项目 | 当前可采信范围 | 不能据此推定 |
| --- | --- | --- |
| A–F | [主计划](../plans/rust-core-hardening.md#执行状态)记录阶段交付完成；E/F 的 PR #112/#113 及双平台 CI 已接受 | 不是新发行包、安装器或干净机器验收；不重新实施 E1 |
| D 实机决定 | [索引](rust-hardening-d-acceptance-index.md)记录 pidan 的 accepted 决定，并保留布局、并发、连接/断开等有限组 | 未覆盖项没有变成测试通过；不同组快照不能拼成当前基线 |
| M6 首次运行 | [实现说明](../ui/m6-pr-b-first-run.md)与[策略](../policy/m6-ui.md)规定入口和顺序；[独立代理报告](rust-hardening-d-acceptance-2026-12-02.md)有已有服务自动过 Guard、文件选择、Skip None 等有限叙述 | 不是 Root 对当前候选全新安装、真实 UAC、完整 constructor/首次运行及默认托盘退出的独立验收；报告缺原始材料处仍有限 |
| 订阅 | [隔离 WinHTTP/TEMP 组](rust-hardening-d-subscription-native-live.md)使用 synthetic caller/FakeGuard，不连接安装 pipe；后续 UI harness 有[索引](rust-hardening-d-acceptance-index.md)所列有限现场证据 | 不能把 TEMP 组写成安装服务的生产存储验收，也不能把 test-only 输入/Close hook 写成默认生产行为 |
| UI harness | [说明](../ui-subscription-input-harness.md)限定 cfg(test) 与显式 feature，真实按钮仍必要 | libtest 不是发行 UI；v10 的实际退出不证明默认生产托盘退出，原 Finish 失败保留 |
| 质量功能 | L1–L3 及 stale 字段跟进已合并；[设计](../design/front-quality-ranking.md)的 P0/N 门槛仍独立 | 不默认纳入或排除首发；不因 A–F accepted 自动接受原生质量功能 |

质量当前缺口：[P0-1 解析有限通过](front-quality-p0-1-parser.md)，但
[唯一合成 runtime](front-quality-p0-1-runtime-failure.md)在 `winhttp_send` 失败，
两跳/TLS 完成计数零，清理汇总 false；Root 后查进程/配置不存在不补成数据面或四端口验收。
[P0-2](front-quality-p0-2-current-state.md)仅有限状态快照，检测可靠性、受控 TUN 样本和接口绑定需求未定。
完整 P0-1/P0-2 未接受，N1–N4 继续 gated；本文不安排重跑或绕过门槛。

## OS / 架构：观察事实不是支持承诺

| 证据 | 已证明 | 尚需发行负责人确定/验收 |
| --- | --- | --- |
| [CI 配置](../../.github/workflows/ci.yml) | Windows job 安装 x86_64-pc-windows-msvc target，执行 Windows workspace 检查；Ubuntu job 检查平台无关代码 | 正式最低 Windows 版本、具体版本/版本号矩阵及架构；滚动 windows-latest 不是固定 Win10/11 VM 矩阵 |
| Windows 有限报告 | D 索引记录开发环境中的具体有限操作；M2 记录 Windows x64/MSVC 本地构建 | 未证明所有 Windows 版本、干净用户配置、升级状态或低权限场景 |
| Ubuntu CI | 平台无关 crate 的编译、测试与 lint | Linux 桌面 UI、Linux 产品包或其它 OS 的发行支持 |
| Wintun 多架构 ZIP | 官方有多架构成员，当前 Nextfo 默认核对的是 amd64 摘要 | x86/ARM/ARM64 的 Nextfo 构建、功能与 DLL 验件，不能凭 ZIP 成员存在推定支持 |

睡眠/唤醒硬件未覆盖、无全局 IPv6 的 N/A、UAC-off 真实 No 未覆盖仍见 D 索引。
它们是否为首发必测或明确保留限制，须逐项决定；正常托盘退出不新增为原 D 硬门槛。

## 二进制 / 源码组件来源

| 组件 | 来源与当前证据 | 发行门槛 |
| --- | --- | --- |
| Nextfo UI | 当前 main 的 [UI manifest](../../crates/nextfo-ui/Cargo.toml)及生产入口；Windows window/tray 依赖与 test harness 分列 | 需绑定实际默认 release 产物、签名及包内容；旧 libtest/开发候选不能重标成新构建 |
| Nextfo CLI / 服务 | [CLI manifest](../../crates/nextfo-cli/Cargo.toml)及[service_cmd](../../crates/nextfo-cli/src/service_cmd.rs)；服务由该可执行文件的服务子命令承载，不凭 crate 名假定存在独立服务二进制 | 实际服务 image/参数、身份、保护目录、升级/卸载合同须与包候选核对 |
| 字体 | UI 内嵌 [Noto CJK subset](../../crates/nextfo-ui/assets/README.md)，有[完整 OFL](../../crates/nextfo-ui/assets/OFL-1.1-Noto-Sans-CJK.txt) | 字体许可与版权材料不能遗漏；系统 fallback 字体不是内嵌包来源证明 |
| clash-rs | v0.10.12 / `2f624526…`；[固定 no-process patch/manifest](../../patches/clash-rs/README.md)和[NOTICE](../../patches/clash-rs/NOTICE.md) | sock2proc 仅从补丁构建移除；实际产物需绑定输入、features 和图，不能放行未打补丁二进制；上游及独立依赖材料分别保留 |
| 当前 TUN Rust 路径 | [M2 §2.7](../m2-clash-rs-license.md#27-windows-tun-辅助实现来源发行-hold2026-12-03)记录 tun-rs 2.8.16 Windows helper 来源待澄清，2.8.20 相同文件不解除问题 | **HOLD**；结构对应不是法律定论，metadata 许可也不能代替源码来源证明 |
| Wintun DLL | [M3](../m3-wintun.md)记录官方 0.14.1、独立 Prebuilt Binaries License 和 amd64 摘要；DLL 是外部组件，非 Nextfo vendored payload | 实际 DLL 来源/架构/签名、精确字节、适用条款与声明待发行验件；不能用根 Apache 或 Rust wrapper 的 MIT 替代 |
| 候选 wintun 0.5.1 | 未进入 main 的替代实现；精确包/VCS `4cc365de…` 的 Rust wrapper 为 MIT，通过 load/load_from_path 动态加载，无 include_bytes! | **候选而非已接入产物**；源码包另带四架构 DLL 及独立 wintun/LICENSE.txt。Root 只读核对其 amd64 字节与 M3 摘要相符，其它架构未据此清除；未嵌入 Rust 库不等于安装包不会复制 |

候选 adapter 的依赖 probe 或许可声明不是完整 sidecar 新构建图、行为等价或 DLL 分发放行。
所有组件还须按实际发行图整理版权、许可、修改说明及第三方 NOTICE；不复制本地原始日志、配置、证书或秘密入包。

## 必须由产品负责人决定的首发项

| 决策 | 当前状态 / 未决时停止点 |
| --- | --- |
| 首发必需功能清单 | 现有 A–F accepted 可作依据；真实安装/M6 及其它未覆盖项哪些必测、哪些保留限制尚未冻结，不能自动豁免 |
| 质量功能是否首发必需 | **未定**。若必需，必须完成 P0 和 N 门槛；若不纳入，也须明确范围决定，不能把 P0 改为通过 |
| 支持 OS / 架构 | **未定**。先明确最低版本及首发矩阵，再安排对应验收，不从 CI 或 DLL 包推导 |
| sidecar / DLL 供应方式 | 随包或外部提供均须决定；完整 TUN 包许可 HOLD 不因供应方式更名而自动消失 |
| 安装与升级/卸载合同 | 包格式/技术未选；用户数据保留、服务/守卫行为、失败回滚和未知 journal 处置须明确，不静默改变当前语义 |
| 签名与发布 | 发布者、证书/密钥管理、签名和时间戳策略、分发方式及最终批准人待定；不默认具备签名能力 |

另有发行测试维护缺口：现 [service_admin ignored 测试第41行](../../crates/nextfo-cli/tests/service_admin.rs#L41)
仍期待卸载后 `NOT unlocked`，而当前 [service_cmd 第165–173行](../../crates/nextfo-cli/src/service_cmd.rs#L165-L173)的卸载合同是服务删除后清理守卫。
这是源码断言冲突，未执行该现场测试；须单独审查测试合同后修正，不能用旧测试作为安装验收通过证据。

## 下一最小步骤与停止条件

负责人先确认上表范围/支持矩阵及未覆盖项处置；许可 R2 的只读来源调查可独立继续。
R1 未冻结前不据本文实施安装器或把质量功能默认纳入/排除。之后只按[发行计划](../plans/release-and-installer.md)
逐阶段安排精确候选、许可材料、签名、干净 VM 新装/升级/卸载/回滚及独立闭合；本文不授权这些动作。
本轮仅文档检查与必需 PR CI，不重跑已接受的产品测试，不触碰脏工作区或现场。
