# D：S 现场窗口失败、恢复 owner 丢失与独立安全收尾

文档基线为 main `02fa0f3837e1b1f05ea23f99fe6d222f94e2c576`，以下均为 **2026-11-29 UTC**。本次首个自然 SYSTEM proof 通过、候选实际启动且 ready，但 UI acknowledgment 未完成；helper 没有启动，没有 Status corpus。父进程提前结束且未留下终态 receipt，第二个自然回调恢复失败。随后主代理单独恢复原 CLI、精确退役并取得独立安全核验。**只接受安全收尾，原案例及 S 测量仍失败；D pending。**

## 来源与离线合同

依赖 [#72 的首次 bootstrap checkpoint](rust-hardening-d-service-runtime-bootstrap.md)及 [S 离线入口](rust-hardening-d-service-correlation.md)。新 ignored 候选从冻结旧包独立复制，唯一运行代码修复是 File.Replace 的 backup 参数改为显式 NullString；WinPS5 97 项离线断言通过，包括实际函数在全新 workspace scratch 连续发布两次、内容更新及无 backup 文件检查。它们不是完整 parent 失败路径或恢复独立性的现场证明。新 bundle SHA 为 `976013374276B04B2257C74D6CA4255630B4DFCC821EC4190D108E2506B7DA07`；旧包、失败案例及证据均未覆盖。

Rust 字节复用实际 source main `79418e9fc7adc033bc5681f3e98d4db3e29bbec7`：候选 SHA `1E9EA93A9EA4B8C58FC124012D801C45193DA7BC94DC3FBE0DA1A77CA364C6BD`，helper SHA `E15298E41829C2DF300659D89F55228D8FF968BC2FFB8836452A641F50FAA845`。没有重编或重标为文档 main02fa；此次候选已实际临时替换 / 运行，不能再泛称从未执行。构建时 manifest 的未安装 / 未运行字段仍是当时事实，不改写历史。安装 UI 始终为实际 b8 来源 F1，clash / Wintun 与产品代码未变。

## 唯一运行的固定事实

主代理单次通过 RunAs 发起父进程提权，UAC 交操作员处理，没有重放 corpus 或控制请求。

| UTC / 阶段 | 事实及边界 |
| --- | --- |
| 18:35:38.2317327–18:35:52.9525976 | 首个自然 SYSTEM 回调 success / safe_recovered=true、entry_clock=not_early；独立审查确认 timing 合同通过、NaturalTimed、held_exited=true、native / unknown 均0。只接受这一个回调，不接受整组 |
| 18:36:21 / 18:36:42 | 主代理读取到公开 await_root_ui；随后发起固定 F1 启动，Sky 实际看见中文 Promises。UiObserved 返回 ui_hint_wrong_phase，没有成功 acknowledgment |
| 18:37:13.8884857 | 受保护不可变首失败：hint_deadline，stage=await_root_ui，line83。保留原值，不由截图或输入调用时点推断业务完成 / 根因 |
| 18:39:15.7076675 | 普通 Close 后窗口仍在；主代理核对自有 UI 路径 / creation 后精确终止，真实退出。不是 tray Exit 验收；未发 corpus |
| 18:42:40.4895125 / 18:42:42.1290018 | 最后 progress 已为 await_original_restoration、accepted_proofs=1、ever_failed=true、gap=false；随后 supervisor terminal exit1、helper_started=false、owners_exited=true。workspace / protected runtime-result 均不存在 |
| 第二个自然到期回调 | due18:46:06，实际 SYSTEM、Task Ready / result1、native WD0；safe_recovered=false，decision=unconfirmed，restored_original=false。entry / final unlock=true、network=true，不能用它们替代完整恢复 |
| 18:53:55.6296614 | 管理员只读仍确认 phase=candidate、当前失败 proof、没有终态 receipt；候选仍运行。未读取或输出 marker，未重放控制请求 |

管理员只读 inspect 前两次未取得有效完整快照：首次 exit1 / 无 receipt；第二次只保留固定 RuntimeException / HResult -2146233087 / line14，位于 receipt 展示阶段。两次均无系统变更，不作恢复证明，也不猜测空 NextRunTime 为确定根因；第三次才取得表中18:53成功检查。

19:01:48.8708120 的独立受保护证据复核确认 ledger 只有上述一项成功回调，整体 ever_failed=true；validated-ready 存在、protected runtime-result 不存在。无 helper_done 或 corpus 文件，不能补造两条 Status、服务时长或 token 关联测量。

## 父进程与 mutex：已知缺口，不推定具体异常

最后 progress 证明原镜像等待至少已进入，不能将“作用域 flag 为 false、完全跳过等待”写成现场结论。原 parent finally 是连续清理序列；静态发现其中进度写盘及部分 drain / native wait 异常可能跳过后续 owner 等待和终态发布，但没有保存 fatal / secondary 异常类别，**父进程提前结束的实际原因仍 unknown**。

旧 named mutex 的长期 handle 由 parent 持有，callback 仅 OpenExisting；手动恢复实际确认旧对象缺失、fresh_mutex_required=true。这说明恢复存在 parent 生命周期依赖。第二回调没有保留精确异常，不能倒补“已证明在某条 OpenExisting 抛错”。supervisor 的 owners_exited 只涵它持有的 parent / helper / token-proof，不等于候选服务已恢复。

## 手动恢复、精确退役与独立检查

| UTC | 单独安全事实 |
| --- | --- |
| 18:56:32.6571240 | 主代理独立审核后单次 RunAs 安全恢复：持有精确当前候选 native owner、正常 Stop 并确认真实退出，恢复已核原04D、启动原服务、最终独立9C解锁；完整基线成功。旧 mutex 缺失，使用新恢复 lease；原 once task 此时保留 |
| 18:57:07.1537406 | 既有 verifier 默认只读：safe_snapshot.success=true，但任务仍存在、整体 success=false / measurement=false。不是成功的功能终核 |
| 18:58:32.0775060 | 另行审核 / pin 的 safety-only retirement，核精确 CIM / COM 身份、terminal result1、native / unknown0及完整基线，只注销该任务；退役后12类资源全0。失败 SYSTEM proof 不改判 |
| 18:59:09.9510915 | 原 verifier 在任务已移除后以 RetireIfSafe 参数执行，exit0 / safety_checked / success=true，task absent、system_changes=false；本次没有再删除任务。safe_snapshot.success=true、12类资源及 native WD / unknown 均0，measurement=false |

最终为 Status Idle / Clean、Diag Current Idle / noPending / Clean、同网卡 DHCP、原全表 IPv4 路由 hash、github.com:443 可达、服务 Running、服务配置 digest 与四个安装 hash 符合原基线；CLI 已恢复原04D，UI F1 / clash / Wintun 不变。手动恢复、失败 callback、退役及独立检查是不同证据，不能把原 proof 的未确认字段改写为通过。既有失败 receipt / sources / artifacts 保持冻结。

## 下一依赖与停止条件

先由主代理审本报告、最终 head 与 Windows / Ubuntu 双 CI。下一步只拟定 / 审核离线恢复正确性 Plan：先修复 parent 异常包含、固定 secondary error 与实际 parent_exitcode 留存，以及 parent 已退出时 callback 的独立 mutex 生命周期。可评估在完整 SYSTEM / current-inv / source 身份校验后，核验同组既有 owner / DACL 或单一恢复 owner 重建缺失 mutex；不新增任务、控制器或放宽权限。纯故障注入须覆盖 parent exit + missing mutex、progress write / drain failure 和 failed terminal proof。

恢复独立性先通过，再单独审 UI prestarted ordinary host：Root 仍实际 Sky 观察并单次 acknowledgment；不延长60s / 120s窗口、不先跑 helper、不自动点击或重放。此 PR 不实现后继方案，不改产品 timeout、缓存、策略或 OS 配置，也不发起新现场。

本次仅做文档链接 / 隐私 / 空白 / diff 检查。既有26视图 production-draw native 布局在本机380×520 / scale1.25的有限 gate 已接受，不新增真实150节点 I/O要求；其他真实 UI、UAC取消、订阅、控制交错、并发可用性、换网及硬件未覆盖仍按原 D 清单处理，已接受的 UI 安装接受链不重复列缺口。原78+2次超时、Medium native拒绝及所有旧失败保留；D pending，E/F等待，公开分发许可证门槛不变。
