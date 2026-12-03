# P0-2 D1：生产只读 Windows collector 设计

日期：2026-12-04（Perth）；main `b6ea06bbf0ba35ba1f5b3abefc00eeef4536c878`。
**仅设计；P0-2 未验收，不授权 D2、OS 查询或 E 现场。** 不把 collector 的事实摘要当独立路径证明。

## D1 阶段计划（先于实施）

- 依赖：[A–F 计划](../plans/front-quality-p0-2-readonly-detector.md)、[B 合同 #146](front-quality-p0-2-input-contract.md)、[C #170](../reports/front-quality-p0-2-pure-classifier.md)、[质量设计](front-quality-ranking.md)、[M5](../policy/m5-service.md)/[M6](../policy/m6-ui.md)。沿用保守 Unknown/Conflict、不自动测量/切点；不重选策略。
- 范围：核当前 API/feature/license 原材料；规定内部字段、失败传播、一次性采集与 owned-table 生命周期、fake API 测试。单一文档交付；不写 collector/classifier 代码，不改 manifest/lock/协议/UI。
- 检查：固定源码/锁/缓存 archive 身份与原许可材料、相对链接/隐私/空白/合同一致性；必需 Windows/Ubuntu CI 仅验证提交，不执行本设计的 API。
- 接受：API 候选、材料与职责边界有主源或明确 HOLD；不接受检测准确性/实际权限/硬超时/原生释放已验证。任何新依赖、权限、来源或不明语义先 HOLD；明确不兼容停止相关路径。
- 禁止：本轮调用 OS/网络/服务/WFP/sidecar、安装/签名/Program Files，运行构建/脚本/collector、读取代理值或 Clash Verge 配置/进程/端口；不下载二进制或触碰 dirty 工作区。

## 已有源码可复用与不可外推

| 主源 | 实际边界 |
| --- | --- |
| [netwatch windows.rs:23–60](../../crates/nextfo-netwatch/src/windows.rs#L23-L60) | GetAdaptersAddresses 当前从 16 KiB 起、最多四轮 buffer 试读，并复制 FriendlyName/Description/addresses；不能直接用其输出作公开 collector DTO，名称不是物理身份。D1 不选择该宽数据 helper 作为新增采集入口 |
| [同文件 notifier](../../crates/nextfo-netwatch/src/windows.rs#L119-L208) | 接口/地址通知及 CancelMibChangeNotify2 owner；不是所有 route/wake 代际的完整证明，不在 collector 中新增注册线程/回调 |
| [现有 route helper](../../crates/nextfo-dataplane/src/tun_windows.rs#L1076-L1113) / [NIC helper](../../crates/nextfo-dataplane/src/tun_windows.rs#L1146-L1215) | PowerShell 查询含 SilentlyContinue 与名称/IP/DNS字段，所在模块还有变更动作；不导入/执行该流程，不复用其空输出作成功，也不以 ErrorAction Stop 文字代替全部错误传播 |
| [C 内部类型](../../crates/nextfo-service/src/path_observation.rs) | Option 代际区分缺失和有效零；Family::Both 才有分类/测量候选；缺 Policy/独立证据必 Unknown。新 collector 只能提供事实，不把 physical+default route 转成 Direct |
| [PlanAuthority](../../crates/nextfo-session/src/plan.rs#L16-L84) | 现有 allocation identity/session/network 失效票据，不是 C 所需 service/network/wake 的完整 publisher；不能随意拷计数/填 Some(0) 或把丢失 route/wake 事件当稳定 |

## 明确且有界的 API 候选

只在未来 D2 另获释放、前置输入/limits 可验证时：同一 owning worker 的一次 collection 最多调用 **GetIfTable2Ex(MibIfTableNormal)** 与 **GetIpForwardTable2(AF_UNSPEC)** 各一次，不轮询、不尝试到成功、不调用 PowerShell/CIM/netsh，不做 DNS/socket/探测或 BestRoute 的目的地查询。不增 GetAdaptersAddresses、proxy/registry 或第三方源。
[Microsoft GetIfTable2Ex](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getiftable2ex)说明枚举逻辑/物理接口；[GetIpForwardTable2](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getipforwardtable2)的 AF_UNSPEC 包含双族路由；二者返回码是成功/失败来源，**不调用 GetLastError 替换直接返回码**。先存 rc，再作任何转换/日志；固定 enum 记录失败，不输出 FormatMessage/原始字符串。
[FreeMibTable](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-freemibtable)是两种表的对应释放函数、无返回值。成功得到非空 owned pointer 后立即放入不可复制 RAII owner；每个成功表恰好调用一次释放，转换失败、第二次 API 失败或取消亦不泄漏第一张表。错误返回/null/重复指针不按成功表盲目接管；异常组合 Unknown/Malformed 并停止，D2 须按 SDK 所有权合同源审。
字段读取必须在 table owner 活着时；先检查 row count、checked byte arithmetic/索引、显式容量上限，再投影到无 raw pointer 的事实摘要。未知/超限/空成功结果不得默认成功。OS 分配表不是不可信任意 caller pointer；fake 层传 owned typed rows，不能让 JSON/测试地址进入 unsafe FFI。
当前声明可核：[windows-sys 固定源](https://github.com/microsoft/windows-rs/blob/32c3144490c016fe496a0aed769bce60987a2e9d/crates/libs/sys/src/Windows/Win32/NetworkManagement/IpHelper/mod.rs)的 GetIfTable2Ex/GetIpForwardTable2/FreeMibTable、MIB_IF_ROW2/MIB_IPFORWARD_ROW2。它们所需 IpHelper/Ndis/WinSock/Foundation 已在[netwatch manifest](../../crates/nextfo-netwatch/Cargo.toml)；service 本身未声明 IpHelper，因此拟在 netwatch 实现私有 native adapter、以中性事实类型供 service 转换，不添加 service→Windows API 的依赖或反向 crate 依赖。这只是后继布局设计，不增加公开 wire 类型。

## 字段白名单与独立证据隔离

| 内存输入/投影 | 来源、完整性与禁止推断 |
| --- | --- |
| collection/source/collector/schema revision；service instance、service/network/wake before/after；单调 clock-domain/start/finish | 由未来可信 owner/publisher 提供，不从 caller JSON/随机常量伪造。任何缺失保留 None/Unknown；不同域/代际、重启/唤醒/未来/倒退按 C 拒绝。具体年龄/跨度/行数/容量限制必须显式审过，无默认常量 |
| interface LUID/GUID/index、type/tunnel/oper status、物理硬件证据 | 只复制用于同表关联/身份的必要字段；raw identity 留服务内存、不 Debug/Serialize。GUID/LUID 不是永恒代际，索引复用须 publisher 绑定。HardwareInterface 位的准确 SDK 映射/normal-filter语义须 D2 源审，未证只给 physical=None，绝不凭 Alias/Description/Hyper-V 标签填 true |
| route family、default/split 分类、identity 关联、候选数/完整性/歧义 | 原表中 prefix/next-hop 可能含地址，只在 owner 生命周期内检查分类，不复制/日志/落盘原值。只保留 V4/V6 覆盖与相同身份的候选事实；多默认/拆分/metric tie 或未证实际选择都 Unknown/Conflict，不猜 Windows 胜出路由或排掉虚拟项制造唯一物理默认 |
| 独立 path evidence | 本设计两个 API **不产生**；默认 Source::Unknown(PathUnconfirmed)，不是 placeholder Direct。若后继要建立已证 Direct/CurrentSession，另审实际 producer/控制事实/身份与范围，不能由本 collector 结论反证自己 |
| proxy corroboration | 本 collector 不采集；保持各 Option=None。不读取 HKCU/WinHTTP proxy 值/布尔、Clash Verge 或任何第三方。既有快照布尔不证明流量路径，更不授权新增代理来源 |
| 输出/失败 | 仅内部 typed facts/status；公开证据投影固定 enum/count/必要代际，不输出名称、原身份、IP/网关/DNS/MAC、完整路由/代理、路径/命令行、原 API message。空结果不证明没有拦截/IPv6，不新增 IPv6-absence 放行模型 |

## 错误、时限、权限与生命周期：不可证明的门保留 HOLD

每个 API 分开记 ObservedComplete/Unknown/Conflict，保留第一次真实错误。Denied/unsupported/no rows/partial/overflow/malformed/clock或代际改变均传播 Unknown 或明确 Conflict，不用前一来源成功覆盖后续失败。FreeMibTable 无返回码，只能报告 owner 执行过释放，不声称有“系统释放成功 readback”。
禁止静默 PS fallback：既有 SilentlyContinue、exit0+空文本、解析失败、stderr、超时都不能转 Observed；新设计根本不启动 shell。fake 中仍需验证 SuppressedError→Unknown，防未来改动把旧 helper 混入。
进程不新增权限或角色：未来只在已审宿主/token 的 owning worker 查询，不自动提权，不切 LocalSystem、不启动 helper/Job/service。当前常规 token 是否可读取不能从文档假定；拒绝或部分访问保持 Unknown，现场权限矩阵另审。
两个同步 API 没有本设计可证明的硬 timeout/cancel 参数。只能在调用前后比较显式预算；若阻塞，不能伪造 TimedOut 后 detach/继续连接。不得强杀线程/外部进程，owner 尚未返回就保持 pending、阻止依赖它的动作；实际等待/取消/服务停止合同及有限运行时边界 **HOLD，未解决前不接生产调用**。不引入通用后台 dispatcher 或任意命令入口。
现有通知尚未证明所有路由变化/睡眠唤醒都覆盖；需要的真实 publisher、count/size/age/span policy、physical 位映射和独立 path proof 任一未知，都不能发布为 ObservedComplete 或开始测量。这些不是可以用 fake Some(0)/超大阈值填补的待办。

## 精确依赖 / source / license 材料（不扩图）

根[Cargo.lock](../../Cargo.lock)含多个 windows-sys 版本，本设计仅选 netwatch 当前 **windows-sys 0.61.2 → windows-link 0.2.1**；不拿其它版本或 MSI 工具图替代。
既有本机 .crate 原字节 SHA-256 分别 `ae137229bcbd6cdf0f7b80a31df61766145077ddf49416a728b02cb3921ff3fc`、`f0805222e57f7521d6a62e36fa9163bc891acd422f971defe97d64e70d0a4fe5`，均匹配根锁；两包 manifest 许可均为 MIT OR Apache-2.0；发布归档成员核查未见根 build.rs，manifest 无 build dependencies，windows-link 无 normal dependency。不将规范化 manifest 的 build=false 写成上游原始 manifest 存在该字面键。
两包实际根 license-apache-2.0 SHA `c16f8dcf1a368b83be78d826ea23de4079fe1b4469a0ab9ee20563f37ff3d44b`、license-mit SHA `c2cfccb812fe482101a8f04597dfc5a9991a6b2748266c47ac91b6a5aae15383`，MIT 署 Microsoft Corporation，未见额外根 NOTICE。固定 [windows-link 来源](https://github.com/microsoft/windows-rs/tree/d468916ac27a36fb8a12bafc1bf5c0ec2fe92238/crates/libs/link)为链接声明宏，不是本包携带 iphlpapi.dll；本设计使用操作系统 API，不分发系统 DLL。
只读选中声明文件 SHA `a36f9f6369d37b16efcc32269998d315b8155b35a760e2eceb1c42e91f82136a`；windows-link src/lib.rs SHA `ca9cf5a2a97cf72d855c677c936355b6d29e41682e5abfa505f28b3d216b5333`。材料身份/许可路径可核，不作整个 Windows/产品图法律放行；后继若新增 feature/package/resource/权限须另审，不能静默扩大。

## D2 fake 合同与 E 门（尚未执行）

D2 先交独立代码/源审，所有真实 FFI 只在未调用 native adapter，测试注入 typed fake：恰好一次 API/零重试；第一表成功第二表失败/取消/转换失败时 owner 正确释放；rc失败/null、零行/超限/畸形/重复身份；两族不足、多默认/拆分/metric不明、名称不作证据；代际 None/有效零/变化、同域边界、缺 policy 与 pathproof、guard优先和错误不被覆盖。fake 计数只证明调用链，不冒真实 pointer 或 OS 清理验证。
D2 的纯测试不得启动真实 collector/PowerShell/API/sidecar；正常入口保持未接线，fmt/strict clippy/相关测试、Root source review、精确依赖/材料与必需 CI 后才接受离线代码。上述 hard-timeout/publisher/limits/bit mapping 门须明确处置，不能靠“已能编译”放行生产接线。
E 仍需独立释放和[A–F ground-truth 矩阵](../plans/front-quality-p0-2-readonly-detector.md)：每格三次、false-direct=0、Unknown单列不算可靠检测、direct-control false-positive即HOLD；无充分路径事实不把系统代理布尔/TUN标签当样本。不得读取/切换 Clash Verge 或路由/代理，任何真实路径试验另审授权。
本轮只完成文档/缓存 tar 摘要及固定公开源码/官方文档读取，未调用上述 API、脚本或构建。P0-1/P0-2/N、R2/R4、签名/VM/发行门均不变。
