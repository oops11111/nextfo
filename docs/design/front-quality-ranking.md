# 加速前置节点质量排序 · 设计稿（已拍板）

状态：**设计已拍板（2026-12-01，pidan，全部按推荐），未实施**。决定见第 8.4 节；第 7 节的规格正文改写随第一个实施 PR 提交。实施分两段：先做纯离线部分，原生测量与实机验收排在 D 阶段之后。P0-1 的精确合成 Phase-C 用例已验收；P0-2 仍待实测。该状态不授权任何后继原生阶段。
基线：main `8fe0a33`（2026-12-01 17:42 Australia/Perth，UTC+8）。
占位符沿用 `docs/policy/m3-dns-ipv6-udp.md`：`<VPS>`（落地）、`<FRONT>`（前置）、`<EGRESS>`（出口地址）；订阅链接一律写作 `https://•••`。本文及后续 PR、日志、报告不得出现真实节点名、地址、端口、订阅 URL 或检查地址。

---

## 0. 现状与约束（读过的依据）

| 现状 | 依据 |
| --- | --- |
| 加速只是订阅单选列表，「没有延迟榜」；「延迟排行」列为不碰项；真实列表「不做搜索与排序」 | `docs/ui/sketch.md` 第 38、42、132 行 |
| `list_fronts` 只读、本地、任何状态可用；只回 `id`（`<revision>-<index>`）、`name`（≤48 字）、`protocol`，至多 150 条 | `docs/policy/m5-service.md`「Front list (M6 PR-c)」；`crates/nextfo-service/src/protocol.rs`（`Request::ListFronts`、`FrontEntry`、`MAX_FRONTS_LISTED`） |
| 两跳是实验功能、默认「不使用加速（直连 VPS）」；所选节点不在新列表时自动回到直连 | `docs/policy/m6-ui.md` 偏差 6、9 |
| WFP 守卫只放行 loopback、TUN、**被钉住的首跳**（单跳 = 落地，两跳 = 所选前置）、DHCP、当前网卡子网；其余全部阻断 | `docs/policy/m4-wfp.md`「Fail-closed rule set」 |
| 订阅拉取：WinHTTP `NO_PROXY`；已连接走隧道；守卫 clean 直连；已阻断无会话 → `blocked_no_session`，**不为拉取开任何 WFP 例外** | `docs/policy/m5-service.md`「Subscription update and egress probe (PR-e2)」；`crates/nextfo-service/src/core.rs`（`Request::UpdateSubscription` 分支） |
| 出口探测 `check {egress:true}` 只在「已连接 + guard: blocking」时发出，GET 出口文件的 `check_url`，只回枚举 + 国家码 | 同上「Egress probe」；`crates/nextfo-service/src/http.rs`（`classify_egress`） |
| 管道单实例、一次一个客户端、核心锁只在处理请求时持有；UI 轮询 `status` | `docs/policy/m5-service.md`「Pipe」「Update mechanism: polling」 |
| 协议 v2 所有类型 `deny_unknown_fields`；新增请求按「additive to v2，UI 与服务同发」处理 | `protocol.rs`；m5-service「Version 2」「Front list」 |
| sidecar 配置无 `external-controller`（测试断言其不存在），控制 SOCKS 在 `127.0.0.1:17890` 只用于就绪探测 | `crates/nextfo-dataplane/src/clashrs_config.rs`（`assert_common`）；`crates/nextfo-dataplane/src/lib.rs`（`Inbound`） |
| 持续约束：不新增 WFP 网络例外；不操作 Clash Verge、不用其端口；不做自动节点切换；不加第三方依赖（需先审） | `docs/plans/rust-core-hardening.md`「持续约束」第 28、30、32 行附近 |
| 管道请求权限：除解除类操作外，对交互用户开放 | `crates/nextfo-service/src/authz.rs`（`Op::is_privileged`） |

由此得出的硬边界：**测量永远不能成为阻断状态下的新出口**；也不能借 sidecar 控制 API 或 Clash Verge 端口完成。

---

## 1. 目标与非目标

### 1.1 「质量」的定义

**质量 = 经「该前置 → 自己的 VPS 落地」整条链路，到出口文件 `check_url` 的端到端表现**，由三项组成：

1. **可达性 / 失败率**：一轮内 N 次样本里成功（HTTP 状态 2xx/3xx，且收到首字节）的比例。
2. **端到端时延**：从发起请求到收到首字节的时间（TTFB，含前置握手、落地握手、到 `check_url` 的 TLS），取中位数。
3. **抖动**：同一轮样本的 p90 − p50（样本少时用 max − min）。

为什么不用「前置到公网的延迟」（机场客户端常见的 `generate_204` / ping 前置）：

