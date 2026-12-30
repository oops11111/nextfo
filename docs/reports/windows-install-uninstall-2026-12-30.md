# Nextfo Windows 安装、卸载与网络恢复测试结果

- 测试时间：2026-12-30 20:02–20:55（Australia/Perth，AWST）
- 仓库：`oops11111/nextfo`
- 分支：`main`
- 提交：`0710dd7f7ed0ead95ad23a35ee7268b67334f569`（`fix(ui): snap thin border widths to whole physical pixels`）
- 产品版本：0.1.22，ProductCode `{69980A67-993F-4BEC-A1F3-4D2E9F2AB7D3}`
- 源码改动：无。
- 性质：工程验证。R5 验收和发布验收仍未成立。

## 1. 结论

6 个场景中 3 个通过，3 个失败。

- 全新安装正常。MSI 安装、守卫服务安装和出口文件导入都成功。
- 守卫服务运行时，MSI 卸载失败（退出码 1603，错误 U03）。产品和服务保留，网络处于阻断状态。
- 卸载失败后的回滚会施加阻断。即使卸载前没有开启保护，失败后网络也会中断。
- 先停止守卫服务再做 MSI 卸载，可以清除阻断并恢复网络。
- 命令行 `nextfo-cli service uninstall --i-understand` 可以清除阻断并恢复网络。
- 命令行卸载会留下 `%ProgramData%\Nextfo`，之后的 MSI 安装被拒绝（退出码 1603，错误 I08）。

## 2. 环境与构建

| 项目 | 内容 |
| --- | --- |
| 操作系统 | Windows Server 2022 Datacenter 10.0.20348 x64，独立云测试机 |
| 工具链 | rustc / cargo 1.99.0，便携版 pwsh 7.7.1 |
| 执行身份 | 默认 shell 为中完整性；测试场景和看门狗以 SYSTEM 计划任务运行 |
| IPv6 | 测试机没有可用的全局 IPv6 地址，记为 N/A |
| 主机构建 | `tools/local-msi/build-host.ps1`，退出码 0，约 210 秒 |
| MSI 生成与校验 | 未修改的 `make.exe` 和 `verify.exe` 均通过，716 个 CAB 成员比对一致 |
| MSI 大小 | 23,027,712 字节 |
| MSI SHA-256 | `516AF7EC79F2D903602243260A86920E5620D3AEFDC9C00DDD25EFAA6DBBEC94` |
| 恢复用 CLI SHA-256 | `F2CC72B77E3960E8F6AF2D8E5E8FB6C3C95C157B397C42E67453E8DF2FC7D46F` |
| 单元测试 | `cargo test --locked -p nextfo-service --example msi_remove`，29 个通过 |

测试包是仅在本机使用的本地 MSI。`nextfo-cli.exe`、`nextfo-ui.exe` 和 `msi_remove.dll` 是真实构建产物。配套的 clash-rs 内核和许可材料包在仓库与 CI 中都不可用，所以 `clash-rs.exe` 和许可文件用占位文件代替，未使用 `package.ps1`。

## 3. 测试方法

- 安装与卸载使用 `msiexec /i` 和 `msiexec /x`，静默执行并记录日志。
- 守卫服务由安装目录下的 `nextfo-cli service install --i-understand` 注册，与界面首次运行使用的命令相同。
- 阻断由 `nextfo-cli guard apply --i-understand` 施加，第一跳使用文档保留地址。
- WFP 状态以 `guard status` 的过滤规则数为准，并用 `netsh wfp` 独立核对。`netsh` 命中数比 `guard status` 少 2（49 对 51、50 对 52），差异原因未调查，两者对“有无阻断”的判断一致。
- 连通性检查包括 3 个公网地址的 TCP 443 连接、DNS 解析和 HTTPS 请求。
- 配置对比包括网卡、路由、DNS 数量、NRPT、WinHTTP 代理、用户代理、防火墙配置文件和 hosts 哈希。
- 每个场景先记录卸载后的实际状态。若仍有阻断，再由测试脚本执行兜底清理。兜底清理不计入通过。
- 另设独立看门狗。空跑时看门狗按时触发，因当时没有阻断而未执行清理。正式测试中看门狗没有触发。

