# Windows 运行架构

在安装模式下，NextfoGuard 持有保护策略和会话。关闭窗口不会把清理责任交给 UI。

```text
nextfo-ui.exe / nextfo-cli.exe service <请求>
                   │ 命名管道 v2
                   ▼
NextfoGuard（nextfo-cli.exe service run）
  ├─ ServiceCore          请求鉴权、状态、故障收尾
  ├─ nextfo-guard         WFP 策略
  ├─ nextfo-session       两阶段启动、路由和 DNS 恢复
  ├─ ProcessWatch         等待本次进程句柄，只发送唤醒事件
  └─ nextfo-dataplane     持有本次会话的 Windows Job 和文件句柄
                   │ 创建时加入 Job
                   ▼
            clash-rs.exe（内嵌 Wintun）
```

守卫和数据面分属两个进程。图中各 Rust 模块运行在守卫内。直接运行独立 CLI 的 TUN 路径时，CLI 持有同样的 Job，沿用自身的等待循环。普通非 TUN 入站保留原启动方式。

## 从请求到可用会话

1. 守卫校验调用者、配置、路由计划和文件，安装第一阶段 WFP 阻断。失败时不启动数据面。
2. `clashrs_sidecar/tun_job.rs` 固定会话目录，核对可执行文件身份和配置内容。创建私有 Job，只允许子进程继承用于标准流的 NUL 句柄。紧邻创建进程前释放 DNS 端口预留。通过 [Windows 进程创建属性](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-updateprocthreadattribute) 在创建时指定 Job。失败就中止，禁止退回普通启动。
3. 等待入站和 TUN 就绪。会话层在放行 TUN、设置 DNS、交出活动会话之前分别检查原进程。失败进入恢复流程并保留阻断。
4. `windows/session_host.rs` 在返回成功前安装退出监听。监听建立失败则停止本次会话，清理不完整时保留所有权。C16 表示无法确认隧道进程正在运行，界面仅展示固定文案。

## 退出与恢复

| 情况 | 行为 |
|---|---|
| 进程句柄被触发 | 监听线程唤醒服务。服务复核当前会话及退出事实。锁忙时保留通知，以 25 毫秒间隔重试，保留原有一秒空闲检查。以上间隔不构成恢复时限。 |
| 旧会话通知、查询失败 | 唤醒事件无操作权限。无法确认退出时不按已退出清理。后续确认当前进程退出才允许进入对应的恢复流程。 |
| 进行中的订阅或出口检查 | 已建立会话的请求绑定原进程的只读等待句柄。失去进程或无法确认时取消请求，保留原超时和守卫前置条件。 |
| 根进程先退出 | 终止残留的 Job 成员。只有确认根进程退出且 Job 已空，才能释放文件并清理会话目录。正常停止超时保留所有权，等待显式重试。 |
| 服务仍运行，数据面异常退出 | 服务负责恢复路由和 DNS。失败保留待清理状态。退出通知自身不能选新节点、改走直连或解锁。 |
| 服务进程突然终止 | 最后一个 Job 句柄关闭时由 [Windows Job](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects) 终止成员。持久 WFP 策略与恢复记录独立存在。下次守卫启动时尝试恢复，不能据此推定网络已恢复。 |

停止时先取消并回收监听线程。监听线程不持有服务核心锁。普通停止有预算，最后持有者析构时若系统始终无法确认退出，仍可能等待。Job 只处理进程生命周期。进程存活也不能证明流量已通过预期出口。

## Windows 数据面降权候选

默认构建沿用宿主令牌。使用 Cargo 特性 `nextfo-cli/restricted-sidecar` 编译的 Windows 候选对以下两处强制降权，运行时没有开关或失败降级选项。

| 启动路径 | 候选行为 |
|---|---|
| 已核对文件身份的版本探测 | `-v` 和 `--version` 使用相同的令牌策略和截止时间。只有参数被拒绝才尝试另一种写法。 |
| 服务与独立 CLI 的 Windows TUN 子进程 | 创建前验证受限令牌，创建时加入私有 Job。保留文件固定、标准流白名单、退出观察和恢复流程。 |
| 守卫及系统助手 | 保持原有权限和调用边界。独立的非 TUN smoke 进程不在本轮降权范围内。 |

数据面从当前进程主令牌派生子令牌，不使用管道调用者的身份。使用 [CreateRestrictedToken](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-createrestrictedtoken) 的 `DISABLE_MAX_PRIVILEGE`，再用 [GetTokenInformation](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-gettokeninformation) 核对类型及特权列表。允许空列表或仅有 `SeChangeNotifyPrivilege`。额外特权即使处于禁用状态也被拒绝。通过 [CreateProcessAsUserW](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessasuserw) 启动，失败时不改用宿主令牌。界面将对应的固定错误显示为 C17。

