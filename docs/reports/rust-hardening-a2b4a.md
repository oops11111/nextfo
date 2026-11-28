# Rust 核心加固 A2b4a：系统 helper 取消与预算

日期：2026-11-28。基线：main `0a4257c`，分支：`fix/helper-cancellation-budget`。状态：主代理审查后已合并 [#34](https://github.com/oops11111/nextfo/pull/34)，最终 head `5e9e0d7`，main `09b01dc`；[CI 46152966725](https://github.com/oops11111/nextfo/actions/runs/46152966725) Windows / Ubuntu 均成功；A 保持 active。

前置 [#33](https://github.com/oops11111/nextfo/pull/33) 已主审合并，最终 head `0d68a9d`，main `0a4257c`；[CI 46151502514](https://github.com/oops11111/nextfo/actions/runs/46151502514) Windows / Ubuntu 均成功。

## 范围与预算

新增平台无关 OperationContext：绝对 deadline、取消回调及 setup / cleanup 区分。WindowsHost.start 的 prepare 和 flow.start 共用一个 120 秒 aggregate；服务 StopSignal 立即使后续 helper 进入取消路径。每次新连接或显式 refresh 新建 setup scope。helper 单次最多 10 秒，取与 aggregate 剩余预算的较小值。CLI guarded connect 也覆盖 prepare + start，并在进入长期等待前释放 setup scope。

每轮显式 stop、启动回滚的 TUN restore 或 guard 恢复建立新的 30 秒 cleanup aggregate，不继承过期 setup 或服务停止取消；嵌套恢复复用同一绝对 deadline，不逐步骤续期。下一次显式恢复才获得新预算。恢复超时保留原 ledger / owner，不据此解除 WFP。

SystemRunner 与目录 icacls 都使用同一个 runner。物理路由 / 快照 / DNS / 路由 / LUID / TUN readiness 的 helper 调用已接预算；管理员检查从 net session 改为只读进程 token elevation 查询，不启动命令。生产 helper 仅允许系统目录中的 PowerShell 与 icacls，路径由 GetSystemDirectoryW 获取；lpApplicationName 明确指定，参数逐项 Windows quoting，拒绝 NUL 和超过 Windows 长度限制的命令。不经过 PATH / COMSPEC 查找。

## 进程与 I/O 所有权

CreateProcessW 以 CREATE_SUSPENDED 启动，先成功放入禁止 breakaway、kill-on-close 的 Job 才 ResumeThread。STARTUPINFOEX 仅白名单继承 stdin NUL 和两个输出写端；属性列表自持稳定 HANDLE buffer，销毁属性列表后再关闭父进程写端，均在 resume 前完成。

两个匿名字节管道由单线程独占读端，读端不可继承。每轮公平处理 stdout / stderr 的有限 chunk，PeekNamedPipe 后只读取当前已可读字节，再检查取消 / deadline；每路最多保存 64 KiB，超限固定失败并终止 Job。没有 reader 线程，也不将匿名管道声称为 overlapped I/O。

正常完成、取消和超时返回前，确认根进程已 signaled、Job ActiveProcesses 为零并排空 / 回收输出。ProcessOwner 在 CreateProcess 成功后立即持有 Job / 根进程 / 主线程；任何早退或 panic 展开也会终止并确认整个任务退出，不能仅 close Job 后丢所有权。prepare 发生在 Running 之前时仍由当前栈持有资源，错误不携带被遗弃的进程。

异常 OS 无法确认终止、查询或同步管道操作完成时，可能继续在原栈等待；SCM 保持 StopPending。这里承诺所有权不丢失，**不承诺任意异常驱动下硬实时返回**。没有 detached reader、长期 registry 或新业务线程。

依据：[匿名管道不支持 overlapped](https://learn.microsoft.com/en-us/windows/win32/ipc/anonymous-pipe-operations)、[PeekNamedPipe 的同步 / 多线程边界](https://learn.microsoft.com/en-us/windows/win32/api/namedpipeapi/nf-namedpipeapi-peeknamedpipe)、[继承白名单与属性值生命周期](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute)。

## 许可证和依赖

离线核对已锁定 windows-sys 0.61.2 的 Cargo.toml：MIT OR Apache-2.0，与项目 Apache-2.0 兼容。无新 crate；Cargo.lock 无变化，windows-link 仍为 0.2.1。

`cargo tree -p nextfo-dataplane -e features --prefix none` 前为 Globalization（隐含 Foundation）；现在显式增加 Foundation、Security、Storage_FileSystem、System_IO、System_Threading、System_Pipes、System_JobObjects、System_SystemInformation。它们只扩展同一 windows-sys 的 Win32 API feature；隐含 Storage / System 父 feature，没有新包。

## 验证

| 检查 | 结果 |
| --- | --- |
| fmt / workspace clippy all-targets -D warnings | 通过 |
| workspace build | 通过 |
| 相关 lib 默认测试 | core 32；dataplane 77 通过 / 6 忽略；session 37；service 203 通过 / 14 忽略；UI 66 |
| CLI --bins | 23 通过 |
| 显式 native_helper_lifecycle | 1 通过，最终含 argv roundtrip 运行 1.84 秒 |

默认测试证明取消 / 绝对预算、过期且取消的 setup 后恢复获得新的接近 30 秒预算、嵌套 cleanup deadline 相同、Host StopSignal 接线及固定 helper allowlist。已有 profile ACL 用例只操作合成临时目录，经新 icacls runner 通过。

显式入口：`cargo test -p nextfo-dataplane --lib windows_helper::tests::native_helper_lifecycle -- --ignored --exact --test-threads=1`。fixture 只运行当前 Rust 测试二进制，覆盖正常两路输出、flood 超限、hang / 子树 deadline、取消；实际 argv roundtrip 包含空串、空格、中文、引号、引号前反斜杠、尾反斜杠，另拒绝 NUL / 超长输入。非白名单的可继承事件不会被 child 信号到父进程的原对象。

故障注入先真正观测 Job ActiveProcesses 至少为二，再让取消回调 panic；展开结束后复制的根进程 handle 已 signaled、Job 进程数为零，验证 owner Drop 的子树回收。没有真实 PowerShell 路由 / DNS 命令、生产管道、SCM、WFP、网络、sidecar、安装目录或 Clash Verge 操作。既有临时 profile ACL 测试使用精确 sandbox 外测试权限。

## 剩余边界

- A2b4b：ToSocketAddrs 两入口、SOCKS / TUN / LUID readiness 循环的整体取消与时间计算、sidecar wait 仍待处理。这里只有 readiness 内的 helper 已受预算约束，不宣称整个 setup 均可及时停止。
- A2b4c：WinHTTP 仍为同步阶段 timeout，尚无 Stop 立即取消或分块读取整体预算；NO_PROXY 及 blocked_no_session 门槛不变。
- 文件系统、WFP、网卡枚举等其他系统调用没有被本 PR 包装成可取消 API；真实 SCM Stop / helper 修改 / DNS 路由恢复属于 D 现场授权验收。未重复未修改的离线 PowerShell 或原生服务管道测试。
- 内存 owner / ledger 留存不提供跨进程 journal。没有改变默认策略、四态、权限或增加自动重连。
