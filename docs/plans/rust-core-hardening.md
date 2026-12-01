# Nextfo Rust 核心加固开发计划

状态：第二版执行计划，已合并两份审查意见；用户已授权按阶段实施。P、A、B、C 开发 gate 已验收。D 的 M3 / M4 有限组已验收，M5a 标准用户组、M5b1 服务数据面退出有限组及各自独立清理已通过；UI #54 已双绿合并、局部真窗布局及仅 UI 部署通过。M5b2 正常服务停启有限组及 05:27:58 独立清理已通过；U1 首次运行仅有局部观察，断开后观测丢失且恢复时 timer 已介入、全表路由 hash 差异未定位，整体未通过；第 4 步初始实验标记 #56 已完成开发与中英文有限真窗复核。U1b / v2 的原失败与安全恢复分开保留；v3 已取得救援前完整断开快照及 08:46:04 独立清理核验，主代理接受本次有限 UI–服务断开 / 恢复组。v3 的 40 次只读调用无失败、无复核，不替代并发验收；后续真实 F1 UI + 两 CLI-helper 唯一 corpus 达到 100 组严格交集，但 200 请求中 78 次 ReadTimeout，可用性未验收；后续固定六次分段诊断 Open / Hello 均成功、Status 4 Ok / 2 ReadTimeout，仅接受测量合同与安全收尾，不替代原可用性失败；单次 Medium native status 在 enum_create 被拒绝，未测完整枚举或成功延迟，只保留失败测量与安全收尾。schema2候选实际启动 / Ready有效，但Root未取得窗口观察、未发OBSERVED，无helper / selected leaf / observed-final；hint_deadline失败与02:01:42精确安全退役 / 完整基线通过分开保留，未获得native leaf成本。独立outside-host后继case真实Promise已晚观察，hint_deadline与parent cleanup_failed保留，无ACK / helper / leaf；03:29:39独立精确安全退役通过，不作为测量通过。后继schema2已及时观察真实Promise并完成有限leaf采证 / 独立安全核验，但send失败及一次read timeout使functional=false；enum_create约506/500ms仅两条有限观测，尚未证明timeout根因。26 视图 production-draw 布局有限 gate 已接受；其余真实 UI / 订阅 / 控制交错 / 并发可用性 / 网络变化等仍待验；睡眠 / 唤醒因硬件不支持未覆盖。D pending，E / F 不越过 D。日期：2026-11-30（现场 UTC 日期逐报告注明，最新比较为 2026-11-30 UTC）。当前文档基线：main `1679a4530063c8567ef3c84fd5c358cb3313bdb4`；当前已安装 UI 为 F1，产物实际来源 main `b8e3d4ccc627ac5b6bc8073510942134ac8dde69`（不是文档 main）。

目标是提高连接失败、服务争用和网络变化时的可诊断性与恢复可靠性。先完成管道问题定位、安全诊断、故障模拟和 M6 补验，再统一协议能力与连接计划。clash-rs 继续钉在 v0.10.12。

先将本计划独立提交并通过审查及 CI，再按依赖实施。第一批为 A–D，第二批 E–F 在第一批验收后推进。由一个持续实现子代理负责实现、测试、提交和开 PR；主代理审查 diff、跟踪 CI、处理失败并合并。

## 现状与范围

限定工具 [D 原生布局 fixture](../reports/rust-hardening-d-native-layout-fixture.md) 经 #59 双绿合并，原 9 个缺陷视图保留；[固定窗口窄修复](../reports/rust-hardening-d-fixed-window-layout.md) 经 #60 双绿合并及 26 视图复核，本机 rounded logical 380×520、native / effective scale 1.25 的有限 synthetic 布局 gate 已接受。main b8 / release F1 的 UI-only 部署曾复制后因最终 proof 历史字段校验失败而回滚，该失败组保持失败；10:48 精确安全退役及 10:52 独立核验通过，不替代部署验收。该次回滚后安装 UI 为旧 main 9f9 / 856。其他 DPI / 完整真实流程不由此通过；新 scheduled-final 工具的 91 项 pure 验证通过，但首 Arm 因 NextRun 与 once boundary 不同而在复制前失败；11:42:40 精确安全退役及 11:46:59 独立核验通过，只接受安全收尾。最终 scheduled 部署分支未触达；随后[任务时间采证](../reports/rust-hardening-d-task-timing.md)仅接受有限自然 SYSTEM 入口与 12:54:33 独立安全核验，原 noop 权限 / 定义合同仍失败，历史原因未定。其后[两次自然 SYSTEM 救援与 UI-only 部署](../reports/rust-hardening-d-timed-ui-deployment.md)于 13:52:29 获主代理有限验收：原真实恢复体两次自然十分钟 quiescent proof、父完成及独立完整基线核验通过，仅 UI 从 856 更新到实际 b8 / F1，其余文件不变。当前已安装 F1；旧失败不倒改，noop 不替代真实恢复。[真实并发 checkpoint](../reports/rust-hardening-d-real-overlap.md)保留 strict / certified 100、unknown 0 与 122 Ok / 78 ReadTimeout；独立算术和完整安全收尾通过，只接受测量覆盖，不接受可用性或整个 D。随后[六次客户端分段诊断](../reports/rust-hardening-d-client-phases-live.md)完成 18 phase / 6 budget 行，Open / Hello 各 6 Ok、Status 4 Ok / 2 ReadTimeout，15:27:22 独立于 collector 的收尾检查全基线与八类资源零；仅接受测量合同，私有 Instant 预算仍为保守区间，未证明服务端 / WFP 根因。其后[Medium 单次 native 观察](../reports/rust-hardening-d-native-status-medium.md)在 enum_create 返回 access_denied / rc 5，失败调用总长 2.8188ms，后续枚举阶段未执行 / elapsed=null；16:01:26 固定测量复核及 15:59:20 九类资源零的安全收尾完成，但 native 读取未接受，不能据此排除完整枚举成本。S 仍用于定位实际服务内接收 / core lock / guard 总长 / 响应及有效 token，不自动 Admin 对照、不加预算 / 缓存 Current / 重跑筛绿。S 的 [PR #71 离线服务相关采集入口](../reports/rust-hardening-d-service-correlation.md)已提供；实际部署 / 运行仍须独立主审、恢复与当场授权门槛，首次 [S 现场准备 checkpoint](../reports/rust-hardening-d-service-runtime-bootstrap.md) 在注册前因工具文件替换失败，候选 / helper 未启动；独立只读安全快照及网卡格式补充仅接受有限安全核验，保留原失败、CIM creation 精度限制及 N / 可用性失败。后继 [S 窗口与恢复失败 checkpoint](../reports/rust-hardening-d-service-runtime-window.md) 的首个自然 SYSTEM proof 通过，候选实际启动 / ready、真实 F1 Promises 已观察，但 acknowledgment 超窗失败，无 helper / corpus；parent 提前结束且无终态 receipt，第二自然回调恢复失败。独立手动恢复04D、精确退役及 18:59:09 独立核验只接受安全收尾，实际 S 测量与临时部署仍未验收；后继离线恢复正确性126项 pure与新角色88项 pure分开保留；[父仍存活、mutex缺失的单次自然证明](../reports/rust-hardening-d-missing-mutex-proof.md)已获有限验收：callback实际 created / security verified，父 handle已关闭且原服务同实例，20:07:20独立只读核验任务 / 12类资源零。只证明该角色，不证明 killed-parent / 候选转换或 S可用性；其后[PS5启动与progress失败 checkpoint](../reports/rust-hardening-d-service-runtime-ps5.md)保留首次无桥启动失败 / 原异常unknown；显式PS5前检后新运行已启动，但首proof观察在progress line22失败，候选复制 / UI / helper / corpus未触达。21:08:56独立清理只接受安全收尾，不升级匹配安全proof为完整自然计时验收；一次12写 / 136读离线矩阵未复现。其后[mutex rights与1175 checkpoint](../reports/rust-hardening-d-mutex-rights-progress.md)保留3465 callback读取拒绝及21:48:53独立安全闭合；一次Local机制对照支持一行requested-rights纠正，8C实际现存Global / SYSTEM strict读取与自然callback通过，但progress_publish / 1175使case仍失败，candidate / UI / helper / corpus未触达。22:15:33独立全基线 / 任务资源零只接受安全与有限callback角色，observer未实采。其后[实际服务 guard 总长 checkpoint](../reports/rust-hardening-d-service-guard-spans.md)在新逻辑发布合同下完成首自然 proof、candidate ready、真实 F1 Promises观察与唯一两请求均 Ok；关闭确认超窗使整个 case仍失败。第二自然回调经 SCM fallback恢复04D新实例，23:14:49独立全基线 / task与12类资源零仅接受安全收尾。显式 ArchiveFinal采证及独立算术确认两行 guard total约523 / 528ms、known SYSTEM上下文；native leaf未测，不能用两次Ok洗原78 / 后2次Timeout。现场1175观察0，未覆盖恢复分支。随后[batch1024有限比较与恢复256](../reports/rust-hardening-d-enum-batch-comparison.md)完成正常有限S流程：两次自然SYS proof、parent停止候选并恢复04D新实例、00:12:15独立全基线/任务及12类资源零；一次已记录1175在新逻辑发布合同下resolved。ObservedFinal两role guard total约516/539ms，均未达各自20%降低门槛，性能候选不接受，源码恢复256且不重测筛绿。有限S流程与新合同单分支事实不替代原并发可用性失败；不加预算/cache/执行模型或新benchmark。其后[schema2窗口未获Root观察 checkpoint](../reports/rust-hardening-d-schema2-window-unobserved.md)记录PR80及离线gate后候选实际ready2有效，但Sky未返回Nextfo窗口、未发OBSERVED、没有helper / leaf样本，首错hint_deadline / await_root_ui；原因未知。首自然SYS proof成功，第二safeRecovered但SCMfallback / success=false；parent cleanup_failed及secondary保留。02:01:42独立RetireIfSafe全基线 / 任务资源零仅接受安全收尾，system_changes=true仅精确退役；没有observer或leaf算术调用。一次自然1175在93.747ms再发起 / attempt2 resolved，仅新合同有限分支，不洗本次失败或原78+2timeouts。本checkpoint不启动后继实现 / 现场；后继仍走既有主审 / 恢复 / 当场授权门槛。默认测试仍不开窗，D 其他 gate 不变。

