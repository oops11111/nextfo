# P0-2 D2：未接线的 Windows 事实采集器

日期：2026-12-04（Perth）；基线 main `10f3e4e3d616b64e44fc348aa9b0cb0d9ce05213`。

## 实施前计划

- 依赖 [D1](../design/front-quality-p0-2-windows-collector.md)、[C](front-quality-p0-2-pure-classifier.md)及根锁；只在 nextfo-netwatch 增 crate-private、未接线模块，保持现有 windows-sys 0.61.2/features，不加依赖。
- 交付 typed fake seam、两次固定只读 native query 的适配层、自有成功表 RAII 与必要事实投影；没有 service/session/CLI/UI 调用者，不生成 C Observation、Direct 或路径证据。
- Root 批准的离线防御上限为 4096 interface rows / 65536 route rows，仅约束 Rust 投影，不限制 OS 分配或同步调用时间。其余生产 count/size/age/span policy 不在本阶段决定。
- 验证仅 fake tests（Windows/Ubuntu）、FFI 声明/布局的源码与内存测试、fmt/strict clippy/diff/隐私；不运行真实 API/collector、产品、网络、PowerShell、安装/服务/WFP/现场。
- 接受只限离线代码与失败/释放调用路径；硬 timeout/cancel、完整 route/wake publisher、physical 标志、独立 path proof 和 E 现场仍 HOLD。所有权/布局不能证明则停止对应 native 部分，不造验证结论。

## 实现与隔离

[fact_collector.rs](../../crates/nextfo-netwatch/src/fact_collector.rs)与其 private native 模块没有 service/session/CLI/UI caller、reexport 或 runtime entry；只在 crate-private 未接线模块内定义两次 native query。typed fake seam 调用相同 collect 流程，不接收 caller raw pointer。
成功投影只返回接口 LUID/index/type/tunnel/oper 与 route family/prefix-kind/route metric；不保留名称、GUID/MAC、原 prefix/next-hop、DNS 或代理。身份/事实不实现 Debug/Serialize、不日志；测试 Debug 仅固定 reason/prefix enum。prefix 原字节只短暂用于合法性/类别投影，不进入 Facts。
GetIfTable2Ex/GetIpForwardTable2 各有一个固定调用点，直接 rc 先存局部并分类，不读 GetLastError/FormatMessage。成功非空/不同 allocation 才建立不可复制、非 Send/Sync owner；Drop 配对 FreeMibTable，无公共任意 pointer 构造器。错误状态不盲目释放不明 pointer，null/alias 拒绝。
表 count 在任何 row 投影前检查；row offset/size 使用已锁 windows-sys repr(C) 声明及 checked arithmetic，越界/溢出拒绝。任何来源失败、空/超 cap、错误身份/跨表不匹配或 malformed prefix 不产生部分成功 Facts；第二次失败/早返会释放已取得的表，无轮询/重试或丢弃坏行筛绿。
Facts 不是 C 的 ObservedComplete：单族事实可被记录，但没有双族完整性/默认路由胜出/独立路径声明，不能绕过 C 的 Family::Both 门。physical 恒 None，independent_path_evidence/generation_binding/age_policy 均缺失；没有 Direct/CurrentSession 证据或自动测量。

## 实际验证

独立 clone/branch 精确基线 10f3e4e；Cargo test/dev profile 仅本轮环境设 debug=0、incremental=0，不改提交的 profile。既有 windows-sys 0.61.2/current features 能编译 native 声明，Cargo.toml/Cargo.lock/依赖 feature 均无变化。

| 实际命令/检查 | 结果与证据边界 |
| --- | --- |
| `cargo test --locked --offline -p nextfo-netwatch --lib fact_collector -- --nocapture` | Root review 补测后 exit 0：10 passed、0 failed/ignored、19 filtered；仅 Windows 本机执行，0.00s 纯测试时间 |
| Windows 四项内存测试 | 用自有 repr(C) Box fixture 验证生成头/行的 offset、第二行 stride/IPv6投影、边界及配对 Rust releaser；新增 IPv4 fixture 实际进入 Routes::row 的 AF_INET/S_un.S_addr 分支，验证 default 与上半区 /1 的字节投影。另测 rc/null/alias/size overflow。这仅是内存 repr(C) 路径，不冒完整 IPv4 API/native 覆盖。没有调用 NativeApi/collect_native/FreeMibTable 或 OS 查询，不能冒原生 allocator/实际权限/释放验收 |
| 六项 portable fake 测试 | 在本机 Windows 确认，Ubuntu 尚待本 PR CI；覆盖恰好一次调用、每类 query 失败不重试、空/超 cap 先拒绝、畸形投影/重复或跨表 identity、prefix 类别、第二 query 失败/早返/unwind 释放。未被查询的 fake response 不计成已取得表的释放 |
| `cargo clippy --locked --offline -p nextfo-netwatch --lib --tests -- -D warnings` | exit 0；不运行产品/native entry，未压制新的 clippy 错误 |
| `cargo fmt --all --check` / `git diff --check` | exit 0；文档相对链接、隐私/空白与生产消费者静态核查另验 |

unwind 测试主动注入固定 fake panic 并 catch，stderr panic 行保留；测试通过不表示没有发生过该预期分支。首版 9 项通过不冒充覆盖 IPv4 union；Root review 后增加第 10 项。补测首轮有 unnecessary unsafe 警告，移除无用块而非压 lint，最终 10 项与 strict clippy 均通过；不累加各轮测试数。编译/格式工具进程不计为产品/sidecar spawn。
可用空间在检查后偏低，因此停止后续构建；本阶段没有磁盘失败或清理/换盘，未删除前阶段产物。本地通过不替代新 head 的 Windows/Ubuntu 必需 CI。

## 接受、HOLD 与后继

本交付只接受未接线代码、Windows 本地内存/typed fake 合同；不接受真实 API 的分配大小、返回/取消时间、释放成功 readback 或实际现场路径能力。FreeMibTable 无返回值，不能记录伪造的原生 cleanup confirmed。
两 cap 只限制 Rust 投影：不限制 OS 表分配/同步调用时间，不是生产采集预算或有效期。原生表来自 OS 合同，而非验证任意外部 pointer；内存测试证明固定布局/指针步长与自有释放分支，不是损坏 OS pointer 的健壮性证明。
同步 hard-timeout/cancel、完整 route/wake/service generation publisher、physical bit mapping、生产 count/size/age/span policy、独立 path proof 仍按 D1 HOLD；不通过默认零/超大阈值或单族空表补齐，不接正常调用者。D2 离线源/测试接受也不授权生产接线。
后续 E ground-truth 矩阵须另行释放，未知不给 Direct/可靠分档；P0-1/P0-2/N、R2/R4、现场/签名/发行门不变。本阶段无真实 OS query、PowerShell、Clash Verge、代理读取、网络/服务/WFP、安装目录或 dirty 主工作区动作，无依赖新增或二进制下载。
