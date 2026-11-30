# D：blocked-no-session有限组与独立补充验收

文档基线 main `79d7002575549ab5e89a411ce4c4050e1e8ba749`；时间为 **2026-11-30 UTC**。本组有限 `BlockedNoSession` gate与独立安全收尾已接受；原 verifier 的 functional / measurement=false保留，另有新离线补充验收。**D仍pending，E / F等待**；[只读100轮有限gate](rust-hardening-d-combined-snapshot-acceptance.md)、原78+2Timeout及其他失败均不改判。

## 来源及离线边界

本组只执行原安装04D CLI / 服务，实际产品来源 `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`。27E仅是harness前身，79d仅是准备文档main；没有新产品构建，不执行此前622构建的CLI / UI / helper。安装04D / F1 / clash35FB / WintunE5DA及服务配置未替换；无SCM Stop / Start、安装 / 卸载、Connect或真实订阅覆盖。原rescue9C沿用，tokenE259历史build / commit linkage仍未确认。

冻结bundle SHA256 `49EED7F442464ECD96914833102F3FB3DE9C02310BE83095315DAA043331240D`。Root静态核对15源、8个whole-byte依赖及原state前缀；首个EB21纯run输出到41断言后因夹具缺少合成bridge变量而exit1，失败receipt `4858C9DFB3D137514FD45A442257A9AD24FE026E7F67619F172D074BE80513D3`保留。仅修fixture初始化后，单次明确授权WinPS5纯run最终58断言 / exit0、stderr0，15源及bundle前后哈希一致，receipt `37CFBBE2A8CED49111D469A43661EF68254B51EFAB2EB3FE6D59AAB744E5A74F`。假API顺序 / schema / 发布检查不代替native证明；Root harmless preflight另行通过。

## 唯一实机组

先取得完整自然SYSTEM proof，再arm第二次救援。原服务持续Running，父actor使用固定合成fixture建立guard-only阻断；无DNS / TUN / LAN输入。绑定第二invocation的readiness确认BlockKnown、Idle、无pending及sidecar / TUN零。普通supervisor身份gate通过后，仅一次原04D `service update-subscription --url-stdin`，输入固定非法、无scheme sentinel；不传真实URL或读取真实订阅来制造场景。

最终固定typed结果为 `BlockedNoSession`、exit1、start1 / stdin1、owner实际退出、stdout / stderr均terminal且EOF、无stream error。结果先完成临时payload的Flush / Close再单次发布final；父消费固定投影，不透传任意公开字段。正常固定unlock与最终unlock通过，所有父 / supervisor / launcher实际终态exit0。parent success / functional=true、首错null、secondary空、cleanup_failed=false、gap=false，精确移除本task；receipt `2621DDCFF85AC7457C5461DFF6E6D0F688BADABFAF4CB6A6DD15F7230CF3DBCD`。

两次自然SYSTEM入口 / 结束分别为10:04:55.2298120–10:05:09.2325996及10:15:22.2312136–10:15:36.1405034；均not_early、quiescent、success / safeRecovered，held退出、native / unknown零，无SCM fallback或DNS compensation。持续原服务实例身份保持；不将query-only服务句柄当临时进程等待其退出。

publisher记录一次自然1175：10:00:11.0844027，同一logical发布的attempt1经固定双名字节校验，82.3407ms再发起attempt2并resolved；journal完整、无gap / overflow。这仅是本组有限工具分支观测，不证明具体locker或同步native调用可在100ms内取消，不改旧1175失败。

## 原verifier缺陷与新独立离线验收分列

10:16:38独立frozen verifier实际exit0：safety=true、two_natural_proofs_valid=true，task absent，12类资源 / native / unknown全零；原文件hash / 服务配置、guard Clean / CurrentIdleNoPending、同NIC DHCP、全表routes及网络基线通过，system_changes=false。receipt `2455469C73F5A6274B593AC6CEF660D6D2497E6C0939E3FA9FB7559D38AD4C01`的 **functional / measurement=false仍原样保留**。

确定的工具缺陷是actor读取请求2048B，而冻结 `Read-Schema2Json`只允许4096 / 16384；纯fake没有覆盖此限制。Root实际WinPS5离线对同一公开start记录验证2048拒绝、4096成功。这不是产品失败，也没有重跑native / guard / update来取得不同结果。

新固定离线checker在读取前后绑定10份不可变公开记录、5源及bundle哈希，actor使用合法4096B、parent16384B，复用原实际reader / completion / actor predicates；并核对Root持有者终态、parent结果及既有独立safety / 两proof证据。唯一实际离线执行exit0，新receipt `C6CEB66C9A5CF49E9F8898077CCF11267ABC34D6F8572313BE86F113E52C589A`得到 `finite_functional_accepted=true`，同时显式保留旧functional / measurement=false。原packet、verifier及收据未修改；这是新增独立补充验收，不是原verifier原生通过，也不重新证明native基线。

## 接受范围与未覆盖项

只接受本次Some非法sentinel的有限策略拒绝及独立安全收尾。None入口仍仅源码推论；没有fetch / store计数，不能从拒绝结果宣称实测零调用。真实订阅成功 / 失败I/O、隔离 / staleRef、控制交错、完整UI及其他D组仍待各自验收，无总体性能或可靠性结论。

用户确认本机UAC关闭，[真实UAC取消有限组](rust-hardening-d-uac-cancel-live.md)仍属环境未覆盖；本组不改设置或模拟No。后继需单独主审与实际授权，本报告不启动新case、修改预算或产品。报告整理只使用Root脱敏结论及受审工作区公开证据，未额外读取protected、原始日志、用户配置或真实订阅。