- 用户实际流量永远是 client → 前置 → `<VPS>` → 公网。前置到 Google 快，不代表前置到 `<VPS>` 快；不同机场线路对特定 VPS 机房的回程差异往往大于前置本身的差异。
- ICMP ping / TCP 连前置端口只证明前置活着，测不到落地握手是否能过（例如前置对某些目标端口限速、阻断或劫持）。
- 测第三方目标（`generate_204`、测速站）会向第三方暴露「此用户在用此前置」，违反「不转第三方」（`sketch.md` §2.6 的检查原则）。
- 端到端测法与现有出口检查用的是同一目标（`check_url`），不引入新的外部方。

「不使用加速（直连 VPS）」作为一项同口径参与：client → `<VPS>` → `check_url`。

### 1.2 目标

- 在加速面板给每个可用前置（含「不使用加速」）一个**分档**和**相对排序**，帮助用户手动选择。
- 测量全程 fail-closed：任何状态下都不新增出口、不改 DNS、不碰 53 端口、不碰 Clash Verge（7897）。
- 管道只出枚举、分档、序号与计数；不出地址、不出原始毫秒数（已决定，见 4.4）。

### 1.3 非目标（仍然不做）

- 国旗、位置表述、「干净 / 住宅 IP」、流媒体解锁检测、IP 纯净度 / 风险分、带宽测速（下载大文件）。
- 测第三方目标（任何不在出口文件里的 URL）；`check_url` 缺失时**不**退回第三方。
- 自动节点切换、自动重连到「最优」节点（与 `rust-core-hardening.md` 持续约束一致）。
- 搜索、分组、收藏、规则列表。
- 在已阻断且无会话时测量（见 2.2）。
- 改变两跳「实验、默认关闭」的性质。

---

## 2. 测量方法

### 2.1 在哪测：服务侧（LocalSystem）+ 一次性的「探测 sidecar」

| 方案 | 结论 |
| --- | --- |
| A. clash-rs `external-controller` 的 delay test | **不用**。需要在 sidecar 配置里开一个控制 API（当前测试明确断言不存在），且 delay test 的目标是 URL 测试地址，语义是「经该代理访问某 URL」；开控制面等于新增本地攻击面，也与「不用其端口」的惯例冲突。 |
| B. 在当前会话 sidecar 里热切换前置测 | **不用**。会改动正在保护用户的数据面；与「不做热切换」一致。 |
| C. 服务侧另起**探测 sidecar**（同一钉版 clash-rs v0.10.12、同一受保护拷贝），配置为仅 loopback 入站、无 TUN、无 DNS、无 `external-controller`，链为 `<FRONT>` → `<VPS>`；服务用现有 WinHTTP 通过该 loopback 入站 GET `check_url` 计时 | **采用**。复用 `nextfo_session::front` 的选择规则、`clashrs_config` 的两跳渲染（`connect-via`）和 sidecar 钉版校验；测到的就是将来真正会用的那条链。 |
| D. 服务直接 TCP 连 `<FRONT>` 端口 | 只作为 C 不可用时的降级「可达性」信号，不参与时延分档（测不到落地）。 |

**P0 前置验证（P0-2 仍待实测；离线 PR 不受阻挡，后继原生步骤仍须另行授权）：**

1. **v0.10.12 HTTP 入站可用性**：WinHTTP 不支持 SOCKS 代理，只支持 HTTP 代理。探测 sidecar 需要 HTTP/mixed 入站，服务端以 `WINHTTP_ACCESS_TYPE_NAMED_PROXY` 只指向自身 loopback 端口。这是对「订阅走 WinHTTP NO_PROXY」惯例的**局部例外**（仅探测、不读系统 / 用户代理），已写入 m5-service 正文改写（7.3）。配置解析子门已有[有限通过](../reports/front-quality-p0-1-parser.md)；早期[合成环回运行失败](../reports/front-quality-p0-1-runtime-failure.md)记录了 `winhttp_send`、两跳及 TLS 完成计数为零、清理汇总未通过。后续 v10–v14 失败记录也保持历史原貌。实际生产 WinHTTP 路径现已由唯一的[v15 合成 Phase-C 用例](../reports/front-quality-p0-1-phase-c-v15-acceptance.md)验收：精确 DER 叶证书钉扎、固定响应、两跳 worker 完成及资源收尾均通过。此接受只适用于该审查绑定的合成环回候选，不覆盖真实节点/VPS、用户任意配置、P0-2 或发行。若其他候选/配置表现不同，须另行分析和授权，不能从这一用例推断普遍兼容。
2. **Clash Verge TUN / 系统代理截流检测**：未保护时若用户开着 Clash Verge 的 TUN 或系统级全局代理，探测流量可能被其截走（见 2.2）。须在实机上确认：用现有 netwatch 的物理网卡信息判断默认路由是否指向物理网卡，能否可靠识别这两种情况；识别不了时是否需要给探测 sidecar 绑定物理出口网卡（`interface-name`，v0.10.12 是否支持同样要验证）。检测只读，不读取或修改 Clash Verge 的配置、进程、端口或系统代理设置。

   已记录一次[脱敏当前状态快照](../reports/front-quality-p0-2-current-state.md)，仅含接口 / 默认路由索引及代理布尔值。它不能归因用户代理、不含受控 TUN-mode 样本，也不能证明检测可靠或决定接口绑定需求；**P0-2 尚未验收**。当前 netwatch 的适配器枚举 / 通知不等于该检测器，此记录不启动后续现场或 N1–N4。

