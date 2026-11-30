# D：实际服务 native leaf 有限采证与 failed send

文档基线 main `1679a4530063c8567ef3c84fd5c358cb3313bdb4`；时间均为 **2026-11-30 UTC**。本次 measurement / safety通过，functional=false；不是整体D或可用性通过。此前[schema2窗口与晚观察失败](rust-hardening-d-schema2-window-unobserved.md)原结论不变。

## 来源、窗口与安全收尾

沿用[已合并的私有schema2入口](rust-hardening-d-service-native-leaf-entry.md)及冻结17源；实际candidate与默认helper由clean main `01a46d78042246aeceda5b49f74fe7ab47905908`构建，manifest SHA256 `E3CF3EFDEE27F4FF620184B4A7CBFF34EF0F0B9688DDC0900B4AB56C3EC93995`。不重标为文档main，WFP batch保持256；tokenE259历史build命令 / commit linkage仍unknown。
Root持有普通outside-sandbox UIhost及所有原owner；真实cue在03:55:38.463收到，定向Sky截图于03:55:44.227返回，Root真实看到Pipe模式Promise。03:56:04.493独立phase/time检查确认UI自03:55:36.107启动约28.386s，随后Root单独OBSERVED；helper唯一执行，两OS子进程各一次Status，原绝对2s不变。
Root随后单独请求精确owned UI终止，确认真实OWNED_UI_EXITED再独立CLOSED；host与launcher均exit0。不是自动ACK、按钮工作流或正常tray Exit验收。UI生产poll仍运行，实际cycle数未知；没有扩大60/120/2s或helper_done30s门槛。

两自然proof通过既有独立验证，parent首错null / secondary空 / cleanup_failed=false / gap=false，ready / final / known token有效。Root独立verifier于 **04:06:35** exit0，receipt SHA256 `6415EFA5D950003EE61FC7C63784D7F07B21892AF40A7E3070C17BC3AF7D3482`：safety=true、measurement=true、functional=false、two_natural_valid=true、task absent、system_changes=false；12类资源及native / unknown owners均0。原04D恢复、F1 / clash35FB / WintunE5DA与服务配置、guard clean / CurrentIdleNoPending、同NIC DHCP / 全表路由 / 网络基线均通过。安全通过不覆盖客户端与send失败。

## 同次原guard.status的十阶段

ObservedFinal固定投影 SHA256 `F78A4A091F45BA4A8E237E4A3788051692EB8FC5C4D84057EF04429C783F720C`；Root只对已脱敏投影及固定客户端文本做离线检查，算术结果 SHA256 `C2B2A30D7B04515D5E4A1672319B9BD644E90571003B667973404FB093F1F63F`。13项合成actual-checker fixture通过后，唯一实际算术exit0，原numeric / source / shape / clock / token / cleanup规则未放宽；不改旧checker或projection。
两role均为known process/effective SYSTEM，before / after thread_state=none且一致；同频QPC为10,000,000Hz，九点顺序、admission window、每role恰一次guard及十stage计量有效，measurement_complete=true / failure=null。不是独立native token清理观测；记录包含计时hook成本，未单独标定或扣除。

| 阶段 | A ms | B ms | calls A / B |
| --- | ---: | ---: | --- |
| engine_open | 0.4098 | 0.3296 | 1 / 1 |
| provider_lookup | 0.0936 | 0.0892 | 1 / 1 |
| sublayer_lookup | 0.0638 | 0.0586 | 1 / 1 |
| enum_create | 505.6229 | 500.2156 | 1 / 1 |
| enum_batches | 43.0368 | 43.8317 | 20 / 20 |
| filter_projection | 1.8570 | 1.9380 | 20 / 20 |
| enum_destroy | 0.0694 | 0.0650 | 1 / 1 |
| engine_close | 0.1617 | 0.1083 | 1 / 1 |
| memory_free | 0.3320 | 0.2815 | 20 / 20 |
| status_total | 552.1193 | 547.3120 | 1 / 1 |

各role枚举返回4897对象；enum_create约占各自status_total的91.5786% / 91.3950%，仅这两条有限观测。outer guard为552.1337 / 547.3155ms，server scope为552.1807 / 547.3484ms，core-lock wait各0.0001ms；含服务hook / bookkeeping，不扣除观测成本。总计覆盖子阶段，十行不能相加。
provider / sublayer查找RC为2150760453 / 2150760455，即 `FWP_E_PROVIDER_NOT_FOUND` / `FWP_E_SUBLAYER_NOT_FOUND`；[Microsoft WFP错误码](https://learn.microsoft.com/en-us/windows/win32/fwp/wfp-error-codes)给出对应0x80320005 / 0x80320007。这是对象缺失，原算法允许该状态，不把所有非零RC解释成业务失败。enum_destroy / engine_close RC0、cleanup_nonzero_observed=false，但cleanup仍not_independently_confirmed；memory_free等void观察无RC，不补成功确认。

## 客户端与failed send分列

first_failure固定为 `send`：两row guard_ok / complete=true，A send_ok=true、B send_ok=false。measurement有效不要求把失败操作改绿，guard_send_all_ok=false、client_replies_all_ok=false与functional=false保留。
固定客户端文本 SHA256 `1C0DF4CB7B646436A8E4F06F229FFA0956978EC4CC6827C4064DE64C0AF89810`经<=16KiB、RUN / A+B round0 / SUMMARY、hash / frequency / typed outcome严格检查；不输出raw响应 / 错误 / 配置。

| role | whole-call ms | typed outcome | Status scope起点−client start ms | server send end−client end ms |
| --- | ---: | --- | ---: | ---: |
| A | 552.6317 | ok | 0.3167 | -0.1343 |
| B | 2000.3848 | timeout / read / timeout / code none / unknown=false | 1630.5192 | +177.4828 |

whole-call包括open / Hello / Status，没有本次phase分段。Status scope起点在服务解码Status后开启，不是kernel实际接收；B的scope前间隔不能全部叫queue，也不能推断UI轮询次数。服务源码串行accept / serve / drain / disconnect是上下文，不等于已经证明此次timeout因果；500ms小于2s同样不能排除或确认根因。服务send返回失败与客户端timeout并列，不混为同一测量。

[Microsoft枚举文档](https://learn.microsoft.com/en-us/windows/win32/api/fwpmu/nf-fwpmu-fwpmfiltercreateenumhandle0)说明NULL template返回all filters，enumerator不是live；若要求其结果current，create与enum须在同一显式transaction内。这是文档边界，不是本报告新增事务或复用旧enumerator的优化授权。本报告不授权枚举复用、缩scope、缓存Current或加预算；后继仍须保留provider OR sublayer OR keyprefix所有权与cleanup语义。若需调整执行模型，须另拆Plan及PR，经过完整回归和现场gate。

原[122 Ok / 78 Timeout](rust-hardening-d-real-overlap.md)及[后续4 Ok / 2 Timeout](rust-hardening-d-client-phases-live.md)可用性失败不变；本次另有一次read timeout。D pending、E / F等待，其他UI / 订阅 / 网络 / IPv6 / 硬件与许可证门槛保持。此PR仅报告与计划链接，定向docs检查；不改产品、产物或旧报告，不运行新case。