本轮只缩减令牌特权。服务模式仍使用 LocalSystem 的用户和组身份，按这些身份授予的对象访问权限可能仍然有效。不能将其视为低权限账户或完整沙箱。

### 如何辨认构建

离线构建时使用 `cargo build --locked --offline --release -p nextfo-cli -p nextfo-ui --features nextfo-cli/restricted-sidecar`。编译前必须独立核验内嵌 Wintun 的 sidecar，再按现有流程提供其 SHA-256。运行 `nextfo-cli --version` 只读取当前 CLI 编译信息。候选会显示 `restricted-sidecar candidate`。其中 `TUN pinned` 表示编译时设置了绑定值，不代表已检查安装目录、运行中的服务或实际网卡。`TUN unpinned` 不能建立真实 TUN。

合成进程测试只能验证令牌和生命周期。切换默认构建前，需要在隔离的 Windows 环境验证 LocalSystem 下的版本探测、Wintun 创建和关闭、意外退出及网络恢复。若创建失败，记录失败阶段，保留守卫阻断，不自动增加特权。

## 守卫重启

服务模式沿用受保护运行目录的 `network-restore.pending`。它同时阻止 MSI 在未确认恢复时删除程序。首次建立使用独占创建，后续检查点先写同目录临时文件并刷盘，再替换原记录。独立 CLI 的生命周期保持不变。

1. 服务在网络变更前写入意图，收到路由创建结果后更新归属。恢复记录只含回退所需的数据，包括网卡身份、分地址族的 DNS 原配置、尝试状态和路由键。服务使用 [Windows DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata) 按服务账户封装，不使用机器范围解密。记录和临时文件不得上传或写入日志。
2. 守卫启动时发现记录便标记待清理。管道开始监听、服务报告 Running 后才尝试恢复。没有记录时跳过恢复。恢复与管道操作串行，期间客户端可能需要稍后重试。
3. 必须能核对物理网卡身份。DNS 只处理原配置或有变更意图的预期值。仅凭现有 DNS 值不能推断原配置是 DHCP。路由缺少创建确认时只检查，不删除。若数据面产生的分流默认路由仍存在，保留待清理状态。
4. 每确认完成一项，就更新剩余记录。全部确认后才移除标记。整个流程不会解除持久 WFP 阻断、连接或选择新节点。

### 仍然提示 C04 时

使用 `nextfo-cli service diagnose` 检查 `cleanup_pending`、`guard` 和 `last_failure`。若仍有待恢复项，先确认原网卡可用。原会话用户身份已随进程丢失，只有提权管理员能通过 `nextfo-cli service disconnect` 显式重试该清理。该操作不代替显式解锁。旧版空标记、无法解密的记录、残留目录或外部配置冲突都可能阻止恢复，需人工核对，切勿直接删除标记或重置所有网卡。

### 边界

Windows 网络写入和文件更新不是同一个事务。进程可能在系统完成操作、守卫尚未写下确认结果的间隙退出。对此可能只能保留待恢复状态。同一网卡上由外部软件重建的完全相同路由也难以仅凭路由键区分。真实异常退出和断电测试需单独验收。

## 验证边界

合成子进程覆盖创建、后代回收、宿主异常退出、退出通知和请求取消。故障注入覆盖启动期间三处失效、过期通知及恢复重试。上述测试不安装服务、不运行真实隧道。实际 WFP、适配器、DNS 与路由恢复需在单独授权并验证自动恢复后实测。

### 切换默认的验收门（G-20，未满足）

默认构建仍沿用宿主令牌，不切默认。原因：受限令牌下 Wintun 适配器创建
从未在真机验证，切换失败的形态是连接直接失败（fail-closed，不泄漏，
但产品不可用），且没有运行时开关可回退，回退只能重建不带该特性的
构建。满足以下全部条件后才切默认：

1. 隔离 Windows 环境中，LocalSystem 服务以受限令牌启动 sidecar，
   Wintun 创建、split 路由、DNS 劫持、正常停止与意外退出恢复全过。
2. 独立 CLI（管理员）路径同上全过。
3. 失败注入：受限启动失败时界面报 C17、守卫保持阻断、不自动改用
   宿主令牌。
4. 切默认的提交同时更新本文与三处 Cargo.toml 注释，并保留特性开关
   作为回退构建路径至少一个版本。