并发链：每个前置一份独立 sidecar 进程最简单（原生阶段先这样做）；单进程多 listener 多链依赖 v0.10.12 的 `listeners` 能力，未验证前不采用。

### 2.2 各状态下能否测（关键安全点）

WFP 只放行被钉住的首跳。一个**未被选中**的前置在阻断状态下根本出不去——这是正确的，设计**不**改变它。

| 守卫 / 会话状态 | 可测范围 | 流量路径 | 说明 |
| --- | --- | --- | --- |
| `guard: clean`，无会话（未保护） | **全部前置 + 直连 VPS**（受预算限制） | 物理网卡直连 `<FRONT>` / `<VPS>` | 此时机器本来就没有 Nextfo 阻断，测量不比普通上网多暴露什么；目标只有前置、自己的 VPS 和 `check_url`。 |
| 已连接 + `guard: blocking`（已保护） | **只测当前路径**（当前前置或直连） | 走现有会话隧道，与 `check {egress:true}` 同门槛、同 WinHTTP 路径 | 其余前置显示「上次测量」并带陈旧标记，不在保护期间去拨未钉住的首跳。 |
| 已阻断（`blocking` / `partial`）且无会话，或 `guard: unreadable` | **不测**，拒绝 `blocked_no_session` | 无 | 与订阅拉取同规则；不开 WFP 例外。 |
| 正在连接 | **不测**；若有测量任务在跑，先终止 | — | 见下「与 connect 的互斥」。 |

**与 connect / retry / unlock / disconnect / 服务停止的互斥（必须实现，否则会泄漏）：**

- WFP 的 `ALE_AUTH_CONNECT` 只审批**新**连接。若探测 sidecar 在 clean 状态下建好的 TCP 流在 `connect` 安装阻断后仍存活，它就是一条绕过守卫的已建立连接。
- 因此：`connect` / `retry` 在调用 `nextfo_session::windows::prepare`（即装 WFP 之前）**必须**先取消测量任务、终止并等待所有探测 sidecar 进程退出（有界等待；超时则 `connect` 失败、保持原状态，不带病装阻断）。
- `disconnect` / 服务停止 / `unlock` 同样先取消任务；服务停止不得因等待探测而拖延 fail-closed 路径（取消是 best-effort + 进程 kill，阻断不受影响）。
- 测量期间 guard 状态被外部改变（例如 CLI `guard apply`）：每个样本开始前复核 `guard.status()`，一旦 `block_filters > 0` 且无会话，立即中止整轮，结果标 `aborted`。

**DNS 与 53 端口**：探测 sidecar 配置无 `dns` 段、无 `dns-hijack`、无 TUN；不监听 53；不改网卡 DNS。前置 / 落地主机名按现有 `hop.rs` 做法在服务里用系统解析器预解析（clean 状态下系统 DNS 本来可用）。已保护状态下当前路径样本走隧道，DNS 路径与现有 egress probe 相同。

**Clash Verge（7897）零干扰**：

- 探测 sidecar 只绑 `127.0.0.1`，端口由服务随机选（49152–65535，排除 7890–7899、17890 及当前会话占用端口），绑定前探测空闲，失败重选，不复用任何已知端口。
- WinHTTP 不读系统 / 用户代理（显式命名代理只指向自己的 loopback 端口）。
- 不读取、不修改 Clash Verge 的配置、进程或系统代理设置。
- 已知干扰：若用户在 clean 状态下开着 Clash Verge 的 TUN 或系统级全局代理，探测流量可能被其捕获，结果不代表真实路径。判断默认路由是否指向物理网卡；不是则整轮标 `path_not_direct`，UI 显示「当前网络经过其他代理，测量结果不可靠」，不给分档。检测方法与是否绑定出口网卡是 P0 前置验证第 2 项。

### 2.3 测什么目标

- **只测出口文件里的 `check_url`**（与 `check` 同一目标；`docs/policy/m5-service.md`「Egress probe」）。建议用户把 `check_url` 放在自己的 VPS 上；文档写明「测量会访问出口文件里的检查地址」。
- `check_url` 缺失：整个功能置灰，「出口文件没有检查地址，无法测量；不会改用第三方」（与 `sketch.md` §2.6 措辞一致）。
- 不读响应内容做出口判定（那是 `check` 的事），只要状态码与首字节时间；响应体最多读 4 KiB 即断开。

### 2.4 并发、超时、频率、预算（建议初值，常量集中在一处）

