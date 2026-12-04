# R3：Install后台线程未启动的离线修复

2026-12-04；基线 main `b0732aa0ed0970ad4988bd412395f7cba66cca8c`。
依赖[R3缺口表](release-r3-first-run-gaps.md)、[M6首次运行](../ui/m6-pr-b-first-run.md)
及[提升合同](../../crates/nextfo-ui/src/elevate.rs)。仅修Install线程创建失败，不重开A–F。

此前FirstRun::install先设Busy::Install，而app忽略Builder::spawn的Err；
线程未创建时不会发送Installed，故该次busy没有完成回调。这是源码失败路径，
不是本轮复现过的操作系统故障或真实安装失败。

新增无分配泛型启动边界，将生产spawn Err映射为WorkerNotStarted；
app同步交给既有Installed错误处理，解除本次Install busy并留在Guard。
固定中英提示为“安装操作未启动，请重试”/“Background work did not start. Please try again”，
不显示原始线程错误，不将其称为UAC取消、CLI失败或已启动但终态未知。
成功spawn的工作closure、相邻CLI、提升/等待及StartedUnknown处理不变；
不自动重试，后续明确点击才重新发起。picker、订阅worker和协议均未修改。

纯fake starter拒绝且不调用工作closure：计数0、busy=None、Guard不前进、
installed/done仍false，Connect不可发起；显式第二次操作可重试。
成功fake只同步调用计数closure，不创建线程；创建成功仍保持Install busy，
只有原有安装结果处理改变状态。StartedUnknown仍按原合同留在Guard。
生产失败分支不走handle_outcome或持久化路径，因此不写完成marker/metadata；
该结论是调用链静态核对，不冒充真实文件写入计数或UAC观察。

Windows离线锁定验证：first_run 16/0/0、elevate fake 7/0/0、copy 8/0/0；
fmt/check与`cargo clippy --locked --offline -p nextfo-ui --all-targets -- -D warnings` exit0。
首次fmt检查只要求换行，格式化后通过；泛型fake闭包曾因类型推导E0282编译失败，
改为具名泛型同步starter后，first_run与strict clippy重新通过。失败不隐去。
无新增依赖/feature/锁变化；测试不创建线程/窗口/CLI/UAC/进程或原生API调用，
仅已有PE检查测试使用自有合成临时文件。实际生产线程及真实提升未运行。

接受仅限本地未启动分支的反馈与状态恢复；当前发行候选、实际UAC、clean-VM、
服务/guard安全及正常退出仍需独立验收。R3未验收，P0/N与R2/R4 HOLD保持。

## CI字形覆盖修正

首个PR head的Windows/Ubuntu CI均在embedded_subset_covers_the_copy_table失败：
新增中文含现有子集未覆盖的“台”“工”。保留该失败；仅将中文改为上文准确的
“安装操作未启动，请重试”，全部字形来自既有子集，英文语义不变。
没有添加/生成字体、修改字体材料或引入依赖；字体覆盖属于原固定文案硬门，不能跳过。
修订后locked/offline重跑first_run 16、elevate 7、copy 8、fonts 5项全部通过，
0失败/忽略；fmt/check和strict clippy exit0，最终head仍须等双CI。
