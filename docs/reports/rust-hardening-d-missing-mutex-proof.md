# D：父 actor 释放 mutex 后的单次自然恢复证明

本报告基线为 main `8509335495bf75bebb0d5d7de8eaec9cf15cb5b8`。以下现场时间均为 2026-11-29 UTC。
主代理仅接受 missing-object with parent alive 有限 gate；D pending，E / F 仍等待 D。
本组不证明 killed-parent、候选转换恢复、S 可用性或整个 D；[前次窗口与恢复失败](rust-hardening-d-service-runtime-window.md)保持失败。

## 依赖、范围与来源

先完成前组安全恢复 / 退役 / 独立清理，再审查离线恢复正确性 successor。
冻结560 full-S 包的126项纯断言与本组新角色的88项纯断言是不同证据，不能互换计数或覆盖范围。
主代理对新角色12源 before / after 哈希、Parser及实际 WinPS5 exit0作独立核对后，只批准本次运行。
新包 SHA256 为 `5A5EC5B9D59C30745C3F520CF54CFAC1861BF89E77A52A5D182E8431AC80F18F`；实际 runtime 字节独立钉住，没有冒用旧 full-S driver。

仅一个 original-only 角色、一次 Arm、一个自然十分钟 SYSTEM 回调。
父 actor 创建 mutex并读回严格 System / Admin owner与DACL，随后 Dispose唯一 handle、确认 IsClosed并清除引用，才 Arm。
callback在完整 SYSTEM / source / current-inv身份校验后独立取得对象，必须实际 created且 security_verified=true；opened不算本角色通过。
父进程始终存活；保留原服务 native查询 handle，前后确认同一原服务实例，最终只释放查询 handle而不等待健康服务退出。

未写 ProgramFiles、未更换 CLI；没有 candidate / UI / helper / Status corpus，也没有计划内服务 Stop / Start或 Connect。
现场实际执行了原04D只读CLI及9C解除 / 查询，且按既定流程向新受保护 case复制原04D escrow与9C；不能称未运行或未复制任何 binary。
这些现场事实不回写离线 CALLS 的“准备时未运行”字段，也不改旧 sources / artifacts / receipts。

## 唯一现场结果

| UTC / 项目 | 固定事实与边界 |
| --- | --- |
| due20:05:32 | 唯一任务自然到期，无手动 Start / Run或 rearm |
| 20:05:32.2251910–20:05:46.6491777 | 实际 SYSTEM entry / end，entry_clock=not_early；同机 UTC / QPC合同通过 |
| callback / parent | mutex_acquisition=created、security_verified=true；parent_handle_closed=true、实际 parent alive；原服务前后 identity相同 |
| proof / 故障 | proofCount=1，no failure / persistence gap，secondaryCount=0；quiescent恢复，无 DNS补偿或 SCM fallback |
| 20:06:08.889 | 父进程 terminal exit0，proof_only_accepted=true；精确任务已退役，12类资源均0 |
| 20:07:20.0390432 | 原独立 verifier默认只读 terminal exit0；proof_only_accepted / safety=true，task absent、system_changes=false |

独立检查确认 Status Idle / Clean、Diag Current Idle / noPending / Clean、同网卡 DHCP、原全表 IPv4 route hash、网络可达、服务配置 digest与四个安装 hash符合基线，12类资源均0。
主代理验收记录 SHA256 为 `BAB3475438D9D289529845A0D16F4691F8E33074AAC23B08CCCE03C6A44EE218`。
CLI仍为原04D；UI仍为实际 b8来源 F1，clash / Wintun不变。安全清理与有限角色覆盖分开验收，S_measurement / functional_case不由此通过。

## 验证与未覆盖

88项纯断言覆盖实际角色 / timed-proof predicates、注册未知结果、单条当前 NaturalTimed ledger及终态 owner证据、安全与测量分离、实际 publication AST失败注入等；原生身份 / ACL / Task行为由本次有限现场另行证明，不能由纯测替代。
只有本次父仍存活且已释放唯一 handle时 callback创建缺失对象得到实证；没有杀父、崩溃注入或候选切换，也不倒补旧回调丢失的异常类别。
前次首回调通过、第二回调失败 / 手动恢复、原78+2次超时及 Medium native拒绝均保留，不重标通过。

## 下一依赖、交付与停止条件

本 PR仅交付报告与计划引用，执行文档链接 / 隐私 / 空白 / diff检查；不重复产品测试或现场操作。
主代理审最终 head及 Windows / Ubuntu双绿后，才另行批准已审 prestarted ordinary UI host的离线实施；本 PR不实现或启动 host。
后继仍复用冻结 full-S恢复语义及原候选 / helper来源，Root实际 Sky观察后单次确认；不自动点击 / ACK、不延长60s / 120s / 2s，不提前发 corpus或重放控制。
任何身份、owner、时序或恢复未确认均停止新增测试并优先安全收尾；本角色不替代候选转换与完整 S运行门槛。
既有26视图 production-draw布局有限 gate保持已接受，不新增真实150节点I/O要求；真实 UAC取消、其他 UI / 订阅 / 控制交错 / 并发可用性 / 网络变化及硬件未覆盖项仍按原 D清单保留。
已有真实 UI安装接受链保留为基线；公开分发许可证门槛不变，E / F不越过 D。