| 项 | 初值 | 理由 |
| --- | --- | --- |
| 每轮最多测前置数 | 24（+ 直连 VPS 1 项 + 当前所选必测） | 150 条全测太重；超出部分按「从未测 > 最陈旧」轮转，多轮覆盖 |
| 并发探测 sidecar | 4 | 控制本机与机场连接数 |
| 每节点样本数 | 3（间隔 300 ms） | 能算失败率与粗抖动 |
| sidecar 就绪超时 | 3 s | 超时记该节点 `start_failed` |
| 单样本超时 | 连接 3 s / 总 6 s | 与 WinHTTP 现有超时同量级但更紧 |
| 整轮硬上限 | 90 s | 超时取消剩余节点，已得结果保留 |
| 手动触发冷却 | 60 s | 防连点 |
| 结果有效期 | 30 min，之后标「过期」 | 网络环境变化快 |
| 网络变化 / 睡眠唤醒 | 已有结果全部标「过期」 | 复用 netwatch 事件 |

### 2.5 只手动触发（已决定）

- 只有加速面板一个「测量」按钮（已保护时为「测量当前路径」）；托盘不加。
- 不自动测：订阅更新成功后不测、连接成功后的自动检查不顺带记录时延、首次运行不测、没有后台周期测量（会在用户不知情时连接机场节点）。

---

## 3. 打分与排序

### 3.1 指标与合成分

对每个节点、每一轮（3 样本）：

- `ok_rate = 成功数 / 样本数`
- `rtt_p50 = 成功样本 TTFB 中位数`
- `jitter = 成功样本 max − min`（样本 ≥5 时改为 p90 − p50）

样本窗口：最近 **3 轮**（同一订阅 revision 内，且未过期），合并计算。

合成分（越小越好，仅在服务内部使用）：

```
score = rtt_p50 × (1 + 2 × (1 − ok_rate)) + 0.5 × jitter
```

### 3.2 分档（对外只出分档）

| 分档枚举 | 中文 | EN | 条件（建议初值） |
| --- | --- | --- | --- |
| `good` | 好 | Good | ok_rate = 100% 且 score ≤ 250 ms |
| `fair` | 一般 | Fair | ok_rate ≥ 67% 且 score ≤ 600 ms |
| `poor` | 差 | Poor | 其余有成功样本 |
| `failed` | 不可用 | Failed | 窗口内 0 成功 |
| `unmeasured` | 未测 | Not measured | 无样本 |
| `stale` | 过期 | Stale | 有结果但超过有效期 / 网络已变化（同时保留上次分档以灰色显示） |

阈值是相对粗的绝对档，防止用户把 40 ms 与 45 ms 的差别当意义。

### 3.3 失败节点处理

- `failed` 排到最后，仍可选（用户可能知道原因）；不隐藏，不自动删除。
- 失败原因只出固定枚举：`start_failed`（sidecar 未就绪）、`timeout`、`connect_failed`、`http_status`、`aborted`、`path_not_direct`。不出原始错误文本（与 `service_session::redact` 同原则）。
- 连续两轮 `failed` 的节点，下轮轮转优先级降到最低，节省预算。

### 3.4 稳定性（防抖动重排）

- 排序键：`(分档序, score)`；同档内 score 相差 < 20% 或样本 < 2 轮时视为相同，**保持订阅原顺序**。
- 只在一轮测量**完成**时重算一次排序，不随单样本实时跳动；测量中列表顺序冻结。
- 用户正在看的列表不因后台轮询自动重排：UI 收到新排序后显示「有新结果 · 重新排序」小字链接，点击才应用（N3 实现）。

### 3.5 「不使用加速」直连项

- 与前置同口径测量（client → `<VPS>` → `check_url`），给同样的分档。
- **始终置顶显示**（它是默认选项，`m6-ui.md` 偏差 6），不参与位置排序；但在它的行上显示分档，并在前置行旁给出与直连的对比：若某前置 score 不优于直连 ×0.8，则该前置不标「比直连快」。
- 不因为直连更好就替用户切回直连。

---

## 4. 协议 / 服务接口（协议 v2，增量）

### 4.1 原则

- 不改 `list_fronts` 的请求与回复：旧 UI + 新服务仍能用；新 UI + 旧服务对新请求收到 `bad_request`（未知请求类型），UI 隐藏排序功能、显示「守卫服务版本不支持测量」。
- 新增两个请求，均对交互用户开放（非 privileged，`authz::authorize` 不变）。
- 所有新类型 `deny_unknown_fields`；可选字段缺省时省略，与 PR-e2 / PR-c 同样「additive to v2」处理。

### 4.2 `measure_fronts`（启动，立即返回）

```text
{"v":2,"id":20,"request":{"type":"measure_fronts"}}
```

- 不在请求处理里同步测量（管道单实例，长请求会挡住紧急解除）。服务登记一个后台任务，**不持有核心锁**进行网络操作，立即回：

```text
{"v":2,"id":20,"result":{"type":"measure_started","revision":"0a1b2c3d4e5f","planned":25}}
```

