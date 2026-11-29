# D：PS5 启动前检与 progress 失败 checkpoint

本报告基线 main `e3ad9f892ced118bdd11962cdc8681ee12bcc53d`；现场时间均为 2026-11-29 UTC。
本阶段只接受最终安全收尾，S 测量仍失败，D pending，E / F 等待 D。
[前次 S 窗口失败](rust-hardening-d-service-runtime-window.md)及[父仍存活的缺失 mutex有限证明](rust-hardening-d-missing-mutex-proof.md)保持各自结论，不倒改旧案。

## 启动失败与离线环境对照

首个普通 UI host包实际启动时，PS7 wrapper通过原始 .NET ProcessStartInfo启动 WinPS5 supervisor，立即 exit1、stdout0 / stderr388；没有 bridge、UAC父、Task、candidate / UI / helper或 corpus。
原 stderr按当时契约在 RAM丢弃，现场精确异常仍 unknown，不能补写成已证明的 Get-FileHash异常。

离线对照中，dot-source默认 host没有改变 wrapper目录 / pin变量；同参数无害子脚本成功。
实际 supervisor前缀在桥创建前截断：PS7 raw.NET→WinPS5本地出现 CommandNotFoundException / HResult -2146233087；显式 PS5 parent成功；仅移除子进程 PSModulePath也成功，没有改全局环境。
这些结果仅证明本地可重复的模块继承差异，不能回填原 stderr或断言现场精确根因。

后继普通 launcher保持前驱14脚本、三份 EXE及 build manifest逐字节不变，只新增 launcher / 纯测试；默认无 I/O，显式运行前要求 WinPS5/Desktop、模块 metadata及 source-bound无害前缀前检。
实际 WinPS5 48断言 exit0、16脚本 Parser0；主代理独立48项及完整 PreflightOnly通过后，才单独发起新运行。host72 / full-S126仍是各自既有纯证据，不与48项合并冒充新覆盖。
新包 SHA256：`62D2E67A85211846D15DBE9ED9A34AD4B6CF435B43983A4C5DFD355A6A87F683`。Rust仍实际 main794来源 candidate1E9 / helperE152，token工具与 manifest未重编或重标；UI保持实际 b8来源 F1。

## 新运行：启动通过，首 proof阶段失败

| UTC / 项目 | 固定事实与限制 |
| --- | --- |
| 启动 / 前检 | 显式 PS5普通 launcher通过此前启动点；实际 supervisor / parent身份与同启动唯一桥绑定成功，普通 host已预启动并输出 HOST_WAITING |
| 后来检查的文件元数据 | Length0、LastWriteTimeUtc=21:02:25.6991411，比首失败早约20ms；不是当时逐步写入观测，不能将空文件状态倒推到该瞬间或据此确定失败组件 |
| 21:02:25.7196527 | parent不可变首失败 unclassified_error，stage=first_natural_proof，runtime-state line22；secondary=safety_observe / argument / HResult -2147024809 / line22 |
| supervisor / launcher / host | 均 terminal exit1；launcher确认 bridge_bound=true、stdout0 / stderr0；parent有终态 receipt，不同于前次丢失终态的失败 |
| 未触达 | candidate_started=false，CLI复制未触达、helper=false、UI launchCount0；无 corpus，不能补造服务 / guard时长或 token关联结果 |
| due21:06:08后 | 当前 invocation的匹配安全 proof已存在，native WD / unknown均0，安全快照通过；这不是独立重验完整 not_early timing合同或自然 measurement proof |

line22同时包含 ConvertTo-Json、Join-Path与 Set-Content UTF8，行号和固定 argument分类尚不能确定组件。
源审另发现 Wait-RuntimeFinalOwners只在 registrationUnknown时强制等待当前 callback完成；已知注册的 Ready-before-due / native0可结束等待，不能视为未来任务已经完成。该工具缺口不等于 line22异常根因。

## 独立安全闭合

| UTC | 单独安全证据 |
| --- | --- |
| 21:07:04 | 原默认 verifier安全快照及 matching_current_safety_proof=true、native0 / unknown0，但 Task计数1，所以整体 exit1；不把快照成功当作完整清理 |
| 21:08:06 | 单独审核的 RetireIfSafe精确退役，exit0，Task及12类资源0；原04D同实例 Running，守卫 / DNS / 路由 / 网络 / 四hash / 服务配置基线通过 |
| 21:08:56.6368026 | 新结果目录的独立默认 verifier，16源 / pins逐字节相同，exit0；task absent、system_changes=false，全基线及12类资源0 |

最终为 Status Idle / Clean、Diag Current Idle / noPending / Clean、同网卡 DHCP、原全表 IPv4 route hash、网络可达及原服务同实例；CLI仍原04D，UI F1 / clash / Wintun未变。
主代理仅接受安全收尾，验收记录 SHA256 `88C002326E0257935AD7B08F2BA2F134DA07232985D8A3973111C482DFFB34F8`。
当前安全 verifier检查匹配 / safeRecovered / System / source字段，不代表主代理已读取原始 proof全部计时字段或重新统计；不扩大为 killed-parent、候选转换、S 可用性或整个 D验收。

## 一次固定离线 progress诊断：未复现

真实提取函数的连续写入、有限作用域 / 类型对照及 JSON / 路径 / 写入分段均成功；null bridge负例的参数绑定异常与现场不同。
随后仅运行一次12写 / 一个 reader矩阵：12次真实函数写入全部成功，reader exit0、136读全部 ok，stdout / stderr0；没有反复筛绿。
两个人为持读 control（FileShare.ReadWrite及 Read）都得到 IOException / HResult -2147024864，文件仍293bytes；均非现场 argument / -2147024809，不据此推定 Get-Content实际共享模式或原始原因。
所有复现仅新 workspace scratch / 合成数据，无产品 / token EXE或系统目标；结果仅是不复现及机制限制，不是对真实失败的否定。

## 下一依赖与停止条件

本 PR仅报告与计划链接，检查文档相对链接、隐私、空白和 diff；不重复产品或现场测试，所有旧包 / receipt冻结。
本 checkpoint主审及双 CI合并后，再单独审核极窄工具纠正 Plan：progress按组件保固定错误，以既有 NullString原子发布模式避免空 / 撕裂快照；失败须 sticky veto测量，但不能结束既有 safety proof观察；须保留直接阶段发布失败时拒绝推进业务的门槛，具体包含边界另审。
所有仍存在的当前 invocation，无论注册已知或未知，须完成 callback或严格证明 absent才释放 owner；不将 Ready / native0当作未来任务已结束。只用真实体及 fake时间 / Task / 文件错误测试，不改产品、预算、Rust产物或构建新控制框架。
未获后继批准前不实现纠正或重跑。原78+2超时、Medium native拒绝与各旧失败保留；26视图布局有限 gate已接受，不新增真实150节点 I/O要求。
已有真实 UI安装接受基线不重复列缺口，真实 UAC取消及其他 UI / 订阅 / 控制交错 / 并发可用性 / 换网 / 硬件未覆盖继续保留；E / F及公开分发许可证门槛不变。
