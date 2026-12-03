# P0-2 输入与 Unknown / UI / retry 候选合同

日期：2026-12-04（Perth）；基线 main `d6d6091ea44ba84c375eebbda2e851ed01f96688`。
**计划 B 文档提案，不是产品决定；P0-2 仍 NOT ACCEPTED。** B 可通过文档审查完成；下表待决项未裁定时 C 不得启动。本 PR 不引入类型、协议、API、权限或网络例外。

## 依赖、范围与交付

依据[阶段计划 A–F](../plans/front-quality-p0-2-readonly-detector.md)、[质量设计 §2.1–2.2](front-quality-ranking.md#21-在哪测服务侧localsystem-一次性的探测-sidecar)、[M5 服务质量合同](../policy/m5-service.md#front-quality-measure_fronts--front_quality)和[M6 UI 合同](../policy/m6-ui.md)。交付仅是内部输入 schema 候选、失败分类及逐项待决 UI/retry 行为；不修改既有协议或其 dormant decoder 行为，不提前写 collector/classifier。

现有硬门不待重选：clean / 无会话才可考虑全部候选；connected + blocking 只走现有当前路径；blocking/partial 无会话、unreadable 不测，connecting 取消测量。不得借路径判断扩大 WFP 放行、切换节点、改变 DNS 或自动绑定 NIC。P0 两项及 N1–N4 的后继门保持。

## 内部 schema 候选（不是 wire DTO）

以下字段拟在服务内部使用；公开记录只能投影固定 enum/count/必要代际，不输出 raw 身份、名称、地址、路由、代理值或毫秒。表中 producer 说明的是现有来源或待设计来源，不表示采集已实施。

| 字段组 / 白名单 | 来源与完整性 / 隐私边界 |
| --- | --- |
| envelope：schema_version、collection_id、source_revision、collector_revision、observation_state | 版本与唯一采集票据由未来真实 producer 产生，不接受 caller 随意声称已验证；字段缺失/不识别版本不得默认成功 |
| freshness：started/finished 单调时点、service_instance、service_generation、network_generation_before/after、wake_generation | 内部时点不进质量 UI；同一实例/时钟域、完成不早于开始、前后代际相同才具候选新鲜性。无法读、倒退、未来时点、重启/唤醒/网络变化均不可复用；具体最大年龄/采集跨度须裁定，未定时不放行 |
| adapters：internal_identity、if_index、identity_generation、oper_state、if_type、tunnel_type、hardware_evidence、source_status | [netwatch 枚举](../../crates/nextfo-netwatch/src/windows.rs)目前提供 index/type/up/tunnel 等；[LAN classifier](../../crates/nextfo-netwatch/src/lan.rs)只作过滤。GUID/LUID 等稳定身份及其核验由后续设计证明，不把当前 index 或 friendly label 当稳定身份；原始字段留内存，公开只计数 |
| routes：address_family、default_or_split、selected_identity、selection_reason、ambiguity_count、coverage、source_status | [现有 route helper](../../crates/nextfo-dataplane/src/tun_windows.rs)有 IPv4 默认/拆分默认与 metric、HardwareInterface；不是目的地/进程实际路径证据。完整性必须显式记录，空数组不能等于已证明无拦截；IPv6 未覆盖不能宣称覆盖 |
| independent_path_evidence：kind、scope、evidence_revision、completeness | 仅接受后续预审的独立控制事实；operator 控制条件、物理默认和路径事实分开，collector 自己的结论不能反证自己。未知/不可取得显式保留，不伪造 direct proof |
| corroboration：proxy_enabled、autodetect、proxy_value_present、winhttp_mode、provenance、freshness、source_status | 仅可选旁证，Boolean 必须可表达未观察，不能缺省 false；当前仅有[历史脱敏快照](../reports/front-quality-p0-2-current-state.md)。本提案不授权新增读取系统/用户代理设置或值；若未来需要该来源须单独澄清与 M5 禁止访问合同，不能偷偷接 registry/API |
| admission_context：guard_state、session_state、instance/generation、observation_status | 使用真实新鲜状态门，不能以路径推断替代 guard/session 读取；当前路径证据与 clean physical 候选分开。任何未确认均不产生新测量准入 |

`source_status` 的候选闭集：ObservedComplete / Unknown / Conflict，附固定原因；不是 Win32 原始消息。每个必需来源独立标记，不能用某一来源成功覆盖另一来源失败。字段数量、数组上限、身份 producer 及年龄阈值由 B 审核/待决项固定后才可实施；不接任意 JSON/路径或秘密输入。

## 状态与错误候选映射

| 输入事实 | 内部候选分类 / 不允许的推断 |
| --- | --- |
| 完整、一致、新鲜，且只对已定义 scope 有证据 | Observed；仅代表读到了什么，不自动等于 direct 或可靠测量 |
| access denied / API error / timeout / parse error / silent PowerShell error | Unknown：分别固定 access_denied / read_failed / timed_out / malformed / suppressed_error；保留来源失败，不把进程 exit 0 或空输出当成功 |
| 字段/来源缺失、partial、空结果无完整性证明、族未覆盖 | Unknown：missing / partial / coverage_unknown；不能补默认值、用标签或代理布尔填洞 |
| 时钟域未知、过龄、重启/唤醒/网络代际变化、索引身份未绑定 | Unknown：stale / generation_changed / identity_unknown；重新采集也不能自动启动测量 |
| 同一 scope 的身份/路由选择互相矛盾，或多候选无可证明唯一选择 | Conflict：identity_conflict / route_ambiguous / observation_conflict；不是 nonphysical 或恶意归因。代理布尔与物理默认可以同时为真，本身不算逻辑冲突 |
| 新鲜完整证据明确默认路由非物理 | 保持设计 `path_not_direct`、不分档；不归因具体第三方。若证据只有 Hyper-V/设备名等标签，仍不足以证明实际路径 |

不把 Unknown/Conflict 偷映射成既有 `path_not_direct` 或新增公开错误码；wire/UI 映射须待决定，后续若需协议变化另提范围审查。`blocked_no_session` 只沿用既有 guard/session 拒绝合同，不冒充路径读取失败。技术建议是 Unknown/Conflict 下 fail-closed 地拒绝本轮测量，保留历史结果而不产生当前分档；**这是推荐，尚未裁定**。

## UI / retry 备选及待产品裁定

| 待决 ID | 推荐（非决定） | 备选与影响 / 进入 C 前必须明确 |
| --- | --- | --- |
| Q1 未知/冲突的准入 | 不启动该轮，提示“无法确认网络路径，未测量”，不声称经过其他代理 | 备选为要求用户查看诊断后重新采集；不得把未知视 direct 或只靠用户勾选放行。决定具体分类和公开表示 |
| Q2 历史结果 | 沿用 M6 灰显上次分档/previous_tier/轮数，明确不是本次路径；不显示毫秒，不改选中项或排序 | 备选隐藏历史徽标但保留可读历史；须与 M6 保留 stale 合同对齐，若改变先另审规格，不能静默覆盖 |
| Q3 retry | 只允许显式用户动作请求重新采集；新 guard/session/身份/代际全套复核后才可另测，遵守既有 cooldown/budget | 自动重试或网络变化后自动测量违背手动触发约束，不列作可直接采用方案。决定按钮、错误提示、重试前提及次数，不延长预算筛绿 |
| Q4 新鲜性与范围 | 单次采集前后代际相同，样本前重新确认；年龄/跨度阈值及 IPv4/IPv6、不支持状态逐项固定 | 未定阈值或没有族覆盖只保留 Unknown；不要复用质量结果的 30 分钟 TTL 作为 detector 观测有效期 |
| Q5 来源与路径证明 | 物理身份/路由和独立 path evidence 分列，代理布尔只旁证；不读第三方或代理设置 | 若确需新增允许观察来源，先产品/安全合同裁定，再做精确依赖/权限审查；绑定物理 NIC 的必要性和效果仍留 F 另评 |

## 离线验收、停止与后继

1. 本 B 文档以来源/字段/错误/UI/retry 逐项对照现有设计、M5/M6 与阶段计划，记录 Q1–Q5 待决；只做链接、隐私、空白和一致性检查，不调用 OS/网络或运行代码。
2. 后续 C 才可用合成输入验证：缺字段/partial/denied/silent-error、时钟倒退/过龄/代际变化、索引复用、路由歧义、标签与旁证不构成路径、guard 优先拒绝；全部 pure/fake，无真实读取。这是测试规格，不是已通过测试。
3. B 文档经 Root 与必需 CI 可完成提案交付，但 Q1–Q5 未裁定、producer/界限未固定则 C HOLD；D1/D2 collector 与 E 现场矩阵仍按独立设计/代码/许可证/现场释放门，不因本 PR 自动批准。
4. 不读取/修改 Clash Verge 配置、进程、端口，不读取代理值或更改代理/路由，不做网络探测、安装/服务/WFP操作，不新增依赖/权限/协议/网络例外。任何建议与已定合同不一致先停并列差异，不替产品负责人选择；P0-2 及真实路径保持未验收。
