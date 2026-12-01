# D：真实确认框与本机人工输入有限验收

最初文档基线 main `c3880ab1c0c131163e65f288d4947dbde4c709b1`；时间均为 **2026-12-01 UTC**。最初checkpoint接受真实Pipe UI的紧急解除确认层 focus / checkbox / Cancel 有限组，以及独立安全闭合；末节另列后续有限Submit验收。R2证据是**本机操作员一次清单报告**，不是Root逐帧观察；不代表完整UI currentness、M6收尾或整体D。D pending，E / F等待，[UAC关闭环境缺口](rust-hardening-d-uac-cancel-live.md)不变。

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


## 2026-12-01：workspace解除提交准备与未执行尝试

本段不改变上述R2 Cancel-only有限PASS。PR100 / main `03b2c8d53160b3d1e114548d805bfb3e41c6a958`修复普通UI的确认解除权限协调：确认后固定相邻CLI runas，服务authz不放宽、无ordinary pipe fallback，pending不可假取消，未知结果不自动重放。离线两配置UI各114通过 / 1手动native忽略、严格clippy通过；这不是原生Submit证据。

实际默认release候选为workspace UI `B9DAF6BBF1CEE2669657E6A24E14A9D544DA56784671D3D219CC32C1B3AC34A0` /6608384 B与同目录CLI `F703C5C0DFBBB19E418B3E1FAF2214E31A031002E2033BE759DE0F193E88B17D` /3614720 B，均来源03b。未替换安装目录；原04D服务与F1安装UI仍分别标原来源。只读候选窗口预检及再次实际token检查确认creation绑定 / 同用户 / 非提权；不声称exact Medium或真实UAC取消。

原Arm source `780DA2C733F776A18213A3B25AD3DF8AC28818C86B372E521EDC05CE068574B1`实际exit1，first_natural读取到非0后提前报错，原值没有捕获，不能补猜具体TaskScheduler代码。独立后验观察取得同任务Ready / result0、nonce匹配及安全proof：原arm14:48:09.5419301 UTC、due14:58:09.5419301、proof14:58:14.3270529；TaskInfo LastRun14:58:58在proof之后。两者仅在允许原窗口内核验，不能用于精确耗时或解释原非0原因；原Arm失败不改。

已审continuation source `F3F9B0927EC90515B8EDBA032DC2BFA71142ED9F994C0BC60EABAD4A223F504A`实际Resume exit0，仅对同一已完成任务rearm，未来due15:17:16.643 UTC，没有新首轮自然等待。Root单次固定synthetic guard apply实际exit0，15:09:45.047确认服务Idle / WFP Blocking。未执行订阅None请求、Connect或Retry。

**本次没有执行Submit：** 两张实际capture UTC为15:08:07.875（apply前Unprotected）和15:17:37.121（自动恢复后Unprotected）。远控/模型链路未在阻断区间取得可用Blocked截图；尝试标签不是目击证据。没有打开确认层、勾选、Submit或启动elevated Unlock helper。因此不判UI功能通过或失败，不推断缓存 / 产品缺陷，也不伪造RootObserved或CLI终态。

到期callback实际result1 / proof success=false：guard_clean / direct_unlock / DHCP / sameNIC / network=true，routes_baseline=false，sidecar / TUN / guardian零。守卫已解除，但整callback仍失败，不计成功第二proof。Root随后对实际owned UI精确单次终止并确认exit−1；15:29:50对已到期失败任务精确disable / unregister及双absence成功，不能称正常early Retire。

路由hash差异尚未定位。Root只在RAM中分别排除当前任一 / 任两行后计算hash，未匹配原基线；没有确认哪些行新增，也没有修改路由或ClashVerge。该有限比对不证明差异来源，不以guard / 网络部分恢复替代完整基线。

**15:40:47.999133 UTC独立verifier实际exit0，仅部分安全状态通过：** 收据SHA-256 `A9079D84A2CDF0D83AD223DF686356EFE5CFB4A669AA546FA6F49EE53EAF85A3`。guard / DHCP / sameNIC、同Running服务身份及SCM二进制路径 / 启动方式 / 服务账户、Idle / 无pending、四项安装hash与Github443均true；任务零及COM absence、UI / sidecar / guardian / inspector / TUN / native owner / extra CLI均零。`guard_network_and_resources_clean=true`，但当前33条路由与原hash不匹配，`same_routes=false`、`full_original_baseline=false`；不能称FullSafety PASS，exit0也不改变这一false。未读取或hash真实用户配置。 后续仅允许离线方法可行性研究；任何新实测须先解决当前安全基线差异并另经具体审查。原R2 PASS、所有TIMEOUT、UAC-off真实No环境缺口与旧78+2Timeout不变，D仍pending / E-F等待。

