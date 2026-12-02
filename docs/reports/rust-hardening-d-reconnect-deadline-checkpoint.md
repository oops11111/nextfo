# D：重连固定期限失败与手动安全收尾

2026-12-02 UTC；测试源 `bfad733f5869501cfa00e04dc11f53fb0b06b961`。这是[前次四动作失败](rust-hardening-d-reconnect-native-checkpoint.md)后的唯一新native执行；整体仍失败，实际退出101、测试记录78.82 s，不能称新功能通过或D验收。E / F仍等待。

## 固定阶段摘要与三图

新增摘要记录首错 `deadline`，观察时间60012 ms，对应原60 s整体窗口；实际准备3个动作、保存3张capture并完成worker join。Connect、首次Disconnect各有实际post-draw pending、对应accepted Done及其后新Status / Current诊断。Retry也有实际pending与accepted Done，但没有记录到其后新Status / 诊断；末次观测仍是前一票据的Kept状态。第四次Disconnect未准备输入，没有capture3或成功terminal。

摘要不含Outcome接收时刻，不能由总时长精确定位慢段，不能把runner期限失败称为产品Timeout或服务Retry失败，也不直接延长预算筛绿。Root在安全恢复后实际审阅三张475×650无损图，分别为Found、Protected、Kept；原图及转换像素一致。它们不是live RootObserved，test-owned空metadata窗口也不覆盖生产constructor、托盘或完整首次运行。

## 回调失败与恢复分列

新任务的首个10min自然quiescent proof实际成功，之后同任务rearm；`twoNatural=false`。native失败后，Root显式调用已审回调，实际退出1。session helper第114–115行仍绑定旧候选路径及旧40C摘要，因而在harness barrier拒绝本轮绑定，未进入服务Disconnect分支。候选pin清点和双方源码审查遗漏保留；入口解除后一次实际状态读取为Connected / guard off，不能把回调当安全恢复成功。没有在受保护脚本中临时修pin或重试回调。

随后Root仅一次显式服务Disconnect实际退出0；这是Root恢复操作，不是最后一次UI动作或自然触发。manual safety-only精确退役实际退出0，于01:07:50.939移除任务；不是正常Retire、callback safe或functional PASS。

01:08:12.081独立核验实际退出0：Idle / Clean / noPending、完整原路由摘要 / 同NIC / DHCP、同受控冷启动服务实例及SCM配置、四项安装文件与用户metadata摘要不变；命名Nextfo actor / TUN / task为零，精确COM任务不存在，GitHub443检查通过。所有本轮Root OS session已实际终态。这份完整安全收尾不改写native101、回调1或四动作失败，也不以真人点击或UAC Yes / No作为验收证据。

本地脱敏case评估SHA-256：`258B71CED7102B11B7EBE23C1B2BFE305E8895B52A5CED109649200DE522A8F1`；独立最终核验SHA-256：`FDE1809956B069BC334365BC87E6D7B3C31F858EFD281C7CA1B4493FA90B0DC2`。

下一步仅先审查离线候选pin全量清点及固定窗口测试覆盖缺口；本checkpoint不改代码、预算或恢复算法，不授权重试。其他有限接受与环境缺口仍见[D索引](rust-hardening-d-acceptance-index.md)。
