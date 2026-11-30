# D：combined snapshot 默认产物的唯一100轮有限采证

文档与实际构建来源均为 main `622c9becd2dbd3f8cb7ba4569f3c13b2140bbe0e`（#84）；时间为 **2026-11-30 UTC**。本次原100轮 corpus 的严格交集及200Ok经独立复核，但关闭确认超窗，整个case仍失败，不是D或部署验收。此前[122Ok / 78Timeout](rust-hardening-d-real-overlap.md)、六次诊断中的两次Timeout及[有限leaf failed-send](rust-hardening-d-native-leaf-live.md)结论不改。

## 来源与实际观察

clean tracked source的233项输入、toolchain和lock前后相同；fresh isolated target按默认features顺序构建CLI、UI及原100 collector，未使用私有计时候选。manifest SHA256 `B89549117DDBB2A1D5E08F09F4BF86A1826635504A4F782C81042F212F0E17E5`；Root构建审查 `B9E1F1C6DFAB661BA7FC4B525933D1F59A7ECFAEB5ABF89B3D464268D9E7CB82`。

临时CLI为2D855、workspace UI为AA8A、helper为E5A16；均为此次实际fresh构建，原100 collector逻辑与既有来源对照一致。安装目录F1未更换，UI使用真实Pipe生产路径与两个逻辑视图；没有降为NoService、fake或减少请求。tokenE259沿用历史已审hash，原build / commit linkage仍unknown。

第一自然恢复门槛于05:53:00到时。Root前Promise截图于05:53:50.035结束，05:54:04.536独立核对phase及UI age24.526s后发送OBSERVED。唯一corpus由两个OS helper各发100次Status，原绝对2s及完成后至少100ms冷却不变；UI生产poll继续，实际cycle数未测。helper_done于05:56:54.068记录exit0、streams与owners完成。

后Promise截图于05:57:02.996结束，于05:57:27.290核对phase，随后发送post-observation ACK并收到关闭提示。Root随后显式精确终止owned UI并确认真实exit；独立CLOSED晚于原await_ui_exit60s，host于05:58:07以close_wrong_phase / line110退出1，closed=false。这不是正常tray Exit或完整UI流程验收。

时间依据Root实际工具输出汇总的observation trace，SHA256 `74023A8E92199A739945AA228BA576EF958E1B7EF68EE8615614ED0C816EA5D8`；该记录不是编排代码逐字节执行见证。

## 原100合同的独立算术

Root独立checker的8个fixture通过，唯一实际复核exit0；没有重跑corpus筛选结果。原文件SHA256 `32B22643AEEE8CC68BEB180CB27A68E13F661911F2F905555EA0046C7A4D2BFE`；独立算术结果SHA256 `2C6C8956A9F8262F0032A5C7FA3A281A9E9C43F0F3A7DB4A9E0A83622751F604`；checker SHA256 `E50DB509E093C0920827E98D4F90E783FF09E6C8A0CA5F0C8802F650B057A678`。

| 固定指标 | 本次结果 |
| --- | --- |
| paired / strict / certified | 100 / 100 / 100 |
| 请求分类 | 200Ok，其余0 |
| ambiguous / unknown | 0 / 0 |
| frequency / 最小实际冷却 | 10MHz / 1001594 ticks（100.1594ms） |
| A p50 / p95 / max | 1004.652 / 1541.311 / 1547.256ms |
| B p50 / p95 / max | 1503.603 / 1548.199 / 1564.302ms |
| 严格交集 p50 / p95 / max | 980.469 / 1003.936 / 1012.874ms |

这些是本次客户端whole-call与严格区间结果，不是native leaf成本或一般性能保证。就corpus自身而言，完整typed数据、coverage与200Ok分别成立，不能越过本次失败的编排 / 清理门槛，也不抹除原F1基线失败。

## 失败与独立安全闭合

parent首错为hint_deadline / await_ui_exit，05:57:54.653 / line209；06:03:45的secondary safety_observe及cleanup_failed保留。launcher、supervisor、collector及其子进程全部真实退出，host exit1；不将后续安全恢复改写成parent清理成功。

第二自然SYSTEM callback为06:03:28.233–06:03:41.797，安全恢复原04D，使用SCM fallback且proof success=false。accepted_proofs=2不等于两个干净成功measurement proof。

精确RetireIfSafe前安全基线通过，执行退役后即时absence为read_unconfirmed，receipt `C0498C46889F418B3A8F45AD0B4894E56934CB22ADFD45A29C6D87BD4080BBEF` 保留exit1、retired / system_changes=true；原因unknown。后续同源独立只读核验于 **06:05:26.348** exit0，receipt `32E6D60ABD30A9FD9431CD3C649AED38AF1346DFD1482822C71B58EB49CCE720`：原04D / F1 / clash35FB / WintunE5DA与服务配置、guard clean / CurrentIdleNoPending、同NIC DHCP / 全路由 / github443均通过，task absent、native / unknown及12类资源均0，system_changes=false。只读终核不覆盖此前退役即时确认缺口。

报告整理仅使用Root提供的脱敏摘要与既有工作区构建证据，不额外读取protected、原始corpus、配置或日志；实机核验按受审入口执行。本checkpoint不启动后继复测或调整预算。D仍pending，E / F等待，其他UI、订阅、网络变化、硬件与许可证门槛保持。