- 拒绝（固定文本，不回显任何值）：
  - `blocked_no_session`（复用现有错误码）：已阻断且无会话 / guard 不可读。
  - `measure_busy`（新）：已有任务在跑或冷却未过。
  - `no_check_url`（新错误码；或回复内枚举，见实现时与现有 `EgressCheck::NoCheckUrl` 对齐）。
  - `failed`：无订阅副本（与 `list_fronts` 同文本）。
- 已保护时：只登记「当前路径」一项。

### 4.3 `front_quality`（只读，轮询）

```text
{"v":2,"id":21,"request":{"type":"front_quality"}}
```

```text
{"v":2,"id":21,"result":{"type":"front_quality",
  "revision":"0a1b2c3d4e5f",
  "job":"running",              // idle | running | done | aborted
  "path":"direct",              // direct | through_session | path_not_direct
  "done":7,"planned":25,
  "direct":{"tier":"good","age":"fresh","rounds":2},
  "fronts":[
    {"id":"0a1b2c3d4e5f-3","tier":"good","rank":1,"age":"fresh","rounds":2},
    {"id":"0a1b2c3d4e5f-0","tier":"failed","rank":9,"age":"fresh","rounds":1,"why":"timeout"},
    {"id":"0a1b2c3d4e5f-5","tier":"unmeasured"}
  ]}}
```

- `id` 就是 `list_fronts` 的不透明 id；`revision` 不一致时 UI 丢弃结果并重新 `list_fronts`（订阅变了，结果全部作废）。
- `tier`：3.2 的枚举；`rank`：1 起的序号（同档同分并列时同序号）；`age`：`fresh` / `stale`；`rounds`：0–3；`why`：3.3 的枚举，仅失败时出现。
- **不出**：地址、端口、主机名、`check_url`、节点名（UI 已从 `list_fronts` 拿到）、原始毫秒数、样本明细。
- 条目上限与 `MAX_FRONTS_LISTED`（150）一致；每条约 80 字节，150 条约 12 KiB，远低于 64 KiB 行上限。
- 结果只保存在服务内存（按 SID 分开），服务重启即清空；不写盘（已决定）。

### 4.4 不出原始延迟（已决定）

- 管道、UI、CLI 都**只出分档 + 序号**，不出毫秒数或样本明细。理由：①毫秒数诱导用户追逐无意义的小差别，正是 `sketch.md` 原先把「延迟排行」列为不碰项的原因；②分档足以选节点；③原始 RTT 组合起来是一种网络位置指纹，进日志 / 截图 / 报告后不易脱敏。
- 服务内部计算用的毫秒值只在内存中，不序列化、不进日志与审计。

### 4.5 审计与服务日志

- 审计 op：`measure_fronts`（结果 `measure_started {planned}` 或错误码）、`front_quality`（**不记**，纯读，量大；与 `status` 同）。
- 任务完成写一条审计：`measure_finished {measured, failed, aborted}`（计数）。
- 不写节点 id、节点名、分档明细、时延、地址。

---

## 5. UI（380×520 内）

### 5.1 加速面板（`crates/nextfo-ui/src/app.rs` 的 `accel_panel` / `front_radios`）

```
┌ ‹ 返回  加速（可选）───────────────────┐
│ 订阅 https://•••  节点数 24  最近更新 …  │
│ [输入框][更新订阅]                        │
│ 选择前置 [实验]                           │
│ 质量：经前置到你的 VPS 检查地址 · 分档估计   │
│ [测量]  ☐ 按质量排序   上次测量 17:32      │
│ ┌──────────────────────────────────┐ │
│ │ ◯ 不使用加速（直连 VPS）      ● 好   │ │
│ │ ◉ 节点 03 · vless           ● 好   │ │
│ │ ◯ 节点 07 · ss              ◐ 一般 │ │
│ │ ◯ 节点 11 · trojan          ○ 未测 │ │
│ │ ◯ 节点 02 · ss              ✕ 不可用│ │
│ └──────────────────────────────────┘ │
└──────────────────────────────────────┘
```

- **分档徽标，不显示毫秒数**：形状 + 文字（● 好 / ◐ 一般 / ◔ 差 / ✕ 不可用 / ○ 未测），不只靠颜色（延续四态色 + 形状编码原则）；颜色用现有调色板（青绿 / 钢蓝 / 赭红 / 石灰），不引入新色。
- **排序开关**「按质量排序」：默认**关**（订阅原顺序）；打开后按 rank 排，直连项始终第一行。开关状态存 `%LOCALAPPDATA%\Nextfo\ui\meta.txt`（新增 `sort_by_quality=0/1`，无地址）。
- **默认不自动选最优、不自动切换**。理由：①两跳仍是实验、默认直连，自动选会把用户悄悄推上实验路径；②测量只在未保护时进行，结果对保护期间的真实路径只是估计；③自动切换意味着改变首跳，等于改 WFP 钉住的首跳，必须走完整 connect 流程，不能静默发生；④`rust-core-hardening.md` 持续约束排除自动节点切换；⑤避免一次偶然的好样本把用户切到不稳定节点。
- 选中一个 `failed` 节点时，单选下方小字：「这个节点上次测量不可用，仍可尝试」。

