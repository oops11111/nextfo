# R3：Skip None生产动作接线的离线验证

2026-12-04；基线 main `4edab51a927e3b0f58892e69ba4bd9e875f6395e`。
依赖[R3缺口表](release-r3-first-run-gaps.md)与[clean-VM合同](../plans/release-r3-clean-vm-first-run-contract.md)。
仅新增测试，未发现或修复产品行为矛盾；无依赖、锁、文案或协议变化。

Windows下使用已有test-only裸App对象（不是生产constructor），meta_path/marker均None、
无tray/窗口/后台线程。Context与Frame为内存测试对象，不调用eframe原生入口。
直接调用实际App::perform(Action::Connect(None))，不在新helper重建预期任务序列；
既有native-layout fixture保护与生产消息/ticket过滤完全不改。

合成FirstRun按既有状态接口到达Accel并Skip；App的旧metadata front_ref为Some，
worker另预置一个旧front。实际App动作必须把meta与saved_meta清为None、FirstRun chosen
为None，并按SetFront(None)先于Run(Connect)输出恰好两个实际任务，ticket顺序也核验。
测试将这些实际任务原样交现有run_worker，预排Stop并同步使用FakeBackend；
只允许一个Connect请求，front_ref=None、stored_subscription=false，不能有订阅请求。
没有额外线程或轮询等待，fake backend不接触真实服务/网络。

生产App::logic先拒绝旧ticket的Connect成功，首次运行仍Busy::Connect，不能提前完成。
随后分别由fake worker产生当前ticket的Connected、AlreadyConnected、Unreachable结果：
前两者按当前合同完成首次运行，失败留Ready并显示原错误。三分支是同一个新增测试，
不是三个独立实测样本。meta/saved_meta检查仅为内存状态，marker路径为空，未写文件。

Windows locked/offline：新增接线测试1项、first_run状态测试17项及两个既有backend
front/request合同测试分别通过，合计20项，0失败/忽略；fmt/check、strict nextfo-ui
all-target clippy exit0。新App测试是Windows cfg限定，Ubuntu不执行它；Ubuntu CI仍
验证既有平台无关状态/worker合同，不能合并声称新App接线跨平台执行。

没有UI/自己的viewport/系统picker/UAC/CLI/进程、真实管道、网络或服务操作。
仅生产动作函数与fake请求贯通的离线子证据，不证明默认release constructor、磁盘
持久化、实际服务/两跳、真实Skip路径或clean-VM通过。R3未验收，P0/N和R2/R4 HOLD保持。
