# B2：CLI 被动诊断与兼容回退

日期：2026-11-29。基线 main `5dbc8b465a999eefc2abf9590639a71885e3a918`，来自 [B1b #42](https://github.com/oops11111/nextfo/pull/42)。主代理 pin `ea4e404`，run `46163736545` Ubuntu `141036552205` / Windows `141036552487` 双绿后 squash 合并。B 仍 active，B3 / D 未完成。

## 范围与交付

新增 `nextfo-cli service diagnose`，只请求专用 Diagnose；失败后至多另建一个连接 hello → Status。不是 SCM 安装 / 运行查询 `service status`，也不进行 active egress、订阅、控制重放、自动恢复或解除。顶层手写帮助和 clap 子命令帮助均补入口；无 `--egress` 参数。

共享 `nextfo-service::diagnostic_client` 独立于 CLI，供 B3 后续复用。工厂只暴露 Diagnose / Status 两种被动请求；首个 client 在 fallback open 前已析构。只在 **Diagnose 本身**收到合法 ErrorCode::Unsupported 时标 ExplicitUnsupported；hello 的 Unsupported、legacy BadRequest、EOF、超时、无效协议等均 Unconfirmed。仅依据错误枚举，不读服务 message 猜版本。

整个 helper 从入口起最多分配四秒绝对预算；首轮 open + hello + Diagnose 共用至多两秒，fallback open + hello + Status 共用 min(剩余总预算，两秒)。Windows Native 使用同一个绝对 Instant 创建管道 transport，不从 hello / request 重新计时。每阶段返回后，不论 Ok / Err 都先检查期限，过期 Unsupported 不能变成明确不支持。没有剩余预算则不再 open。异常 OS 取消 drain 仍须安全完成，不宣称所有系统故障下硬实时四秒返回。

## 安全展示边界

helper 只保留固定 ReadFailure（ErrorCode 或 ClientFailure），丢弃 ProtocolError.message。fallback 将旧 StatusReport 转为独立 SafeStatus：固定 session / guard / ui、revision、audit flag，不保留 guard_error 字符串；只要 guard_error 存在便标 Unreadable，即使不一致回复还带 clean / blocking summary。

CLI 只打印固定枚举和说明，不打印 instance 值、owner、地址、节点名、密钥或原始错误。Current 明确解释为同代次采集，RecordedReady / RecordedApplied 是历史步骤完成而非实时适配器 / DNS 健康；Stale / IdentityUnavailable 显示证据不可用。legacy ui/session 明确标为旧服务报告值，不能当作当前隧道健康证据。详细响应命令 exit 0（表示取得响应，不代表健康）；进入 fallback 则 exit 1，即使取得旧 status。

## 测试与验收

- service lib：252 passed，17 ignored。新增八项纯 fake factory / 虚拟时钟测试，记录 open / hello / 请求 / drop 顺序，证明成功不 fallback、失败新连接、hello 失败不发 status、late Unsupported 固定超时、各阶段与两次连接不续期、总预算耗尽不 open、固定分类及 raw message / guard_error 隐私。
- CLI bins：26 passed。新增帮助 / clap 纯解析、所有 freshness / Recorded 文案和 instance 不回显、带 clean summary 的 raw guard_error sentinel；不运行 CLI help 管道集成测试，不 dispatch 真实服务。
- UI lib 66 passed；workspace fmt、clippy all-targets `-D warnings`、build，最终结果见 PR。无新增 crate / feature / lockfile 改动；无真实 pipe、SCM、WFP、网络、DNS、路由或安装目录操作。service 库既有合成临时目录 ACL fixture 采用已知所需的精确 sandbox 放行。
- 原旧 v2 最小冻结 DTO / unknown-request fixtures 继续随 service lib 验证；不是完整旧二进制互通验收。主代理审查且 CI 全绿前不得合并。

## 下一步与未覆盖

### 主审后追加修复

主审发现 helper 在 request 返回后统一归类 Read Timeout，会覆盖底层真实 Write Timeout 阶段。本分支追加修复（不改写已推送历史）：期限优先判断保留已返回 Transport 的原阶段，kind 归一 Timeout、outcome_unknown=false；迟到 Ok / Rejected 无底层阶段时才使用该步骤的默认阶段。Open / hello 同样处理。新增负例覆盖超期 Write Timeout、其他已知阶段和迟到 open / hello 错误；原 late Unsupported → Timeout / Unconfirmed 测试保留。增量 factory tests 9 passed；完整服务库此前 252 / 17 ignored 的结果不冒称已含新增测试。fmt / workspace clippy / build 增量复核，最终以新 head CI 为合并门槛。

B3 接入共享 helper、次级 UI 诊断和 Unprotected + cleanup pending 的显式恢复入口；fallback 不得当作 fresh detailed health。D 真实设备、旧二进制现场兼容、UI 布局和端口行为仍 pending；本 PR 不把 #41 端口失败的一次重跑非复现解释为根因修复。