M3 / M4 / M5 的本轮核心实机项目、首次运行已有服务路径、服务未安装时的 UI 提权安装链路及常规窗口布局已经通过，证据见 [K93 验收记录](../reports/k93-live-2026-11-28.md)。这些项目保留为回归基线，不重新列为待开发功能。

当前需要解决的事项：

- UI 运行时出现过独立 CLI 管道检查失败，UI 关闭后复核成功；原因未确定。
- 服务管道是单实例，客户端直接打开管道；UI 已在每次请求后释放连接。不能把这次失败直接认定为连接泄漏或服务并发缺陷。
- 连接失败只能得到较粗的结果，现场排障仍依赖临时脚本。
- `flow.rs` 已有状态逻辑和 fake，`Prepared` 已包含首跳、网卡、LAN 与固定后的链。后续扩展从这些代码开始。
- 协议 v2 已有请求 ID，但没有跨连接请求去重保证；请求和响应使用严格字段检查。
- M6 仍有独立断开观察、订阅失败及长列表布局等补验项。

### 持续约束

- 只用 Rust；本计划不换内核、不增加连接协议、不扩大 UDP / IPv6 策略，也不调整两跳的实验性质和默认关闭设置。
- 阻断建立后，失败、超时、换网、清理错误和服务停止均不得隐式解除。解锁权限和原有确认流程保持不变。
- 不新增 WFP 网络例外。订阅仍走 WinHTTP NO_PROXY；已阻断且无会话时仍拒绝拉取。出口探测仍只在会话建立且守卫阻断时执行。
- 真实节点信息、真实出口地址、订阅 URL、密钥和 UUID 不入库。日志及诊断回复不包含地址、节点名、SNI、检查地址及其主机名；诊断采用固定枚举、布尔值和必要的计数。测试沿用合成 fixtures，涉及出口展示时使用 `<EGRESS>`；出口卡仍只显示结果与可选国家码。
- 不操作 Clash Verge，不使用其端口。规格正文保持原样；2026-12-01 pidan 决定的加速质量分档除外，见[质量分档设计](../design/front-quality-ranking.md)；确有实现偏差时记录在既有偏差章节。
- 默认不增加第三方依赖。需要新增时先审查具体版本、features 和传递依赖；许可证不兼容则停止该项并报告。GPL 项目只参考行为和设计，不拷贝代码。
- 本计划不含历史改写、安装包分发、自动节点切换或自动重连产品策略。

## PR 顺序与交付

每个 PR 从当时最新 main 开分支，以 main 为合并目标。先完成依赖项，再开始下一阶段。

| 批次 | PR | 主题 | 依赖 | 交付与验收重点 |
| --- | --- | --- | --- | --- |
| 第一批 | A | 管道失败定位与最小修复 | 当前基线 | 明确失败阶段；有限等待；避免重复执行控制命令 |
| 第一批 | B | 安全的分层诊断 | A | 被动诊断快照、固定错误分类、v2 兼容验证 |
| 第一批 | C | 可重放的故障模拟 | A、B | 注入时钟与事件序列，验证阻断及恢复不变量 |
| 第一批 | D | M6 与并发实机补验 | A–C | 独立断开、解除层、订阅与布局、并发请求及最终清理 |
| 第二批 | E | 统一协议能力表 | D | 分类和配置生成共享判断，保持当前支持范围与节点引用稳定 |
| 第二批 | F | 统一连接计划 | E | clash 配置、首跳守卫和旁路路由使用同一份已验证输入 |

第一批粗估 7–12 个开发日，第二批 3–5 个开发日，不含操作员排期及外部许可处理。如果 A 证实需要调整服务执行模型，另拆一个 PR，增量粗估 2–4 日，不将大范围重构塞入最小修复。A 结束时预排 D 的操作员窗口，C 通过后确认；没有现场窗口不记作实机通过。E、F 可提前做只读设计，实施和验收仍按依赖顺序推进。

### 阶段交付与暂停条件

以下阶段均以 main 为合并目标，代码 PR 均须通过后文统一检查及 Windows / Ubuntu CI。每阶段交付一条可追踪记录，包含分支、提交、PR、测试结果、未覆盖项和下一步；尚未创建的 PR 不预填编号。

