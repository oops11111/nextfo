# D：冷启动连接、断开与 Retry 有限接受

2026-12-02 UTC；默认 UI libtest源 `35c374ea8253004f72e1836c97eb598685f88ee7`，产物SHA-256 `956B627E2158AE0D2A7FDBE6C258E8EDCB5F83CB912B3DAABC459D62538E0F79`。真实服务仍为已安装原04D / source `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`，未替换安装目录或修改Clash Verge。

**Root接受本次有限 UI 四动作组。** 唯一native实际退出0，1 pass / 0 fail，测试记录50.23 s。该时长不是窗口调整带来加速的因果证据；D整体仍pending，E / F仍等待。[第一轮native失败](rust-hardening-d-reconnect-native-checkpoint.md)、[60 s期限及回调pin失败](rust-hardening-d-reconnect-deadline-checkpoint.md)与当时手动清理保持不变。

## 离线准备与准入边界

- 修正私有session helper中 Stop-RcHarness 的候选路径及摘要，并级联更新helper摘要、driver / case.hashes、普通owner与固定helper的来源绑定。不能把含候选literal的旧helper当作候选无关依赖原样复用。
- 选定实际函数体、AST条件 / prefix的managed测试使用同一实际manifest数据及完整路径hash map：新绑定正例、旧路径 / 摘要分别拒绝、旧helper对新绑定拒绝、正常terminal不lookup / Kill、managed forced-owner的缓存句柄 / 身份 / 单次Kill / 实际等待合同，以及候选来源摘要链与510 s边界。它们不是完整真实入口或真实强制终止验收。
- 首次pure因动态guard缺少脚本目录上下文而退出1；仅夹具内存上下文适配、反转核对后，修订输入单轮45项断言通过，十项源 / manifest依赖前后摘要与长度一致。没有把旧43项相加，也不把该夹具失败当产品失败。
- 仅fixture整体观察窗改为120 s，业务每命令120 s预算不变；保留matching Done及其后新Status / Current诊断 / noPending门槛。guard之前另需510 s双UTC / QPC余量，即360 s正常退役门槛加120 s观察与30 s收尾预留。这是有限正常路径准入，不保证OS操作可取消、收尾固定耗时或四个业务最坏预算都能正常退役。

## 实际四动作与安全收尾

首个fresh10min自然quiescent proof实际成功，随后同任务rearm；受控冷启动以实际旧owner退出及新服务身份为依据。真实普通窗口 / production worker / Pipe随后通过实际控件分帧输入完成 Connect → Disconnect → Retry → Disconnect，各一次；四阶段均观察到实际pending、accepted Done及其后新Status / Current诊断，同服务实例、无cleanup pending，generation依次1–4。最终为Idle / Blocking；摘要accepted=true、failed=false、worker joined=true，没有首错。

保存四张475×650自身viewport图，依次为Found、Protected、Kept、Protected。Root在安全恢复后实际审阅全部无损转换图，像素与原PPM一致；这不是live RootObserved。test-owned空metadata窗口不代表生产constructor、托盘、真实metadata加载或完整首次运行；不以真人点击或UAC Yes / No作为验收证据。

02:05:35.886受保护pre-rescue快照确认Idle / Blocking、noPending、原DHCP / 全表路由与同受控服务实例；阻断中未作网络探测。02:05:51.531正常Retire实际退出0并精确移除任务：没有回调介入、forced abort、SCM fallback或手动清理；`twoNatural=false`，不伪造第二次自然proof。

02:08:05.973独立最终核验实际退出0：Idle / Clean / noPending、完整原路由摘要 / 同NIC / DHCP、同受控冷启动服务实例与SCM配置、四项安装文件与用户metadata摘要不变；命名Nextfo actor / TUN / task为零、精确COM任务不存在、GitHub443通过。所有本轮Root OS session已实际终态。观察器的functional为null，有限UI接受由Root结合上述功能 / 图像 / pre-rescue证据判定，不能把救援后Clean冒充功能依据。

本地脱敏SHA-256：case评估 `5477B938B10FE3911B1B4873E8B1CDEFF53D9AC8779915DEA8A207878F055495`；四阶段摘要 `4E8CBFB335880580575CA3FEABD9046BD2F273A35CD5ADDCE7D7A2064A250216`；独立最终核验 `4BB4898627086DB48C248B4E07D3D5AF64D95EEF519958AA7B74668CD0E37710`。

其余原因页面、完整业务流程、网络变化和环境限制仍按[D索引](rust-hardening-d-acceptance-index.md)分别收口；本报告不扩大为whole D、完整UI或长期性能保证，也不授权下一组现场。