### 安装前基线

| 项目 | 状态 |
| --- | --- |
| 连通性 | TCP 3/3，DNS 正常，HTTPS 200 |
| 安装状态 | 无 MSI 产品，无 `NextfoGuard`（SCM 1060），无开始菜单快捷方式，无 Nextfo 进程 |
| WFP | 无 Nextfo 对象，`guard status` 干净 |
| 网络配置 | NRPT 0 条，WinHTTP 直连，用户代理关闭，防火墙开启 |
| hosts SHA-256 | `2D6BDFB341BE3A6234B24742377F93AA7C7CFB0D9FD64EFA9282C87852E57085` |

测试机上有同日早先测试留下的目录：`%ProgramFiles%\Nextfo\cargo-target`（870 个文件），以及 `%ProgramData%\Nextfo` 下空的 `config`、`logs`、`run`。未发现恢复标记。T1 早期一次安装因此被 I08 拒绝，移走这些测试残留后重跑。

## 4. 场景结果

| 编号 | 场景 | 退出码与耗时 | 卸载后网络 | 结果 |
| --- | --- | --- | --- | --- |
| T1 | 只装 MSI，不注册服务，再卸载 | 安装 0（1308 ms）；卸载 0（2458 ms） | 一直可用 | PASS |
| T2 | MSI + 服务 + 导入出口文件，空闲时卸载 | 安装 0（1296 ms）；服务安装 0；导入 0；卸载 1603（815 ms，U03） | 中断 | FAIL |
| T3 | MSI + 服务，施加阻断后卸载 | 安装 0（1305 ms，取自 MSI 日志）；`guard plan` 0；`guard apply` 0；卸载 1603（833 ms，U03） | 仍被阻断 | FAIL |
| T4 | MSI + 服务，施加阻断，停止服务后卸载 | 安装 0（1706 ms）；`sc stop` 0；卸载 0（2457 ms） | 已恢复 | PASS |
| T5 | 命令行安装、阻断、卸载 | 安装 0；`guard apply` 0；卸载 0 | 已恢复 | PASS |
| T6 | 重新安装并卸载 | 首次安装 1603（893 ms，I08）；移走残留后安装 0（1740 ms）、服务安装 0；卸载 1603（822 ms，U03） | 中断 | FAIL |

### 各阶段连通性

所有场景开始前均为：过滤规则 0，TCP 3/3，DNS 正常，HTTPS 200。下表“可用”指这一状态，“中断”指 TCP 0/3、DNS 失败、HTTPS 超时。

| 编号 | 施加阻断后 | 卸载后过滤规则 | 卸载后连通性 | 兜底清理 |
| --- | --- | --- | --- | --- |
| T1 | 未施加 | 0 | 可用 | 无 |
| T2 | 未施加 | 51 | 中断 | 删除 51 条 |
| T3 | 52 条，中断 | 52 | 中断 | 删除 52 条 |
| T4 | 52 条，中断（停止服务后） | 0 | 可用 | 无 |
| T5 | 52 条，中断 | 0 | 可用 | 无 |
| T6 | 未施加 | 51 | 中断 | 删除 51 条 |

`guard apply` 的 52 条规则中，放行 15 条、阻断 37 条。

### 安装状态检查

| 检查项 | 结果 |
| --- | --- |
| 安装文件 | 716 个文件已安装并记录了 SHA-256；日志中没有与预期哈希逐一比对的结论 |
| 开始菜单快捷方式 | 安装后 1 个，卸载后 0 个 |
| 开机自启 | 扫描完成，未发现 Nextfo 自启项 |
| 服务配置 | LocalSystem，自动启动，依赖 BFE，路径 `"%ProgramFiles%\Nextfo\nextfo-cli.exe" service run` |
| 服务状态 | `session: idle`，`guard: no Nextfo WFP objects (guard off)`，`ui: unprotected` |
| 服务诊断 | `service: Ok`，`guard: Clean`，`session: Idle`，`cleanup_pending: false`，`last_failure: none` |

