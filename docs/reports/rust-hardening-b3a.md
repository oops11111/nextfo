# B3a：UI 后台诊断与出口证据关联

日期：2026-11-29。基线 main `4c1e1a3bc8e2a73507ad63aa68c966c88d0c3498`。[B2 #43](https://github.com/oops11111/nextfo/pull/43) 首稿 `e97f646` 后，主审发现超期检查覆盖底层 Write 阶段的问题，追加 `f983455` 保留真实 transport stage；run `46164888195` Windows `141040105079` / Ubuntu `141040105420` 双绿，主代理 pin squash 合并。B 仍 active；本 PR 不绘制诊断面板、不提供清理按钮，B3b / D 尚待完成。

## 范围与调度

UI Backend 复用 B2 的 typed diagnostic helper，默认缺失观测保守 Unconfirmed。普通 worker 轮次先被动 Diagnose，再 Status；诊断可确认当前 owner 失效，后续 status 才反映到既有四态。普通轮最多分配诊断四秒 + status 两秒，之后使用原轮询间隔（默认一秒，失败沿既有退避）；不是保证每一秒完成一轮，也不宣称异常 OS drain 下硬实时六秒。

新普通轮之前先读取已排队 job；已排队 Stop 不再开始诊断，诊断期间到达的 Stop / job 优先于追加 status。不会取消已发出的控制业务。原未知控制结果的有限恢复保持六秒内至多三次 status-only，不插入诊断，不把状态应答当控制成功。

主动 Check 之前必须有 Current、非空公开 stamp、Active、无 cleanup pending、Guard Blocking、Process Running 的被动诊断，否则返回固定“状态未确认或已变化”，不发送 active Check。成功回复之后重新诊断，必须满足相同门槛且 stamp 一致才返回出口枚举 / 国家码。两次被动读各最多四秒，Check 沿用业务预算、不续期；本 PR 不扩大服务侧出口探测门槛或放行。

每次前 / 后诊断取得时立即发送同 ticket 的 UpdateDiagnostic 并唤醒 UI，不等可能很慢的 Check 完成，避免已知代次变化后还保留旧国家码。前置发布时 UI 已断开则不开始 Check；已经发送的 Check 不重放。后置诊断先于 Checked 结果。传输失败不会在结束时将旧 preflight 再发成“刚取得”的证据。

## 票据与展示边界

Job / Update 外层带 UI 单调 ticket；新命令使用 checked_add，不能回绕。Connect / Retry / Disconnect / Unlock 开始立即清旧诊断和出口依据。app 在处理 status、outcome、diagnostic、data 或 recovery-finished 前拒绝旧 ticket；model 也有严格 ticket / stamp 接受接口，旧结果不能清新 pending 或恢复国家码。

Checked 只在当前证据为 **Some 且等于结果 stamp** 时接受；None 不代表匹配。不同实例 / generation、Stale、IdentityUnavailable、无 stamp、fallback、失联、非 Protected status 均清旧出口成功 / 国家码。任何 Check 失败立即清证据，不等下一轮 poll。无公开 identity 时不会把过期出口结果当作当前结果。

普通 StatusReport.guard_error 在 worker 入 Update 前和 model 入口都替换为固定字符串，正文不进入新的 Update / Model Debug。旧 Status / Check wire、四态及权限不变；诊断 Current / Recorded 不代表实时 NIC/DNS 健康。

## 数据工作与对话框

本 PR 选择显式放弃关联，而不是新增第二套数据请求调度：新 control ticket 产生时，旧 panel Pick / Import / Subscribe / List 忙态结束为固定 Unconfirmed；首次运行相同数据忙态同步结束，停在原步骤，不自动推进 / 重放。旧 DataReply 仍按旧 ticket 丢弃，不能清后来新建的数据忙态；这不宣称服务端已取消先前数据写入。Install 不随控制放弃。

文件选择器捕获 spawn 时的 ticket，Picked 在首次运行 / panel 处理前先校验；Pick A → 新 control → Pick B 后，A 迟到不能命中新 Pick B。安装结果不附该票据，保持原授权链路。

## 验证与验收

- UI lib 82 passed（原 66 + 新 16）。fake 覆盖所有 Check 前后门槛、严格 Some stamp、跨实例 / 代次、None / stale / fallback、同 ticket 晚结果、失败立即清除、票据耗尽、旧 outcome 不清新 pending、数据忙态与首次运行紧急解除、晚到 picker、固定 guard_error Debug 隐私。
- worker fake 覆盖队列优先、Stop 在诊断期间到达、普通 diagnose → status、恢复路径诊断调用即 panic 的 status-only 证明、post proof 先于 Checked。阻塞 Check 测试证明前置新 stamp 已发送、model 已清旧国家码，之后才释放合成等待；另证 UI 通道关闭后不发主动 Check。均为纯内存 / 合成线程，不启动服务、系统对话框或真实出口请求。
- CLI bins 26 passed，service diagnostic_client 9 passed；workspace fmt、clippy all-targets `-D warnings`、build。未变更 service 生产代码、依赖、feature、lockfile 或 CI。未运行 CLI help 管道集成或生产 UI / pipe / WFP / DNS / SCM。
- 开发中旧 worker 测试最初仍期待排队 Disconnect 前先 poll，改为断言优先执行已排队命令、Stop 前无额外普通读；一个 picker fake 最初未进入 ExitPanel，补正确前置后通过。无放宽断言、ignore 或更改 CI 门槛。

### 新请求组合的隔离负载回归

旧 A 基线只有 UI Status，不能代表 B3a 的新组合。因此仅在现有 unique NextfoTestStop fake-core fixture 中适配 UI 周期：独立 connect/hello/Diagnose 关闭后，另一次 connect/hello/Status；两 CLI 各 100 请求、完成后间隔 100 毫秒，UI 完成整个周期后间隔一秒。未增加业务延迟，没有调用真实 PipeBackend / 生产管道。CLI 严格交集仍使用配对 round 的 max(start) < min(end)，不计 barrier 等待，不把单实例服务串行派发称为并行执行。

唯一显式入口 `windows::pipe::stop_tests::isolated_server_two_cli_and_one_second_ui_polling_baseline` 本阶段仅运行一次，10.17 秒通过：CLI 各 100 成功，严格 overlap 100/100；UI 11 周期、Diagnose 11 请求 + Status 11 请求。所有 busy / unreachable / timeout / protocol / unknown 均为零。耗时单位微秒：

| 项目 | p50 | p95 | max |
| --- | ---: | ---: | ---: |
| CLI 0 完整交换 | 900 | 1079 | 3357 |
| CLI 1 完整交换 | 678 | 1078 | 1885 |
| UI Diagnose 完整交换 | 524 | 2455 | 2455 |
| UI Status 完整交换 | 392 | 501 | 501 |
| UI 双交换周期 | 917 | 2851 | 2851 |
| CLI 严格交集 | 496 | 678 | 1882 |

周期从第一个交换前到第二个返回后计时，含 fixture 统计记账；单请求仍从 connect_named 前到完整结果后计时。fixture 检验合法回复、IO 分类与时间，不证明真实 adapter/DNS 健康。service fixture 相关 clippy 和严格区间纯测试另通过；不改写 A 历史记录。D 须用实际 UI/CLI 请求节拍测量，不能将这些合成周期数当作真实 UI 或现场通过。

主代理 diff 审查并 pin 最终 head 双 CI 前不得合并。B3b 仍须完成次级诊断界面和 Unprotected + fresh cleanup pending 的显式 Disconnect 恢复入口；D 实际布局、UI/CLI 负载和现场网络 / stop 门槛仍 pending。

### 首轮 CI 夹具修复

首轮 head `ba51ba0`，run `46167086283` Windows 通过；Ubuntu job `141046912292` 在 UI 81 passed / 1 failed。新增 picker 回归使用 Windows 驱动器字面路径，Linux std::Path 不将其识别为绝对路径，生产 panel_picked 正确拒绝，造成测试预期不成立。本分支正常追加提交，将两个合成路径改为 `std::env::temp_dir().join(...)`（不创建文件），保留生产绝对路径校验、完整旧票据 / 新 picker 断言和 CI 门槛。UI 82 项、fmt / 相关 clippy 增量验证；以新 head 双 CI 为验收依据。