### 5.2 状态文案

| 状态 | 显示 |
| --- | --- |
| 未保护，可测 | 「测量」可点 |
| 测量中 | 按钮变「测量中 7/25」并禁用；列表顺序冻结，已出结果的行逐个更新徽标 |
| 已保护 | 「测量」改为「测量当前路径」；其余行徽标灰显 +「上次」 |
| 已阻断（无会话） | 「测量」置灰，小字「已阻断时不测量；不会为测量放行网络」 |
| 无 `check_url` | 置灰，「出口文件没有检查地址，无法测量；不会改用第三方」 |
| 经其他代理 | 「当前网络经过其他代理，测量结果不可靠」，不显示分档 |
| 服务不支持 | 隐藏「测量」「按质量排序」，只保留原单选 |
| 结果过期 | 徽标灰显 +「过期」 |
| 订阅已更新 | 全部变「未测」 |

- 主窗不加任何质量信息（主窗保持一屏，`m6-ui.md` §7「不要并入」）；主窗加速行仍只显示「节点名 / 不使用」。
- 首次运行第 4 步**不**加测量（只手动测，且在面板里测；保持五步简洁）。

### 5.3 布局影响

- 新增两行（说明一行 + 「测量 / 排序 / 上次测量」一行），约 44 px；列表区 `max_height = available_height − 28` 会自动缩短，仍可滚动。须在 `native_layout_fixture` 的 380×520 / scale 1.25 视图里新增「24 节点 + 测量中」「150 节点 + 排序开」两个视图复核，不增加窗口高度。
- 每行右侧徽标固定宽约 64 px；节点名已截到 48 字，长名在 egui 中省略号截断，不换行。
- 暗任务栏只影响托盘；面板为浅色米纸底，徽标对比度按现有调色板核对。

---

## 6. 隐私与日志

- 仓库、PR、报告、fixtures、测试名、审计 / 安全日志中**不得**出现真实节点名、地址、端口、SNI、UUID、订阅 URL、`check_url` 及其主机名、真实出口地址；统一写 `<FRONT>`、`<VPS>`、`<EGRESS>`、`https://•••`。
- fixtures 只用 `example.com`、`203.0.113.0/24`、`2001:db8::/32`（`m5-service.md` 开头约定）。
- 探测 sidecar 的临时配置写在受保护会话目录同级的独立目录（SYSTEM + Administrators），用完删除；其 stdout/stderr 不落盘、不进日志（与会话 sidecar 相同）。
- 错误统一固定文本；`FetchError` 与 `redact` 规则覆盖探测路径（URL、主机、IP 形字符串一律不回显）。
- 实机报告只写分档分布与计数（例如「24 个中 good 5 / fair 9 / failed 3」），不写节点名和毫秒数。
- 新增测试断言：`front_quality` 回复序列化后不含任何 fixture 中的 server / port / host 字符串；审计行不含节点 id。

---

## 7. 需要改动的现有规则（已决定：直接改写正文）

pidan 决定直接改写 `sketch.md` / `m6-ui.md` / `m5-service.md` 正文，不只加偏差条目。`docs/policy/m6-ui.md` 第 40 行「上面的规格正文不改」与 `rust-core-hardening.md` 持续约束「规格正文保持原样」都是针对实现偏差的；本次是产品决策，正文改写随第一个实施 PR 提交，并在两处注明这是 2026-12-01 pidan 的决定。

### 7.1 `docs/ui/sketch.md`

第 38 行，现文：

> 加速（前置）可选，只能来自订阅链接：URL 输入（脱敏显示）、订阅名、节点数、最近更新、更新失败提示，以及一个单选列表（含「不使用加速」= 直连 VPS）。没有合并节点列表，没有延迟榜，没有分流规则。

改为：

> 加速（前置）可选，只能来自订阅链接：URL 输入（脱敏显示）、订阅名、节点数、最近更新、更新失败提示，以及一个单选列表（含「不使用加速」= 直连 VPS）。列表可按需显示**质量分档**（好 / 一般 / 差 / 不可用 / 未测），由用户手动「测量」，测的是经该前置到你自己 VPS 检查地址的端到端表现；不显示毫秒数，默认按订阅顺序，可手动开启「按质量排序」，从不自动选节点或切换。没有合并节点列表，没有分流规则。

第 42 行，现文中的「延迟排行」改为：

> ……解锁流媒体、**毫秒延迟排行与测速**、规则列表……

第 132 行，现文：

> 加速节点数 24、「已显示 4 个」只是示意，真实列表需要滚动，不做搜索与排序。

改为：

> 加速节点数 24、「已显示 4 个」只是示意，真实列表需要滚动；不做搜索。排序只有「按质量排序」一个开关，默认关闭（见设计稿 `docs/design/front-quality-ranking.md`）。

