# Rust 核心加固 B1a：诊断协议、实例与会话代次

日期：2026-11-28。基线：main `dba7050`，分支：`feat/diagnostics-protocol-generation`。状态：本地验证完成，待主代理审查及双 CI；B1 / B 整体仍 active，B1b、B2、B3 未开始。

前置 [#40](https://github.com/oops11111/nextfo/pull/40) head `39828bc`，合并 main `dba7050`；[CI 46159885662](https://github.com/oops11111/nextfo/actions/runs/46159885662) Windows `141024628092` / Ubuntu `141024627843` 均成功。主代理依据 A 逐项盘点及 100/100 严格调用区间验收 A 开发 / 隔离 gate；D 真实设备项仍 pending。

## 计划与边界

B1a 先建立专用 typed protocol、进程实例、会话 generation / freshness 和 backend contract；B1b 再接真实被动 getter。把协议 / 代次安全与 Windows owner 观测分开审查，不将缺失数据伪装成当前健康。B2 CLI 要等 B1a+b 合并，B3 UI 再消费，分别独立 PR / CI。

新增可选 v2 Diagnose / Diagnosed。原 status / check 字段、版本号、四态不改；诊断是短只读请求，共用客户端 2 秒预算，失败不变成 mutation unknown 或重放。与 Status 同授权层，外层 DACL / 远程拒绝不变；hello 仍必须先完成。被动诊断只读取守卫和 backend metadata，不联网、不改变 WFP、不调用连接、恢复、LAN refresh 或出口探测。

专用 report 仅包含 service / guard / session 固定枚举、cleanup_pending、stamp / freshness、process / TUN / DNS 观测和最后失败的固定 stage / kind。guard 读取原文错误只转 Unreadable；Connect / Restore 失败只取已知调用边界和错误类别，不解析或复制原始字符串。Diagnose 像 Status 不新增审计记录，不把 backend 错误写 audit。严格字段拒绝固定错误，不回显诊断 payload。

**生产 backend 在 B1a 尚无当前 getter**：进程 / TUN / DNS 一律 Unknown，freshness 为 ObservationUnavailable；实例缺失则 IdentityUnavailable。逻辑 session Active 不是实时隧道健康声明。RecordedReady / RecordedApplied 类型明确只指记录证据，不能凭 stamp 存在就报告当前健康。

## 实例、代次与失效

Windows service 每次创建 core 使用 BCryptGenRandom 系统首选随机源获取 128-bit nonce，编码为受限 32 位小写 hex；不是节点 UUID、机器地址或持久设备身份，Debug 不展开值。随机填充失败不发布部分字节、不退回时间戳 / static counter；identityUnavailable 不阻止既有 status / 紧急解除。随机标识采用概率唯一性，不宣称数学绝对唯一。

授权通过且真正开始的新 connect / retry attempt 才推进代次；failed-start 结束、断开 / pending cleanup 和 on_stop 也使旧证据失效。授权前拒绝不会推进已有会话；溢出不回绕，拒绝新 attempt 并使 identity 不可确认，清理 / 显式解除仍可执行。

backend setter 契约是使旧观测失效、仅为未来采集设置代次，禁止将旧 RecordedReady 重贴新 stamp。Core 收到 invalidation 必须先确认 source stamp 属于采集前当前实例 / generation；旧代次或其他实例只能 Stale / Unknown，不能改变当前 generation、revision、block reason、session 或 probe 门槛。匹配事件推进代次后，本次跨代次 snapshot 丢弃；之后不会重复推进。未确认退出的失效类别不能冒称 Exited。

B1b 必须单独证明真实 owner 的内部 generation 归属，尤其 identityUnavailable 情形；只有后台确认当前 owner 失效才能清 active/probe 并保留 cleanup owner。B1a 没有实际 sidecar 退出观测，也不把现有 refresh / stop 借作被动 getter。

## 兼容与隐私证据

冻结 main `dba7050` 的旧 v2 unknown-request 分支：完整 11 种 request-kind 顺序、BadRequest、可读 id、close=false。新客户端对该 fixture 收到 BadRequest，不能称明确 Unsupported；EOF / 超时仍为传输失败。这里只冻结该分支，不冒充完整旧服务或旧二进制验证，B2 fallback 仍须新开 hello/status 连接。

另使用独立的最小旧客户端 LegacyReply / Status / Check / Guard / UiState DTO，不复用当前 report 类型。新 service 的 Idle 与 Blocked / cleanup-pending status/check 均能严格解码并往返；顶层 generation 和嵌套 freshness 注入被拒。新 diagnosed 的未知字段也被严格拒绝，客户端只报固定 decode failure，不回显敏感哨兵。实例、guard 原始错误、成功 report / Debug 隐私用例通过。

## 许可证与验证

离线核对 cached windows-sys 0.61.2 manifest：MIT OR Apache-2.0，兼容项目。仅 service 增加 Win32_Security_Cryptography feature；`cargo tree -p nextfo-service -e features --prefix none` 确认该 feature，仍是 windows-sys 0.61.2 / windows-link 0.2.1。无新 crate、Cargo.lock 无变化。

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets -D warnings | 通过 |
| workspace build | 通过 |
| service lib | 237 通过 / 17 忽略 |
| CLI --bins / UI lib | 23 / 66 通过 |
| 显式本地系统 RNG | 1 通过，不输出 nonce、不调用服务或网络 |

新增 fake 覆盖：授权拒绝、attempt / failed-start / retry / end、当前退出事件跨代次丢弃、旧 gen / 异实例 invalidation 不改变当前状态或 probe gate、溢出不回绕且仍可清理、无 identity 仍可解除、旧 readiness 不重贴、固定 Restore 失败类别、raw guard 错误不进序列化 / Debug。authz ALL 手工矩阵已加入 Diagnose。

首轮局部 closure lifetime / 未使用导入均已修正，最终检查通过。既有临时 ACL fixture 使用精确 sandbox 外测试权限。所有 compatibility 测试是纯内存；没有请求任何域名、生产管道、SCM、WFP / DNS / 路由修改、真实 sidecar、安装目录或 Clash Verge 操作。

下一步：主代理 pin 最终 head、双 CI 后合并 B1a，再实施 B1b 的真实保守 getter；不要将 B1a 的 Unknown 当成已交付 B1 全部观测。B2 CLI / B3 UI 与 D 实机仍待后续阶段。
