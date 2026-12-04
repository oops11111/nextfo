# P0-2 D3c：未接线来源生命周期纯模型

日期：2026-12-04（Perth）；基线 main `13f03cdcb83312261621778aeb37b7c0c0bf1560`。**P0-2 NOT ACCEPTED；真实 publisher/有界取消及生命周期仍 HOLD。**

## 实施前计划

依赖 [D3a](../design/front-quality-p0-2-generation-source-contract.md)、[D3b](../design/front-quality-p0-2-service-publisher-lifecycle.md)与 [C](front-quality-p0-2-pure-classifier.md)。仅在 nextfo-service 新增 crate-private dormant 纯模型、测试及 lib 声明；不改 C/PlanAuthority、stop、观察、协议、UI、依赖或 feature。交付事件转移与失败拒绝合同，不提供 native adapter 或 collector 调用者。

## 增量与边界

[模型](../../crates/nextfo-service/src/path_source_lifecycle.rs)分列 Interface/Address/Route/Wake 的注册报告与 callback 模型计数。默认/缺失保持未知；初始通知不产生变化，有效来源的实际变化立即返回 Invalidate，不等待 debounce。AllReported 只表示四个注册报告齐全，不是完整来源资格、连续性、路径证明或测量许可。不新造代际计数、retry ticket、时钟或 age/span/count policy。

BeginClose 后不再返回 AllReported；未知/在途注册、取消失败/未返回、callback 未退均不产生 ModelQuiescent。取消成功报告与模型 callback 清零最多得到 ModelQuiescent，**绝不是 OS 释放安全证明**。quiet 后迟到 callback、乱序/重复非法事件、计数溢出会锁存拒绝；没有 reset/replay 凑成功。RegistrationFailed 锁存拒绝：失败不证明原生失败已无资源，取消其它来源也不能使模型 quiet。Registering 期间变化立即 Invalidate，同时锁存连续性未知；迟到成功报告不能重获资格。Unavailable/关闭后的变化严格拒绝。

本模块没有 raw handle/pointer/context、FFI、线程、channel、系统事件、OS/网络/文件 I/O、Debug/Serialize 原身份或 native caller。只有固定 enum 与普通 Rust 数值；未来真实 producer 必须另审每个事件来源、owner、取消与 callback lifetime，不能把模型事件或布尔当实际凭证。模型不导出 C Observation/Epoch，不发布新 sample；实际未知 cancel 不能因此释放 context。

既有 PlanAuthority 测 session/network ticket、poison/耗尽与副作用复核；C 测代际缺失/变化、新鲜性和 retry；D2 测表投影/释放。此处只补 D3a/D3b 明确待做的注册/关闭事件合同，不重复或替代上述证据。

## 测试与验收门

新增 10 项纯合成测试：每源缺失/失败，初始与变化，取消未返回/失败，活跃 callback，quiet 后迟到 callback，关闭期间 callback，乱序/重复，注册中关闭/计数溢出。仅测试模型输入及状态，不调用 OS、socket、WinHTTP、sidecar 或 native owner；计数溢出用私有内存夹具注入，不伪造操作系统报告。

首轮 CI run 47233336109 的 Ubuntu rustfmt exit 1，clippy/tests 被跳过；按 formatter 输出修正排版，失败记录保留，不声称该轮执行过测试。后续最终 head 结果以 CI 为准。

Root review 另指出注册失败后取消其它来源可能错误得到 ModelQuiescent；已改为失败锁存拒绝并加入该负例及注册中变化的立即失效/连续性未知测试。首版未覆盖此路径，不据旧测试清单称已证。

后续 CI run 47233674389 已通过 fmt，但 strict clippy exit 101：新增测试索引循环及 test build 已用完符号导致 dormant expect 未满足；改用 enumerate，并将该 expect 限于非 test build，不压制 clippy。该轮 tests 未执行；最终结果仍待新 head CI。

本地系统盘仍不可用，按 Root 指示 connector-only：未写盘/清理，未执行 Cargo/fmt/clippy/tests。10 项是待 CI 的测试清单，不宣称本地通过。CI 必须执行最终 head 的 fmt、strict clippy、tests，Windows/Ubuntu 全部必需检查及 Root pinned review 后才接受纯模型；定向入口为 `cargo test --locked -p nextfo-service --lib path_source_lifecycle`。现有完整 CI 包含该模块，不运行 normal/native 入口。失败记录保留，不降门槛。

文档相对链接/隐私/尾随空白与新增调用静态核验在内存完成；依赖/manifest/lock/feature 无变化。接受限于普通 Rust 模型合同，不证明无丢事件、真实权限、OS 取消时间或 context 安全；六项独立 D1 HOLD、P0/N、R2/R4/VM/发行门不变。若需要 runtime 接线、政策常量、公开字段或改变停止行为，立即停止另审。
