# D：固定 UI 重连组失败与有限证据

2026-12-02 UTC；测试源 main `5f6b0a289655b9c4a4f9ef98288b441807269d6d`，默认 UI libtest 产物 SHA-256 `40C176CE3DE32B9E762AEEA8BA5D18DEF61F9DB31BC5B1BA76CABA4A07941E02`。已安装服务仍为原04D / source `425c7b0b9dd11cf24e63d8eab6b4e3d693cf2419`，没有替换安装目录。

**本轮四动作验收失败。** 唯一 native 执行实际退出101，记录总时长64.01 s；只有 captured0 / 1 / 2，没有 captured3或成功终态文件。此前[冷启动显式 Connect 离线修复](rust-hardening-d-startup-reconnect-offline.md)和[确认解除有限接受](rust-hardening-d-ui-confirmation-live.md)保持各自范围，不替代本轮重连接受。D整体 pending，E / F仍等待。

## 实际功能证据及限制

- 真实 production worker / Pipe与控件分帧输入，固定顺序为 Connect → Disconnect → Retry → Disconnect。窗口采用 test-owned App与空合成 UI metadata；既有用户 metadata仅用于 None准入及前后摘要不变检查。这不是生产 constructor、托盘、真实 metadata加载或完整首次运行验收。
- 三张自身 viewport图在恢复后由Root实际审阅；原PPM与无损PNG像素一致，均为475×650。图中依次为 Found blocked、Protected、Kept blocked。源码门绑定首次 Connect / Disconnect 的对应 Done票据及其后新状态，支持有限冷启动显式连接成功和断开保留阻断页面证据。
- capture回调UTC分别为00:06:16.171、00:06:50.298、00:06:53.499；这些是回调记录，不是Root当时目击时间，也不是每个动作的准确起止时刻。
- 只读 typed audit在固定窗口按操作 / 结果白名单投影：00:06:49.207 `connect/connected`、00:06:52.362 `disconnect/disconnected`、00:07:07.939 `retry/connected`。因此本例有服务 Retry成功记录，不能写成“Retry未发送”或“服务Retry失败”。
- 父进程在实际 Wait之后于00:07:08.585写入退出记录；这不是独立内核退出瞬时。Retry成功记录距该记录约0.646 s，仅说明记录区间，不是性能结论。Retry后的 Protected截图与最后一次 UI Disconnect未闭环；缺少首失败分类，不能确定 deadline根因或产品 Retry缺陷。

## 恢复与独立安全收尾

首个 fresh10min自然 quiescent回调实际成功，随后同任务 rearm；`twoNatural=false`，不计作双自然成功。普通窗口 token检查确认为同用户、非提权；不以真人 UI点击或UAC Yes / No作为验收证据。

失败后，普通 owner的实际终态已通过受保护 terminal Bind交给恢复路径。Root显式调用已审回调，实际退出0；audit中的00:08:46.580 `disconnect/disconnected`属于该恢复，不是最后一次 UI动作。随后精确 safety-only退役实际退出0，不能称正常功能 Retire或自然 test-trigger通过。

00:13:59.474独立核验实际退出0：Idle / Clean / noPending、原全表路由摘要 / 同NIC / DHCP、受控冷启动服务实例仍Running且SCM配置相同、四项安装文件摘要与用户metadata摘要不变；任务及命名Nextfo actor / TUN为零，精确COM任务不存在，GitHub443检查通过。该安全快照不改写 native101；独立核验的 `system_changes=false`仅描述该次只读核验。

本地脱敏证据 SHA-256：

- 固定case评估：`C37E15A46EE9C6672AF127752B86F4E1F4EF048C1A1981B2CD8446701DB09E31`。
- 独立最终核验：`2D692385E8CBC4BE3A2CB06517E8E94FCC7D3B9834C14F4E505D732DF52C1FF8`。

下一步先审查有限阶段摘要的离线补观测方案，区分输入、对应结果、新状态与期限失败；本checkpoint不改预算、不重跑、不将安全收尾或有限截图升级为完整重连 / Retry / D通过。既有历史失败、真实UAC No与网络 / 硬件边界仍按[D索引](rust-hardening-d-acceptance-index.md)保留。
