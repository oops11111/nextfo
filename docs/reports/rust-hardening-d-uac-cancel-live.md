# D：真实UAC取消有限组失败与独立安全收尾

文档基线 main `4aa799aea6564240afec25d31f6c991bba1d2e69`；时间为 **2026-11-30 UTC**。本轮仅接受独立安全收尾及有限准备 / 观察，**真实UAC取消仍未验收，D pending，E / F等待**。此前[只读100轮有限gate](rust-hardening-d-combined-snapshot-acceptance.md)的接受范围及其他历史失败不变。

## 来源与离线证据边界

bundle5ABA沿用实际clean default main622构建，manifest SHA256 `B89549117DDBB2A1D5E08F09F4BF86A1826635504A4F782C81042F212F0E17E5`；workspace UIAA8与相邻CLI2D未重标为文档main。安装04D / F1 / clash35FB / WintunE5DA均未替换；tokenE259历史build / commit linkage仍unknown。

U0纯决策28、U1假API顺序81已接受，不代表native恢复证明。Root对U2的16源Parser、7资产及8个whole-byte依赖核对通过；唯一U2纯run `d9c1e2` 最终38项通过，合成plan仅内存2349B≤4096。run报告全部源before / after相同，但当时没有持久化逐项列表；后续转录receipt `BF097BA59E54D85CDECF5BA110CCC0663A4DBB387D34ACA35775D9EFFBA57120`不是原始stream-byte见证。此前initial11C1及hint / StrictMode / mutex等U2夹具问题均在源审阶段纠正，没有U2 body运行失败。harmless preflight通过。

## 唯一真实组：陈述、截图与时限分列

首个自然SYSTEM callback为08:30:06.2305209–08:30:20.4161416，not early / quiescent / success / safeRecovered=true，无fallback。第二次自然任务arm后，在原04D仍Running时验证可信reader / context / hash / config，再正常Stop并持真实原owner到exit、验证held-exit receipt，才开放真实生产Pipe UI Guard。

Root实际中文Guard初截图于08:30:49.900结束，独立GUARD_OBSERVED后收到Root点击提示，fresh Guard截图后仅一次Sky Install点击，随后实际显示busy。父提权与UI安装UAC是不同步骤，不把父进程成功提权当作按钮取消见证。

当时用户先回复“已点击否”及“没有看清程序名”，随后明确更正为“完全没点过UAC”。因此本轮人工No未发生，先前陈述不得作为真实取消操作事实。用户随后进一步确认本机UAC已关闭；该环境没有本组所需的可验人工拒绝路径，真实取消仍属环境未覆盖。该事实来自用户明确说明，未读取或修改Windows UAC设置。Root此前对操作员实际Yes的推断亦撤回：RunAs父进程实际启动并不证明用户点击Yes。后续实际UI截图显示 **“安装未完成(exit 1)”**，不是固定Cancelled提示；来源原因unknown。不能据此推断用户误点、Win32 ERROR_CANCELLED或取消成功。OPERATOR_NO晚到，host已失败；没有Cancelled或CLOSED hint。

| 父阶段窗口（10MHz） | UTC起止 | 结果 |
| --- | --- | --- |
| Guard观察 | 08:30:39.5011228–08:31:01.7321909 | accepted=true |
| operator No | 08:31:03.0288802–08:32:03.0830986 | accepted=false |

parent首错为hint_deadline / await_operator_no，08:32:03.0950771 / line541。人工调度超窗与实际exit1提示分别保留，不只归为服务或UI缺陷；不增加预算或重复筛绿。

Root另行精确核对所属UI身份后仅一次终止，08:33:49.301556确认真实exit；这是安全清理，不是tray Exit或正常host关闭。UIhost exit1，launch1 / observed=true / closed=false / owned exit=true，首错operator_no / line167，secondary0 / gap=false。精确退出receipt SHA256 `18A49D1B82A6F3EF10AB341BF9FA4D283C4C3EA6DE7EB15FAF9533D832164A36`；host result `D98656AD2A67BDFB8BDD719E564C550753879283F1CF07B9D0C17BA95DC8DF32`。

## 自然安全恢复与独立精确退役

第二自然SYSTEM callback为08:40:33.2382667–08:40:46.7397938，not early / safeRecovered=true，SCM fallback=true、success=false、secondary空。冻结U1安全路径恢复原04D新实例，不读取public UI owner、不拷写ProgramFiles。它是本次有限Stopped恢复事实，不把未知UI / 安装线程或取消测量改为通过。

parent于08:40:54.5156183记录success / uac_cancelled / functional=false、cleanup_failed=true、gap=false、exact task removed=false；08:40:51.8043661的secondary safety_observe / line94保留。parent result SHA256 `BCBCA6430CF8C72CF37253160936C63CF6CF7CF6BC771F2C0F702D7BE24493D8`。launcher及supervisor / parent所有owner均真实终态，不能用后续安全恢复洗掉parent失败。

Root独立冻结verifier执行精确RetireIfSafe，于 **08:41:47.2645365** exit0；receipt SHA256 `E7ED4DAAF000E215D992E70AB1457F55679201F873DA4C570895C1B1E82B75A1`：safety=true，measurement / coverage / availability / functional / two_natural_valid均false，exact task absent / retired_safety_only / matching proof=true，native / unknown0、secondary空。system_changes=true仅指本次精确task退役，不是只读终核。

08:41:47.2475136完整基线确认04D / F1 / clash / Wintun与服务配置不变、原04D恢复后的新实例Running、CurrentIdleNoPending / guard clean、同NIC DHCP / 全路由 / github443均通过，12类资源全部0。随后工作区复核16源 / 7资产mismatch0，无新系统操作或活动session。

报告整理仅使用Root脱敏汇总与已审工作区来源，不读取protected、raw日志、配置或corpus；实机验证按受审入口执行。真实取消须在开启UAC的环境中实际验收；关闭状态或exit1均不能替代。exit1具体native原因仍unknown，不由UAC关闭这一事实补写根因。此前拟议token前检只完成ignored源准备及Parser / hash核对，已停止，未运行body / pure / native probe / preflight；不新增gate工具或模拟No。本checkpoint不授权更改Windows设置、产品 / 预算、新native方案或复测。
