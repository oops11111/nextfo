# P0-1：离线诊断工具修复阶段计划

日期：2026-12-04（Perth）；基线 main `71ee62bfe22431bfcbb8ce5c6b1645c1e10e5229`。
**离线工具修订已有有限验证；P0-1 仍 NOT ACCEPTED / incomplete。** 本文不授权数据路径、HTTPS CONNECT、联网或现场试验。
计划由 #143 合并；后续私有副本的源码审查、六项纯 lib 测试与 compile-only 检查见[离线证据报告](../reports/front-quality-p0-1-offline-diagnostics.md)。源码保持私有；这不是可执行验证路径或数据路径验收。

## 依赖与已知缺口

- 依据[单次 runtime 失败](../reports/front-quality-p0-1-runtime-failure.md)、[解析有限通过](../reports/front-quality-p0-1-parser.md)及[设计 §2.1](../design/front-quality-ranking.md)；解析成功不证明数据路径。
- 已只读核对旧私有 Rust harness，源码 SHA-256 `9F2915BA2CFCD33CEEF075EE094BA8839137923706AE00E5CEC1E2F15A28A732`；旧源码/产物/锁/失败证据保持不变，新实现须使用独立副本。
- `check`/`https` 的发送失败仅保留 `winhttp_send`，没有失败瞬时 OS 错误码。cleanup 把 worker 业务错误与 join 结果合计，取消前未 accept 与 deadline 也未区分；不能据源码缺口断言旧运行首因。
- 保留旧 actual exit1、零两跳/TLS完成计数、cleanup 汇总 false 和独立四端口核验缺失；后查进程/配置不存在不改写这些结果。

## 范围与交付物

1. 只修复私有 sibling 工具副本的诊断与终态记录，不改产品、RPC、sidecar、拓扑、目的地限制、TLS pin、预算或依赖/features；不重放旧 case。
2. WinHTTP 固定 API 阶段枚举、失败瞬时 `GetLastError` 数值分类与 sticky 首错；数值/分类输出有界，不记录原始消息、地址、URL、证书/密钥、用户代理值或节点信息，不自动重试。
3. 固定 front/landing/origin worker 分别记录 Completed、CancelledBeforeAccept、Failed、Panicked、JoinUnknown；业务失败与实际终态分开。只在 `is_finished` 确认后 join；有界等待未确认不得宣称 joined。
4. 保留精确自有 Child 单次终止、同 held handle 有界 Wait/reap、只有实际终态后删除自有配置的合同；逐项记录 socket shutdown、child terminal、配置缺失、各自有端口检查，不以 aggregate 掩盖 unknown，不碰外部进程。
5. 交付最小工具 diff、固定摘要 schema、源/锁/输入摘要、真实检查命令/退出/测试数与限制。正常入口不在本轮执行；公开报告只含固定枚举/计数/数值，私有 raw 材料不入库。

## 具体离线测试与验证

| 定向测试 | 必须证明 |
| --- | --- |
| WinHTTP 阶段/错误注入 | 失败瞬时数值正确归类；首错不被迟到 deadline/cleanup 覆盖，不输出原始错误或秘密，不重试 |
| worker 取消与失败 | accept 前取消、业务失败、panic 分开；已确认终态才 join；未完成/timeout 保持 JoinUnknown，不虚构实际退出 |
| child / 配置边界 | query/kill/wait 固定失败的分项诚实保留；wait 未确认不得删除配置，不能按名称/PID猜清理 |
| 汇总与隐私 | 任一端口/终态 unknown 不得报完整 cleanup；业务失败即使安全清理通过也不报功能成功；只输出白名单字段且有界 |

所有测试只执行纯函数/选定函数体与明确 fake 依赖，边界为 **0 harness/sidecar/child spawn、0 socket、0 真实 WinHTTP 调用**；Cargo、rustc、既有 build scripts 与 test runner 自身进程不计作 harness actor，不以 fake 结果冒充 native。
运行有限针对性 tests、fmt、strict clippy 及必要 compile-only；依赖图/feature 不变，若需要新增依赖先停止另审；不运行旧 native suite 或 harness 正常入口。

## 接受与停止门

- 工具增强接受条件：分项/首错/unknown 语义可核、全部定向检查实际通过、失败轮次保留，Root 审 exact diff 和证据；这不接受 P0-1 数据路径，也不决定失败根因或产品降级。
- 若必须执行真实 API/进程/套接字才能判断修复、无法保持严格目的地/TLS/owner 合同、发现依赖变化或未知清理行为，立即 HOLD；不放宽门槛、延时筛绿或扩大框架。
- **任何新的真实 HTTPS CONNECT 必须另形成单次有界运行计划，固定新源码/可执行文件/来源、目的地 allowlist、真实 owner 与独立清理，并另获具体现场授权；本阶段不实施。**
- 不触及用户代理、Clash Verge、服务、WFP、安装目录或系统设置；不启动 P0-2、N1–N4，不把质量范围建议当现场许可。
- 本轮 main 接线只经过静态审查和编译；其错误捕获/worker/资源记录尚无 native 行为证据。下一步须先审定可执行验证路径及私有源码是否释放的决定，不能因本报告或仓库 CI 通过而自动运行。
