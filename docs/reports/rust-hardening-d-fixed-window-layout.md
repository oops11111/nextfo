# D：固定窗口内容布局修复

日期：2026-11-29。依赖 [#59](https://github.com/oops11111/nextfo/pull/59) 经主审及 CI 46246707330 的 Windows / Ubuntu 双绿后合并的 main 320e85067ab45465a07d8b23b9ddc2917affed2c。原 [native fixture 记录](rust-hardening-d-native-layout-fixture.md) 的 9 个缺陷视图保留；本次只修对应布局，D 整体仍 pending，E / F 不越过 D。

## 触发、范围与行为

原工具已证实 logical 380×520 / native scale 1.25 下，首次运行加速页底部继续 / 跳过按钮、常驻英文更新订阅行，以及双语 120 字符文件名存在裁切。本次没有修改窗口大小、字号、文案、五步顺序、默认不选加速、动作授权或协议，也没有改服务、路由或守卫逻辑。

- 首次运行加速页将正文、统计、列表与 busy / error 提示放入有界滚动主体；继续 / 跳过保留在主体外。底部预算来自既有 40 / 36-point 按钮、间距及 item spacing，避免长内容挤掉动作。原列表仍可滚动，选择与点击分支不变。
- 常驻订阅输入框与更新按钮分行，保留原 TextEdit / Button 与点击逻辑，不再用固定 96-point 假设英文按钮宽度。
- key/value 行显式约束两列宽度，完整 value 换行并扩高。长文件名不截断，也不再撑宽父布局、挤出 key 或主动作文字。

改动限 app.rs、邻接 cfg(test) 几何回归及计划 / 报告。fixture 只新增测试 include，不改变其原生场景、导航、metrics 或 effects guard。没有新增依赖或 package / feature / lock 变化。

## 红回归与纯几何证据

先在未修复产品代码上运行完整生产 draw_ui 回归，得到失败：AccelFirst150 双语、AccelResident150 英文、ExitFirstLong / ReadyLong / ExitResidentLong 双语，正好 9 个视图；其余 17 个视图的相关 principal 集通过。失败包含必要文字未绘制（matching_count=0）与已绘制但超出 screen / clip 两类，不靠过滤剩余 shapes 得到空集合通过。

每场景先固定两帧 warm，再测第三帧，输入 native scale 1.25。必需动作 / key 的完整 galley 文本必须相等；仅 Ready 等组合值允许包含完整文件名。每个集合必须非空，文字必须存在，visual bounds 须同时在 screen 和 clip 内，允许 1.5 logical-point 的字体边缘误差。断言只针对相关 principal 文字，不把装饰 stroke 或有意滚出的列表项当作全局越界。

修复后，26 视图的原完整 required 集通过。另增加同为 120 字符、没有空格或连字符的合法文件名（115 个 ASCII 字母加扩展名）变体，在三个长值场景、双语共 6 个变体上验证完整值、key 和动作；既有 egui wrap 可断长词，无需额外截断策略。每次绘制还断言未发出 job，front_ref / first-run chosen 仍为 None。

新增错误提示断言曾把 fixture 的 Failure::Unconfirmed 误写成 StateUnconfirmed 对应文案；依据实际映射改为 ErrUnconfirmed，未修改产品错误语义，也未用这一测试期望错误充当产品缺陷证据。

## 验证与验收边界

本地 UI 库默认测试 100 passed / 1 ignored / 0 failed；cargo fmt --all -- --check、邻接 include 测试文件的 Rust 2021 格式检查、UI all-target clippy（-D warnings）及 UI build 均通过；默认 ignored native 入口没有启动。文档相对链接、隐私字面量与 diff 空白另作检查。该代码验证阶段没有执行真实文件选择、服务连接、安装、Task、守卫、SCM 或网络修改；后续独立现场动作见下节及部署 checkpoint。

初始交付要求主代理对同一 26 视图作 native 复核，特别检查底部完整按钮、英文更新行、长值与标签可见，以及 150 项尾部可到达；纯几何通过不能替代实际观察，随后结果见下节。旧产物 SHA 764F3675DE04B0092CF38C0081952BE73B18C0A97358991ED075E199B09171D6 已另存，旧现场记录不覆写，新 libtest 产物另行交审。

若 native 再发现布局问题，保留失败并在同一窄范围修复；若需改变产品流程、字号规格或窗口大小，停止并重新限定 Plan。完整 UI / UAC、控制交错、并发、网络变化等 D 余项不因本次修复而通过；睡眠硬件缺口及 E / F 依赖不变。

## 主代理 native 复核：有限布局 gate 通过

主代理独立复核冻结源码 e28b50cf471807b8205c3d04e150b6f951f6b0d1、libtest SHA A9D22D673C89FD936E301764D944EB7C585E01EA8FF17733182E2D50A0DC9B0D。手动 ignored 项查看全部 26 视图，1 passed / 100 filtered、进程 exit 0，用时 620.87 秒；以 Alt+F4 关闭，09:51:07.516 UTC 再核 fixture 窗口零。本轮只实点 F7 逐页，未实点 F6。

26 项自报 rounded logical 380×520，native / effective scale 均为 1250。原 9 个缺陷没有复现：全部 26 视图 principal actions 可见；6 个长文件名视图的完整值与 key 可见；first-run / resident 的 150 项列表双语均可滚到尾部 149；首次运行主体和内层列表滚动后 Continue / Skip 仍可见。中文直接连接默认项实际可见；英文未宣称本轮每个列表顶部都重新目击，默认 None 另由模型 / 绘制测试证明。

双语错误反馈可见；Unlock / Cleanup 双语均见 Cancel 焦点和未勾选确认 disabled。本轮没有重放 checkbox / Cancel 动作，前次有限动作证据仍作为历史记录；这些是 synthetic 接线，不是实际 UAC 或服务控制。

主代理接受本机、该尺度、该冻结产物的有限 synthetic native 布局 gate。原失败记录保留，不倒改；其他 DPI、完整真实首次运行 / UAC、并发及 D 其他 gate 仍 pending，E / F 继续等待。初始 head 的 [CI 46248556838](https://github.com/oops11111/nextfo/actions/runs/46248556838) Windows / Ubuntu 均成功；随后文档追加未改变源码与产物。#60 最终 head 2ecaadce42cb8c2382e5e9e590601d460575a868 经主审及 [CI 46249576622](https://github.com/oops11111/nextfo/actions/runs/46249576622) Windows / Ubuntu 双绿后，pin 合并为 main b8e3d4ccc627ac5b6bc8073510942134ac8dde69。

09:52:18.505 UTC 另行只读收尾核验确认守卫 clean / Idle、github.com:443 可达、服务运行、已安装 UI 与 fixture 进程均零；没有发送控制操作。截至该时点 ProgramFiles 未部署，已安装 UI 仍为 main 9f9 / SHA 85670993ACD94B10DF0D591EB655732AD10EC1C45CA62A6D7BC91E0AD6567A89，不能把新 synthetic 布局复核等同已安装 UI 更新或真实服务流程完成。

## 实际 main release 与 UI-only 部署失败 checkpoint

以下时间均为 UTC。本 checkpoint 依赖 #60 合并，仅更新计划与本报告，不修改产品或冻结现场工具，不重跑部署。交付为失败、回滚、精确安全退役及独立核验事实；安全收尾通过与部署验收失败分开。

在 tracked-clean main b8e3d4ccc627ac5b6bc8073510942134ac8dde69 正常执行 release UI build（--locked / --offline），9.81 秒成功，源码树与批准的最终 head 相同。独立保存产物与 manifest，未混用 debug A9D22D 或较早 release UI：

| 项目 | 公开来源 / SHA / 大小 |
| --- | --- |
| 新 release UI 候选 | F1AB88070526B8BE42A3DD5AAC54640B56099A16FB3FBCB8903A02CBA7D93689，6596608 字节 |
| 构建 manifest | AB0D06915482096A5D4B3D6A47352E79F5BF7953A4B2442FCB5A7E93BE0F0CC2，记录实际 b8 来源 / toolchain / lock；installation_performed=false 为构建时事实 |
| Cargo.lock | F2D3F288A279588542E0A13623B37D974E9A9E5CEA4F4187E0B30752F40D2285 |
| 部署 driver | 3875AAC2DBB0A56A0457AD5CEBCFB7A7A444CDB70D7158E5B51DD018C09B4487；源码 / 首失败 receipt 保留 |

主代理在本轮现场授权下唯一手动 UAC 启动该候选。driver 曾将 F1 复制到 ProgramFiles，复制后快照的新 UI / CLI / clash / Wintun 四 hash 与当时预期匹配；随后失败并仅回滚 UI，不能写成「从未复制」。原 UI 856 的受保护备份保留，主代理另行核对 ProgramFiles 已恢复旧 856；CLI 04D、clash 35FB、Wintun E5DA 没有替换。

| UTC / 阶段 | 事实与判定 |
| --- | --- |
| 10:19:44.508，首 SYSTEM proof | quiescent / success / safe，无 DNS 补偿、无 SCM fallback；被父校验接受，accepted proof 数为 1 |
| 10:20:05.251，第二次手动触发后的新 proof | 当前执行标识的新 quiescent proof 出现，但 TaskInfo LastRun 未超过 armPrior；父校验没有确认本次执行，不能补造第二个 accepted proof |
| 10:20:08.982，部署结果 | success=false，stage=final_system_proof，failure_line=67 / proof_without_actual_run；final proof 未接受，UI rollback=restored，整组部署失败 |
| 10:26:47.303，只读快照 | 当前 proof 仍为 10:20:05；Task Ready / LastResult 0，LastRun 转 UTC 为 10:19:19、Kind=Local，与 armPrior 相等，runAdvanced=false；WD / 未知命令行计数均零 |
| 10:29:29 / 10:29:55.102，既定 timer | 既定 scheduled tick 已介入，后续当前 proof quiescent / safe / noComp / noFallback；这是新的安全事实，不倒改失败部署 |
| 10:32:31.853，首清理候选 | inspection_complete=false / task_inspect，snapshot=null、未删除任务、未作控制；当时没有异常类别，不把后来发现的 NextRun 空值断言为这次失败根因 |

工作区失败 receipt 的 ledger 为 ever_failed=true / count 1，而受保护 ledger 仍为 false / count 1；父 catch 更新内存失败标志后没有把该失败持久化，是保留的工具证据缺口。不能用受保护 ledger 的 false 值声称部署成功。上述 Task 历史字段持续未前进的原因也未确定，没有先归因为缓存、延迟或产品问题。

### 仅安全退役与独立最终核验

后续独立候选保留首次清理源码及结果，只采固定身份布尔、类型、日期 / 时间、计数；不输出原命令行、SID 或配置，不启动 / 重置任务、解锁、断开、操作服务或复制安装文件。读取函数允许 actual NextRun 缺失并保留 null / type，在已严格核定的 once boundary 上作近时触发判断；历史 LastRun 是否推进只作证据，不能阻止其他严格安全门槛全部满足后的自有任务退役，更不能借此接受部署。

Windows PowerShell 5.1 的 37 项 pure 断言通过：包括实际 JSON 往返、原 identity 函数对 fake Task 的同 UTC / missing / wrong boundary、两个真实读取函数面对 fake TaskInfo 的 null / empty NextRun 与过期 fallback。主代理独立复核同样通过；它们不是真实 Task 注册或部署测试。

10:48:48.037，主代理唯一执行安全清理候选：inspection_complete=true / retired_safety_checked / retired=true。严格 identity 全部布尔通过、边界 UTC 相同；actual NextRun 为 Missing / null。Task LastRun 转 UTC 为 10:29:29、Kind=Local，已超过原 armPrior；matching 当前 proof 为 scheduled tick 后的 10:29:55.102。Ready / LastResult 0、有效 quiescent proof、原旧 UI 856 完整基线、native WD 与未知命令行计数零等门槛全部满足后，只注销该精确任务，再核四 hash / 同服务 PID 与 creation / 同网卡 DHCP / 原全表路由 / github.com:443 / 全资源与任务零。没有重写原 proof、ledger 或部署失败 receipt。

10:52:08.315，另行只读核验 success / read_complete：Current Idle / 无待清理 / Clean、同网卡 DHCP、原全表路由 hash、github.com:443 可达、服务运行，UI / sidecar / TUN / guardian / 两类任务全零。两份安全结果均保留 functional_case_pass=false / original_deployment_failed=true。主代理只接受安全收尾，不接受部署；F1 仍是候选，ProgramFiles 为旧 856。

下一阶段先只读审查新部署工具 Plan，优先保留两次 proof 而最终仅观察既定十分钟 scheduled tick，不再手动启动第二次；同时将 catch 失败标志立即持久化，保留所有前失败。该方向随后获准实施，结果见下一节；原失败目录没有重跑，部署门槛没有降低。D pending，E / F 继续等待；既有许可证分发缺口不变。本次文档只做相对链接、隐私字面量与 diff 检查，不重复产品或真机操作。

## Scheduled-final 候选：复制前失败与安全收尾

本节依赖 #61 双绿合并后的 main 8f64081d8445b074d3f565214d74532e55068167，只记录独立新工具的有限事实。范围仍为 UI-only 部署准备；复用实际 b8 来源的 release F1 / manifest AB0D，不把文档 main 当作二进制来源。旧部署失败、回滚、清理失败及全部原 receipt 保持冻结。

新 driver SHA 32D370CE85279774319F22666F397892FDBD2F3AC43015B74D3DF21B6FC189BF 经 Parser、Windows PowerShell 5.1 的 91 项 pure 断言及主代理独立复核后冻结。合同覆盖 scheduled 观察不启动任务、nullable NextRun、提前执行拒绝、失败先持久化及失败标志不被后续 proof 清洗；pure 不等于真实 Task / 部署覆盖。交付为失败 checkpoint、安全退役与独立核验，不修改产品或既定超时。

| UTC / 阶段 | 已确认事实 |
| --- | --- |
| 11:25:18.929，受保护首失败 | code=deadline_boundary_mismatch，stage=first_system_proof，line=87；受保护 firstFailure 与 ledger ever_failed=true 一致 |
| 首次 Arm 读回 | NextRun=11:35:35，与所存 once boundary=11:35:18 不一致，严格相等校验失败；没有手动 Start，没有复制 UI，first / final proof 均未接受 |
| 11:35:26.970，Safety proof | quiescent / safe，无 DNS 补偿或 SCM fallback；只作为安全事实，不补造部署 proof |
| 11:35:30.472，父观察 | Task Ready / LastResult 0、native WD / 未知命令行计数零、NextRun Missing；所读 LastRun 转 UTC 为 11:35:35，晚于该观察时点；保留矛盾字段，不归因缓存、时钟或任务服务 |
| 11:35:30.557，部署结果 | success=false / first_system_proof / line 87，copy=false、rollback=not_needed、persistenceGap=false；ledger ever_failed=true，只有 1 项 Safety，整组失败 |

本次未触达最终 Observe-ScheduledProof 部署分支，不能将 timer 后的 Safety proof 视为该分支实测覆盖。仅只读发现组草稿未运行。ProgramFiles 始终保持旧 UI 856；CLI 04D、clash 35FB、Wintun E5DA 不变。旧组曾复制后回滚的历史事实不因本次 copy=false 而改变。

### 精确退役与独立核验：只接受安全收尾

安全 reader SHA CC29B9CC51F2607E30977C160E6654D9D2EBAE64F74534416D5986AB3A467264 沿用已审读取 / identity / nullable NextRun / 无 owner 门槛，37 项 WinPS5 pure 断言通过。11:42:40.309，主代理执行后 inspection_complete=true / retired=true；全部身份布尔通过，trigger 与 control boundary 均为 11:35:18、String、同 UTC，LastRun 转 UTC 为 11:35:35、Kind=Local，actual NextRun Missing。严格 matching quiescent proof、Ready / LastResult 0、native WD / 未知命令行零及完整旧 UI 856 基线均通过后，仅注销该精确任务。

退役前后四文件 hash、同服务 PID / creation、同网卡 DHCP、原全表路由 hash、github.com:443 均符合基线；退役后 CLI session / sidecar / UI / TUN / guardian / 两类任务 / native WD / 未知命令行计数全零。原 receipt、proof、ledger 没有被重写。

独立只读 verifier SHA 238305ACF3B07F35B86AD7FFE07A04E4D618F5EE038BCC239DF76F3DD66CA01D 于 11:46:59.628 成功 read_complete：Status Idle / Clean，Diag Current Idle / 无待清理 / Clean、同网卡 DHCP、原全表路由 hash、github.com:443、服务运行、精确任务不存在，UI / sidecar / TUN / guardian / watchdog / limited 全零。11:47:43 主代理仅接受安全收尾；functional_case_pass=false、原部署失败保持不变。

下一步依赖本 checkpoint 审查、Windows / Ubuntu 双 CI 与合并，只读比较 TaskScheduler 时间字段的来源，再提出有证据的独立验收 Plan。不得修改 OS 时钟或任务服务，不以容差降低既定部署 gate，不重跑冻结目录，不增加产品超时或新 UI 组；若时间来源仍缺证据则记录缺口并停止部署准备。D 仍 pending，E / F 及许可证分发 gate 不变。本次仅检查文档链接、隐私字面量与 diff，不重复产品测试或真机动作。

后续只读历史查询、独立 noop 自然 SYSTEM 时间采证与精确安全退役见[任务时间 checkpoint](rust-hardening-d-task-timing.md)。只接受有限采证 / 安全收尾，原部署与 noop 合同仍失败；历史时间差异不据此归因，已安装 UI 仍为旧 856，D / E / F 及分发门槛不变。
