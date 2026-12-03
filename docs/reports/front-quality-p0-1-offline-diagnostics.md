# P0-1 离线诊断工具：有限证据

日期：2026-12-04（Perth）；文档基线 main `41b0d50351bd37df047512404bf158b7ec1586c7`。
**P0-1 仍 NOT ACCEPTED / incomplete。** 本文只记录[已合并计划](../plans/front-quality-p0-1-offline-diagnostics.md)的离线进展，不接受 HTTPS CONNECT 数据路径。

## 范围与证据

旧 harness、输入和[单次失败](front-quality-p0-1-runtime-failure.md)保持不变。修订位于独立私有副本；main/lib 源码、原始收据、配置和本机路径不在本 PR 发布。没有重放旧 case，也没有运行新 harness、sidecar、WinHTTP 或网络。

| 检查 | 实际结果与边界 |
| --- | --- |
| 私有 lib 纯测试：`cargo test --locked --offline --lib` | exit 0；6 passed、0 failed、0 ignored。测试固定错误分类与首错、worker 取消/失败/panic/未知 join、缺失观察与资源确认、child/config 删除门及摘要；只用纯函数/fake 输入 |
| 私有 lib 格式与 lint | `rustfmt --edition 2024 --check src/lib.rs` 和 `cargo clippy --locked --offline --lib -- -D warnings` 均 exit 0；随后 lib 字节未变，没有重复累计测试数 |
| main 接线静态审查 | 审查 WinHTTP 失败返回后即时捕获 last-error 的顺序、关闭/证书资源、固定 worker 身份、有界 join、held child wait 与配置终态门；不等于真实 API 行为覆盖 |
| main 格式 | 初次 check exit 1，仅格式差异；保留原稿后只应用 rustfmt，main/lib 格式 check exit 0，未改逻辑或依赖 |
| 格式后 main 编译 | `cargo check --locked --offline --bin p0-loopback-check` exit 0；只编译，不执行二进制。不能把 lib 的六项测试归作 main/native 测试 |

纯 lib 目标经静态隔离检查，不引用 main、socket、WinHTTP 或 process-spawn 叶。这里的零调用边界是 **0 harness/sidecar/child spawn、0 socket、0 真实 WinHTTP 调用**；Cargo、rustc、既有 build scripts 和 test runner 进程除外。它不是全机器遥测结论。

## 保留的限制与下一门

- 私有 main 默认源码门拒绝运行。分项记录和 unknown 语义只经过源码审查/编译；无新的实际退出、端口重绑、TLS、两跳或 cleanup 通过证据。
- 原运行的发送失败、零两跳/TLS 完成计数、cleanup aggregate false、独立端口检查不足全部保留；没有新证据可确定原始根因。此前[解析子门](front-quality-p0-1-parser.md)仍只证明配置解析。
- 工具与产品依赖/features、目的地限制、TLS 校验合同、拓扑和预算没有扩大。未接触用户代理、Clash Verge、服务、WFP、安装目录或系统设置。
- 下一步先审定可执行验证路径及私有源码释放决定；任何真实 HTTPS CONNECT 都要独立计划、固定来源/目的地/owner/清理门与明确授权。未授权前不运行，不启动 P0-2 或 N1–N4。
- 本文 PR 的 Windows/Ubuntu CI 只验证仓库提交，既不编译私有 harness，也不能替代 native/发行验收。
