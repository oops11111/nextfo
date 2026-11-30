# D：batch1024 有限比较与恢复 256

本报告基线 main `f4bdca5c53f0e0c6f16c5e9de63e16df4eb05c95`，该候选由 [PR #78](https://github.com/oops11111/nextfo/pull/78) 合并；原[候选说明](rust-hardening-d-enum-batch-candidate.md)保留为准备时历史。
本次真实比较及安全收尾为 **2026-11-30 UTC**；progress 原生 1175 事件为 **2026-11-29 UTC**。产品只把 `ENUM_BATCH` 从 1024 恢复为 256，不改写历史、不重测筛绿。

## 来源与正常 S 有限运行

实际 clean main f4bdca5 顺序构建 candidate（opt-in=1）和 service helper（default）；225 项 tracked inputs / 工具链前后一致，旧产物不重标。
candidate SHA256 `07BA154FC64381B02713697DDBBCCE096BFD04D4EDAD671D70AA80591896525A`，3609088B；helper `BE44B126E02FC216B01B5CA8D02C85D859F18BE470BA574FADE6460D21DE134F`，721408B。
manifest SHA256 `B5E5CA6A93B8AE09343E62F83EF10CD1B92FCD7FE370A8B9E30B157F2356364D`；tokenE259 复用此前已审 standalone 字节，原 build 命令 / commit linkage 未确认，不能由当前源码推旧 EXE 来源。
后继包只改三份脚本 metadata，反向逐字节核对等于已审 host 包；实 WinPS5 108 / 126 / 76 / 17 / 50 与 observer 51 / 12、Parser、harmless PS5 前检通过，均不替代现场。

首自然 SYSTEM 回调 00:00:36.2271693→00:00:50.7038074，第二次 00:11:03.2244288→00:11:17.8520594，均 success / safeRecovered=true，无 SCM fallback / DNS compensation。
callback 记录 restoredOriginal=false；parent 已先停止 candidate 并恢复原04D新实例。
本轮 parent 与 UI host 均 exit0；parent success / measurement / functional=true，candidate 停止、最终任务移除。唯一两 role 各一次客户端请求均 Ok，不是 100-round 重验。
本组有限 S 流程通过与下面的性能候选不接受是不同结论；不升级为一般并发可用性或整个 D 验收。

## 同合同有限比较：未达预设改善门槛

全 actor 终态与独立安全后，只执行一次显式 ObservedFinal 采证；投影 SHA256 `171E351EE7B2F8FE7EF2C0934FCB4D54DF1DD09144854AB865A5735F5DD4622E`。
主代理独立原九点 / 频率 / 窗口 / 每 role 一次 guard / known SYSTEM token / guard-send-complete / workerJoined / coreCleaned 全部复核；算术审核 SHA256 `6BB26B943A4344FA2AE30D0D5FDD555430AEAED17F1010AEEA1075DE8D1420B0`。

| role | 旧256 guard ms | 新1024 guard ms | 新 server ms | lock wait ms | send ms | whole client ms | 预设 guard 门槛 ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| A | 522.7975 | 516.1223 | 516.1654 | 0.0001 | 0.0207 | 516.6332 | ≤418.2380 |
| B | 528.1708 | 539.0394 | 539.0811 | 0.0001 | 0.0249 | 1056.1563 | ≤422.53664 |

两 role 各降低至少 20% 的预设条件均未满足。A 约降 1.28%，B 约升 2.06%；仅各一行、旧 B 先 / 新 A 先，不宣称总体回归、稳定改善或 native leaf 根因。
whole client 含 open / Hello / Status，不是 guard 成本；guard total 含固定 instrumentation，native leaf / cardinality 未测。
主代理决定不接受该性能候选并恢复 256，不再调参或重复筛选。NULL 全枚举、ownership OR、foreign name 投影、循环 / free / destroy、预算 / cache / 执行模型都不改。

## 有限 1175 分支与独立安全收尾

本轮 parent terminal journal 为 561 次 logical publication、native 1175 一次，cap16 / overflow=false / noGap / complete；独立 verifier 的 measurement journal 校验也通过。
logical19 attempt1 在 11-29 23:51:15.510845 返回精确 IOException / 1175；诊断中的 before / after 双原名 / temp / destination 校验均 true，retryElapsed=89.8243ms，attempt2 resolved。
只接受新合同这一次有限自然分支，不是同步调用 100ms 完成 / 取消保证、不推定 locker；旧8C fatal case永远失败，前次8B观察0的事实不改。

00:12:15.6975638 独立 verifier exit0：twoProofsValid / 全基线 / exact task absent / 12类资源 / native与unknown0，system_changes=false。
guard clean / CurrentIdleNoPending、同 NIC DHCP / 全表路由 / 网络可达 / 四安装 hash / 服务配置均通过；原04D恢复新实例，安装 F1 / clash / Wintun不变。
安全验收 SHA256 `CD19094E4474D6CD7DF4D4F623DE4EEC15B6FD00F0931F253ABE689DDDAC5C79`；现场 / 原失败证据冻结，回退源码不表示安装目录执行新部署。

## 交付、验证与边界

交付仅常量回退、历史候选后继链接、本报告与计划状态；不新增 benchmark、诊断框架或现场。定向 fmt / strict clippy、既有 guard / service / CLI bins 非 native 测试和 release 无运行构建，exact-head 双 CI 与主代理审查后才合并。
原[122 Ok / 78 ReadTimeout](rust-hardening-d-real-overlap.md)及[六次 4 Ok / 2 ReadTimeout](rust-hardening-d-client-phases-live.md)的可用性拒绝保持，不能用本轮两次 Ok 洗掉。
D pending，E / F等待；完整 UI / 真实 UAC取消 / 订阅 keep-old 隔离 / 控制交错 / 网络变化 / IPv6 / 硬件与分发许可证等边界保持。没有新现场或后续实现授权。

本次回退离线验证均 exit0，产出的 release CLI 未执行：

- `cargo fmt --all -- --check`；三 package `nextfo-guard / nextfo-service / nextfo-cli` 的 `cargo clippy --locked --offline ... --all-targets -- -D warnings`。
- `cargo test --locked --offline -q -p nextfo-guard --lib`：58 passed / 1 ignored（manual native）。
- service `--lib -- --skip windows::`：237 passed / 54 filtered；`--lib windows::service::tests`：6 passed / 1 ignored；不是 service 全 lib 通过声明。
- CLI `--bins`：26 passed，不运行 installed-pipe help 集成测试；`cargo build --locked --offline --release -p nextfo-cli` 通过，无运行 / 安装。
- 49 个相对链接有效、隐私与空白检查通过；依赖 manifests / lock 不变，产品源码 diff 只有常量恢复。
