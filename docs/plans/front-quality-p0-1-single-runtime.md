# P0-1：一次性合成 runtime follow-up 计划

日期：2026-12-04（Perth）；基线 main `f38961b1c44f4a5e879dd5bc258a1e0f9015c399`。**仅计划，不授权运行、源码发布、产品修改或现场；P0-1 仍 NOT ACCEPTED。**

## 依赖、范围与交付

依赖[质量设计 §2.1](../design/front-quality-ranking.md)、[parser 子门](../reports/front-quality-p0-1-parser.md)、[旧运行失败](../reports/front-quality-p0-1-runtime-failure.md)及[离线诊断计划](front-quality-p0-1-offline-diagnostics.md)/[有限验证](../reports/front-quality-p0-1-offline-diagnostics.md)。六项纯 lib 测试和 main compile-only 不证明新数据路径或清理已过。

唯一目标：在另获具体释放后，用 **fresh 私有 sibling harness** 对旧 winhttp_send 缺诊断的问题做恰好一次有界合成 HTTPS CONNECT 验证；不重放旧 case，不覆盖或复用旧 harness/运行目录/输入/收据/输出。新副本可承接已审诊断逻辑，但所有运行材料必须新建、独立 pin 和审查。

交付分三段：①运行前私有源码/diff/锁/输入/产物清单与纯/fake/编译证据；②Root审过的精确单次命令、owner/预算/终止/独立闭合清单及具体运行释放；③单次实际结果与独立清理证据。公开只交固定枚举/计数/有界数值及必要 source/artifact 摘要的脱敏报告，不发布私有源码、脚本、原始收据、配置、本机地址/端口/路径、URL、证书/私钥或用户数据。

## 固定拓扑与禁止项

只允许合成 loopback：WinHTTP 显式 named proxy→钉版 patched clash-rs HTTP/mixed 入站→固定 front/landing 两跳合成 SOCKS→本机 TLS origin。每个自有 listener 明确绑定 loopback；两 hop 仅允许私有清单中精确目的地，不解析任意主机，不转发未知目标。合成主机使用 .invalid 类占位；实际地址/端口只在私有工具/运行清单内，不能进入公开文档。

sidecar 仍绑定 v0.10.12 / `2f62452678211746348b97e72fee0e78b8dc1b40`及既定 no-process-rules patch，必须证明匹配既有审查产物；此计划不构建/下载/拷贝或授权分发它。配置无 TUN、DNS、controller、规则/provider 下载或外部入口；无真实节点/外网/系统或用户代理读取写入、WPAD/PAC、Clash Verge、服务/WFP、安装/Program Files 或全局证书库变化。

TLS 沿既有审查的合成合同：临时证书/私钥仅在内存；保留 hostname/date 校验，仅限定合成 unknown-CA 例外并核精确 peer DER pin，不能放宽到任意证书或把 flags 当验证已执行。运行前逐调用核准 pin 的时点和失败路径；不清楚即 HOLD，不临时改数据路径产品策略。

## 运行前 source/owner 门（本 PR 不执行）

- 固定新 main/lib、manifest/lock、synthetic 输入和编译 EXE 的完整 SHA-256，记录确切工具链/target/features、已审 sidecar hash/配方。发布前再比对实际源/EXE；不匹配停止。私有源码可执行释放需Root单独审定，不能因计划合并而移除默认拒绝门。
- 新依赖/feature/版本、未知许可/NOTICE、所需新下载或 admin/全局设置立即 HOLD；不修改产品 Cargo 或选择替代方案。R2/R4来源/分发 HOLD 不因本合成试验解除。
- 静态证明所有 socket/connect/DNS/WinHTTP 入口的目标白名单、固定请求和无 fallback/应用自动重试；非 loopback或未知目标必须在 connect 前拒绝并计数。自有遥测只证明已覆盖调用点，不能宣称全机无外部通信。
- WinHTTP 每个失败 API 返回后，任何日志/其它API前立即捕获数值 GetLastError；固定阶段/错误类别/有界数值，sticky 首错不被 deadline/清理/后续失败覆盖。不记录 FormatMessage、原始API文本或敏感字段，不据错误码猜旧失败根因。
- 固定普通 owning process、实际 Process/held child handle与出生身份、stdout/stderr EOF、实际 Wait/exit；未知启动结果不重放、不按名称/PID猜终止。预算沿已审工具值，不放宽；总时限、accept/transfer/join/child wait和独立核验上限必须在私有清单明确，任一缺失不得释放。

## 静态模板与动态实例绑定合同（2026-12-07 补记，仅计划）

静态核查已证明四项源码原始字符串拼写与既有摘要 4/4 匹配，但最终输入字节仅 2/4 已证明；
原始转义拼写、Rust 解码字节和格式化后的实例不得混称。三个格式参数来自运行期 `local_addr()`，
不能用模板摘要或旧实例证明本次动态输入；这些计数只描述静态核查边界，不是功能接受。

