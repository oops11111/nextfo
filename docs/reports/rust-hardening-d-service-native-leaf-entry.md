# D：实际服务 native leaf 采集入口（离线，未实测）

本改动基线 main `d064734de20d1d3cb37bcad210419c23950ed17c`；[有限服务 guard 总长](rust-hardening-d-service-guard-spans.md)与[批量候选未达门槛](rust-hardening-d-enum-batch-comparison.md)保持原结论。这里只提供后继只读诊断源码，不定位 native 根因、不放行 D。

## 激活、API 与原业务边界

新增 own Cargo feature `private-native-status-timing`，guard / service 默认均关闭；service 转发 guard。CLI 直接 dependency feature 选择，无新增 CLI forwarding / 参数 / 管道 v2 字段、第三方依赖或 guard serde。
该 feature **增加受 feature gate 的 Rust DTO/API**：guard `private_native_status_timing::status_once(frequency, clock)` 返回原 `Result<GuardStatus, GuardError>` 与固定数字摘要；不是“无 API 变化”。仅原 status 一次，provider OR sublayer OR key-prefix、NULL 全枚举、256 batch、原 native error / free / destroy 顺序不变。
默认 production 不含 leaf hooks；feature alone、opt0 不 probe / publish。既有 compile opt1 候选才允许 startup protected control / image / expiry / readiness 校验（该候选的启动探测仍存在），合法激活与已鉴权标记两 role 才选择 leaf capture。feature-absent 原 S 仍 schema1；旧包 / 案例 / observer 不改。
未标记请求不调用 leaf clock、token、disk 或额外 status；feature-on native hook 有 inactive TLS 检查，不宣称零 CPU 成本。新增测试只用 fake；本机 CLI 仅 --bins、排除既有可能读取 installed pipe 的 help 集成测试，CI 保持原 all-targets 门禁。

service 只在短 capture lock 内拷 role / frequency，释放后才调用 guard；clock 是同线程现有 QPC / test Cell，无 capture lock。原 status 及其 RAII cleanup 完成后，guard 清理 TLS，再由 service 短锁合并。
独立 ENABLED 与 OWNED 保证 borrowed stale payload 不再采时、nested 不窃取 outer；同线程 scope / generation 拒绝跨 session 记录。success / error / missing / borrow / early return / Drop 后均有 unmarked 零 probe 回归。
借用错误只在实际 try_borrow 失败时记录 Borrow；缺 payload / generation overflow 为 Incomplete，新 attempt 不继承前次错误。诊断不重放业务、不改变其 Result；测量失败与已测 native / guard / send 失败分开。

## 私有 schema2 与解释限制

仅 leaf feature + opt1 +可信控制激活路径产生私有 ready / final schema2、leaf_capture=true；schema1 的原顶层 / row 字段集合兼容测试保留。feature alone 不能用来启动采样。
同一行保留原九 QPC 点、process instance、control digest、频率和 token before / after；新增 native_leaf 为固定十阶段摘要：engine_open / provider_lookup / sublayer_lookup / enum_create / enum_batches / filter_projection / enum_destroy / engine_close / memory_free / status_total。
每阶段仅 calls / elapsed_ticks / returned_objects / invalid_clock / rc_samples / last_rc / first_nonzero_rc / saturated 与固定阶段名；calls 是已记录的 hook 观察计数：measurement_complete=false / 捕获不可用时，默认 slots 的 calls0 不证明实际 native 未执行或成本为零（原业务 status 仍恰一次）；只有有效完整捕获中的未执行阶段，才可将 calls0 + elapsednull 解释为未调用。同频率关联与 measurement_complete / failure / elapsed_interpretable 明示。没有调用时 elapsed=null，不伪造零耗时；invalid context 的原 ticks 即使保留也不可换算成合格时长。
provider / sublayer 的正常 NOT_FOUND 也可能是非零码，first_nonzero_rc 不一律代表业务失败。elapsed_interpretable 只表示时长上下文，不是 cleanup 独立确认。
cleanup_confirmation 始终 not_independently_confirmed；void free 的 rc=null，cleanup 非零码保留，不补独立成功。不同 span 有包含 / 重叠，不能相加当独占工作；guard-total 与 leaf 都含固定 bookkeeping，不扣估计 overhead。send_ok 仍仅原 encode / write / flush 返回，不等于 client 收到。
无过滤器名 / GUID / 地址 / 条件 / 原始 Status / Error Debug / marker / SID；原 protected record 的 process / candidate / digest 绑定不变。guard 不序列化，service 逐字段白名单映射。
原 teardown 后才序列化 / 发布 final，固定两行 × 十 stage、16KiB 硬上限；overflow / publication / 缺失一律未确认，不裁行或补成功。最坏数字宽度 / 隐私测试仅证明大小和类型，不是 native 角色实证。

## 离线验证与未来门槛

Windows / Linux CI 保留默认 job，并显式增加 own feature clippy、非 native pure tests、opt1 CLI release 无运行编译；不用 --all-features，避免开启 fault-injection。
定向 pure 覆盖实际 guard Session / TLS 和实际 service framing + fake backend / summary seam；测试不调用 native status API。fake service callback 内再次 update / clock 用于检查桥接未持 capture lock；不把 fake DTO 当真实 leaf 成本。
本机离线结果均 exit0：

- 默认 `cargo test --locked --offline -q -p nextfo-guard -p nextfo-service --lib -- --skip windows::`：guard 64 passed / 1 manual ignored；service 238 passed / 54 filtered，不称完整 Windows service lib 全测。
- 同命令增加 `--features nextfo-service/private-native-status-timing`：guard 64 passed / 1 ignored、service 241 passed / 54 filtered；补全后的最大宽度 fixture 单独 1 passed，含四 token snapshot / query-error 最大值 / 完整 header 与 20 slots。
- service `--lib windows::service::tests`：6 passed / 1 ignored；CLI `--bins`：26 passed，未运行既有 help 集成测试。
- `cargo fmt --all -- --check`；三个 package 的 default / explicit-feature `clippy --all-targets -- -D warnings`；均通过。
- `cargo build --locked --offline --release -p nextfo-cli --bin nextfo-cli`（opt env absent），以及同命令加 `--features nextfo-service/private-native-status-timing`（仅该构建进程 opt1）均通过；两个产物未运行，编译环境已恢复。这是工作树编译验证，不是可部署来源 manifest。
- WFP 文件反向恢复 cfg 后逐字节 / 换行规范化等于基线，256 / 原 native 调用及清理 body 不变；依赖定义与 lock 不变。CLI 直接 package/feature 编译成功，没有 forwarding。

ignored native / pipe / token / SCM / GUI / Task / 安装或新 case 均未执行。
后继 schema2 validator / observer / runtime bundle 必须独立 Plan / 主审并绑定实际 source / feature / opt1 / artifact；旧 schema1 工具不能静默解释新 final。
即使源码 / CI 通过，Root 仍须另审受保护控制、恢复 / rollback / native owners、实际 process / token / frequency 与在场 UAC，才可单次有限实际服务观测；当前未授予部署、编译候选运行包或现场操作。
原 78 / 200 与后 2 / 6 ReadTimeout 可用性失败、D pending / E-F 等待及许可证门槛均不变；不加预算 / cache / 执行模型、新查询或 controller。
