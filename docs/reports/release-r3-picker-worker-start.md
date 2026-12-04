# R3：首次运行文件选择未启动的离线修复

2026-12-04；基线 main `e2200e3ac153c737c83a72abebdec85933552ea9`。
依赖[R3缺口表](release-r3-first-run-gaps.md)、[M6合同](../ui/m6-pr-b-first-run.md)
及[已接受Install修复](release-r3-install-worker-start.md)，本轮不重复或改动Install。

FirstRun::pick_exit_file先设Busy::Pick；此前共享picker忽略线程创建Err，
若线程未创建就不会发送Picked，该次首次运行busy没有结果可收。
现新增泛型假启动边界，try_pick_file返回本地创建结果；仅首次运行Action分支
消费Err，在Exit且Busy::Pick时清busy并显示固定错误，不生成Picked(None)。
因此不把“未启动”混成用户取消、无效文件或导入失败。

中文“文件选择未启动，请重试”与英文“File selection did not start. Please try again”
均用现有字体字形；没有字体/依赖/协议/锁变化。生产工作closure中的ticket、
dialog、Picked消息与repaint不变；原pick_file无返回值wrapper继续忽略启动错误，
保留主面板及原fixture调用合同。本轮不修主面板，不改订阅worker或晚到消息过滤。

纯fake拒绝启动时closure计数0、busy解除、Exit不前进、pending_file/exit/done不变，
不能发Import；明确再次点击才能重试。另覆盖原取消、fake同步成功后正常产生Import
动作，以及启动失败通知不能清除已进入Busy::Import的owner。
所有fake同步执行，不创建线程/窗口/文件框/进程。未启动分支不调用Import队列、
persist_meta或完成marker；这是生产调用链核对，不是实测文件写入计数。

Windows本地locked/offline：first_run 17、copy 8、fonts 5全部通过，0失败/忽略；
fmt/check与strict nextfo-ui all-target clippy exit0。初稿fmt解析失败经修正后通过；
首次目标测试曾有fixture忽略Result警告，改为保留原无返回值wrapper后消除，
未更改fixture或压制lint。最终head的Windows/Ubuntu CI仍须通过。
复用隔离阶段拥有的Cargo target缓存，只更改本轮干净worktree源码，未动用户脏目录。

不运行UI、系统文件框、UAC、CLI、安装、服务、WFP或网络。
接受仅限首次运行本地线程未创建分支；真实picker/导入、发行候选和clean-VM
仍未验收。R3、P0/N与R2/R4来源/发行门保持，不从fake推现场通过。
