# D：DNS listener 端口预留的窄修复

日期：2026-11-29。依赖：#50 final 8274bb0311eefc02bff15d2b6bb24f2fb6df1df3，run 46207998710 Windows 141175014626 / Ubuntu 141175014728 双绿，pin squash 为 main 39958a9c122c8d0ab34f540b8f61eb5c83870264。

## 触发证据与已安全收尾

#50 的 CLI-only release 候选经主代理审查、操作员 UAC 后部署；UI / clash 保持原安装版本。诊断首样本（UTC 00:54:49）在 connect_m3 早退：exit 1 / dataplane_start，stdout 0、stderr 76 字节、readiness=null。任务已真实 idle 验证；recovery.success=false / safe_recovered=true / graceful_exit=false：CLI 早退不能视为任务完整优雅成功，但安全基线已恢复，DHCP 无补偿、路由回基线、资源 0、网络正常。原 fixed receipt 保存在本地 m3-diagnostic-first.json，未做第二样本。

76 字节恰好等于固定 DNS reservation exhausted 模板，但长度不是唯一匹配；后来 guardian 新增的 exact-line 类别只经合成验证，尚未用于真实 M3，不能倒推此次原错误。#41 曾有同函数 CI 失败，但缺 UDP OS error 证据；不能认定同一根因。

UTC 01:01:54，主代理审脚本并经 UAC 只清理本次精确 task；guard / DHCP / route / network 全 true，Nextfo child / guardian / adapter / watchdog 四 count 0，dirs / 备份不删。M4 / M5 及后续真实组仍未开始。

## 一次预定的 bind-only 诊断

操作员本轮现场授权范围内，经主代理明确批准，在非 sandbox 的同一交互 token 执行 std-only 本地诊断；token 为 **Medium / elevated=false**，没有启动 UAC、connect、send、守卫或配置更改，没有接触 Clash Verge。每组固定 32 次，不重复直到通过；所有 socket 在作用域结束释放。只读 netsh 动态 / 排除区间在进程内解析，仅输出数量 / 成员布尔计数，不输出 port / 地址或范围原文。

| 组 | 真实统计 |
| --- | --- |
| 原 TCP:0 → 同 port UDP，失败丢 TCP | TCP 成功 32，unique 32 / duplicate 0；UDP 成功 0、PermissionDenied / Win32 10013 共 32；候选 32 全落 UDP 排除区，也全在 TCP / UDP 动态区；低端口 / 保护端口跳过均 0 |
| 预定对照：保留失败 TCP 避免复用 | TCP 成功 32，unique 32 / duplicate 0；UDP 成功 0、10013 共 32；候选 32 全落 UDP 排除区；末尾 held 32 全 drop |
| 独立预定 UDP:0 对照 | 成功 32，unique 32 / duplicate 0，高端口 32 / 低端口 0，落 UDP 排除区 0，error 0、保护端口跳过 0，全部 drop |

两次只读排除区间采样均识别 13 段。统计留本地 dns-bind-probe-result.jsonl / dns-udp0-probe-result.jsonl；fixture 源 / 产物仅在 target 下，不纳本 PR。实验否定本次“反复选择同一 TCP 候选”的解释，证明本 Medium token 下原跨协议选择穷尽候选、同时 UDP 自动分配可用；支持 TCP / UDP 端口可用集合不一致导致不必要拒绝。不把该结果泛化为此前 HighIL M3 或 CI 的已证明根因，不修改系统排除区 / Hyper-V / 其他代理。

## Primary source 与最小实现

钉版 clash-rs source HEAD 2f62452678211746348b97e72fee0e78b8dc1b40：

- clash-lib/src/config/def.rs:616–637 定义 scalar DNSListen::Udp，multiple 另有 udp / tcp。
- clash-lib/src/app/dns/config.rs:352–357 对 scalar 只赋 udp，其余 Default；clash-dns/src/handler.rs:216–238 只为存在的协议字段 bind。
- Nextfo clashrs_config.rs 的 tun_dns 生成 scalar dns.listen；不要求 TCP。sidecar start 仅在 TUN 模式预留，SOCKS 路径不预留；原 TCP handle 仅为选择 port，另有一个 both-protocol 单测。

因此本 PR 只把私有 reserve_dns_listener 改为返回 UdpSocket，让 OS 按真实所需 UDP 协议自动选 port，生产 YAML 从该 socket.local_addr 取 port。保留 loopback / 高端口门槛、原最多 32 候选（仅低端口跳过）、系统 bind 错误立即固定拒绝、spawn 前释放和原失败关闭。没有扩展 TCP DNS、协议 / UI / v2 字段、依赖、额外重试或系统配置。

释放到 sidecar 实际 bind 间的原竞态仍存在；UDP-only 预留不是 handoff / 原子绑定保证，也不承诺以后一定成功。若未来生成 multiple/TCP listener，必须另审真实所需协议，不能默认本函数涵盖 TCP。

## 合同测试 / 验收

替换不再适用的 both-protocol assertion，直接调用生产 reserve_dns_listener：验证 loopback 高端口、持有时第二个默认 UDP bind 被拒、drop 后同地址可重绑；另一测试把该实际 port 交 production renderer，核 YAML 的 scalar UDP listener 与 interface 一致。测试没有新建预期镜像 allocator，没有连接 / 发包或模拟假成功。

本地两项生产入口合同测试通过；全 dataplane lib 101 passed / 10 ignored，四项既有 profile ACL fixture 因 sandbox icacls code5 失败，精确 unsandbox 补跑三项 write_profile + 一项 constructed_ss 均通过，合计 105 passed / 10 ignored。UI lib 94、CLI bins 26、workspace fmt / clippy all-targets -D warnings / build 均通过；没有 CLI help 生产管道集成。必须 Windows / Ubuntu CI 双绿后由主代理 pin / review / merge。此 PR 尚未安装或实测。D / M6 pending，E / F pending；下一真实 M3 只能在新产物 / 独立恢复任务重新验证后安排，发生明确诊断失败就停止，不为绿继续采样。
