# P0-2：只读 detector / validation 阶段计划

日期：2026-12-04（Perth）；基线 main `ab5d872b5455a5d3275cd11292a1d07401c706de`。
**总计划；已有未接线离线实现，P0-2 仍 NOT ACCEPTED。** 本文不决定绑定物理 NIC，不授权后继实现或现场观测。原日期/基线记录初始计划来源；当前状态见下节。

## 当前离线子门状态（2026-12-04）

main `4d3925c4a8632a1dfb01beefb5d3c5166afa104e` 已接受 C（#170）、D1（#171）、[D2 #172](../reports/front-quality-p0-2-fact-collector.md)与[D2b #173](../reports/front-quality-p0-2-os-reported-flags.md)各自离线子门；不把历史报告中的当时 pending CI 改写为新运行证据。D2 为未接线的事实采集定义/纯测试，D2b 仅保留 OS-reported raw flags，physical() 仍 None。

[D3a publisher 来源/生命周期合同](../design/front-quality-p0-2-generation-source-contract.md)已由 #174 接受为设计子门；[D3b 同进程取消/停止决策](../design/front-quality-p0-2-service-publisher-lifecycle.md)仅记录 HOLD，不授权代码、注册或新架构。同步硬 timeout/cancel、完整 route/network/wake publisher、物理身份映射、生产 limits/age/span policy、独立 path proof、E ground-truth/权限矩阵分别 HOLD。D2/D2b 接受不等于完整 D 阶段或 P0-2 验收，也不释放 E/N 或 collector 生产接线。下表保留阶段依赖，不代表自动授权。