### T1 仅 MSI
安装后有 716 个文件和开始菜单快捷方式，守卫服务未注册。这符合设计，服务由首次运行时的提权命令安装。卸载后网络可用，未触发兜底清理。

### T2 服务空闲时卸载
使用 `fixtures/exit/ss-aead-no-checkurl.yaml` 导入出口文件。卸载前没有施加阻断。卸载在会话排空阶段失败，产品和服务保留。回滚写入 51 条 Nextfo 过滤规则，TCP、DNS、HTTPS 全部失败。兜底清理删除了这 51 条规则。表中为 T2 第 4 次执行的结果。这次卸载失败后，已导入的出口文件仍留在 `%ProgramData%\Nextfo`。

### T3 阻断状态下卸载
`guard apply` 写入 52 条过滤规则，连通性检查失败，服务报告已阻断。卸载以 U03 失败，原有阻断保留。兜底清理删除了 52 条规则。

### T4 停止服务后卸载
停止服务后阻断仍然保留，符合 fail-closed 设计。随后 MSI 卸载成功，Nextfo WFP 对象为 0，网络恢复，`%ProgramData%\Nextfo` 已删除，未触发兜底清理。

### T5 命令行路径
服务从 `%ProgramFiles%\NextfoCliTest` 安装，日志未记录耗时。

| 步骤 | 退出码 | 观察 |
| --- | --- | --- |
| 不带 `--i-understand` 安装、卸载 | 2 | 按预期拒绝 |
| `service install --i-understand` | 0 | 安装成功 |
| 重复安装 | 1 | 按预期拒绝 |
| `guard apply --i-understand` | 0 | 连通性检查失败 |
| `service uninstall --i-understand` | 0 | 清除 52 条规则，SCM 中服务已删除，网络恢复 |

命令行卸载后留下空的 `%ProgramData%\Nextfo` 目录。

### T6 重新安装
T5 留下的数据目录使 MSI 安装以 I08 失败。移走该目录后安装成功，但服务运行时的卸载再次以 U03 失败，回滚施加的阻断由兜底清理移除。

### 数据清理

T4 和最后一次恢复性卸载都记录了 `managed data cleanup ok`，并删除了 `%ProgramData%\Nextfo`。T2 的正式卸载在清理之前就失败了，之后的恢复性卸载移除了该目录，但那次的 MSI 日志没有保存。因此“卸载时清理已导入的出口文件”只有间接证据。

### 网络配置对比
T1、T4、T5 之后以及最终收尾时，网卡、路由、DNS 数量、NRPT、WinHTTP 代理、用户代理、防火墙和 hosts 哈希均与基线一致。

### 重试记录

| 时间（AWST） | 执行 | 经过 | 归因 |
| --- | --- | --- | --- |
| 20:06 | T1 早期执行 | 安装 1603 / I08，随后移走旧测试残留 | 产品拒绝已有数据目录 |
| 20:07 | T1 重试 | MSI 日志显示安装成功，测试脚本未取到退出码 | 测试脚本 |
| 20:10 | T1 最终执行 | 通过 | — |
| 20:12 | T2 第 1 次 | 服务已安装，测试脚本未取到退出码而中止 | 测试脚本 |
| 20:14、20:15 | 清理卸载两次 | 均为 1603 / U03，回滚施加阻断 | 产品 |
| 20:17 | 恢复性卸载 | 先 `sc stop` 再卸载，成功 | — |
| 20:18 | T2 第 2 次 | 导入失败（文件所有者不符）；卸载 1603 / U03 | 导入为测试脚本，卸载为产品 |
| 20:21 | T2 第 3 次 | 导入失败（文件对不受信任账户可写）；卸载 1603 / U03 | 导入为测试脚本，卸载为产品 |
| 20:23 | T2 第 4 次 | 将测试文件权限收紧为仅 Administrators 和 SYSTEM 后导入成功；卸载 1603 / U03 | 产品 |
| 20:49 | T6 第 1 次 | 安装 1603 / I08，网络保持可用 | 产品 |
| 20:51 | T6 第 2 次 | 安装成功；卸载 1603 / U03 | 产品 |

