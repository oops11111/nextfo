# P0-1 R3 失败诊断修复计划

日期：2026-12-04（Perth）；基线 main `d180ec979702b467d6baae02198c20b6597eddca`。
**仅离线诊断准备计划；P0-1 仍 NOT ACCEPTED，不授权 runtime、新依赖/feature 或产品改动。**

## 依赖与范围

依赖[一次性合成运行计划](front-quality-p0-1-single-runtime.md)、[R3 失败事实](../reports/front-quality-p0-1-runtime-failure.md#r3-follow-up-one-valid-attempt-2026-12-04)及 Root 已审的私有 R3 source/owner/装配证据。唯一有效调用 exit1、accepted=false；旧失败、未观测字段和保留的 one-run claim 不得改写或重放。

后续工具阶段仅在 fresh 私有副本准备诊断代码，保留旧源码、输入及失败材料。唯一范围是 worker 固定阶段/退出原因与实际 exit 记录，以及每个已绑定自有端口的安全事实回报；不改变请求、TLS、白名单、预算、Job/owner、配置清理或产品合同。合并本文不等于私有代码执行或运行释放，后续源码/测试仍先交 Root 审查。

## 小步交付与验证

| 小步 | 依赖、唯一范围与交付 | 定向测试、接受/停止门 |
| --- | --- | --- |
| A：缺口定位 | 依赖 R3 结果；只读对照 worker 早退和 supervisor 错误路径，列出实际 exit、阶段及端口事实的 producer/consumer。交付私有最小 diff 设计，不猜根因。 | 每个缺口须对应现有路径；无法绑定实际 owner 或需改变数据路径即 HOLD。 |
| B：阶段与退出诊断 | 依赖 A 的 Root 审查；固定枚举记录最后已确认阶段、固定失败类别及真实 OS exit。未生成记录保持 Unknown/NotObserved；私有回报继续使用既有认证、限长、同 case 绑定。 | 纯/fake 覆盖早退、错误 opt-in、认证/发布失败、重复/乱序、panic、terminal 未确认及实际非零 exit；不得把“进程退出”当业务完成。 |
| C：逐端口事实 | 依赖 B；仅登记成功绑定后已确认角色的自有端口，分列绑定、记录发布、后续核验状态。实际数值只留私有材料，公开只报固定角色/状态。 | 纯/fake 覆盖绑定前失败、绑定后发布失败、部分清单、错 case/认证、缺项及核验失败；未执行、权限/身份不明不得由 false 推导实际失败或成功。 |
| D：离线交付 | 依赖 B/C 完整私有源审；生成源码/锁/输入规范/产物装配及真实 test count/exit 记录，公开只交脱敏阶段摘要。 | 仅有界纯/fake tests、fmt、strict clippy、必要 compile-only；0 harness/sidecar spawn、0 socket/WinHTTP/native 调用（Cargo/rustc/test runner 自身除外）。任何依赖/feature/版本变化先 HOLD，不自行下载。 |

状态须区分 NotObserved、Unknown、实际观察成功及实际观察失败；默认值不能是观察证据。父 owner 只有在实际 terminal 确认后才记录 exit；迟到回报不能覆盖 sticky 首错或使 accepted=false 变成功。无 prepared 不能单独证明从未分配端口或从未进入某个内部阶段。

端口核验只可针对已认证、同 case、明确归属的端口；本阶段仅用 fake，不探测旧端口或第三方资源。不新增端口扫描、系统/用户代理读取、Clash Verge 检查、网络请求、服务/WFP、安装、注册表或全局证书操作。

CONFIG 可能因失败而保留时继续 cleanup=false；不新增自动删除。Unknown owner/总预算的既有边界保留，不以 Drop、后验进程或文件不存在替代逐项闭合。

## 验收、暂停与下一门

本阶段接受条件仅为：Root 可核对的最小私有 diff、producer/consumer 对照、全部定向纯/fake 结果及装配证据；隐私 schema 无原始消息、路径、地址、端口、PID、证书/密钥、私有源码或产物摘要。公开文档仅核链接、隐私、一致性、空白及必需 CI，不发布私有工具。

若需要真实 API、进程/监听、外网、实机、权限、依赖或产品策略变化，立即 HOLD。无法区分未观测与失败、实际 owner 不明、认证或清理证据不完整也 HOLD；不得放宽门槛或自动重试。

**任何下一次 runtime 必须另建计划，使用新的私有 case/claim/source/input/owner 绑定，经 Root 精确审查及具体一次性释放后才可执行。** 本计划不重新启用 R3 claim，不授权运行；R2/R4 许可/发行 HOLD 不变，P0-2、N1–N4 不因本阶段推进而放行。
