# D：任务时间字段与独立 noop 采证 checkpoint

本报告基于 main 3d43311f9c71e73a59d1c12a7ef94d68bfd25074（#62 已双绿合并），时间均为 2026-11-29 UTC。依赖此前两次失败部署的精确安全退役，范围仅为只读历史查询、单次独立 noop timer 的有限时间采证及其安全收尾。交付为本报告与计划引用，不修改产品、冻结工具或系统；不重跑现场组。原 [UI-only 部署失败](rust-hardening-d-fixed-window-layout.md) 不倒改为通过。

## 历史字段：事实与缺口

StartBoundary 是定义中的触发器激活时间，NextRunTime 是下次计划运行时间，LastRunTime 是最近运行时间，不能单独充当本次执行标识的 acknowledgement。构造时存下的 boundary 与注册后定义读回也是不同采集来源；CIM 与 COM 访问路径不自动构成独立因果证据。各次读取顺序执行，并非原子快照。[Microsoft StartBoundary](https://learn.microsoft.com/en-us/windows/win32/taskschd/trigger-startboundary)、[NextRunTime](https://learn.microsoft.com/en-us/windows/win32/taskschd/registeredtask-nextruntime)、[LastRunTime](https://learn.microsoft.com/en-us/windows/win32/api/taskschd/nf-taskschd-iregisteredtask-get_lastruntime)。

主代理只读本机 ScheduledTasks CDXML 源确认：Get-ScheduledTaskInfo 调 GetInfoByName / Object，输出 MSFT_TaskDynamicInfo；NewTrigger 返回 MSFT_TaskTrigger，At 绑定 DateTime、RandomDelay 绑定 TimeSpan。这只说明接口和类型来源，不能据此解释旧记录中的差异。

| 只读采证 | 原样保留的结果与限制 |
| --- | --- |
| 11:59:56.539–56.606，固定 Operational channel metadata | enabled=false、record_count=null、log_mode=Circular；原投影按字段检查顺序给 gap=invalid_metadata，未修写为其他结论，没有读取事件 payload |
| 12:09:08.168–08.280，首失败部署历史窗 | 固定 10:18–10:31 窗口，精确任务过滤，no_matching_records / read_count=0 / invalid=0 / truncated=false |
| 12:09:08.283–08.301，第二失败部署历史窗 | 固定 11:24–11:37 窗口，精确任务过滤，同为 no_matching_records / 0 / 0 / false |

两个查询均有最多 128 事件的上限，没有重试、启用日志或改变保留设置；没有保存 Message、原始 XML 或事件敏感内容。禁用通道或无匹配记录不证明历史未执行。旧任务已经退役，当时的实际 RandomDelay / 定义 XML 未保留，不能从后来构造的任务补造历史值；历史原因仍未确认。

另一次当时 PS7 / PS5 嵌套运行的只读时钟采样中，PS5 child UTC / QPC 位于 parent 区间内，parent wall 约 0.43697 秒、monotonic 约 0.43813 秒，未复现固定 17 秒跨 runtime 偏移。首份派生差值受 PS7 JSON 自动日期转换后再转字符串丢失小数影响；后续保留字符串日期的分析已另存修正。该方法限制与这一有限采样都不能解释历史差异，也不能证明系统时钟或 Task Scheduler 有缺陷。

## 单次自然 SYSTEM callback：有限采证，不接受原 probe 合同

独立 noop parent SHA 23BD24D2D883BB06D89AC36B067354FF54A9D80FDEA286AEDD966CEA2C009210 经主审、Parser 与 WinPS5 实际子进程 53 项 pure 断言后冻结，由主代理单次通过 RunAs 发起提权，UAC 交操作员处理。pure 没有注册真实任务或调用 CIM / COM。实际组只注册一个独立 SYSTEM / Highest once noop timer，不调用 Nextfo、CLI、守卫、DNS、路由、网络、服务、安装文件或 GUI；manual_trigger_count=0，没有 Start / Run / rearm。

原 due=12:40:15，以 arm 采样后的 UTC 加十分钟向上取整至整秒。保留 arm UTC / QPC 区间及正 frequency，使用保守 QPC 上界；要求 IsHighResolution=true、相同 frequency，跨线程 ±1 tick 的次序歧义只记 timing_unconfirmed，不作为允许提前的容差。QPC 用作同机间隔证据，不是外部 UTC 权威。[Microsoft QPC / Stopwatch 说明](https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps)。

| 项目 | 实际事实 |
| --- | --- |
| 首失败 | task_acl_changed / register_once，12:30:16.597730；原 strict predicate 要求两个 ACE 且 DACL protected，实际未满足，失败先持久化 |
| 自然 callback | SYSTEM=true，entry=12:40:15.2247768，end=12:40:15.6061947；entry 比原 due 晚 224.7768ms，未手动触发 |
| QPC / owner | high-resolution、same frequency=10000000；entry 超过保守 due 上界 2265670 ticks，noearly 通过；owner_observed=true，持有 native handle 并确认实际退出 |
| 时间字段 | 本组触发前 Next 与触发后 Last：CIM 转 UTC 为 12:40:40，COM 为 12:40:15，定义也为 12:40:15；仅记录这组 25 秒差，不推定缓存、时钟、OS 或历史根因 |
| parent 结果 | 12:42:16.170，success=false、definition_complete=false、persistence_gap=false、registered_once=true、task_removed=false；manual=0，samples=41，原 source / 结果冻结 |

实际 Task ACL 为三个 Allow ACE，仅 System / Admin：System mask 2032127、Admin mask 2032127、System mask 1179785；DACL protected=false。原 strict gate 因此仍失败。后续 GetSecurityDescriptor owner 投影为 Admin，owner_is_current_user=false；不保存 SID 或原始 SDDL。

退役前 RAM-only 定义 XML 投影成功：trigger_count=1、time_trigger_count=1、StartBoundary=12:40:15；RandomDelay 元素缺失、ticks=null，Repetition / Interval 元素均缺失。构造时 zero 与注册后缺属性 / 缺元素分别保留，没有把 missing 自动当作已验证 runtime zero。

微软说明 SetSecurityDescriptor 可指定 TASK_DONT_ADD_PRINCIPAL_ACE（0x10），该标志阻止添加 context principal 的 allow ACE；冻结源码使用 flags=0。这与额外 principal ACE 的观察相容，但并不单独证明具体 mask、数量或 protected bit 的形成原因。RandomDelay schema 的 minOccurs=0、default=PT0M 是文档默认语义，不能倒补旧 case 的 XML，也不把本组 missing 改写成原严格合同所需的 runtime zero 证明。[SetSecurityDescriptor](https://learn.microsoft.com/en-us/windows/win32/taskschd/registeredtask-setsecuritydescriptor)、[TASK_CREATION](https://learn.microsoft.com/en-us/windows/win32/api/taskschd/ne-taskschd-task_creation)、[RandomDelay schema](https://learn.microsoft.com/en-us/windows/win32/taskschd/taskschedulerschema-randomdelay-timetriggertype-element)。

## 精确安全退役与独立最终核验

主代理确认 parent 实际 terminal 后，按固定失败结果 hash 审核新的退役候选 A4E1826DBF2B489A245A7E39E15EEF5BAEDFED55FB8D2C75511FFFCC55BAEB33；WinPS5 pure 16 项通过，仅测安全合同 / XML 隐私投影，不是真实退役证明。安全合同只允许本组实测的三个 System / Admin ACE tuple，不修改任务 SD，也不改变原 probe 的失败 gate。

12:47:37.213，主代理唯一执行精确退役：safety_cleanup_success=true / retired=true / retired_safety_only。当前 action / principal / trigger / boundary 严格匹配，completed SYSTEM / noearly proof、双 API Ready / result 0、native / unknown owner 0、held handles 已退出，才注销该精确任务；随后 CIM / COM 确认不存在、native owner 0。定义白名单和 owner metadata 在删除前保留，没有落盘 raw XML、参数或身份值。

独立只读 verifier FD0FBC58685F58666C1F0C2B8AB04B4A71FA05E538D47DAD6FD5A16C0D6D510D 于 12:54:33.374 成功 read_complete：精确任务 CIM / COM 均不存在，native / unknown callback 0；旧 UI 856 / CLI 04D / clash 35FB / Wintun E5DA 四 hash 匹配，Status Idle / Clean、Diag Current Idle / 无待清理 / Clean、同物理网卡 DHCP、github.com:443 可达、服务运行，UI / sidecar / TUN / guardian / watchdog / limited 全零。此前基线的全表路由 hash 相等仅作诊断布尔，没有借此修改 / 恢复路由或建立新基线。

| 冻结结果 | SHA256 |
| --- | --- |
| 失败 parent | 2E2D8C354E52F82943F829C79521EF08EC266AE096B9A4F3194201950142D738 |
| 精确安全退役 | ED6C26B516478D01AC37E7D8D605E06E99C7228816A8ACD1016EE40E520F865B |
| 独立最终核验 | AF2FC95F8033B32A8CA7B7C6E423C2BB970A06EABA3C61D8985D28AA137259AC |

12:55:23 主代理只接受安全收尾和有限自然 SYSTEM 时间采证，原 probe 合同仍 FAILED，旧部署与整个 D 均未通过。noop 不能替代真实 Nextfo watchdog 连接态恢复证明。已安装 UI 仍为 main 9f9 / 856；b8 / F1 仍是未验收部署候选，没有新复制或安装。

## 下一阶段依赖与停止条件

依赖本 checkpoint 文档审查、Windows / Ubuntu 双 CI 与合并，再由主代理审核独立真实 watchdog / UI 部署验收 Plan。以真实 SYSTEM 入口 UTC / QPC、明确任务权限和定义语义验证执行；CIM 日期不单独充当本次执行 acknowledgement。不再扩探针，不启用日志或修改 OS 时钟 / 任务服务，不增加产品超时、不降低 fail-closed 门槛、不洗旧失败；若执行身份 / 定义 / 恢复证据仍不足，停止并报告缺口，不能以 noop 的成功片段替代真实恢复验收。

D 的完整 UI / 其他 DPI / 并发 / 控制交错 / 网络变化仍待验，睡眠硬件未覆盖，E / F 继续等待 D；既有许可证分发缺口仍阻断公开二进制发布。本 PR 仅检查相对链接、隐私字面量与 diff，不重复产品测试、部署或实机操作。