另获明确授权的一次 fresh loopback 执行中，须在数据实际消费/WinHTTP 调用之前，
在内存取实际最终字节，并以同一次成功 owned bind 的 `SocketAddr` 事实独立重建期望字节，
逐字比较；不能只比较模板、长度、同一 producer 的重复输出或事后摘要。
缺角色、重复角色、未成功 bind、字节不等或任一 Unknown 均保持拒绝，必须在数据消费前失败，
不得补猜端口、改目标或重试。校验不得改变请求路径、TLS、目的地 allowlist、预算或 owner/cleanup 合同。

地址、端口及其可枚举/unsalted digest 不得进入公开日志/报告；公开仅出固定 role、matched count/status，
不发布私有源码、输入或可逆标识。本合同不授权工具源码释放、联网/WinHTTP/socket、sidecar、候选或运行；
单次执行仍须新鲜完整 source/owner/manifest/artifact 审查及独立明确的一次性释放。
若既有路径不能在消费前取得并比较同一最终字节，须 HOLD 并另审最小方案，不据此直接改数据路径。

## 定向离线检查（须另获工具阶段释放）

| 检查 | 接受条件 / 停止点 |
| --- | --- |
| 错误注入/首错 | 各WinHTTP失败阶段即时数值分类，迟到错误不覆盖首错，0应用重试；隔离纯lib执行，无真实API/socket/child |
| worker状态 | front/landing/origin逐一记录 Completed、CancelledBeforeAccept、Failed、Panicked、JoinUnknown；业务结果与join分列；Completed须满足规定协议/数据完成条件，不能只因线程退出而赋值 |
| owner/清理fake | query/终止/wait错误保留Unknown；只确认终态后reap，等待始终有界；child终态未确认则保留自有配置，不以Drop/命令返回替代实际Wait |
| 资源/隐私 | 默认/缺观察不算已创建或已清；listener/accepted socket/port/config分别有显式记录；任何unknown令完整cleanup=false；白名单schema不输出秘密或原始地址 |
| 编译/格式/lint | fresh副本仅既有审定图，有限tests/fmt/strict clippy与compile-only真实exit/count/hash可核；不运行正常入口，不把编译当native验收。Cargo/rustc/test runner不计作harness/sidecar child |

## 单次运行与逐项闭合（另获授权后才可做）

1. 重新核source/EXE/sidecar/input pins、fresh输出不存在、预定listener/端口可用及owner清单；不探查第三方端口/进程。任一未知停止，不启动替代actor。
2. 只启动这一组自有workers和精确sidecar一次，执行一个固定合成请求；无自动重试、无失败后换预算/配置/证书/产物再跑。恰好一次新运行，无论结果如何都消耗本次释放。
3. 记录三worker各自业务状态与实际join；accept前取消仅能是CancelledBeforeAccept，不能算两跳/TLS成功；panic、未完成/未join为对应失败/JoinUnknown。join只在确认finished后进行，超时不阻塞等待或伪报完成。
4. 停止接收与自有socket shutdown逐项记录；精确held child单次终止/有界Wait/reap，实际terminal与exit单列。无法确认则保留证据/配置并报告cleanup_unconfirmed，不触及非自有进程、不detach冒清理。
5. 只删除本例CreateNew后确认owned的精确配置，且必须在无child启动或实际child terminal确认后；部分写入/启动失败同样执行此门。未知文件不覆盖/删除，删除后核absent。
6. 独立确认harness和精确child终态、无额外自有actor、四个自有listener均关闭且各自端口可重绑、owned config absent；每个结果单列。权限拒绝/不可核项记Unknown，不能用按名进程缺失或汇总替代逐项证明。公开不输出地址/端口/PID/本机路径。

## 验收与硬停止

功能接受须实际WinHTTP HTTPS CONNECT/TLS/固定请求响应及两hop/origin协议完成证据全部匹配；安全接受须实际owner terminal、三worker join和每项自有socket/listener/端口/config独立闭合。功能失败即使安全闭合也仍HOLD；任一cleanup未知不报完整成功。通过也仅限合成环境，不接受真实节点、系统代理/TUN干扰、P0-2、N1–N4或发行。

旧失败的exit1、零hop/TLS计数、cleanup=false、四端口独立缺测原样保留；后查进程/config不存在不倒改。新失败只保留分项证据，不自动重放/降级；要再运行必须新的计划/审查/具体释放。

若目的地/证书/owner不明、依赖图或产品数据路径需改变、需要物理现场/外网/系统设置或不能保证有界闭合，立即HOLD。该停点不是取消/跳过安全收尾的理由；只对本例自有资源按已审路线收尾，未知保留，不扩大动作。

本PR只有本文；链接/隐私/一致性/空白与Windows/Ubuntu必需CI只验证计划质量。Root审固定head后才可合并；合并不授权工具编辑、构建或runtime。后续仍先交fresh私有源码与离线证据，再审精确执行和单次释放。