| 阶段 | 验收来源与交付物 | 定向验证命令或入口 | 暂停条件 |
| --- | --- | --- | --- |
| A | K93 管道失败记录；故障阶段分类、最小修复、停止取消及并发基线记录 | `cargo test -p nextfo-service -p nextfo-ui --lib`；随机管道的显式隔离测试入口 | 涉及执行模型调整则拆 PR；无复现和缺陷证据则不扩大重构 |
| B | A 定位结果及既有隐私 / v2 契约；诊断模型、专用报文、兼容矩阵 | `cargo test -p nextfo-service -p nextfo-session -p nextfo-ui --lib`；`cargo test -p nextfo-cli --bins`；旧版解码 fixtures | 无法保留严格 v2 兼容则先单列协议设计 |
| C | B 的代次模型及本节不变量；虚拟时钟、固定故障序列和重放记录 | `cargo test -p nextfo-session -p nextfo-service --lib`；固定种子重放入口 | 发现隐式解除、旧事件串代或恢复误报，必须修复后才能进入 D |
| D | UI 规格、A–C 验收项；脱敏实机报告及清理证据 | 人工授权后的独立实机入口；不纳入默认 cargo test | 无当场同意、恢复任务未验证或清理失败时停止新增测试，优先安全恢复；未覆盖不记通过 |
| E | 现有能力分类及 front_ref 契约；共享能力表与黄金 fixtures | `cargo test -p nextfo-core -p nextfo-session -p nextfo-dataplane --lib` | 支持范围、列表或引用语义变化需先给出独立兼容方案 |
| F | E 能力表、现有 Prepared 与 M4 策略；连接计划、失效校验及派生一致性证据 | `cargo test -p nextfo-session -p nextfo-dataplane -p nextfo-guard --lib`；钉版 sidecar 离线解析入口 | 首跳 / 网卡输入不一致、计划失效或 fail-closed 回归未通过，不进入实机验收 |

定向命令只覆盖受影响库；CLI 二进制测试仍按统一检查执行，不因表内命令省略。新增隔离和重放入口在对应 PR 明确名称、参数及输出，不把尚未实现的入口当成可运行命令。D 的报告 PR 同样保持现有 CI 门槛，CI 不能替代实机证据。

计划文档完成标准已满足：两份意见逐项有去向，阶段范围、依赖、交付物、验证、合并目标和暂停条件齐全，文档链接及空白检查通过。计划完成不等于 A–F 完成。

### 执行状态

