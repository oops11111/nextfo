# D：mutex requested rights 与 progress 1175 checkpoint

本报告基线 main `adfffa0f54f64c3953b62b28a60c36589e535c70`；现场时间均为 2026-11-29 UTC。
仅接受安全收尾与父仍存活时现存 Global mutex的 SYSTEM callback有限角色事实；S / case仍失败，D pending，E / F等待。
[前次 PS5 / progress失败](rust-hardening-d-service-runtime-ps5.md)与[父存活、缺失对象证明](rust-hardening-d-missing-mutex-proof.md)保持各自结论，旧失败不倒改。

## 3465：恢复读取拒绝，独立安全闭合

progress发布 / RWD reader纠正后，首个十分钟未出现发布失败或 gap；父等待保持至当前 failed callback完成及 native / unknown0才终态，有 receipt。
自然 SYSTEM entry=21:43:04.2251411、entry_clock=not_early，但 callback_main记录 access_denied / HResult -2147024891 / line90，safe_recovered=false / Task result1；结合源码该行与后文 Local对照定位到 ReadRuntimeMutexFacts.GetAccessControl路径，不补写原始堆栈。
generic callback_clock_or_identity_failed不是独立时钟根因；candidate / UI / helper / corpus均未触达。

21:45:11默认 verifier安全快照通过，但 Task计数1，所以整体 exit1。21:48:24另审精确退役 exit0；21:48:53.0625767独立固定 verifier exit0、task absent、system_changes=false，全基线 / 12类资源0，原04D同实例。
主代理只接受该次安全收尾，原 failed proof不改；验收记录 SHA256 `EE0484A789D8002556FE9C9368667117D11AA961813C6D919E436FC64165B76F`。

## 单次 Local机制对照与一行纠正

一次普通 WinPS5 Local测试，只创建一个当前用户默认 security descriptor对象，creator持实际 handle；不改 ACL，不用 Global或真实运行组。
默认 OpenExisting成功，但同一实际 ReadFacts读取返回 UnauthorizedAccessException / -2147024891；指定 Synchronize | Modify | ReadPermissions后，同 reader成功。
21:52:16.1847255–21:52:16.3940950单次对照 exit0；creator与两个返回句柄均 IsClosed=true。只证明 requested-handle-rights机制，不证明 SYSTEM / Global策略或完整恢复。

后继只改 OpenRuntimeMutexHandle一行请求上述三项 rights；strict ReadFacts / TestFacts / Create分支及其他16源逐字节不变，不修改 ACL、允许主体、权限策略、产品或预算。
Rust三份 EXE / manifest保持实际794来源 candidate1E9 / helperE152 / token工具原字节，不重编、不重标。新 bundle SHA256 `8C87816E08635CE4BE791906B813BEFBA9F6ED057C558B56164159330A9A1968`。
实 PS5四套58 / 126 / 75 / 49均 exit0，17 Parser0；主代理独立源码 / artifact / 完整 PreflightOnly审核通过后才单独批准唯一现场，没有重复 Local对照。
这些纯测的 fake Task / timing与实际系统角色分开，不把计数当现场证明。

## 8C：现存对象读取走通，逻辑发布失败

| UTC / 项目 | 固定事实与边界 |
| --- | --- |
| 22:01:43.9609303 | 不可变首失败 progress_publish，first_proof，line40；secondary io / HResult -2147023721，即 Win32 1175 / ERROR_UNABLE_TO_REMOVE_REPLACED |
| 后来文件元数据 | 一个非空296B临时文件，LastWriteUtc=22:01:43.9392453；不是当时逐步写入观测，不能倒推瞬时文件状态或具体 locker |
| 22:10:50.234723–22:11:04.7231101 | 自然 SYSTEM callback success / safe_recovered=true、not_early、secondary空；父观测 held_exited=true、native / unknown0。该次现存 Global mutex完整 strict ReadACL路径实际走通 |
| 父 / supervisor / launcher / host | 父等当前 callback完成才退出；launcher / host exit1，UIlaunch0；case仍 failed / gaptrue、measurement=false |
| 未触达 | candidate / helper / corpus0，没有候选转换或 S关联测量，不升级为 killed-parent恢复或可用性验收 |

1175不是 Win32 32 sharing violation，也不是旧62D ArgumentException。微软 [ReplaceFileW文档](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew)说明该错误无法移除被替换文件、两文件保留原名；该定义不识别本案具体 locker或底层原因。
主代理静态类型检查确认 FileShare按位或结果为 enum7，不是误选 FileStream的 bufferSize重载；没有追加该分支对照或先加 I/O重试。

## 本次精确退役与独立终核

| UTC | 单独安全事实 |
| --- | --- |
| 22:12:42 | 默认独立 verifier全安全基线 / 同04D实例 / matching safety proof / native0unknown0，但 Task计数1，整体 exit1 |
| 22:14:26 | 另审 RetireIfSafe exit0，exact task absent、12类资源0 |
| 22:15:33.9332932 | 新结果目录的17源 / pins逐 hash同 verifier默认独立检查 exit0：完整基线、同04D实例、12类资源0、native0unknown0、system_changes=false |

最终 Status Idle / Clean、Diag Current Idle / noPending / Clean、同网卡 DHCP、原全表路由 hash、网络可达、四安装 hash及服务配置符合基线。CLI仍04D；UI仍实际 b8来源 F1，clash / Wintun不变。
主代理验收记录 SHA256 `E5B6A619155EBA993D41280948DA5198ED55F5C4B7075931A3BE76ABA7B8BB35`，范围仅本组安全收尾与上述 callback有限角色，原8C case永远失败。
observer仅离线绑定后继 source并通过51项纯 fixture和主审，从未实际读取受保护 ready / final，不补造两role或 token测量。

## 下一依赖与停止条件

本 PR仅交付报告及计划引用，检查相对链接 / 隐私 / 空白 / diff，不重复实机，不提交忽略目录工具 / 原始记录 / binary。
下一步只拟窄 Plan并另审：单次逻辑 public progress发布可否对同路径 / 同 temp / 同 payload的1175，最多3次、最多100ms再发起窗口重新调用 File.Replace；每次先确认官方 names保留条件及 temp / 旧目标字节 hash仍符合预期。
每个已恢复1175也须保留有界诊断 / 最终 receipt，未知 / 其他码 / 校验错 / 上限溢出 / 记录丢失或逻辑发布未完成仍按原 fatal处理；不同于清除旧首错筛绿。
只涉及内部 hint元数据 I/O，不重放 protected控制 / proof或 CLI / SCM / Task / WFP；不增加60s / 120s / 2s预算，也不声称同步 native调用可强制100ms取消。本 PR不实现或运行该 Plan。
原78+2超时、Medium native拒绝及全部旧失败保留；26视图布局有限 gate保持，不新增真实150节点 I/O要求。其他 UI / 真实 UAC取消 / 订阅 / 控制交错 / 并发可用性 / 换网与硬件未覆盖仍待验，公开分发许可证及 E / F门槛不变。
