# D：K93 实测与 TUN readiness 诊断补强

日期：2026-11-29。依赖：#49 head 82cf928，run 46174612003 Windows 141070386707 / Ubuntu 141070387118 双绿，pin squash 为 main d32600b53408b971e34b7487f255666f58b9a62c。主代理只验收了 D 准备，不是 D / M6 实测通过。本轮操作员已明确在场并同意安装 CLI / UI / clash 及 D 范围；所有安装 / 任务动作由主代理审脚本后经 UAC 启动。

## 本轮现场事实

时间均为 UTC。机密配置、原 CLI stdout / stderr 均未入库；各 fixed receipt 留在本地 target/d-live/，失败副本分别保存，没有覆盖唯一证据。

| 组 / 时间 | 结果与已证明事实 | 未证明 / 失败 |
| --- | --- | --- |
| D1 00:07:15 | 任务以 SYSTEM 实际执行直接 guard unlock，nonce proof / 退出结果验证后重新设完整十分钟期限；基线解锁、DHCP / 网络正常 | clean-baseline 任务，不冒充连接态恢复 |
| D2 00:10:48 | 独立受保护救援 CLI / 任务真实验证后，备份并更新 CLI / UI / clash，三份安装 hash 匹配候选；服务 Running、守卫干净、DHCP / 网络正常 | 不依赖替换后的安装路径旧 hash 做救援；未连接 |
| M3 第一次 00:23:31 | CLI 未 ready 就早退；之后安全恢复成功，无 DNS 补偿、路由回基线、资源清理 / 网络正常 | 首版 guardian 无退出码 / 固定细类，只知 stderr 154 字节；原因未知 |
| M3 第二次 00:28:13 | guardian ready、TUN operational / address / split routes 通过；最后 CLI exit 0，真实恢复成功、无需补偿 | driver 停在粗粒度 readonly_evidence；三个默认 false 不等于三个产品失败。已确认脚本读 UTF-8 YAML 未指定编码是测试缺陷，但不能逆推它是本次异常唯一原因 |
| M3 第三次 00:31:11 | CLI / sidecar 各一、ready、TUN、物理接口 / profile 绑定、UDP 高端口 listener 通过；CLI exit 0，DNS 无补偿、路由 / 资源 / 网络恢复成功 | TCP 同端口 listener 为 0，被错误测试强断言拒绝；见钉版源码依据 |
| M3 第四次 00:35:08 | ready 前 exit 1，固定类别 dataplane_start；stdout 0 / stderr 154 字节；安全恢复成功，无 DNS 补偿、路由 / 资源 / 网络正常 | 未辨认 helper 耗时、哪项 TUN 条件或其他 startup 失败；系统 DNS 功能检查未到达，不继续重试凑绿 |
| 收尾 00:39:21 | 提权独立检查后仅移除第四次精确 task：guard clean / DHCP / route baseline / network 全 true；Nextfo child / guardian / adapter / watchdog 四计数均 0，服务 Running | 没有宽泛删除、未删除保护目录或用户文件 |

M3 没有发出口请求。M4 / M5 后续真实组、泄漏、换网 / Stop 生命周期和 UI 验收均未开始，D / M6 未验收，E / F 仍 pending。测试期间没有改动 Clash Verge。

## 测试脚本缺陷与 primary source

脚本和 guardian 只在本地 target 下，不纳本 PR；本 PR 不改用户本地脚本。

- Windows PowerShell 5 读取 serde 的 UTF-8 无 BOM YAML 应明确 -Encoding UTF8，否则中文 interface 值可能按 ANSI 误解码。driver 已修编码并加入只允许源内固定 throw 类别的细分阶段；未知异常只报 internal_error，不输出 raw message。
- clash-rs 本地钉版 source HEAD 2f62452678211746348b97e72fee0e78b8dc1b40：clash-lib/src/config/def.rs:616–637 定义 scalar DNSListen::Udp 与 multiple 的独立 udp / tcp；clash-lib/src/app/dns/config.rs:352–357 对 scalar 仅赋 udp:Some，其余 Default；clash-dns/src/handler.rs:216–238 仅在对应字段存在时 bind UDP / TCP。Nextfo crates/nextfo-dataplane/src/clashrs_config.rs:183 生成 scalar dns.listen，因此 UDP=1 / TCP=0 符合实现，不能强要求同端口 TCP。
- driver 改为必须有精确 sidecar 的 UDP loopback 高端口 listener，TCP 仅记录；没有改产品配置或引入 TCP DNS。拟定的 bounded Resolve-DnsName 检查只回 A 记录存在的布尔值，不能证明 cache miss、DNS 泄漏或所有流量通过 TUN；第四次未执行到该项。

两次早退的 154 字节与原固定模板「nextfo-cli: dataplane start failed: Nextfo TUN did not become operational with its configured address and both split routes; physical DNS was not changed」加 LF 恰好等长；通用 dataplane_start 类别也包含其他错误。**这是与 readiness timeout 相符的假设，不是唯一匹配或已证明根因**，不能按长度推断原文或声称修复完成。

## 本 PR：只增加安全诊断，不放松门槛

范围：私有 ReadinessProgress 与既有 virtual-clock / fake Runner 测试，无新公开 API、依赖、线程或现场操作。保持 production 15 秒绝对阶段预算、setup aggregate 预算、全部四项 ready 条件、child 前后检查和失败关闭，不增重试次数。

超时 / 取消错误只附固定 reason、probe 次数、阶段 elapsed_ms、helper 枚举（not_run / snapshot / exit_failure / invalid_output / timeout / io_failure）、late 及四项 true / false / unknown。snapshot 是**最后一次 probe 的可解析四布尔**；最后 probe 失败或解析失败就全部 unknown，不保留历史 valid 当当前。late 只表示 helper 返回时绝对期限已到，不把第二次 child 检查期间取消误称 late。

deadline 仍决定是否接受结果；迟到 snapshot 四项全 true 也只解释被拒绝的结果，不能使连接成功。无 stdout / stderr / 地址 / profile / exception 文本进入诊断；非 deadline helper I/O 错误仍是原固定 cannot inspect Nextfo TUN readiness。

## 测试与验收

- 新三项 virtual-clock 组：partial 到期与 late-ready 均拒绝、准确 probe / elapsed / last bool；异常 helper 的 exit / invalid / timeout / I/O 固定分类和 Debug 隐私 sentinel；取消前零 probe、第二 child 检查取消与 late=false。
- Windows dataplane tun_windows:: 最终 40 passed / 2 ignored，既有 readiness / ledger / ownership 回归保留；Ubuntu 不执行 Windows-only 组，不能冒称真实 API 证明。
- UI lib 94、CLI bins 26 通过；workspace fmt / clippy -D warnings / build 均通过，最后最小回退后相关 clippy / workspace build 也通过。本 PR 代码验证未额外执行 CLI help 生产管道集成、真实 helper、连接或安装操作；此前现场动作如上表。
- CI 必须 Windows / Ubuntu 双绿后由主代理复审合并。

本 PR 是诊断缺口修复，不是 readiness 竞态根因修复或现场通过。合并后仍需主代理决定下一有限实测并重核产物 / 救援任务；尚未安装本 PR 诊断产物，代码验证期间没有再次 real connect。若新诊断证明具体缺陷，再保留证据、补回归并单独最小行为修复；不得凭本 PR 增大 timeout、接受 partial / late-ready、改网络配置或越过 D。
