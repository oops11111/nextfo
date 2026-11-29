# D：Medium 单次 native status 拒绝观察

本报告基于 main `a65b73f5f6994fdbd5615938c4ee3d5fc4281b32`。以下事件日期均为 **2026-11-29 UTC**；本地已进入次日，不改变原始时间。结论是一次 native 读取在 enum_create 被拒绝，**native_read_accepted=false**。仅失败调用的固定测量与安全收尾完成，不证明完整查询速度、filter 数量或服务超时根因。

## 依赖、来源与权限边界

[单次入口](rust-hardening-d-native-status-timing.md)的 [#69](https://github.com/oops11111/nextfo/pull/69) 批准 head `3d66f5afdbd1a01068b810211d98602a5d10fa1d` 经主审及 [CI 46280582511](https://github.com/oops11111/nextfo/actions/runs/46280582511) Windows / Ubuntu 双绿，pin 合并为上述 main。主代理按实际 main 构建 release-libtest，SHA 为 `CD042E6F6050AB8D9940D329CD3C223EAFCB3F8D389A67E7DB42F554271C06B8`，长度 976896 字节；Cargo.lock 仍为 `F2D3F288A279588542E0A13623B37D974E9A9E5CEA4F4187E0B30752F40D2285`。它是 instrumented test-build，不是已安装 CLI 04D 或 LocalSystem 服务字节。

父进程实际为 Medium，非 System、非 elevated Admin；child 由普通 CreateProcess 继承，effective thread impersonation 未验证，保留 unknown。此 token 的 WFP 可见性 / 权限不代表实际服务。此次没有 UI、新 watchdog、控制、安装、订阅、重试、RunAs、SystemTask 或策略 / 权限更改，也没有自动 Admin 对照。

## 唯一失败调用与完整固定记录

15:56:32.8378066–15:56:32.9182631 执行一次现有 `status()`。libtest exit 101 来自已保存固定结果后的 native 成功断言失败；不是未采集的进程异常退出。结果文件 SHA 为 `B2407C5B7360745E09E78C5FD2181D88448DB0AC48D0DCA8E3B5F96949E15700`，案例及原输出冻结。measurement_complete=true 只说明失败调用的测量合同完整；native_outcome=access_denied、native_rc=5，拒绝点为 enum_create。

frequency=10000000；下表为该独立 test-build 内既有 native 调用的聚合本地测量，单位 ms。status_total 是这次 **failed attempt** 的嵌套总长，不与叶阶段相加。

| 固定阶段 | Calls | Elapsed ms | Last rc |
| --- | ---: | ---: | ---: |
| engine_open | 1 | 2.4233 | 0 |
| provider_lookup | 1 | 0.1173 | 2150760453 |
| sublayer_lookup | 1 | 0.0896 | 2150760455 |
| enum_create | 1 | 0.0719 | 5 |
| enum_batches | 0 | null | null |
| filter_projection | 0 | null | null |
| enum_destroy | 0 | null | null |
| engine_close | 1 | 0.1038 | 0 |
| memory_free | 0 | null | null |
| status_total | 1 | 2.8188 | null |

Provider lookup 的 2150760453 和 sublayer lookup 的 2150760455 是原算法接受的 not-found 返回值，不是此次拒绝。随后 enum_create 返回 5。enum_batches / filter_projection / enum_destroy / memory_free 均未执行，elapsed=null；不能写成零耗时或“0 filters”。固定 returned_objects 累加器没有取得枚举结果，不能作为 cardinality。完整成功 status 的延迟未测。

EngineClose rc=0，未观察到 cleanup 非零，但 `cleanup_confirmation=not_independently_confirmed` 保持不变；void / 忽略返回及本次未执行阶段不补写成独立释放成功。原调用、错误和清理顺序未改变。

16:01:26.5987378 主代理独立核对 11 行 / 10 slots、计数、单位、拒绝点及 null，确认固定测量一致，明确 native_read_accepted=false、filter_cardinality_measured=false、full_status_latency_measured=false、service_cause_proven=false。2.8188ms 仅是被拒绝的调用总长，不能据此称完整 WFP 查询快、排除枚举瓶颈或解释先前客户端 Open / ReadTimeout。

## 安全收尾

15:59:20.0746767 postflight success=true：Status Idle / Clean、Diag Current Idle / 无待清理、同网卡 DHCP、原全表 IPv4 路由 hash 相等、服务同 PID / creation、四个安装文件及 test artifact hash 未变、github.com:443 可达。UI / sidecar / TUN / watchdog / native-probe / phase-helper / overlap-helper / guardian / CLI-session 九类资源均零，原生进程已实际退出，没有系统、配置或策略变更。安全收尾不将 native 拒绝改判通过。

## 下一依赖与停止条件

本阶段仅交付本报告及计划引用，做文档链接、空白、隐私与 diff 检查，不改产品 / 工具、不重复纯测或现场调用。主代理审最终 head、Windows / Ubuntu 双 CI 并 pin 合并后，下一步只读细化 S 的实际服务相关采证 Plan：优先评估 service crate 内的接收、core lock、RealGuard.status 总长和响应时长，以及有效进程 / 线程 token、关联与候选 provenance；尽量不增加 guard 公开 API。受保护输出、有限标记 Status、原始身份 / 消息不落盘、候选部署 / 回滚 / watchdog 与当场 UAC 门槛均须先具体审查。

N 在本普通 token 下受 ACL 限制，未取得 enum 成本；不自动提权对照、不放宽权限。S 尚无实现或现场授权。当前不决定缓存、加预算、业务延迟、架构改造或新服务安装；身份、关联、时钟或安全恢复不明即保留失败并停止扩展。

原[200 请求 / 78 次超时](rust-hardening-d-real-overlap.md)及后续[六次诊断 / 2 次超时](rust-hardening-d-client-phases-live.md)原样保留，不能用本次失败测量清洗。安装 UI 保持实际 b8 / F1，其余 CLI / clash / Wintun 不变。完整 UI、真实 UAC 取消、订阅、控制交错、网络变化及硬件未覆盖等边界不变；已有 UI 安装接受链不重列缺口。D pending，E / F 等待 D，公开分发许可证门槛不变。