第 122 行自检第 6 项依据补充：「……与节点单选（含「不使用加速」，可选质量分档）」。

### 7.2 `docs/policy/m6-ui.md`

正文改写：

- 第 3 行「交付」中「独立的出口文件面板与加速订阅面板」后追加：「（加速面板含质量分档、『测量』按钮与『按质量排序』开关）」。
- 第 13 行「验收」中「加速只来自订阅」后追加：「、加速质量只出分档且默认不排序、不自动选节点」。
- 第 7 节「M6 必须并入」列表追加一条：

> - 加速面板质量分档（2026-12-01 pidan 决定）：「测量」只手动触发；只在未保护时测量全部候选，已保护时只测当前路径，已阻断且无会话时不测，不为测量新增 WFP 例外。只显示分档徽标（好 / 一般 / 差 / 不可用 / 未测 / 过期），不显示毫秒数；「按质量排序」默认关，「不使用加速（直连 VPS）」始终第一行；从不自动选节点或切换。主窗与首次运行不显示质量信息。

- 第 40 行「上面的规格正文不改，后续 PR 仍以它为准。」改为：「上面的规格正文除 2026-12-01 pidan 决定的加速质量分档外不改，后续 PR 仍以它为准。」

偏差章节同步（保持与正文一致，不承载新决定）：

- 偏差第 6 条末尾追加：「质量分档与排序见第 7 节；不改变默认选中直连与『实验』标签。」
- 偏差第 8 条「……和节点单选」后追加：「，以及质量分档徽标、『测量』按钮和『按质量排序』开关（第 7 节）」。
- 偏差第 9 条 `meta.txt` 键列表追加 `sort_by_quality`。

### 7.3 `docs/policy/m5-service.md`

- 新增正文章节「Front quality (measure_fronts / front_quality)」：内容取本文第 2、4 节（状态门槛、互斥、预算、只出分档、结果只在内存）。
- 文首 Status 列表追加一行指向该章节。
- 「Which path the fetch takes」表后补一句：探测 sidecar 是唯一使用 `WINHTTP_ACCESS_TYPE_NAMED_PROXY` 的路径，代理只指向服务自己随机选的 `127.0.0.1` 端口；订阅拉取与 egress probe 仍为 `NO_PROXY`。
- 「Front list」末尾补：`front_quality` 用同一 `id`，`revision` 变化后结果作废。

### 7.4 `docs/plans/rust-core-hardening.md`

- 本功能另立，不并入 A–F。持续约束「规格正文保持原样」后补一句：「2026-12-01 pidan 决定的加速质量分档除外，见 `docs/design/front-quality-ranking.md`」。
- 「执行状态」加一行：离线部分可与 D 并行；原生测量与实机验收排在 D 之后，不越过 D。

---

## 8. 分阶段实施、测试与验收、风险、已拍板决定

### 8.1 小 PR 切分（每个 PR 从最新 main 开，Windows + Ubuntu CI 双绿）

**P0 前置验证**：P0-1 的钉版 HTTP 入站实际数据路径已按[v15 合成 Phase-C 报告](../reports/front-quality-p0-1-phase-c-v15-acceptance.md)在唯一审查候选上验收；这不代表真实节点/VPS或任意配置。第 2 项 Clash Verge TUN / 系统代理截流检测仍需实机验证，P0-2 未验收。本设计不授权任一后续原生步骤。

**第一段：纯离线（现在可做，可与 D 并行）**

| PR | 内容 | 默认测试 | 不含 |
| --- | --- | --- | --- |
| L1 | 本设计稿入库 `docs/design/front-quality-ranking.md` + 第 7 节规格正文改写 | 文档链接 / 空白检查；`verify.py` 类禁词检查不新增命中 | 代码 |
| L2 | 协议类型：`measure_fronts` / `front_quality` 请求与回复、分档 / 失败原因 / 任务状态枚举、新错误码；`deny_unknown_fields`；**暂不接入解码路由**（服务对它们仍回 `bad_request`，与新 UI + 旧服务行为一致） | 往返序列化；拒绝多余字段；`list_fronts` 及既有 v2 消息解码不变；回复不含 fixture 地址 / 主机 / 毫秒字段 | 服务接线 |
| L3 | 打分排序纯逻辑模块：样本 → 指标 → 分档、3 轮窗口、过期、20% 并列保持订阅原序、失败节点排后、直连项置顶不参与排序；状态门槛纯函数（clean → 全量 / connected+blocking → 当前路径 / 其余 → `blocked_no_session`）；轮转选点（≤24，从未测 > 最陈旧） | 阈值边界、抖动、并列稳定性、revision 变化作废、门槛表全覆盖 | 网络、进程、计时 I/O |

**第二段：原生与实机（D 之后，且 P0 通过后）**

