# P0-2 D3a：代际 publisher 来源与生命周期合同

日期：2026-12-04（Perth）；基线 main `4d3925c4a8632a1dfb01beefb5d3c5166afa104e`。**仅设计；P0-2 NOT ACCEPTED，不授权 publisher 实现、注册回调、collector 接线或现场。**

## 阶段计划与依赖

- 依赖 [B](front-quality-p0-2-input-contract.md)、[C](../reports/front-quality-p0-2-pure-classifier.md)、[D1](front-quality-p0-2-windows-collector.md)、[D2](../reports/front-quality-p0-2-fact-collector.md)、[D2b](../reports/front-quality-p0-2-os-reported-flags.md)及[总计划](../plans/front-quality-p0-2-readonly-detector.md)已接受的离线子门；不改变测量准入、安全策略或历史证据。
- 范围/交付：一份 source-contract 文档和总计划状态对账；核实际 owner/事件来源、注册/取消/缺失模型及后继 fake 测试表。无代码、依赖、feature、manifest、锁或 API 入口变化。
- 检查/接受：固定源码和官方 API 语义可核、每一缺口明确 HOLD；相对链接、隐私、空白与合同一致性检查，Root pinned review、Windows/Ubuntu 必需 CI。CI 只接受文档质量，不证明事件完整性或实际权限。
- 停止：新来源/权限/依赖、未知生命周期或与 C 冲突先 HOLD；不运行 API、脚本、Cargo、产品、网络、服务/WFP、Clash Verge 或现场，不清理本地磁盘。

## 现有 producer 不足

| 固定基线源码 | 可确认与不能外推 |
| --- | --- |
| [netwatch notifier](../../crates/nextfo-netwatch/src/windows.rs) | 只有接口/单播地址两类注册；callback 只发事件、不证明 route/wake 完整覆盖。现 Drop 调用 Cancel 后释放 context，未传播取消返回码；本阶段不将其 owner 直接认定为新 publisher 的充分实现，不修改既有代码 |
| [debouncer](../../crates/nextfo-netwatch/src/debounce.rs) | 延迟合并后续工作，不是即时失效信号或数据有效期政策；现有 quiet/max-delay 不能复用为本功能的 age/span |
| [PlanAuthority](../../crates/nextfo-session/src/plan.rs) / [Windows network_event](../../crates/nextfo-session/src/windows.rs) | 已有 session/network 失效与 refresh ticket、溢出/poison 拒绝；不是 service/network/wake 完整 producer。不得把 session 计数直接改名为 service 或补 Some(0) |
| [C Epoch 与 freshness](../../crates/nextfo-service/src/path_observation.rs) | 三个 Option 代际、同一单调 clock-domain、明确 policy、before/after/current 一致；缺失不可与有效零混同。新 publisher 不得绕开该合同 |

## 官方 route 通知合同与来源界限

[NotifyRouteChange2 官方合同](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-notifyroutechange2)：AF_UNSPEC 注册本机 IPv4/IPv6 route-entry 变化；不是流量、第三方截流或 wake 证明。返回码直接捕获；成功 handle 才可拥有。InitialNotification=true 的初始 callback 仅确认注册，不代表路由改变，Row 为 NULL；false 不要求该初始回调。注册不跨进程结束/系统重启持久化，不能拿注册前快照或旧实例计数填补空窗。

同一 route callback 的调用被序列化，不推导不同注册源或 owner 线程间存在全局顺序。非 NULL Row 是不完整、OS 所有的借用数据；不能释放、保留指针或当完整路由快照。本候选只保留“失效事件”而不复制 Row/地址，也不增加 GetIpForwardEntry2 查询。初始/变化事件须区分；异常组合保留 Unknown，不把未收到事件解释为没有变化。

[CancelMibChangeNotify2 官方合同](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-cancelmibchangenotify2)：同一 handle 的 callback 线程不能直接取消自己；取消线程也不能持有 callback 等待的资源，存在死锁风险。后继 owner 必须分离关闭与 callback、检查直接返回码，并在证明不会再访问 context 前保留其生命周期。文档没有提供本设计可证明的硬期限/取消超时或事件丢失检测保证；不能把调用发出或函数名当作 bounded completion，不能 detach/强杀后继续。