[D3c #178](https://github.com/oops11111/nextfo/pull/178) 已于 merge [7978259c923cf2ab6a53c7f16b566ea0563c75af](https://github.com/oops11111/nextfo/commit/7978259c923cf2ab6a53c7f16b566ea0563c75af) 接受为未接线纯模型子门；[最终 CI 47233997086](https://github.com/oops11111/nextfo/actions/runs/47233997086) 的 Windows/Ubuntu 均通过，10 个唯一模型测试均通过，常规/feature 重复执行不累加。ModelQuiescent 不证明 OS 释放安全；P0-2 仍 NOT ACCEPTED，D3b 同进程有界取消/生命周期及上述各项独立 HOLD 不变，不授权真实 publisher、collector 或后继接线。

## 依赖与合同对照

- [质量设计 §2.1–2.2](../design/front-quality-ranking.md#21-在哪测服务侧localsystem-一次性的探测-sidecar)：clean / 无会话才允许全部候选；connected + blocking 只测当前隧道路径；blocking / partial 无会话或 unreadable 拒绝测量，连接中取消测量。P0-2 不扩大 WFP 例外。
- 设计要求识别非直连路径并不给分档；默认路由非物理时为 `path_not_direct`。是否需要且足以使用 sidecar `interface-name` 是待验证问题，不是已选择的产品方案。显式 named proxy 只指向自有入站，不证明 sidecar 出站未被截流；订阅 NO_PROXY 合同保持独立。
- [当前状态快照](../reports/front-quality-p0-2-current-state.md)只包含既有接口/默认路由索引和代理布尔值。HKCU 与 WinHTTP 设置不同，设置存在不证明实际流量路径，也不能归因 Clash Verge；Hyper-V 标签不证明物理身份或 TUN 模式。
- 快照中 `Get-NetRoute` access denied；没有绕过权限或补测。单次快照没有受控 TUN 样本，也不能估计漏报/误报。P0-1 的[失败记录](../reports/front-quality-p0-1-runtime-failure.md)及[离线工具证据](../reports/front-quality-p0-1-offline-diagnostics.md)不接受任何 P0-2 路径。

## 当前源码可复用边界

| 来源（本基线） | 可复用事实 / 不足 |
| --- | --- |
| [netwatch windows.rs](../../crates/nextfo-netwatch/src/windows.rs)，`enumerate_adapters`（24–67）、通知（119 起） | GetAdaptersAddresses 与接口/地址通知；不查询默认路由或代理模式。通知不能当路径证明 |
| [netwatch lan.rs](../../crates/nextfo-netwatch/src/lan.rs)，`classify`（91 起） | Up/type/tunnel/name/description 过滤与可选 ifIndex；用于缩小 LAN 例外，不是经过验证的拦截检测器，文字标签只是启发式 |
| [dataplane tun_windows.rs](../../crates/nextfo-dataplane/src/tun_windows.rs)，`preflight_default_route`（287）、`read_selected_physical_nic`（320） | 已有 TUN 连接准入及路由复核；前者要求管理员，不直接调用为本计划的只读检测器 |
| 同文件 `list_default_routes_with`（1076–1101） | PowerShell Get-NetRoute / Get-NetAdapter，HardwareInterface、默认/拆分默认、metric 与 ifIndex；当前 silenced-error/空结果不能升级为“直连”。不是目的地特定路径或进程截流证明 |
| [session windows.rs](../../crates/nextfo-session/src/windows.rs)，`prepare` 中（105） | 真实连接调用前述 preflight；准备路径含解析及后续副作用，不能整体复用作只读 detector |

此轮只读取上述源码，没有调用这些 API、shell 查询或产品入口。

## 分步、交付与离线测试

| 小步 / 依赖 | 唯一范围与交付物 | 验证 / 停止点 |
| --- | --- | --- |
| A：现有设计与快照证据 | 本 PR 的阶段计划及源码边界；不产出 schema 或代码 | 离线核链接/隐私/依赖与停止门，Root 审查、必需 CI 通过后合并；契约矛盾未解则 HOLD，不授权后继 |
| B：A 通过，另获契约设计阶段释放 | 独立文档交付输入 schema（接口身份/代际、路由族/选择/完整性、失败和旁证来源）、Unknown/error 合同、候选 UI 提示/拒绝/retry 行为及待产品决定清单；输出仅 enum/count | 离线逐项对照设计与失败样例；缺字段不得判 direct，已观察/未知/冲突须区分。文档审过才接受该产物；产品行为仍待决定，不编码、不启动 OS 查询 |
| C：B 交付审过，产品负责人明确决定 Unknown/UI/error/retry 合同，另获实现释放 | 单独交付纯 classifier、fake reader、输入新鲜性校验及测试；不能先按建议编码，不得整体 no-op guard | 纯合成测试覆盖物理/虚拟标签冲突、多默认/拆分默认、metric 平局、无 NIC、IPv6 不足、索引复用/代际变化、access denied/空/畸形、代理布尔冲突；fmt/strict clippy/相关测试及源审通过。未知不给可靠档位，决定缺失或语义不符即 HOLD |
| D1：B 合同和 C 源审通过，另获 collector 设计释放 | 单独文档交付生产只读 Windows collector 设计、字段白名单、API/即时错误捕获、权限和部分观测模型、fake 测试边界、精确依赖/feature/license/NOTICE 审计 | 仅离线源审；证明错误/部分/空观测和 silent PowerShell errors 均保留 Unknown，不判 direct、不改设置、不接测量网络入口；API/来源/隔离不清即 HOLD |
| D2：D1 设计/依赖审过，另获代码实现释放 | 单独交付新增生产只读 Windows collector 代码、fake API 测试、源码与输入摘要；不执行真实 collector | fake 测拒绝/部分结果/变化，fmt/strict clippy/定向测试及源审通过；若依赖图或权限范围变更先 HOLD 另审，不以元数据代替许可证材料 |
| E：D2 代码/离线验证通过，ground-truth 来源审过且单独现场释放 | 下表固定有限只读矩阵、允许查询/token/权限白名单及脱敏结果；模式准备另案授权操作者负责，工具不读取/切换第三方模式 | 每格固定 3 次独立完整快照，最多 9 次，不是遇错重试至绿。按下表验收；缺样本、ground truth 不足、一次 false-direct 或输入变化均 HOLD，默认无网络探测 |
| F：E 证据审过且必要产品裁定完成，另获方案评估释放 | 汇总误判/Unknown，交付 interface binding 必要性/充分性及固定版本支持的独立评估文档；不自动选择或实现绑定 | 离线核证据与待验项；绑定效果/真实流量另计划授权，没有数据路径证据不宣称直连。未证明项 HOLD；P0-1、P0-2 均通过后才可另释放 N1–N4 |

### E 的有限 ground-truth 矩阵（未授权执行）

| 受控格 / 预先确认的独立事实 | 每格 3 次的预期与记录 |
| --- | --- |
| clean physical default：独立审过的物理身份、选中路由与无已知截流控制条件，不能只复用 detector 自己的结论 | direct control；三次应一致判 direct。若无法独立证明实际路径，则 ground_truth_unknown，该格 missing，不能拿 physical default 本身当实际直连证明 |
| 受控系统代理状态：操作者确认的控制条件；代理布尔仅旁证，不等于已发生截流 | 有独立非直连证据时应明确非直连或 Unknown，绝不 false-direct；没有路径证据则只记录设置观察/ground_truth_unknown，不把 direct 或 Unknown 计作该格能力通过 |
| 受控 TUN 状态：操作者确认的控制条件，加独立审过的接口身份/路由与路径证据；不观察 Clash Verge 进程/配置/端口 | 已证非直连应明确非直连或 Unknown，绝不 false-direct；只有标签/默认路由不足时保留 ground_truth_unknown，该格 missing |

false-direct 是独立证实非直连却输出 direct，安全接受条件为 **0**；Unknown 不算 false-direct，但必须单列次数，不能算可靠识别成功。已证 direct control 被判非直连是 false-positive，逐次记录理由/输入代际与次数，不删样本或重试冲淡；任一次出现则检测准确性 HOLD，另审改进。此有限组通过还要求三格 ground truth 完整、每格 3 次齐全、direct control 无 false-positive；非直连格若仅 Unknown，只能接受安全拒绝子门，P0-2 检测能力仍未验收。实际路径证据若需要网络试验，必须另行计划/授权，本矩阵不隐含放行。

## 待决建议、验收与硬停止

- 技术建议待产品裁定：读取失败/歧义时不执行本轮测量并保留 unknown；不能擅自把 unknown 当 `path_not_direct` 的已证归因，或自动改绑物理 NIC。需决定 UI 提示与可重试条件，不能放宽现有 guard admission。
- 验收必须有可复现的身份/路由输入、完整失败传播、受控状态证据及明确覆盖限制；系统代理开关不是路径 ground truth。IPv6、分流、多 NIC/权限不足若未覆盖必须保留 unknown，不伪称全模式可靠。
- 不读取/修改 Clash Verge 配置、进程、端口；不读取代理值、不修改代理或路由设置；此阶段不运行网络探测，不写实现，不安装、不调用服务/WFP、不提升权限。未来 collector 若需额外权限或数据先 HOLD 另审。
- 原始名称/地址/SID/代理值不入公开报告；只保留必要白名单 enum/count 和脱敏证明。API/许可证、实际路径或安全隔离无法证明即 HOLD，不以重试、降级或更改设置凑绿。
- 本文文档链接/隐私/空白检查和仓库 CI 仅接受计划质量，不是 P0-2 实机验收，也不授权下一小步。


## Current status (2026-12-11): test-only witness contract

P0-2 remains **NOT ACCEPTED** and still requires actual-path evidence; this update does not reduce the product goal to route assessment. The [test-only same-flow witness contract](../design/front-quality-p0-2-test-witness-contract.md) is a candidate design for an isolated future validation fixture only. It requires a child-owned socket reserved and announced before first connect/send, a private inherited control channel with parent ready-ack, exact Packet Monitor constraints and a same-generation component map before activation, endpoint ground truth, and strict Unknown on missing identity/events/loss/ambiguous mapping/cleanup. The current sidecar does not yet expose this reviewed hook; do not infer it exists. ETW is optional audit evidence, not a required broader capture source. Packet Monitor ABI, OS support, privileges, session-conflict behavior, source identity mapping, callback/cleanup lifetime, and UDP coverage remain unaccepted gates.

Next stages are W-contract review, W-ABI/source/identity/lifecycle feasibility, W-pure API-free parser/state helpers only after feasibility passes, isolated fixture implementation after a separate implementation release, then a separately authorized finite native ground-truth matrix. A proposed conditional profile reserves a wildcard ephemeral source port with reviewed exclusive-address semantics before connect/send, constrains capture by that owned source port and exact remote tuple, and verifies the captured source address against the same socket after connect/first I/O before any path claim. This is not implemented or verified; if exclusivity, exact-socket ownership, post-connect address retrieval or packet correlation cannot be proven without changing the measured route, stop the candidate and keep P0-2 HOLD. Each stage depends on acceptance of its predecessor; no stage is automatically released. No empty-filter capture, route-only pass, Unknown-to-pass, Clash Verge access, or live authorization is implied. Source review, pure tests and CI can accept only their corresponding offline subgate, never actual path truth or hard OS timing.

## Current status (2026-12-11): W-ABI source feasibility

P0-2 remains **NOT ACCEPTED**. The [W-ABI feasibility report](../reports/front-quality-p0-2-wabi-feasibility.md) records that the Packet Monitor candidate has no documented component-to-`NET_LUID`/interface-GUID mapping or data-callback context-quiescence guarantee in the reviewed references; its exact client OS range and ABI also remain unaccepted. Exclusive wildcard-port reservation is only a conditional socket-ownership mechanism, not proof of source-IP or packet-path identity. NDIS ETW has a documented `CloseTrace` → actual `ProcessTrace` return → worker join lifecycle, but provider-side per-flow filtering and the event's precise interface/direction boundary remain unestablished. W-ABI therefore does not pass, and W-pure and fixture implementation must not start for either candidate yet.

The next action is a bounded source-contract resolution for those specific gaps: pre-collection flow filtering, interface identity and observation boundary, loss semantics, callback/consumer quiescence, OS/ABI availability, and privilege requirements. If authoritative contracts do not establish the needed witness, reject that candidate and retain P0-2 HOLD while preserving the actual-path acceptance requirement. No route-only replacement, broader capture fallback, Unknown-to-pass, live authorization, or product change is implied.

## Current status (2026-12-11): isolated actual-path experiment design

The [isolated experiment plan](front-quality-p0-2-isolated-experiment.md) is a
design artifact only; P0-2 remains **NOT ACCEPTED**, and the W-ABI finding above
is not promoted to PASS. E0 reviews the exact candidate ABI, memory/privacy
contract, and session/stream lifecycle while treating interface mapping as a
hypothesis. E1 may observe a GUID→LUID→`GetIfTable2`→GUID conversion for a
recorded profile. It may be called a same-generation witness only when the
generation source is independently established; a helper nonce or matching
before/after tables is insufficient. Even a valid round-trip is not a universal
mapping guarantee. E2 requires an owned socket, non-empty exact-flow filter,
capture readiness, then parent ready-ack before traffic, plus an independently
reviewed callback/resource lifetime. Finite
zero-late-callback observations do not establish a universal barrier. E3
preserves the existing three-cell, three-observation matrix (maximum nine) and
requires independent path/endpoint ground truth; a clean physical control is
not presumed from a VM or default route. Each native-bearing stage needs its own
fresh release. No API, capture, helper, sidecar, route, proxy, DNS, WFP, or system
change is authorized here.
