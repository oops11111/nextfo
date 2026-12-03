# P0-2 C：内部纯分类器与 fake 输入

日期：2026-12-04（Perth）；基线 main `a314fdc580f29f36aeeeab1052eb4ae73611741b`。
依赖 [B 候选合同](../design/front-quality-p0-2-input-contract.md)、[分阶段计划](../plans/front-quality-p0-2-readonly-detector.md)、[质量设计](../design/front-quality-ranking.md)及 M5/M6。Root 本阶段按用户委托批准采用 B 的保守推荐；不将该批准倒写为历史已有决定。
**仅 C 的纯逻辑/合成测试交付，P0-2 仍 NOT ACCEPTED。** 没有 collector、路径实测或原生测量接线，不能据此开始 D/N 阶段。

## 范围与行为

- [path_observation.rs](../../crates/nextfo-service/src/path_observation.rs) 是 crate-private 模块；内部类型不反序列化公开 JSON，不改 wire/UI、旧 decoder、RPC、权限或 NIC binding；没有新增依赖。
- 显式输入完整性、未知/冲突、接口稳定身份/代际、路由覆盖/唯一选择与独立路径证据。设备标签不在类型内，索引不是身份；代理布尔是可缺省旁证，不能独自证明 Direct/NonDirect。
- 缺独立、同 collection/identity/family/revision 的路径证据永不输出 Direct。未来 collector 仍须真实建立该证据；本模块的 Observed 输入不是实际路径证明，不能把 caller 声称的布尔直接当原生准入。
- Root 源审指出首版单族 complete 与全零代际未能表示缺证；修正后本阶段仅 Family::Both 可分类/测量，IPv4-only/IPv6-only 即使彼此 complete 仍 Unknown，不新增“IPv6 不存在”放行模型。Epoch 每项用 Option 区分未观察与有效零：before/after/current、guard snapshot 或 retry 任一必需代际缺失均拒绝；Some(0) 与 None 不混淆。
- 没有默认年龄/采集跨度：缺 Policy 或其版本身份即 Unknown。全部时间由调用方提供，要求同单调 clock-domain、时间顺序有效、service instance 与前后 service/network/wake 代际一致；Policy 的年龄/跨度仅作显式边界比较，不复用质量结果 TTL。测试中的数值只是假资料，不是生产阈值。
- measurement_scope 先调用已有 L3 guard/session admit，再核新鲜观测及 guard snapshot 的 instance/代际/clock/年龄；clean 只接受已证 Direct，connected+blocking 只接受 CurrentSession。没有扩大阻断例外或产生网络动作。
- Unknown/Conflict 不产新 sample/score；stale_history 仅承载已有 measured tier、previous_tier 和轮数，拒绝把 Stale/Unmeasured 再当上次实测分类。不实现灰显 UI，也不覆盖已有测量历史。
- retry 仅接受显式 intent、单次递增票据并绑定 collection/instance/identity/代际/clock；拒绝过龄/未来、重复/旧票据以及现有 cooldown 不足。有效序号即使后续拒绝也消耗，防旧 intent 自动重试。真实票据 producer、状态持有和 collector 均未接线；无后台调度或重试。

## 实际离线验证

独立 checkout 与独立 Cargo target；只运行 Cargo/rustc/clippy/test runner，不运行 harness/sidecar/产品进程或 OS collector。新模块和新测试的叶没有 socket、WinHTTP、进程 spawn、文件/网络 I/O、时钟读取、unsafe 或 serde/wire 入口；复用既有纯 guard/cooldown 函数，非整体 guard no-op。

| 命令 / 检查 | 实际结果 |
| --- | --- |
| `cargo test --locked --offline -p nextfo-service --lib path_observation -- --nocapture` | Root review 修正后 exit 0；15 passed、0 failed、0 ignored、356 filtered out；纯测试耗时 0.00s，不将编译时长当测试覆盖；此前 12 项通过不冒充覆盖这两个首版缺口 |
| `cargo clippy --locked --offline -p nextfo-service --lib --tests -- -D warnings` | 最终 exit 0；命名错误未压制 lint；未运行 integration/ignored 原生测试 |
| `cargo fmt --all --check`、`git diff --check` | 最终均 exit 0；Cargo.toml/Cargo.lock 与 service manifest 无变化 |
| 静态/文档检查 | 只读检查新增调用叶、公开字段边界、相对链接/隐私/空白；不是实际 API 调用计数或现场路径验证 |

最终测试/检查环境对 test/dev profile 显式 debug=0、incremental=0，仅减少本轮生成缓存，不改提交的 profile 或代码行为。
保留首错：首次默认 profile 编译在 libtest 输出阶段磁盘耗尽，exit 1，未运行测试；确认只有本轮自有 target、无 reparse、cargo/rustc/link 已终态后，经 Root 批准只删除该输出树，改唯一 compact target 重建。没有清理其它缓存或写其它盘，源码/失败记录保留。
首次 fmt 检查只报新增代码排版差异，格式化后通过。首次 strict clippy 对两个内部 reason 名称报 enum_variant_names；按命名修正，无 allow，最终 clippy/12 测试再通过。未接线模块沿用 L3 的显式 dead_code expect 并注明后继接线原因，不伪称模块已被生产调用。另一次静态 rg 的 Windows wildcard 路径错误已用显式文件名纠正，不记成源码无命中证明。

## 测试与接受边界

[15 个 fake 测试](../../crates/nextfo-service/src/path_observation_tests.rs)覆盖：必需来源 Missing/Partial/Denied/timeout/malformed/suppressed-error 与 Conflict；物理证据不足/矛盾、身份索引复用、路由歧义/族覆盖；独立证据缺失或错票据；代理布尔不决定路径；版本/Policy 缺失；年龄/跨度精确边界、时钟域/倒退/未来、实例及三种代际变化；真实 L3 gate 优先和 current scope；历史 stale-only；显式 retry/冷却边界、重放和错误绑定。新增三项专验完整单族仍拒绝、每项必需代际在各位置缺失（含一致缺失/全 None）拒绝、实际观察的零代际可用。
本阶段接受上述纯输入策略与测试，不接受实际路径检测能力。摘要型输入的真实 producer、完整性/来源可信性、票据持有及单调时间/代际生产者仍由后继单独设计；不能以 fake 内部对象替代受保护采集结果。
P0-2 collector D1/D2、受控 ground-truth 矩阵 E、interface binding F 仍按原计划独立释放；P0-1、N1–N4、R2/R4、现场/安装/签名/发行门不变。未知不产生可靠分档，不扩大权限/网络例外；若后继需公开字段或生产阈值决定，先 HOLD 另审。