## 5. 问题分析

### 5.1 服务运行时 MSI 卸载失败（U03）

T2 的卸载日志：

```text
Nextfo uninstall | full removal begin
Nextfo uninstall | session drain begin
Nextfo uninstall | failure Query 无法核实守卫服务状态，请检查管理员权限。 (U03)
Nextfo uninstall | rollback guard restore begin
Nextfo uninstall | rollback: block-only WFP policy re-applied
Nextfo uninstall | rollback guard restore ok
```

T3 的日志相同，只是原有阻断仍在，没有 `block-only WFP policy re-applied` 这一行。作为对照，T4 成功卸载的主要步骤为：

```text
full removal begin
managed data preflight ok
restore marker clear and TUN absent
WFP unlock returned success, readback required
WFP readback clean
SCM stopped and original process exited or already stopped
SCM delete begin
SCM absence confirmed, guard clean
commit data cleanup begin
```

U03 的提示是“无法核实守卫服务状态，请检查管理员权限”。在 `crates/nextfo-service/examples/msi_remove.rs` 的 `prepare()` 中，`session drain begin` 之后只有两处会返回 U03：

1. `query_status()` 查询服务状态失败。
2. `OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, ...)` 打开服务进程失败。

已知情况：

- 卸载动作以 SYSTEM 身份运行。
- 另起一个 SYSTEM 进程对服务 PID 调用 `OpenProcess` 可以成功，读到的进程路径也匹配。
- 有记录的 7 次运行中卸载全部以 U03 失败。
- 服务已停止时不经过 `prepare()`，卸载成功。
- 日志没有区分这两处，具体是哪一处失败尚未确定。

### 5.2 回滚在原本未保护的机器上施加阻断

`restore_guard_after_rollback()` 在回滚时检查 WFP 状态，只要当前没有 Nextfo 对象就施加只阻断的策略。代码注释和 `tools/local-msi/README.md` 的意图是“卸载确实解除过保护时才重新阻断”，但实现没有记录卸载前是否存在保护。因此 T2、T6 在解除保护之前就失败，回滚仍然让原本可用的网络中断。

### 5.3 已有数据目录时安装被拒绝（I08）

两次 I08 的日志相同：

```text
Nextfo install | service data directory policy refused at not-admin
Nextfo install | repair identity system=true elevated=true admin=false interactive=false
Nextfo install | data tree policy root-policy
```

`crates/nextfo-service/examples/msi_remove/cleanup.rs` 的 `repair_inner()` 只用 `FILE_READ_ATTRIBUTES` 打开 `%ProgramData%\Nextfo`，随后把同一句柄交给 `admin_may_repair()` 和 `private_to_service()`。两者都调用需要 `READ_CONTROL` 权限的 `GetSecurityInfo`。

- 实测：SYSTEM 在只读属性的句柄上调用 `GetSecurityInfo` 返回 5（拒绝访问），在带 `READ_CONTROL` 的句柄上成功。
- 读取失败后返回 `not-admin`，安装以 I08 终止。
- 日志中的 `admin=false` 不影响判断，因为代码对 LocalSystem 身份直接放行。
- 诊断函数 `diagnose_root_policy()` 使用同样的打开方式，所以日志中的 `root-policy` 同样是读取失败的结果。
- 被拒绝的目录由服务自己创建，所有者为 Administrators，仅 SYSTEM 和 Administrators 可访问。

## 6. 临时处理办法

以下办法来自本次测试中观察到的成功路径，需要在管理员终端执行。

- 卸载前先停止服务：`sc stop NextfoGuard`，再执行 MSI 卸载。若存在未完成的网络恢复记录，这条路径会以 U07 中止。
- 卸载失败后网络中断：在管理员终端运行 `nextfo-cli guard unlock --i-understand` 解除阻断。

## 7. 未覆盖范围

