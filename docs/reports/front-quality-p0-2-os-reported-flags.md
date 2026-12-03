# P0-2 D2b：OS 报告的接口标志投影

## 计划与边界

依赖基线 main `ef421afabe84485a3320509e11eddb3f8f3b3deb` 的 [D1](../design/front-quality-p0-2-windows-collector.md) 与 [D2](front-quality-p0-2-fact-collector.md)。交付仅为 crate-private 原始 OS 标志及纯/owned-memory 测试；无依赖、feature、manifest、lock 或生产调用者变化。先确认 SDK/ABI 来源，再实施投影；无法证明则 HOLD。验收须 Root 审查和最终 head Windows/Ubuntu CI，不能以编译代替路径验证。

## 来源、ABI 与含义

- [固定 SDK MIB_IF_ROW2 声明](https://github.com/microsoft/win32metadata/blob/d31cac6680cadbaf39045301128048baccec92d2/generation/WinSDK/RecompiledIdlHeaders/shared/netioapi.h#L180-L189)给出八个 BOOLEAN 位域的顺序；[Microsoft MSVC 位域文档](https://learn.microsoft.com/en-us/cpp/cpp/cpp-bit-fields?view=msvc-170)说明从低位向高位分配。因此本阶段按 0x01 到 0x80 逐位保留，不复制 SDK 实现。
- [windows-sys 0.61.2 固定生成声明](https://github.com/microsoft/windows-rs/blob/32c3144490c016fe496a0aed769bce60987a2e9d/crates/libs/sys/src/Windows/Win32/NetworkManagement/IpHelper/mod.rs)的 MIB_IF_ROW2_0 为 repr(C)、单个 u8；owned-memory 测试断言其大小/对齐/字段偏移及外围字段、变长表首行偏移。此为 MSVC ABI 绑定与 Rust 内存夹具验证，非实际 OS 分配覆盖。
- [字段语义](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/ns-netioapi-mib_if_row2)只作为 OS 报告保留；[GetIfTable2Ex](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getiftable2ex)说明 Normal 返回过滤栈顶部状态，而且包括过滤器接口。标志既不能证明实际出口，也不能证明无截流。
- 沿用 D1 已核 windows-sys/windows-link 的 MIT/Apache 原始许可材料；无新包、SDK 代码或资源随本改动引入。原始材料与归档身份见 D1，不扩大为发行许可结论。

## 改动与测试门

`OsReportedFlags` 逐项保存 hardware_interface、filter_interface、connector_present、not_authenticated、not_media_connected、paused、low_power、end_point_interface。不添加 Debug/Serialize/日志；矛盾组合照原样保留，不发明分类规则。`physical()` 始终 None，独立 path/generation/age 仍 None，collector 仍无生产调用者。

新增两个测试：portable 纯投影遍历全部 256 个字节；Windows repr(C) owned-memory 夹具遍历相同输入，经实际 Interfaces::row 投影并核释放计数。覆盖零、各独立位、组合、硬件+过滤器+端点等矛盾组合，且每项 physical=None。不调用 NativeApi、collect_native 或 FreeMibTable。预期本模块 Windows 12 项、portable 7 项；这是测试清单，非已运行计数。

## 实际检查与限制

本地预检报告系统盘空闲为零；因此遵照 Root 指示只用 GitHub connector 在内存编辑并发布隔离分支，无本地文件写入、Cargo、rustfmt、clippy 或测试执行。保留该验证缺口；不能宣称本地通过。连接器内存检查限于相对链接存在性、尾随空白/隐私扫描、改动文件白名单和新增调用检查；不替代编译或 Rust formatter。

最终 CI 必须执行现有 Windows/Ubuntu fmt、strict clippy、tests 和相应 build；相关定向命令为 `cargo test --locked --offline -p nextfo-netwatch --lib fact_collector` 与 `cargo clippy --locked --offline -p nextfo-netwatch --lib --tests -- -D warnings`，本地未执行，CI 使用仓库现有完整命令。失败保留并修复同一 PR，不降门槛。

P0-2 仍 NOT ACCEPTED：硬 timeout/cancel、route/wake publisher、明确年龄/跨度 policy、物理身份映射、独立路径证明和另获授权的现场矩阵仍 HOLD。没有 Windows API、网络、服务/WFP、UI、sidecar 或现场运行；没有把本阶段当作 Direct/测量准入或发行许可。