| 阶段 | 状态 | 下一步 |
| --- | --- | --- |
| P：计划入库 | accepted | [#28](https://github.com/oops11111/nextfo/pull/28) 已合并为 `4acf0be`；[CI 46144036057](https://github.com/oops11111/nextfo/actions/runs/46144036057) 双绿 |
| A：管道定位与最小修复 | accepted | 主代理依据 [A 逐项盘点与 100 严格区间](../reports/rust-hardening-a-overlap.md)、[#40](https://github.com/oops11111/nextfo/pull/40) 与 [CI 46159885662](https://github.com/oops11111/nextfo/actions/runs/46159885662) 双绿验收开发 / 隔离 gate；main `dba7050`，D 现场不在此 accepted 范围 |
| B：安全诊断 | accepted | #41–#45 已合并；主代理据最终 diff / 测试 / 双 CI 验收开发 gate，main `62eb26d`；D 真实项不在此 accepted 范围 |
| C：故障模拟 | accepted | 主代理验收 C1 + C2 开发 gate；#48 final `b844b8f` / run `46173977021` 双绿合并为 `9e05a8a`；HTTP 生成未命中边界保留，见 [固定场景记录](../reports/rust-hardening-c1.md) / [重放记录](../reports/rust-hardening-c2.md) |
| D：M6 实机补验 | pending | #53 / #54 双绿合并；M3 / M4、M5a、M5b1 有限组及独立清理通过，UI 局部真窗 / 部署通过；[服务与 UI checkpoint](../reports/rust-hardening-d-service-checkpoint.md) 保留工具失败 / fallback 与未覆盖项，M5b2 正常停启有限组及独立清理已通过；U1 局部连接观察不替代断开 gate，timer 已介入且 route hash 差异未定位，整体未通过；初始实验标记 #56 开发 / 有限真窗已通过；U1b-v2 Status exit 1 的原失败保留；v3 救援前完整快照与 08:46:04 独立核验通过，仅接受有限 UI–服务断开 / 恢复组；40 次只读调用零失败 / 零复核不替代真实并发或复核路径；真实定时救援 UI-only 部署及独立核验有限通过，当前安装 F1 / 实际 b8 来源；实际并发 strict / certified 100 但 78 ReadTimeout，可用性未验收；后续六次分段诊断 Open / Hello 各 6 Ok、Status 4 Ok / 2 ReadTimeout，仅测量与 15:27:22 安全收尾通过，根因未知；单次 Medium native enum_create access_denied，仅失败测量与安全收尾完整，枚举成本未知；S 离线入口 #71 已合并，首次准备注册前失败；后继首 proof 通过但候选 ready 后 UI ACK失败、无 corpus、父终态丢失及第二自然恢复失败，手动恢复 / 退役 / 独立检查仅接受安全收尾；父仍存活 / 缺失mutex单次自然回调有限组及20:07:20独立清理已通过，不替代 killed-parent / 候选转换 / S测量；后继显式PS5启动前检已过，但首proof观察progress失败，候选 / UI / helper / corpus未触达，21:08:56独立安全收尾已接受；后继mutex rights纠正使现存Global/System callback有限路径通过，但1175发布失败、无candidate/corpus；22:15:33独立安全收尾接受，S仍失败，完整 UI / 网络变化等未替代，睡眠硬件未覆盖，E / F 仍等待 D |
| E：能力表 | pending | D 验收后实施 |
| F：连接计划 | pending | E 验收后实施 |
| 独立功能：加速质量分档（不并入 A–F） | L1 文档更新，未实现 | [设计](../design/front-quality-ranking.md)的 L1–L3 离线部分可与 D 并行；本次仅 L1，L2 仍不接解码；N1–N4 原生测量与实机须在 D + P0 通过后另获授权，不成为原 D 的新增验收门槛 |

状态按阶段证据更新；CI 运行中、缺少现场窗口或未覆盖的验收项均不能记为完成。

## A 管道失败定位与最小修复

**依据与入口：** K93 验收记录中的并行管道失败；`nextfo-service/src/client.rs`、`windows/pipe.rs`、`windows/service.rs`、`server.rs`，以及 `nextfo-ui/src/backend.rs`。

本阶段继续拆小：A1 只改客户端传输、错误分类及 CLI / UI 消费，已合并；A2a 处理服务端管道停止取消、真实 join 和隔离并发基线；A2b 处理已确认的长业务 / helper 等待边界，必要的执行模型调整单独论证，不默认重构串行核心。A2a 不宣称长业务已取消或整个停止有硬期限。隔离验收不替代 D；A 未全部验收前不开始 B。证据见 [A1 客户端记录](../reports/rust-hardening-a1.md) 和 [A2a 管道停止记录](../reports/rust-hardening-a2a.md)。

A2b1 已修 DNS 写入结果未知时的恢复标记、成功步骤清除 / 失败步骤保留及精确路由所有权，见 [A2b1 恢复记录](../reports/rust-hardening-a2b1.md)。A2b2 留存已建立会话在失败清理后的 Running / steps / pins，通过原有显式 Retry 授权后先真实清理、成功才重新连接；状态展示仍为无可用会话及既有阻断原因，不增加 v2 字段，见 [A2b2 记录](../reports/rust-hardening-a2b2.md)。A2b3 将 start 失败的局部 owner 在副作用前登记并通过有类型错误留存，见 [A2b3 记录](../reports/rust-hardening-a2b3.md)。留存范围限本服务实例，不引入持久恢复 journal；有界 helper、子进程树回收、可取消解析和 HTTP 总预算继续按依赖拆 PR，保留串行核心。helper 超时不能先于安全补偿上线。A2b4a 接入 helper 单次 / aggregate 预算及 Stop 取消、独立恢复预算，见 [A2b4a 记录](../reports/rust-hardening-a2b4a.md)；异常 OS 无法确认子树退出时保留原栈并等待，不谎报已停止。A2b4b1 实现可取消 WinSock 解析、两种 CLI 启动 scope 及共同 probe scope，见 [A2b4b1 记录](../reports/rust-hardening-a2b4b1.md)。A2b4b2 实现 readiness / sidecar wait 及最终 Drop 固定错误报告，见 [A2b4b2 记录](../reports/rust-hardening-a2b4b2.md)。SCM 最终销毁顺序通过单独窄 PR 修复，见 [SCM 顺序记录](../reports/rust-hardening-scm-final-drop.md)；这是 A 必要验收项，需其 CI / 主审通过后才能确认发布 Stopped 前已完成最终 core / Child 销毁，不能提前验收整个停止路径。A2b4c 实现 WinHTTP 进行中取消 / 整体预算及 close-callback 生命周期，见 [A2b4c 记录](../reports/rust-hardening-a2b4c.md)。A 仍须主代理核对验收证据；现有隔离 fixture 新增每轮 connect_named 前至 hello / status 回复或失败返回后的实际调用区间测量，本机固定参数达成 100/100 严格交集，见 [实际区间与 A 盘点](../reports/rust-hardening-a-overlap.md)。该证据不将 barrier 等待计入窗口，也不等于服务端并行、真实 UI 或长期稳定性；D 已按同参数采集真实 F1 UI / CLI-helper 时间窗口，100 组严格交集达标但 78 次 ReadTimeout，可用性仍未验收，见[真实并发记录](../reports/rust-hardening-d-real-overlap.md)。管道 OVERLAPPED raw-owned 存储及异步字节数契约单独修复，见 [管道存储记录](../reports/rust-hardening-pipe-overlapped.md)；不将 DNS fake 测试当成这些模块的安全证明。

先在 fake transport 中复现连接、hello、请求写入、回复读取、EOF 和超时；原生管道验证使用独立测试入口，默认测试不接触已安装服务。实机只读检查覆盖 UI 轮询与 CLI 同时发起状态请求的情形。

同时复核既有管道安全边界：受保护 DACL 只给 SYSTEM、Administrators 完全访问，交互用户仅有读取和写入数据权限；拒绝远程客户端、禁止交互用户创建服务实例，按连接模拟客户端并检查身份及提权。现有实现已具备这些机制，本阶段确认创建参数、身份还原和各控制命令授权链路，没有证据不扩大权限。原生测试使用随机唯一管道名，禁止连接生产管道。

最小修复优先处理管道打开时的忙状态与有限等待，区分忙、不可达、协议错误和请求结果未知。等待预算集中配置，状态请求初始目标为两秒内返回结果或明确的忙 / 不可达；实施时用实际基线校准。

控制请求尚未发送时，可以有限重试打开连接。请求已经开始写入或已发送而回复丢失时，不自动重放 connect、retry、disconnect、unlock、导入或订阅更新；应报告结果未知，再查询状态。现有请求 ID 不能作为跨连接去重依据。

结果未知时固定提示：「操作结果尚未确认。正在重新读取守卫状态，请勿重复操作。」只读复查暂定最多三次、总计六秒，每次受两秒预算约束；到期提示「暂时无法确认当前保护状态，请重试读取状态」，提供重新读取和原有紧急解除入口。成功读取状态也不能证明先前命令已完成、未执行或不会稍后执行，不据此自动补发。保留现有四态，旧状态附加未确认提示，不冒充当前保护证据。

复核 UI 当前一秒轮询及请求后的连接释放。争用时只对只读轮询采用一、二、四秒退避，上限四秒；控制命令不跟随轮询重放。上述预算为待基线校准的初值，A 交付时记录最终值和依据。

如果根因涉及长操作占有服务核心，单独设计短锁、命令串行执行与状态读取的最小调整。缓存状态须标明是否仍可确认；授权、出口探测和解除决策不能仅依赖缓存的已保护状态。服务停止处理不能被无期限等待读写拖住。

无论是否复现历史争用，都检查服务停止时如何取消阻塞的 accept、读写及等待。用不发送完整报文的隔离客户端验证停止有界完成；若需要可取消 I/O 或调整执行模型，单列最小修复，不以增加超时时间掩盖不可取消操作。

**验收：**

- 假传输覆盖上述阶段及回复 ID 不匹配；失败定位不暴露路径或请求内容。
- 接收方已执行请求、发送方未收到回复的场景中，控制操作执行次数仍为一次。
- UI 与 CLI 交错请求不永久排队；忙提示不成为第五个常驻状态，也不触发自动解锁。
- 并发基线固定为两个 CLI 只读工作者，各发 100 次请求、请求完成后间隔 100 毫秒，同时保留 UI 一秒轮询；以同步屏障和计数确认至少 100 组请求发生重叠。记录正常响应、明确忙、不可达、超时及耗时分布，未分类错误为零。隔离测试先跑，D 用同一参数复核；不能形成重叠时报告覆盖不足。该规模不作为长时间稳定性证明。

**边界：** 如果没有稳定复现，也没有可证实的缺陷，就交付定位结果和回归覆盖，不为一次历史失败改造整个服务。

## B 安全的分层诊断

**入口：** `nextfo-session`、`nextfo-dataplane`、`nextfo-service` 的协议和会话层，以及 CLI / UI 的现有检查入口。

建议记录以下信息：服务可达性、守卫状态、子进程状态、TUN 就绪条件、DNS 是否完成设置、最后失败阶段与固定错误类别。网卡、地址和路由只在服务内部核对，回复只给出结果。首跳已固定不等于握手成功；无法观测的 TLS、DNS 或出口结果明确表示未检查或未知。

默认诊断只读、不联网、不改变系统。主动联网检查沿用现有 `check` 的受保护会话门槛和出口文件中的检查目标，不增加第三方探测地址。健康结果必须与当前会话关联，不能把旧会话成功当成当前状态。

会话代次在 B 引入，C 直接复用：内部以服务实例和递增会话代次关联事件，每次新连接尝试、结束及服务重启使旧结果失效。快照检查采集前后的代次；跨代次结果丢弃或标记过期。专用诊断响应可包含代次与新鲜度，旧 `status` / `check` 响应不加字段。代次不是操作完成证明，也不是授权依据。

优先采用新的可选 `diagnose` 请求与专用响应，保持协议 v2。旧客户端不会主动收到新响应。不得直接往严格检查字段的旧 `status` / `check` 响应中塞入新字段。实作前验证旧服务面对未知请求会明确拒绝、断开还是不回复；只有可识别的兼容性结果才提示不支持。EOF、超时和一般协议错误不能直接解释为旧服务不支持，应提示「诊断不可用，兼容性未确认」，再用新连接执行既有 hello / status。兼容矩阵覆盖新客户端与旧服务、旧客户端与新服务及异常报文；需要破坏兼容时先单列设计，不悄然升级协议。

**验收：**

- 拒绝无会话、未阻断情况下的主动检查；被动诊断在任意状态可调用。
- 只有 SOCKS 监听、只有 LUID、缺少地址或一条路由时，不报告完整 TUN 就绪。
- 服务端诊断输出、CLI、UI、Debug 和审计的隐私测试均不出现敏感输入；错误来自固定类别，不转发 OS 或 sidecar 原文。
- 保留现有审计边界；新增审计只记操作 / 结果枚举和必要数量。UI 使用次级诊断视图，不改变四态和出口卡契约。
- 新旧 v2 请求及响应兼容用例通过；诊断不改变 WFP 对象集合。
- TODO：显式 Unlock 后 guard clean 且 cleanup pending 时，仍诚实显示 Unprotected；通过专用 diagnose 的只读元数据及次级显式恢复入口闭环。旧 status / check 字段及四态不变，不将其谎报为 Blocked；恢复沿用 Disconnect / Retry 完整授权，不自动连接或解除。

### B 阶段拆分（先 Plan 后逐 PR）

| 子阶段 | 依赖 / 范围 / 交付物 | 测试与验收 | 停止条件 |
| --- | --- | --- | --- |
| B1a（已合并 #41） | A accepted；typed Diagnose/Diagnosed、CNG 实例、代次 / freshness、backend contract、legacy fixture；见 [B1a 记录](../reports/rust-hardening-b1a.md) | fake 代次 / 权限 / 溢出 / 隐私；最小冻结旧 v2 decoder；原 status/check wire 不变，缺生产观测必须 Unknown | 需要改旧 wire、猜底层错误或放宽授权则先报告；不称 B1 完成 |
| B1b（已合并 #42） | B1a 已 pin 合并 `6cafe92`；ServiceSession → WindowsHost → WindowsTunSteps → sidecar 真实 passive getter，保留失败 owner | 当前 Child 退出只清旧证据 / 标 pending，绝不 restore / 重连 / 改 WFP；recorded setup 不能当实时健康；无 identity 时另证内部 owner-generation 关联 | 未能验证观测归属则 Unknown；旧事件不得改变新会话 |
| B2（已合并 #43） | B1a + B1b 双绿；CLI 专用诊断与新连接 fallback | 明确 Unsupported 才称不支持；BadRequest / EOF / 超时等均兼容性未确认；固定文本不暴露 payload | 破坏 v2 兼容、需要控制重放则停 |
| B3a（已合并 #44） | B1/B2 双绿；后台诊断、UI ticket / stamp 出口关联，见 [B3a 记录](../reports/rust-hardening-b3a.md) | Check 前后完整门槛与相同 stamp；旧 ticket / 未知证据不恢复国家码；恢复仍 status-only；数据工作显式结束为 Unconfirmed | 不改变服务 probe 门槛，不绘制面板 / 清理按钮 |
| B3b（已合并 #45） | B3a `aa99499` 修复后双绿合并 `6a2bd19`；次级诊断面板、Unprotected + fresh pending 显式清理入口 | 四态 / 出口卡不变；独立确认明确可能按原策略解除，fresh-click Diagnose 后只原 Disconnect；无 TTL / 权限豁免 / 自动连接；见 [B3b 记录](../reports/rust-hardening-b3b.md)，布局真机留 D | 改方向、新产品状态或放宽权限则停 |

每 PR 独立执行 fmt / clippy / 相关测试，主代理审 diff、pin head 且 CI 双绿才合并。B1a 的生产 backend 缺失观测保持 Unknown；B1b 增加内部 epoch / owner 关联的真实被动 getter，见 [B1b 记录](../reports/rust-hardening-b1b.md)。B1a 首轮端口测试失败，同 head 一次 rerun 双绿后合并，未确认根因，D 真实端口项保留；B1b 已 pin 合并 `5dbc8b4`，B2 见 [CLI 诊断记录](../reports/rust-hardening-b2.md)，总预算四秒且最多一次新连接 fallback；B2 已 pin `f983455` 双绿合并 `4c1e1a3`；B3a 已在夹具跨平台修复后双绿合并 `6a2bd19`；B3b head `c19e32b` 经 CI `46169527863` 双绿合并 `62eb26d`；主代理验收 B 开发 gate，D 仍 pending。

## C 可重放的故障模拟

执行拆分：C1 已通过 #47（head `93c3e200`，run `46172443216` 双绿，merge `dfaf1a1`）验收；C2 同 harness 固定 16×64 重放通过 #48（final `b844b8f`，run `46173977021` Windows `141068411070` / Ubuntu `141068411106` 双绿，merge `9e05a8a`）验收，主代理接受 C 开发 gate。C1 直接服务 Check 的两条固定失败已由 #46（head `e6c0416`、run `46171181445` 双绿）合并为 `46b78ff`，不得以 UI 前后诊断替代服务门槛。指定 stash（三 tracked 路径）已恢复并保留不 drop，平台 / production 入口见 [C1 矩阵](../reports/rust-hardening-c1.md)；C2 生成实测计数与未命中边界见 [C2 重放记录](../reports/rust-hardening-c2.md)。

**入口：** 扩展现有 `GuardOps`、`TunSteps`、FakeHost、假进程与假网络通知；状态测试优先放在 `nextfo-session` 和 `nextfo-service`。

将时间和外部事件作为输入，使用虚拟时钟推进，不通过真实 sleep、网卡或 WFP 验证状态逻辑。先实现固定场景和有限事件序列，再加入固定种子生成与失败序列重放。本阶段不自建数据面，不重写 WireGuard / TLS，也不引入大型模糊测试基础设施。

场景至少包含：TUN 晚出现、只就绪一部分、子进程在探测前后退出、DNS 设置失败、恢复失败、断开与换网交错、停止服务与连接完成交错、状态请求与控制请求交错，以及连续重连后的旧事件。

超时按注入的时钟计算，探测调用耗时计入预算，不能把探测次数当实际超时。复用 B 的会话代次，旧会话完成事件不得修改新会话。WFP 的事务失败、保留旧策略和资源释放进入故障场景；现有守卫封装保留。

WFP 事务只保证其自身对象的提交边界，不保证与路由、DNS 跨系统原子提交。明确注入「WFP 成功后路由失败」「路由成功后 DNS 失败」「恢复再次失败」，验证按实际完成步骤补偿、保留阻断，并报告具体失败阶段；不得将部分完成报告为连接成功。

**验收不变量：**

- phase 1 指连接流程先建立的阻断及首跳许可阶段，尚未授予完整 TUN 通行，具体策略沿用现有 M4 规格；该阶段成功后，失败路径不解除守卫，仅经原有权限与确认流程的显式解除可以放开。
- 同一逻辑控制请求不因客户端重试而重复执行；资源创建不重复。清理按已完成步骤记录保持幂等，未创建的资源不清理，失败的恢复步骤允许再次尝试，成功步骤不重复产生资源；恢复失败不能误报全部成功。
- 无会话 / 未保护时不产生主动出口探测，诊断查询不产生网络或系统变更。
- 失败可输出不含敏感数据的种子、事件枚举及预期 / 实际结果，并在 CI 重放。

模拟通过不能替代 Windows API、驱动和真实网络验收。

## D M6 与并发实机补验

最新有限接受、历史失败与剩余原六项的对应关系见 [D 验收证据索引](../reports/rust-hardening-d-acceptance-index.md)；只读100轮与当前服务控制 / Status有限组已接受，不改旧失败或整体D pending。

D 仍 pending。[usable TUN 预算调整](../reports/rust-hardening-d-usable-readiness-candidate.md) #53 及 [英文首次运行布局](../reports/rust-hardening-d-first-run-layout.md) #54 已双绿合并。M3 / M4、M5a 和 M5b1 的有限真机组及独立清理通过；UI 局部布局与仅 UI 部署通过，详见 [服务与 UI checkpoint](../reports/rust-hardening-d-service-checkpoint.md)。M5b2 正常停启有限组及独立清理已通过；其他实际组合、完整首次运行及硬件未覆盖项目保持各自验收门槛。

只在操作员当场同意、十分钟恢复任务注册且实际验证后进行安装或阻断测试；测试后必须解除、验证网络并清理任务和 Nextfo 残留对象。UI 断开观察前刷新已验证的恢复任务，记录时间，避免再次将定时救援与被测操作混淆。

**验收清单：**

- 独立验证 UI 的已保护 → 断开 → 已阻断，以及重连 / 重试、不同阻断原因和紧急解除确认层；默认焦点、复选框、提权接受 / 取消均与规格一致。
- 订阅成功、失败保留上次节点、已阻断无会话拒绝拉取、不透明引用过期拒绝；实机不擅自选择加速节点或建立实验两跳。
- 用隔离测试配置检查 150 节点、最长名称、长文件名、错误提示、中英文以及固定 380×520 中的主要操作；测试资料不得覆盖用户真实订阅。
- A 阶段的并发只读请求，以及状态读取穿插控制操作时的行为通过。
- 换网、睡眠唤醒、会话中停服务和重启后恢复守卫识别分组验收；无全局 IPv6 的机器只能记 N/A，不能用来证明 IPv6 泄漏项目通过。
- 各组结束后记录守卫、DNS、网络、服务、子进程、适配器和任务计数；机密仅留在既有受保护配置中。

交付脱敏验收报告，逐项记录通过、失败和未覆盖。布局确有缺陷时另开限定范围的 UI 修复 PR，不改规格原文。只有完成对应补验后，才更新 M6 收尾结论。

## E 统一协议能力表

**入口：** `nextfo-core/src/model.rs`、`nextfo-session/src/front.rs`、`nextfo-dataplane/src/clashrs_config.rs`，以及读取现有服务摘要的 UI。

将协议、角色、传输、TLS / Reality 和 UDP 策略的现有判断归为同一来源。订阅分类和配置生成都查询这套能力；UI 只使用服务给出的非敏感摘要。Hysteria2 落地仍只解析，当前支持的前置组合不扩大。

**验收：**

- 每个现有支持 / 拒绝组合都有明确结果；可解析不能被误当作可连接。
- 重构前后 fixtures 的可用节点集合、顺序、协议名称和生成配置保持等价。
- 不改变 `front_ref` 的存储副本摘要与可用列表下标方案，同一引用不能因重构指向另一节点。
- 增加黄金用例：同一存储副本引用稳定；刷新、增删或重排导致副本摘要变化时，旧引用被拒绝；新引用只对应预期节点。分类重构不得在同一副本下改变可用列表的下标含义。过期引用不能误选另一节点。
- 若发现旧分类与生成器不一致，单列修复及兼容策略；不借本次统一静默改变可用列表集合或排序。
- 无协议扩展、无新增网络动作、无新增依赖。

## F 统一连接计划

**入口：** 优先扩展现有 `Prepared` / `ChainConfig`，再接入守卫策略、旁路路由和 clash 配置生成。跨 crate 提取纯数据时避免依赖环，不大范围搬迁 crate。

连接前生成一份已验证的不可变计划，包含角色和首跳、固定后的目标、物理出口、LAN 例外、DNS 策略以及 TUN 参数。clash 的有效规则级接口绑定、WFP 首跳许可和旁路路由都从同一计划派生；敏感字段仅在内存及既有受保护会话配置中使用，不进入诊断、Debug 或审计。

计划绑定服务实例、会话及网络代次、配置和存储副本版本、选定物理出口身份。相关输入变化即失效；本轮不引入任意时间 TTL。网络变化时按现有策略重新检测，仅更新允许变化的部分，保留当前对首跳和 TUN 许可的约束。WFP 内部可用事务替换；跨路由和 DNS 仍按 C 的步骤补偿，不宣称整体原子性或彻底消除漂移。执行关键副作用前重新校验计划；失效时保持阻断、清理本轮已完成步骤并要求重新规划，不自动降级直连或切节点。

敏感字段不派生普通 Debug，增加脱敏 Debug 测试，减少不必要的 Clone 和明文副本。本轮不新增内存清零依赖，也不承诺普通 String 释放后已安全擦除；确需引入清零机制时另审具体依赖、覆盖范围及许可证。

**验收：**

- 单跳和两跳 fixtures 均证明配置拨号目标、守卫首跳和旁路路由来自相同输入；实际两跳仍单独授权验证。
- 网卡错配、无可用物理出口、不支持组合及过期计划在副作用前拒绝。
- 原有启动顺序、实验默认值和失败关闭场景不变，A–D 的回归套件继续通过。
- 使用钉版 sidecar 的离线 `-t` 检查生成配置；该检查不启动隧道、不访问真实节点。

## 统一检查与合并门槛

代码 PR 本地按影响范围运行测试，合并要求 Windows 和 Ubuntu CI 双绿。Windows 主检查为：

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --exclude nextfo-cli
cargo test -p nextfo-cli --bins
cargo build --workspace
```

K93 已安装服务时，本地排除会碰到真实管道的 CLI 集成测试。现有 CI 继续跑 workspace all-targets；新增默认测试只用 fake，不启动真实服务、连接、提权、修改 DNS 或 WFP。真实 sidecar 解析、隔离管道和实机连接分别保留显式入口，不混为一种测试通过。

每个 PR 说明触发条件、修复后的行为、验证和已知限制，合并时固定 head SHA。新失败在同一阶段定位，不绕过 CI；回退代码使用正常 revert，涉及持久化数据或协议变化时先说明回退边界，不改写已推送历史。

## 外部借鉴与发布依赖

| 来源 | 仅借鉴的机制 | 使用边界 |
| --- | --- | --- |
| [Firezone 故障模拟](https://www.firezone.dev/blog/finding-bugs-you-didnt-think-to-test-for) | 将状态与 I/O 分离、可重放场景 | 扩展现有 fake；不移植其整套数据面 |
| [Leaf 连接计划](https://github.com/eycorsican/leaf/blob/master/leaf/src/proxy/chain/outbound/plan.rs) | 拨号前计算各阶段输入 | 自行实现当前单跳 / 两跳所需的最小计划 |
| [Sockrocket](https://github.com/sockrockets/sockrocket) | 显式协议能力与支持边界 | 不照搬自动切换、回退或多出口产品策略 |
| [wfp-rs](https://github.com/mullvad/wfp-rs) | 类型、事务与资源管理的复核方式 | 本计划不增加该依赖，不替换现有守卫 |
| [Mullvad 客户端](https://github.com/mullvad/mullvadvpn-app) | 服务 / GUI / CLI 分层行为 | GPL 主仓只参考设计，不复制代码 |

安装包分发仍受 [M2 许可证审计](../m2-clash-rs-license.md) 的 `sock2proc` 授权缺口、Wintun DLL 分发授权及第三方声明要求约束；这不阻止 A–F 的本地开发，但未解除前不能将相关二进制对外分发。安装、升级、卸载、回滚、签名和干净系统验收另列打包计划。

编码代理负责收集版本、来源、授权证据及 notices 清单，并在 D 报告中更新缺口；pidan 决定需要授权协调或产品取舍的事项。截止门槛为首次包含相关组件的对外分发之前，未解决则停止该分发。受控内部交付的文件名和清单标记 `INTERNAL-AUDIT-ONLY`；标记不能替代授权，也不能作为公开发布的豁免。不上传授权未厘清的 sidecar / DLL 到对外发布产物。

## 两份审查意见的合并结论

两份意见均支持先做 A–D、再做 E–F。本版采纳安全边界、超时语义、兼容性验证和验收补充；审查报告中的批准措辞不视为本次实施或实机授权。

| 审查事项 | 合并处理 |
| --- | --- |
| 意见一 3.1；意见二：会话代次与过期状态 | 提前到 B，C 复用；仅新诊断响应承载，不修改旧响应 |
| 意见一 3.2、3.5：管道安全与停止取消 | A 核对既有 DACL、远程拒绝、身份及权限；停止有界检查必做 |
| 意见一 3.3、3.6、3.7、3.8：未知结果与争用 | 固定提示、有限只读复查、轮询退避、明确负载与随机隔离管道 |
| 意见一 3.4：旧服务兼容 | 实测未知请求行为，不将断开或超时冒充明确不支持 |
| 意见一 3.9；意见二：部分提交 | 区分请求不重放与幂等恢复；明确 phase 1；增加跨 WFP / 路由 / DNS 失败场景 |
| 意见一 3.10、3.11：计划与引用 | 定义失效条件、脱敏和内存边界，补引用黄金用例 |
| 意见二：跨连接命令序号与最后完成编号 | 延后为独立协议设计；单一编号不能解决正在执行、服务重启及多客户端归属问题。需要时完整定义身份、操作 ID、去重窗口和结果保留，再审严格 v2 兼容性；本批不加字段、不自动重放 |
| 两份意见：工期、现场窗口与授权缺口 | 调整估时、提前排现场窗口、明确审计责任和分发截止门槛 |
| 意见二：内部产物标识 | 接受受控交付标记，同时保留许可证分发阻断条件 |

## 执行与授权边界

用户已明确要求按本技能执行第二版计划，授权阶段实现、提交和开 PR；合并仍以主代理审查及全部必需 CI 通过为门槛。A–D 先行，E–F 保留为第二批，避免在现场验收未收齐前同时扩大重构面。

诊断默认被动，主动检查沿用现有门槛；能力表与连接计划按第二批单独推进。阶段实施授权不替代安装目录和实机阻断操作的当场授权，也不授权历史改写。凭据、真机或外部服务阻塞须记录证据和准确下一步，不扩大范围或跳过依赖。


最新[schema2独立晚观察案例](../reports/rust-hardening-d-schema2-window-unobserved.md)保留实际UI启动03:17:45、buffered cue03:20:13及晚到的真实Promise截图；不是无窗或及时验收。首错hint_deadline / await_root_ui、parent cleanup_failed与secondary safety_observe仍在，无OBSERVED / CLOSED、helper或native leaf样本。03:29:39独立精确安全退役全基线 / task与12类资源零，仅接受安全闭合；accepted_proofs=2不替代两个干净成功measurement proof。本checkpoint不启动后继现场；只读调度方案仍须主审，原60/120/2s与helper_done30s不变，D pending / E-F等待。


最新[实际服务native leaf有限采证](../reports/rust-hardening-d-native-leaf-live.md)在原60/120/2s与helper_done30s内取得真实Promise / 独立ACK、owned退出、两自然proof及04:06:35独立完整安全核验。测量有效但first_failure=send，A客户端Ok / B read timeout，functional=false；十stage中enum_create约506/500ms、各20batch/4897对象，仅有限成本证据，不推scope前间隔全为queue或timeout根因。默认batch256、actual build01a/E3与全部旧失败不变；D pending / E-F等待，后继方案仍须主审，不新增现场或服务变更。


最新[combined snapshot默认100轮有限采证](../reports/rust-hardening-d-combined-snapshot-live.md)使用clean main622默认fresh CLI / workspace真实Pipe UI，原100严格交集、200Ok及冷却经Root独立复核；前后真实Promise已观察，但CLOSED超原60s，hint_deadline、parent cleanup_failed与secondary保留，整个case仍失败。第二自然安全恢复使用SCM fallback且proof success=false；精确退役即时absence未确认与06:05:26独立只读全基线 / task及12资源零分列。安装F1未改，原78+2Timeout不洗；本checkpoint不启动复测或改变预算，D pending / E-F等待。


最新[combined snapshot只读100轮有限gate验收](../reports/rust-hardening-d-combined-snapshot-acceptance.md)在同一已审默认构建上仅更正Root关闭调度，真实前后Promise观察、显式双意图及真实exit后独立CLOSED在原60s内完成。唯一corpus严格 / certified100、200Ok、unknown / ambiguous0及冷却通过；本轮case measurement / coverage / availability / functional与两自然SYSTEM proof有效。06:44:53独立只读全基线、原04D恢复新实例、task / 12资源 / native及unknown零，system_changes=false。此前关闭超窗 / cleanup / 即时退役缺口与原78+2Timeout均保持原失败；本次只接受有限只读并发组，不代表完整UI、控制交错或整体D，D仍pending / E-F等待。


最新[真实UAC取消有限组](../reports/rust-hardening-d-uac-cancel-live.md)未验收：实际Guard / 单次Install / busy已观察，用户已明确更正为完全没点过UAC，人工No未发生，先前No陈述及操作员实际Yes推断撤回；用户进一步确认本机UAC已关闭，真实取消属环境未覆盖，须在开启UAC的环境实际验收，不改Windows设置或模拟No；RunAs父启动不证明人工Yes；后截图为安装未完成exit1而非Cancelled；operator No hint超原60s，原因unknown，无Cancelled / CLOSED。parent hint_deadline及cleanup_failed保留；第二自然callback仅安全恢复原04D，SCM fallback / success=false。08:41:47独立精确退役与全基线 / task及12资源零通过，system_changes=true仅本task退役；measurement / functional / two_natural_valid均false。只接受独立安全收尾与有限观察，不改已接受只读100gate或任何旧失败；D仍pending / E-F等待，关闭UAC或exit1不算取消通过，exit1具体native原因仍unknown；token前检仅源准备后停止，未运行。后继仍须主审与适当环境，不预授权设置修改、复测或产品 / 预算变更。


最新[blocked-no-session有限组](../reports/rust-hardening-d-blocked-no-session-live.md)以原04D持续Running、固定合成阻断及一次普通CLI Some非法sentinel取得typed BlockedNoSession / exit1，两个自然SYSTEM proof、正常及最终unlock与所有owner终态通过。10:16:38独立完整基线 / task及12资源零、system_changes=false已接受；原verifier因2048 reader工具缺陷留下functional / measurement=false，不改原收据。新增固定4096离线checker绑定全部公开记录 / 源 / 实际终态并复用原谓词，独立补充接受finite functional gate。首次纯fixture失败41与修正后58通过、一次1175的82.3407ms attempt2 resolved均按有限证据保留；None仍source-only，无fetch / store实测计数，不覆盖真实订阅I/O或控制交错。UAC关闭环境gap与所有旧失败不变，D pending / E-F等待；本checkpoint不启动后继现场或产品更改。


最新[原服务 / 新客户端有限控制交错](../reports/rust-hardening-d-control-interleave-live.md)使用原04D/425服务与实际f5c默认构建的新manual client，仅一次Status / acknowledged Unlock；两expected typed回复及严格0.4967668s客户端区间交集通过。11:47:53已在本次阻断后的直接救援或第二callback介入之前绑定Clean / Idle / 同服务实例快照；两自然SYSTEM proof与所有actor实际终态通过。11:59:24独立verify接受safety / measurement / functional，完整原hash / 配置 / DHCP / routes / 网络基线、task / 旧12资源及新worker matching / foreign / unknown全零，system_changes=false。仅接受finite original-service client interleave，不代表最新服务native / ReadSnapshot / UIcurrent或整体D；589 logical中1175为0不验证恢复分支，所有旧失败与UAC-off缺口不变。最新服务交错须另Plan与可逆部署当场门槛，本checkpoint不启动后继现场；D pending / E-F等待。

最新[当前默认服务控制交错失败](../reports/rust-hardening-d-current-service-interleave.md)使用实际cd58默认候选与f5c worker：两个typed Ok，但Status 0.5606191s、Unlock 0.5469015s无交集，Unlock起点晚于Status结束1.8696059s，interleave_not_accepted保留。首自然proof通过，第二仅SCM fallback安全恢复 / success=false；parent cleanup_failed、normal_unlock=false / final_unlock=true与任务未移除均不改。14:08:05独立verify精确安全退役并确认原04D新实例、完整原hash / 配置 / 网络基线、task / 旧12资源及新worker零；safety成功但measurement / functional / two_natural_valid均false。post-publicGO新增复核仅原因假设、无分段计时；所有旧失败及UAC-off缺口不变。本checkpoint不启动后继实现或现场，不改预算 / API / 产品方向，D pending / E-F等待。

最新[GO准入修正后的当前服务有限交错验收](../reports/rust-hardening-d-go-admission-live.md)保留实际candidate build cd58 / worker f5c / preparation f5deb分列，仅将完整服务及两worker校验前移到GO可见前同lease，预算和单pair门槛不变。最终纯run累计69、51文件hash同及独立436C前检通过；唯一实际Status 1.0505871s / Unlock 0.5548256s、严格交集0.5071034s，两typed Ok且owner真实退出。15:35:58候选救援前Clean / Idle快照、正常原04D恢复新实例、两自然success proof与全部actor终态通过；15:47:33独立B6E verify接受safety / measurement / functional，原hash / 配置 / 网络完整、task / 旧12资源 / 新worker零，system_changes=false。只接受有限当前默认服务client interleave，不证明旧延迟根因、性能提升、FIFO / server parallelism / UI currentness或整体D；旧3248失败及6129安全、原78+2Timeout、UAC-off缺口均不改。本checkpoint不启动后继实现或现场，D pending / E-F等待。

最新[UI bootstrap失败与完整入口离线校验](../reports/rust-hardening-d-ui-bootstrap-validation.md)保留071E host cc_ready_unknown / 未Start、无GUI或观察hint，parent观察超时及cleanup_failed；第二自然仅SCM fallback安全恢复 / success=false，00:41:20独立621E精确安全退役与原基线 / task及资源零通过，measurement / functional / twoNatural仍false。源码确认host缺phase、旧48全局phase和partial binding漏实际入口；fresh0E10仅补host依赖与两路径，完整实际producer→JSON→新旧host加载上下文→真实validator的单pure20及单prefix通过，76新旧输入同，RootFA5E仅接受准备门。旧48复用不计68新断言，旧失败不覆写；优化不减10min / 60s或自动ACK，不授权新现场，D pending / E-F等待 / UAC-off缺口保留。


最新[真实确认框与本机人工输入有限验收](../reports/rust-hardening-d-ui-confirmation-live.md)聚合保留0E10两次Unprotected但采集时序未知、7F聊天TIMEOUT及BE1D5本机TIMEOUT；不推缓存bug或覆写旧失败。R2仅两路径 / wrapper一字面量变化、其余22源 / 7资产同，复用已审pure而不累计新断言，launcher自身prefix先于启动。操作员在可见console本机按1，整体operator_report PASS / on_time与前后Blocking / 同实例 / 无救援干预门槛通过，不是Root逐帧观察；actual owned UI / host退出后自动drain、rescue及原04D新实例恢复，首次实际自然10min仍在测试前，正常闭合精确退役免第二自然等待，twoNatural=false如实。06:56:02独立A5C核验接受safety / functional / operator_report / first natural，原hash / 配置 / 网络、task与旧12及worker资源零、system_changes=false。仅接受focus / checkbox / Cancel有限组，不代表完整UIcurrentness / M6或整体D；UAC-off真实取消环境缺口及所有旧失败不变，D pending / E-F等待。本checkpoint不启动后继实现或现场。


最新[订阅失败保留状态的离线修复](../reports/rust-hardening-d-subscription-retention.md)保留两个先失败回归：URL第二项写失败已变更copy，以及ListFronts Failed隐式清选择。订阅专用Prepared / Committed journal与实际ConfigStore故障测试提供双值旧视图 / 提交验证 / 重启恢复，异常记录明确拒绝；UI读取错误保留列表及front_ref，仅成功新列表缺ref时清None。协议 / HTTPS / WFP与默认选择不变，未部署新服务或UI，不把temp文件 / fakeHTTP等同WinHTTP、生产ACL或D实机通过；旧失败、UAC-off缺口及D pending / E-F等待保留。

最新[固定HTTPS / TEMP订阅有限实测](../reports/rust-hardening-d-subscription-native-live.md)仅一次三GET，真实成功、HTTP200解析失败保留、None稳定刷新及旧ref拒绝通过，1 pass / 0 fail / TEMP清理；首自然恢复proof及正常精确退役通过，twoNatural=false。13:50:35独立最终安全复核通过；前检工具失败保留，不等同生产ACL / 实际pipe / UI或传输失败验收，D pending / E-F等待。

最新[03b workspace UI解除尝试](../reports/rust-hardening-d-ui-confirmation-live.md#2026-12-01workspace解除提交准备与未执行尝试)未打开确认层或Submit；仅guard setup及自动解除后的late capture，原Arm失败与callback routes_baseline=false保留。15:40独立guard / 网络 / 资源清洁、task零，但same_routes / full_original_baseline=false，非FullSafety PASS；原R2有限PASS不改，后继仅离线方法设计，D pending / E-F等待。

最新[e9c own-window确认解除Submit有限验收](../reports/rust-hardening-d-ui-confirmation-live.md#2026-12-01own-window确认解除submit有限验收)仅一次真实widget / worker / Pipe / 相邻CLI runas，1 pass / 0 fail，Root恢复后审阅四张viewport图并保留淡入帧限制；救援前Clean / Idle、fresh首自然proof、正常精确退役与22:16独立完整原基线通过，twoNatural=false。旧Arm / callback失败及未知路由差异原因不改，后验原3FA恢复不洗历史；仅接受有限Submit，真实UAC No / Retry / 重连 / 完整首次运行及整体D未因此通过，D pending / E-F等待。