- 含真实 clash-rs 内核的完整安装包。
- 真实隧道连接中或连接后的卸载，包括隧道网卡、路由和 DNS 的恢复。本次阻断由 `guard apply` 直接施加。
- IPv6 连通性。
- 从普通用户桌面经“设置”或控制面板发起的卸载，以及 UAC 交互。本次由 SYSTEM 计划任务静默执行。
- 界面首次运行流程、版本升级、重启后的状态。
- Windows 11。

## 8. 收尾状态

无 MSI 产品，无 `NextfoGuard` 服务，无 Nextfo WFP 对象，无 Nextfo 进程，无 `%ProgramData%\Nextfo`，测试用计划任务已删除。网络与基线一致。git 工作树干净，HEAD 未变。

## 9. 建议的后续步骤

1. 在 `prepare()` 中分别记录 `query_status` 和 `OpenProcess` 的系统错误码，定位并修复 U03。
2. 让回滚只在卸载前确有保护且已被解除时重新阻断。
3. 读取数据目录权限前，用带 `READ_CONTROL` 的句柄重新打开目录。
4. 修复后重跑 T2、T3、T6，并补充从管理员用户发起卸载的场景。
5. 拿到配套内核和测试节点后，补测真实隧道下的卸载。

## 10. 交接记录

```yaml
handoff_version: 1
task_id: nextfo-windows-install-uninstall
status: PARTIAL
objective: 在 Windows 上验证安装、卸载以及卸载后网络是否恢复
repository:
  branch: main
  base_commit: 0710dd7f7ed0ead95ad23a35ee7268b67334f569
  current_commit: 0710dd7f7ed0ead95ad23a35ee7268b67334f569
  working_tree: clean
constraints:
  - 仅在独立 Windows 测试机上执行
  - 不修改源码
  - 不下载 clash-rs 或 Wintun，不发起真实连接
non_goals:
  - R5 或发布验收
  - 修复发现的问题
facts:
  - T1、T4、T5 通过，T2、T3、T6 失败
  - 服务运行时 MSI 卸载返回 1603 / U03
  - 回滚在原本未保护时施加了 51 条阻断规则
  - 已有 ProgramData\Nextfo 时 MSI 安装返回 1603 / I08
assumptions:
  - 本地测试 MSI 的安装和卸载动作与完整包使用同一份源码
decisions:
  - software-engineering skill 不可用，使用 AGENTS.md 中的便携工作流
  - 兜底清理不计入通过
changes: []
acceptance:
  - {id: T1, scenario: 仅 MSI 安装卸载, expected: 成功且网络可用, method: msiexec 与连通性检查, result: PASS}
  - {id: T2, scenario: 服务空闲时 MSI 卸载, expected: 成功且网络可用, method: msiexec 与连通性检查, result: FAIL}
  - {id: T3, scenario: 阻断且服务运行时 MSI 卸载, expected: 清除阻断并恢复网络, method: guard apply 后 msiexec, result: FAIL}
  - {id: T4, scenario: 阻断且服务停止时 MSI 卸载, expected: 清除阻断并恢复网络, method: sc stop 后 msiexec, result: PASS}
  - {id: T5, scenario: 命令行安装与阻断后卸载, expected: 清除阻断并恢复网络, method: nextfo-cli service, result: PASS}
  - {id: T6, scenario: 重新安装并卸载, expected: 可重复安装卸载, method: msiexec, result: FAIL}
  - {id: T7, scenario: 真实隧道下卸载, expected: 隧道、路由、DNS 恢复, method: 需要配套内核和节点, result: BLOCKED}
  - {id: T8, scenario: IPv6 恢复, expected: IPv6 连通性恢复, method: 测试机无可用 IPv6, result: NOT_RUN}
verification:
  - build-host.ps1 退出码 0；make.exe、verify.exe 通过；716 个 CAB 成员一致
  - cargo test --locked -p nextfo-service --example msi_remove，29 passed
  - 最终收尾检查通过，网络与基线一致
rejected_hypotheses: []
blockers:
  - 缺少配套 clash-rs 内核和测试节点
risks:
  - U03 的具体失败调用尚未确定
  - 测试仅以 SYSTEM 身份静默执行
rollback:
  - 测试机已清理
next_actions:
  - 定位并修复 U03、回滚误阻断和 I08 后重测
```