固定 [windows-sys IpHelper 声明](https://github.com/microsoft/windows-rs/blob/32c3144490c016fe496a0aed769bce60987a2e9d/crates/libs/sys/src/Windows/Win32/NetworkManagement/IpHelper/mod.rs#L225-L229)包含 route 注册；[Cancel 声明](https://github.com/microsoft/windows-rs/blob/32c3144490c016fe496a0aed769bce60987a2e9d/crates/libs/sys/src/Windows/Win32/NetworkManagement/IpHelper/mod.rs#L1-L5)与[callback 类型](https://github.com/microsoft/windows-rs/blob/32c3144490c016fe496a0aed769bce60987a2e9d/crates/libs/sys/src/Windows/Win32/NetworkManagement/IpHelper/mod.rs#L3489)可核。沿用 D1 的 windows-sys 0.61.2/windows-link 0.2.1 固定归档和原始 MIT/Apache 材料；本阶段不增加调用/feature、复制源码或分发系统 DLL。不据声明存在宣称覆盖、取消或许可全图已清。

## 后继 publisher 合同（尚未实现）

| 来源/状态 | 必须保持的合同与 HOLD |
| --- | --- |
| service instance | 由真实宿主生命周期创建，不从 caller JSON 采信；新实例不能继承旧票据。具体身份构造和可信 owner 尚待独立设计，不自行选随机/时间/默认零 |
| network | 接口/地址/route 各来源健康状态分列；成功注册不等于观察连续性。任何来源缺失、部分注册、停用或未知返回均不可发布完整代际 |
| wake | 目前没有已证完整来源；不能假设接口通知必覆盖唤醒，不能用 wall clock 跳变代替 wake 事件。来源/API、feature/权限、恢复空窗及事件丢失检测均 HOLD |
| event / collection | 收到实际变化先失效，再 debounce 后续工作；初始通知不冒实际变化。before/after 票据绑定同 owner/实例/clock-domain；跨源并发、重入、关闭中、丢失或溢出保持 Unknown，不制造全局序或“稳定窗口” |
| shutdown | 禁止 callback 自取消、持锁等待循环、未确认就释放 context；部分注册后的已获 handle 仍须真实 owner 收尾。失败/未返回保持 pending/Unknown，不重放注册凑成功 |
| 输出 | 仅内部类型及固定 enum/count；不 Debug/Serialize/log 原身份、名称、地址、路由/代理、callback Row 或 API 原始消息。该合同不生产路径证明或新 sample |

## 后继纯测试与独立门

后续经释放才实现 fake 状态机；测试须覆盖有效零/每项缺失、实例更换、注册前/中/后事件、初始 NULL 通知、真实变更、每一源失败/部分注册、跨源顺序、失效先于 debounce、计数溢出/poison、关闭中 callback、取消失败/未完成、旧票据拒绝。fake 仅证明状态转移，不能证明真实 API 无丢事件、权限或时限。本阶段没有运行这些测试或建立 publisher。

以下保持分离：①同步 query/取消的硬 timeout 与生命周期；②完整 route/network/wake producer；③物理身份映射（D2b raw bits 不等于物理出口）；④生产 count/size/age/span policy（D2 两 cap 仅 Rust 投影）；⑤独立 path proof；⑥ E ground-truth/权限/运行生命周期矩阵。任一缺失不发布 ObservedComplete，不接 collector 或测量。现场注册/换网/唤醒/路径观察另计划并独立释放；P0-1/P0-2/N、R2/R4、VM/签名/发行门不变。

## 本阶段检查记录

只通过 GitHub connector/官方文档进行读取与内存编辑；系统盘此前空闲为零，未清理或写本地文件，未运行构建/测试/API。一个额外 callback 文档入口读取失败，未据其补充合同；本报告 callback 事实来自可读的 NotifyRouteChange2 官方正文及固定类型声明。相对链接/隐私/尾随空白和两文件白名单在内存检查；最终 CI 尚待本 PR 的 head，未声称本地执行通过。