| PR | 内容 | 默认测试 | 不含 |
| --- | --- | --- | --- |
| N1 | 服务接线：任务登记 / 取消（不持核心锁做网络）、connect / retry / disconnect / unlock / 服务停止前取消并等待探测退出、审计计数；`SessionHost` 新增 fake 探测入口 | fake：`blocked_no_session` 不调后端不改 guard；connect 先取消并等待；超时则 connect 失败不装阻断 | 真实 sidecar |
| N2 | Windows 宿主：探测 sidecar 启动 / 终止（Job Object）、随机 loopback 端口与排除表、WinHTTP 命名代理到 loopback、`path_not_direct` | 端口排除与配置单测；真实链路 `#[ignore]` | UI |
| N3 | UI：徽标、「测量」、排序开关、状态文案、中/EN、`meta.txt` 键；布局 fixture 新视图 | `nextfo-ui --lib`；布局 gate | 自动选择 |
| N4 | 实机验收报告（脱敏） | 人工入口 | — |

### 8.2 实机验收项（K93）

前置规则（沿用 `docs/reports/k93-live-2026-11-28.md` 与 D 阶段做法）：

- 需要操作员**当场同意**；服务安装 / 部署需 **UAC**，由操作员本机确认。
- **任何会进入阻断的测试前**：先在未阻断、网络正常时**实际运行一次** SYSTEM watchdog 恢复任务，核对守卫清空、DNS DHCP、`github.com:443` 可达，再**重新设置十分钟触发**；注册成功本身不算验证。测试结束确认守卫、DNS、网络恢复后才移除 watchdog。
- 不操作、不终止 Clash Verge；进程清理只限 Nextfo 对象。

验收项：

1. 未保护：测量一轮，`front_quality` 只含枚举；探测期间 `netstat` 无 53 监听、无 7890–7899 占用变化；Clash Verge 7897 前后可用。
2. 未保护测量进行中点「先启用保护，再连接」：探测进程在 WFP 安装前全部退出（以进程计数 + 连接表证明无残留到 `<FRONT>` 的已建立连接）；随后泄漏检查（`docs/m5-live-test-checklist.md` 第 2 节）通过。
3. 已保护：「测量当前路径」只经隧道；物理网卡无到未钉住前置的新连接。
4. 已阻断无会话：`measure_fronts` → `blocked_no_session`；守卫计数前后一致；无任何外连。
5. 无 `check_url` 的出口文件：功能置灰，无外连。
6. 订阅更新后旧结果作废；网络切换后结果标过期。
7. 审计 / 服务日志 / UI 截图脱敏检查：0 个地址、主机名、毫秒数。
8. 布局：380×520、scale 1.25 下 24 / 150 节点两视图不溢出。

### 8.3 风险

| 风险 | 缓解 |
| --- | --- |
| 已建立的探测连接跨越阻断安装（最关键） | connect 前取消并等待进程退出；有界超时失败即不装阻断；实机验收第 2 项专测 |
| 测量只能在未保护时做全量，结果对保护期间只是估计 | UI 文案「分档估计」+ 上次测量时间；已保护时测当前路径 |
| 用户本机其他代理 / TUN 改变路径 | `path_not_direct` 检测，不给分档 |
| v0.10.12 不支持所需 HTTP 入站 | P0 前置验证第 1 项先验证；降级为 SOCKS5 CONNECT 计时并写明不含 TLS |
| 新增 sidecar 进程数与资源 | 并发 4、整轮 90 s、Job Object 托管；服务停止 kill |
| 机场侧把高频连接视为异常 | 手动触发、每轮 ≤24 节点、冷却 60 s |
| `check_url` 不在自己 VPS 上（用户填了第三方） | 无法强制；文档与面板说明「测量会访问出口文件里的检查地址」 |
| 与 D 阶段实机补验争抢窗口 | 已决定：离线先行，原生 / 实机排在 D 之后 |
| 「延迟排行」原本是刻意不做 | 只出分档、不出毫秒、默认不排序、不自动切换，把诱导性降到最低 |

### 8.4 已拍板决定（2026-12-01，pidan：「按推荐」）

| # | 问题 | 决定 |
| --- | --- | --- |
| Q1 | 规格怎么改 | 直接改写 `sketch.md` / `m6-ui.md` / `m5-service.md` 正文（第 7 节），不只加偏差条目 |
| Q2 | 排期 | 先做纯离线部分（L1–L3）；原生测量与实机（N1–N4）排在 D 之后 |
| Q3 | 原始延迟 | 管道、UI、CLI 都不出原始毫秒数，只出分档 + 序号 |
| Q4 | 触发方式 | 只手动「测量」；不自动测 |
| Q5 | 阻断时能否测 | 不能；维持「不新增 WFP 例外」，已阻断无会话回 `blocked_no_session` |
| Q6 | 结果保留 | 只留在服务内存，服务重启清空，不写盘 |

仍待实测（P0 前置验证，见 2.1）：Clash Verge TUN / 系统代理截流检测（P0-2）。P0-1 的当前精确接受范围见[v15 报告](../reports/front-quality-p0-1-phase-c-v15-acceptance.md)。
