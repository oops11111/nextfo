# P0-1：离线装配绑定与分阶段编译检查点

日期：2026-12-04（Perth）；公开基线 main `b843b72c803745715c8d67443a4a8110fc3d9690`。
依赖[一次性运行计划](../plans/front-quality-p0-1-single-runtime.md)及
[既有失败记录](front-quality-p0-1-runtime-failure.md)。
**仅offline pre-runtime子门；P0-1仍NOT ACCEPTED，没有新运行或数据路径结果。**

## 私有准备与绑定

Root审查了独立私有源码副本的完整diff、严格装配schema、路径/pin及owner边界。
默认/无参数仍拒绝工作；显式once入口仍存在，但本阶段未调用，也未获得运行释放。
产物使用固定profile布局而不复制sidecar；manifest拒绝任意路径，并在解析前对
同一锁定handle字节验证编译期摘要。Worker从父进程限定环境取得同一manifest pin，
继续受既有身份/auth/job门约束；不把环境值自身描述成独立认证。

非循环取证顺序为：固定worker编译→用其摘要生成私有manifest→将manifest摘要
写入supervisor唯一pin常量→只编译supervisor→复核最终worker仍匹配。
CreateNew收据同次记录源码/Cargo/spec编译前后摘要、工具链、命令终态、manifest、
双产物及独立sidecar构建证据引用。编译后源码与对应快照匹配；唯一预期源码变化
是阶段间supervisor pin更新，不追改历史ledger或旧失败。

私有源码、manifest正文、原始收据/日志、地址/路径、case token、证书/请求和
动态输入均不发布。静态说明不被当成本次动态输入证明；本阶段没有生成运行输入。

## 离线命令与实际结果

Rust 1.98.0；x86_64-pc-windows-msvc；Cargo manifest/lock、依赖与features不变。
下列命令均exit 0：

~~~text
cargo fmt --all
cargo fmt --all -- --check
cargo test --offline --locked --lib
cargo clippy --offline --locked --all-targets -- -D warnings
cargo build --offline --locked --bin p0-loopback-check
cargo build --offline --locked --bin p0-supervisor
~~~

CARGO_TARGET_DIR指向经审阅的私有target目录（绝对路径不公开）。

纯/fake lib测试 **56通过、0失败、0忽略**。测试目标不调用装配native loader、
socket、WinHTTP或子进程启动；此隔离边界不是全机API/网络监控证明。
Cargo、编译/构建工具和测试runner与候选正常入口不同；**未启动worker、
supervisor或sidecar候选EXE，未执行网络/端口或产品runtime操作**。

| 固定角色 | SHA-256 |
| --- | --- |
| Worker入口源码（main） | c4e56ed669fd8b22be3610ead9135f24fe212fd41fa811993bc4fb90c8cf88e2 |
| 共享lib源码 | 73f2eeb4987b674f041301f3bfb966b43c78f423bc5b00052f718f756546128a |
| 装配binding源码 | 8647175e310f17e37089ac4fe7e7b645f6f54c4dd8a864e95f8feaf8844e07b6 |
| 装配native源码 | d5e1b3a477de7c3f962c2c3a6aab354574fabc0570aa336aae3446733cc1604d |
| Worker诊断源码 | a407d51687c951f7e8dc62ee4469f3b9a418bce098af2a643222c88fb9155b07 |
| Port诊断源码 | 38ad3b0c07bc256a958b15f27bc82677219fb14a63b6f4fbb12c67c3bb4600d3 |
| 静态input-spec | e2b5c0dc1928380374d279f707e809dcd791db8a956399d00bc206fe3b59da05 |
| Supervisor入口最终源码 | 853cdc4ac35d47fade3ce8c75ff47c9f00ad8073be44b76cd83ed65b7fd73683 |
| 私有Cargo manifest | 167ece9223aa332441d0aee7884d50bdbcab242732d538119e51afa3cf211498 |
| 私有Cargo lock | 41d739bedf2953b7db0b91315647aa29019f0164c401d217103e84b60e8deb0a |
| 私有assembly-manifest（仅摘要） | 3a8515a72ee6f60131c20227df59ea5a7243a163859f2edfb9bb549b86dea092 |
| Worker EXE（2956288 bytes） | 10c4ffa4fd399d317e58b5c1463334047d90c84ce5bc7486501f28451f95b508 |
| Supervisor EXE（1402880 bytes） | a82ce847bbdd45ab6c33cb7684120443d0a8cd957470b83eff4bec2ed5e118fb |
| 既有patched sidecar EXE | 653e90422d663c60c7a8c6f74198bdb5f816c4f97126df5e5ac436800836d760 |

Sidecar文件与其独立build-result证据匹配；该证据绑定固定上游、补丁、features及
锁。本阶段未重建、下载或复制sidecar，前后文件及独立证据摘要不变。
这仅标识内部审计产物，**不解除sidecar的R2/R4来源、材料或分发HOLD**。

## 接受边界与下一门

Root独立复算了收据、manifest、双EXE、sidecar/独立证据及source-after摘要，
并核对测试日志和source diff。Runtime root、claim、config均不存在；
这证明本阶段没有该组运行材料，不是运行后cleanup通过。
此前R3一次性claim保留，旧失败及cleanup/四端口缺测不倒改。

本次只接受离线源码/产物绑定与测试/编译证据，**不接受HTTPS CONNECT、TLS、
两hop遍历、native生命周期、完整清理、P0-2或N1–N4**。未知owner/取消/创建边界
仍须按既有合同处理，不能因摘要匹配宣称无条件进程退出上界或安全清理。

下一次runtime仍需另行具体计划、fresh绑定/动态输入、Root审查精确命令与owner/
总预算/独立闭合清单，并明确释放恰好一次；本报告及其合并均不授权运行。
公开交付只有本文，无产品源码/依赖变化、安装、服务/WFP、系统设置或实机动作。
