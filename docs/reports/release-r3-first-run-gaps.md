# R3：首次运行发行候选缺口表

基线：main `c98a2809b1e87f1f51784ca21c7c09ed05700993`；2026-12-03（Perth）。
仅离线源码/既有报告审计，未构建或执行任何 UI、服务、联网、安装或现场步骤。
**R3 未验收；D 的已接受状态不变，旧证据不重标为当前发行产物证明。**

| 必需证据主题 | 当前源码 / 离线证据 | 已有有限观察 | 当前发行候选仍需的证据 / 停止点 |
| --- | --- | --- | --- |
| 生产入口与五步顺序 | [main.rs](../../crates/nextfo-ui/src/main.rs#L13-L24)处理强制入口；[constructor](../../crates/nextfo-ui/src/app.rs#L316-L405)按真实 profile/marker 决定首次运行；[实现说明](../ui/m6-pr-b-first-run.md)列 Guard→承诺→出口→可选加速→连接 | [旧 F1 报告](rust-hardening-d-acceptance-2026-12-02.md)描述已有服务下五步，非新安装，缺原始逐项 receipt | 精确默认 release UI/CLI/service 来源、干净 VM 原状态、首次启动实际生产 constructor、服务缺失及既有服务分支；缺候选或原状态保留能力即停 |
| 安装 / UAC / Elevator | [perform Install](../../crates/nextfo-ui/src/app.rs#L466-L481)在线程中调用相邻 CLI；[elevate.rs](../../crates/nextfo-ui/src/elevate.rs#L148-L162)与 ShellRunas 处理启动/退出；fake 测试 `installs_the_cli_next_to_the_ui_through_the_elevator`、`failures_map_to_fixed_errors`、`started_process_unknown_never_becomes_success_or_no_start` | 旧 F1 自动过已有 Guard，不证明新安装提升；后续有限解除不是 service install 验收 | 真实相邻产物、安装授权、实际 helper owner/退出与服务应答；取消/失败仍留 Guard 步。UAC-off 不伪造 No；未知启动/退出不重放、不写成功 |
| 真实 picker / Import | [PickExitFile/Import](../../crates/nextfo-ui/src/app.rs#L483-L489)分离动作；[状态机 import_finished](../../crates/nextfo-ui/src/first_run.rs#L395)控制继续；backend 测试 `first_run_calls_carry_the_path_and_url`、`worker_runs_first_run_calls` | 旧 F1 报告 picker 取消、两种文件导入；取消时 Import 调用计数未采，原配置/ACL未获完整独立验证 | 当前候选真实取消及同意导入路径、调用结果/错误反馈、原字节和权限保留方案、敏感文件名不外泄；源码分支不替代调用观察 |
| 订阅导入 / Skip None | [Subscribe/Connect](../../crates/nextfo-ui/src/app.rs#L491-L506)清空输入并传选择；[skip_accel](../../crates/nextfo-ui/src/first_run.rs#L504)及 `an_installed_guard_passes_step_one_without_elevating` 等状态测试 | [D 索引](rust-hardening-d-acceptance-index.md)的 v10 是显式 test harness 三更新/选择保留；旧 F1 仅报告 Skip None | 发行 UI 在首次运行可选页的成功或 Skip None 及实际 metadata/worker 一致性；不把面板测试或 test-only prefill 当默认 constructor，未经授权不选节点/联网 |
| Connect / 完成标记 | [Action::Connect](../../crates/nextfo-ui/src/app.rs#L498-L506)设置前置后发真实命令；[outcome 完成路径](../../crates/nextfo-ui/src/app.rs#L661-L675)才写 marker；`already_connected_completes_first_run`、marker 测试覆盖模型 | 旧 F1 有连接/Kept 的报告；有限冷连接组明确不覆盖完整 constructor | 当前候选真实 Connect、matching outcome/current 状态、UI/请求/service 各自 owner 与完成标记；未知/待清理不能由页面或 marker 推成闭合 |
| Close / cleanup | [exit_ui](../../crates/nextfo-ui/src/app.rs#L611)与 tray 动作分离；[harness 说明](../ui-subscription-input-harness.md)限定测试 Close 支持 | v10 测试窗退出 0，原 Finish 1 保留；后续安全检查/任务退役通过，不证明默认生产托盘路径 | 记录真实窗口关闭行为与实际进程终态；UI 退出不等于 service/网络已清理，须独立数据/guard/DNS/routes/actors 检查。正常托盘退出不倒加为原 D 硬门槛，工具不可达如实记录 |
| 380×520 / 双语布局 | [WINDOW_SIZE](../../crates/nextfo-ui/src/app.rs#L32-L33)及 `first_run_guard_translations_wrap_without_expanding_fixed_window` 等生产 draw 几何测试；[M6 策略](../policy/m6-ui.md)限定窗口 | [D 索引](rust-hardening-d-acceptance-index.md)接受 26 视图、指定 scale 的有限布局；[早期报告](rust-hardening-d-first-run-layout.md)保留原失败 | 不重跑已接受矩阵；发行候选只补安装环境字体/DPI、真实 dialog 或生产入口变化带来的适用性缺口，不能从逻辑尺寸推全 DPI 通过 |

## 文档与冒烟适用性

[README](../../README.md)给出 workspace 构建/检查，不是新安装验收步骤。
[M2 冒烟说明](../m2-smoke-commands.md)针对 CLI/sidecar 的旧 SOCKS 组，不能用作 M6 UI 安装流程或当前发行授权。
M6 实现说明中的“未做桌面实测”是当时 PR-b 记录；后续 D 报告有有限观察，应一起阅读而非改写历史。
上述测试名只核对源码存在，本轮未执行；fake、旧现场、操作员报告和独立安全观察不相互替代。

## 下一最小步骤

先将本表逐项绑定将来的默认 release 产物和 R1 已批准的 OS/架构/环境清单，形成单组干净 VM 验收脚本合同供审查；不增加产品 hook。
该组须先明确原配置/ACL保留、实际 helper/request/service owner 与异常安全路线，再另获具体 VM/安装/网络操作释放。
完整 TUN 分发仍受[R2 HOLD](release-r2-license-evidence.md)阻挡；不因本表清晰就允许打包或启动现场，不重跑无关 D 组。