## 2026-12-01：own-window确认解除Submit有限验收

本轮使用PR102 / source `e9c8334dd7d4c641c4717b70e2d83564d85c814c`的默认debug lib-test产物 `064B4D3A6C0CB9EE142EFD75A180E4F0A59176A5922DED84CB64D8AE5AA0D35D`，与实际source03b的上述F703相邻CLI；服务仍为原04D / source `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`。独立test-owned App通过真实production worker / Pipe / elevator与实际widget RawInput执行，未绕过model或注入Blocked；不覆盖完整production constructor、tray或首次运行。UI实际token检查确认同用户 / 非提权 / creation匹配；固定相邻CLI runas，未整体提权UI。没有真人点击或真实UAC Yes / No，环境为静默管理员提升。

旧397 Arm实际exit1保留：同次安全callback确实成功，但COM LastRun为17:07:24、CIM为17:07:07，相差17秒，原CIM门槛未读取有效proof。不能据此推断调度根因或精确耗时。旧completed任务随后精确退役；199 continuation未执行。原4C路由差异原因仍unknown；22:00:27独立复核已重新匹配最初3FA / 30条原路由及完整原基线，这不把历史callback失败改判通过。新case固定原3FA、使用独立fresh首自然验证，不改旧case基线或复用4C proof。

新恢复source `C53B98501C81B8E4784A7DB369D3D0EC5B4391CE4BCA0DB431B3FE45E95D16D9`实际Arm exit0。首自然COM LastRun22:11:22、CIM22:11:11分别保存，不强求相等；proof22:11:26.5007999成功，随后同任务仅rearm一次。22:12:00独立reader确认原3FA、Clean / Idle与UTC / QPC未来余量均超过571秒。唯一固定合成guard apply于22:12:57.1068实际exit0；不Connect / Retry或访问真实订阅。

**唯一native入口实际exit0，1 pass / 0 fail / 0 ignored / 128 filtered，41.10秒。** 本机自己窗口按真实控件rect分帧press / release，取得4张475×650 viewport capture及回调元数据；capture0至3的QPC区间为2.3082049秒，不当作整体性能指标。四张原PPM经离线无损PNG转换、逐像素相等并保留原hash，Root在恢复后实际查看四图；这是captured后审图，不是阻断期间RootObserved或人工操作。勾选框 / 提交启用及最终Unprotected清楚；未勾选图截于正常modal淡入透明帧，Cancel焦点 / 未勾 / disabled可见，但不作为steady unchecked布局证明。原R2人工Cancel-only PASS独立保留，不重跑筛图。

Unlock完成只由真实accepted worker Done与随后新accepted Clean状态证明；CLI exit0是依生产源码派生的推定，未独立采集helper PID / ExitStatus。**22:14:06救援前**实际Status / Diagnose均exit0，确认Idle / Clean / 无pending、原3FA / 同服务实例与命名资源零；没有用救援后Clean代替功能结果。22:14:47正常Retire实际exit0、CIM / COM双absence，`first_natural=true`、`two_natural=false`如实，不默认等待第二次自然十分钟。

**22:16:17独立最终verifier实际exit0、`current_full_original_baseline=true`：** 收据SHA-256 `ECFFE16F63DDD1136AB5A445DE196684612234CB0687D44FC8AD2C6E5E4F8065`。 四安装hash、同NIC / DHCP、同Running服务身份及SCM配置、Guard Clean / Idle / 无pending、完整原路由hash与Github443均有效；任务与命名owner / TUN零。未写ProgramFiles、SCM、路由或DNS设置；恢复脚手架实际执行guard unlock及任务操作。正式接受收据SHA-256 `BB11AFEB84D450C9641EAFF1DBCFFCEE4B68D6D1AC6140193015482321B6EECC`仅接受有限确认解除Submit及独立闭合，不证明完整UI currentness、Retry / 重连 / 原因区分、完整首次运行或真实UAC拒绝。旧失败和环境边界不变，D仍pending / E-F等待。
