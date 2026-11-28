# B3b：诊断面板与显式清理入口

日期：2026-11-29。基线 main `6a2bd19cde761d03520959e1741f1c32774d2bc0`，来自 [B3a #44](https://github.com/oops11111/nextfo/pull/44)。首轮 `ba51ba0` Windows 通过，Ubuntu job `141046912292` 因 picker 夹具使用 Windows 驱动器路径而失败；追加 `aa99499` 改为平台 temp_dir 合成绝对路径，不改生产校验 / 测试断言。run `46167388572` Windows `141047841542` / Ubuntu `141047841814` 双绿后主代理 pin squash 合并。B 仍 active，D 真实设备门槛未完成。

## 面板与证据

主窗次级动作增加「诊断」，四态与出口卡保持原含义。诊断与原出口 / 加速面板共用 380×520 窗口，固定 header / 底部操作，长正文滚动。显示服务、守卫、会话、进程、证据状态、TUN / DNS 启动设置记录、清理状态、固定失败分类 / 兼容结果；所有新枚举值有固定中英文可读解释，不直接显示 Rust Debug 变体名，不展示 instance 值、地址或任意服务错误正文。Current / Recorded 都不当实时健康证明，缺 identity 也不推断健康。

没有 TTL。按钮准入依赖当前 UI ticket 和最近只读证据；stale / fallback / 失联 / 新控制使清理依据失效。持久的非健康性质 cleanup-may-be-pending 闩锁只保守阻止 Connect：明确 typed pending（包括 stale pending）可置位，但 stale 永不授权清理；只有当前可确认的 typed pending=false 或明确成功 Disconnect 才清。守卫干净仍是 Unprotected，主窗及托盘 Connect 禁用并提示先诊断；原 Blocked Retry 与服务权限不变。

## 显式确认与 fresh-click

点击「重试清理」只打开独立确认层，没有请求。文案明确原断开策略可能解除保护、可能需要管理员授权；勾选前不能确认，真实默认焦点是取消，取消无请求。确认后才取得新 control ticket、清旧证据并排 Cleanup job。worker 立即调用共享只读 Diagnose（最多四秒），只有当轮 Detailed、CleanupPending、cleanup_pending=true，且为 Current + 有 stamp，或 IdentityUnavailable 的明确当前清理元数据，才发原 Disconnect 一次。后者不以 None==None 关联健康证据。

若此轮已 Active、无 pending、stale / fallback / 缺 Current stamp 等无法确认，只返回固定状态未确认并交普通只读轮刷新，不发送 Disconnect。失败 / unknown 不重放，不自动连接，不另发 Unlock。普通 Disconnect 不增加诊断前置，也不改变原授权 / unlock_on_exit 策略。

历史 CLI 会话可能有 unlock_on_exit=true：已提权 UI 确认后原服务可能解除；未提权仍由既有 ForbiddenNotElevatedAdmin 拒绝。本 PR 不授予权限、不触发新的提权流程，独立 checkbox 是对已知继承效果的显式 UI 同意。诊断与 Disconnect 之间仍有外部会话变化竞态；没有新增 compare-and-act wire，不能承诺两请求原子绑定或绝不误断此间新建会话。此边界由主代理审查确认保留。

## 首次运行与规格

仅第 5 步预先已知 pending 时提供同一诊断入口并禁该次 Connect；返回仍 Ready，成功清理后由用户再次点击 Connect。实际开始连接后仍保留原 write_marker / first_run=None 完成时机，失败到 Main 后仍可清理；不新增第六步、不回退 / 跳步、不改变首次运行完成条件。安装授权、文件对话框和原紧急解除流程不变。

授权偏离仅追加在 [M6 policy 末尾](../policy/m6-ui.md)，不改 sketch / policy 规格正文。

## 验证

- Windows UI lib 94 passed（基线 82 + 新 12），包括 fresh Cleanup 只一次 Disconnect、Active / 无 pending / stale / fallback / Current 缺 stamp 拒绝、无 identity 仅清理元数据、原 Forbidden 传播、unknown 无重放、普通 Disconnect 无新前置、确认取消 / 未勾选 / 重复确认、闩锁与诚实四态、失联清确认、Ready 原步骤恢复路径。
- 中英映射覆盖全部新增诊断 enum / failure / compatibility 值与 transport stage/kind；输出隐私哨兵证明 instance / 旧 guard_error 正文不进入面板。没有地址或 UUID 展示。
- 同一生产 content 函数的离线 egui 测试：380×520、中文 / 英文及人工加长固定错误文案，正文确需滚动，固定 footer 两个按钮均在屏幕及 footer 范围内。使用现有 bounded Windows 系统字体加载路径，未启用 default_fonts、未新增字体文件 / crate / feature；没有 native 窗口、服务管道、对话框、GPU 或网络。它只验证布局边界，不是实际字体字形 / DPI / 屏幕视觉验收。
- 离线测试首轮因 egui 0.37 要求显式处理 TexturesDelta 而失败；layout-only fixture 按 API 契约 clear 后通过，未削弱几何断言。既有只读 Check 回归补上本 ticket 的实际 post-proof 夹具，对应更严格的诊断 ticket 接受条件。
- CLI bins 26 passed；service authz 7、diagnostic_client 9 passed；workspace fmt / clippy all-targets `-D warnings` / build。未运行 CLI help 集成或真实 UI / sidecar / WFP / DNS / 路由 / SCM / 安装目录操作。无依赖 / feature / lockfile / CI 变更。

主代理审查且最终 head 双 CI 前不得合并。B3a 的 unique-pipe 新 normal mix 基线仍为 200 CLI + 11 Diagnose + 11 Status，严格 CLI overlap 100/100；本 PR 不改普通请求组合，不重跑或冒称它是 native UI 现场证据。D 的真实布局 / DPI / 授权 / 新负载 / 网络与停止恢复仍 pending。B 开发 gate 是否接受由主代理据最终 CI 和报告决定，随后才进入 C。
