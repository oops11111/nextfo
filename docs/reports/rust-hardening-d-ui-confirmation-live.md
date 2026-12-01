# D：真实确认框与本机人工输入有限验收

文档基线 main `c3880ab1c0c131163e65f288d4947dbde4c709b1`；时间均为 **2026-12-01 UTC**。本checkpoint只接受真实Pipe UI的紧急解除确认层 focus / checkbox / Cancel 有限组，以及独立安全闭合。证据是**本机操作员一次清单报告**，不是Root逐帧观察；不代表完整UI currentness、M6收尾或整体D。D pending，E / F等待，[UAC关闭环境缺口](rust-hardening-d-uac-cancel-live.md)不变。

## 保留失败，再分列本轮证据

| 阶段 | 实际结果与边界 |
| --- | --- |
| 0E10 | 实际启动UI，Root两次截图显示Unprotected，未取得确认层验收；截图采集 / 模型观察UTC未独立记录，无法判断在救援之前或之后。不能据此认定guard缓存或产品bug。所有失败及独立安全收尾保留。 |
| 7F893 | 改为一次operator_report，但聊天送达路径TIMEOUT，没有操作员答案，不算UI通过；机器闭合与独立安全通过另列。 |
| BE1D5 | 改由普通可见host本机按键，仍TIMEOUT且无operator-answer；不推断用户未看到窗口。独立安全通过，不改人工未验收结论。 |
| R2 | 操作员提前确认console可见后，在本机按1；typed operator-answer / operator-report为PASS，on_time=true。一次有限清单与机器门槛共同通过。 |

旧三组独立安全receipt分别为 `1BC8E1FA5FAE65392897BB443D1A5C560FAFD755F69C51957B2F755D33F854EF`、`D6327DF9FBA98B2E0BF208F921C8FCB4273116D10867B7980B32EE14F9129EA2`、`6897AAC98C81A38E8C5DBDD7C749333D8CB5456DD5445AE3A38A68F97635F4AE`；安全成功不覆写功能失败或TIMEOUT。[此前bootstrap失败和完整入口离线门](rust-hardening-d-ui-bootstrap-validation.md)也保持原结论。

## 来源与方法调整

候选服务 / CLI仍为实际默认构建 `cd58ae18e9ab685a7b520cf8be9df1b214323209`，产物 `ADB346B60D9DE8F944786D71388534AE5CD374F24A0EC65C05A18094F780C25B`；workspace UI实际来自 `622c9becd2dbd3f8cb7ba4569f3c13b2140bbe0e`，产物 `AA8A2A8F65C00772E75CFD60CE90B6B365304C54A1D990A25DF3020E063F5B86`。Preparation main为上述c388，未重编或重标产物；安装UI基线仍原F1，原04D / Clash / Wintun / 配置恢复门槛不变。来源详见[当前服务有限交错报告](rust-hardening-d-go-admission-live.md)。

R2包 `80D33A95C1065AAA9E7706AB61DF3D23B8EEA43DE59BC62D1211A8A6D681A959` 相对BE1D5仅更新两条固定profile路径，普通可见wrapper仅更新一个packet字面量；其余22脚本和7资产逐字节相同。已审pure10 / 19 / 20 / 48分别属于各自离线门，未相加当新断言；本轮复用不变pure10，没有再次运行pure或独立prefix-only。Launcher自身在supervisor启动之前执行真实prefix，失败关闭；本轮启动前检查通过，prefix源码SHA-256为 `E4A05D7E3BCB6E1ADB222D9A65283B86502A61448F56AE698CC0BC93CFB2DFD7`，显式WinPS5 / child exit0 / noGap。

按用户要求，普通host自身显示中文清单，真实Ready后清空旧键并启用1 / 2 / 3；仅1代表整份清单符合，没有默认PASS。操作员确认：主页面Blocked；紧急解除默认Cancel焦点、未勾选提交禁用；勾选后启用；取消勾选后再次禁用；Cancel返回Blocked。不点击Submit / Retry / Connect。结果通过既有typed原子记录发布，不经LLM聊天往返，不造五个观察ACK或每步骤时刻；Root不代按键，也不以截图代替用户答复。

## 本轮实际结果与独立闭合

Ready窗口起点 **06:53:19.2440259**，host收到整体人工报告 **06:53:40.3450897**；UTC差21.1010638s，同频QPC差21.1010538s。此数值只描述本次窗口至整体报告，不是五步各自测时或总体性能提升。Parent于 **06:53:48.088** 确认post-Cancel guard Blocking / Idle / UI1、同候选实例及救援前检查有效；随后才发布关闭条件，host自动精确终止所属UI并确认真实exit。Host于 **06:53:50** 无失败终态，不要求额外人工CLOSED。

Parent于 **06:54:54.525** complete：operator / normal closure / functional / first natural / exact task removed / normal及final unlock均true；candidate实际启动和停止、原服务恢复新实例、retirement_unknown=false，first failure=null、secondary空、cleanup_failed=false、noGap。Launcher、普通host及独立verifier均实际exit0，所有actor终态。

首个真实自然十分钟SYSTEM恢复任务验证仍在替换 / guard测试之前。正常完成actual UI / host退出及pending drain后，固定rescue、精确恢复原04D，再依恢复实例身份 / 原配置 / Clean / 网络、任务身份和实际owner门槛精确退役；不默认再等第二个十分钟。`two_natural_proofs_valid=false`按本profile设计保留，没有伪造第二个成功proof。未知Start / Stop / copy / owner仍走原恢复边界；未知Disable不保证fallback仍active，Enabled / Ready或计数快照也不证明从未排队。

**06:56:02.342** 独立receipt `A5C480C5F5D1B695E695E8B0B2B334164953FFC6F3EB83A87C8130C9F38D19F4` 接受safety / functional / operator_report / first natural：原hash和配置、guard Clean / Idle、同NIC DHCP、完整routes、网络及原服务Running均有效；task absent、watchdog unknown0、旧12类和worker资源全零、secondary空、system_changes=false。

仅接受本次有限人工确认层与机器闭合，未验证解除提交、真实UAC拒绝、完整首次运行、所有重连 / Retry或UI currentness。原78+2Timeout、其他旧失败和硬件 / IPv6边界不变；后续原D门槛须另行映射与主审，本checkpoint不启动新实现、现场或打包准入。
