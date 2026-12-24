# Nextfo M3：clash-rs / Mihomo 链式代理对照测试工具

本目录只包含**测试工具与脱敏模板**，不含任何节点配置、密码、UUID、订阅 URL 或完整 IP。
生成的临时配置写入 `%TEMP%\nextfo-core-compare\<runId>\`，其中含凭据的 clashrs.yaml、mihomo.yaml 在 Compare-Cores.ps1 结束时自动删除（单独运行 New-CoreConfig.ps1 时需手动删除）；绝不要复制到 Git 仓库。

## 兼容性

- Windows 10 / 11
- PowerShell 5.1 与 7.x
- 仅使用系统自带 `curl.exe`

## 文件

| 文件 | 用途 |
| --- | --- |
| `New-CoreConfig.ps1` | 读取仓库外落地文件与订阅副本，生成两个内核的独立配置；clash-rs 用 `connect-via`，Mihomo 用 `dialer-proxy` |
| `Test-Connection.ps1` | 启动**单个本工具创建**的内核实例，校验端口归属，执行 SOCKS5H 探测，按归属安全停止进程 |
| `Compare-Cores.ps1` | 编排 T1–T8，AB/BA 交替，增量写入结果并生成脱敏报告 |
| `config.example.json` | 路径与运行参数模板（`expectedEgress` 必须留空或由操作者本地填写，不入库） |
| `clashrs.template.yaml` / `mihomo.template.yaml` | 两个内核的脱敏配置模板，仅含占位符 |
| `New-Report.ps1` | 从完整 attempts.csv 重建汇总与最终报告 |

## 前置条件

1. 两个内核二进制路径可访问；clash-rs 基线为 v0.10.12（Nextfo 钉死版本）。
2. 落地文件与订阅副本位于仓库外，例如：
   - `%USERPROFILE%\.nextfo\smoke\exit-ss.yaml`
   - `%USERPROFILE%\.nextfo\smoke\subscription-anytls2.yaml`
3. 端口 `17890` / `17891` 空闲；被占用时工具直接失败，**不会结束占用进程**。
4. 不修改系统代理、路由、DNS、TUN 或防火墙；不触碰非本工具启动的代理程序。

## 常用命令

```powershell
# 0. 仅生成配置并做内核自带 -t 校验（不发起任何网络探测）
& .\Compare-Cores.ps1 -ConfigPath .\config.example.json -Mode selfcheck

# 1. 快速对照：SS 单跳 + AnyTLS→SS 双跳，各 5 轮，AB/BA 交替
& .\Compare-Cores.ps1 -ConfigPath .\config.example.json -Mode quick -RoundsOverride 5 `
    -ScenariosOverride @('ss-single','anytls-ss')

# 2. 标准对照：追加 T4 持续连接与 T5 空闲恢复
& .\Compare-Cores.ps1 -ConfigPath .\config.example.json -Mode standard -RoundsOverride 30

# 3. 自定义前置节点（按名称子串匹配）与出口校验
& .\New-CoreConfig.ps1 -ExitFile "$env:USERPROFILE\.nextfo\smoke\exit-ss.yaml" `
    -SubscriptionFile "$env:USERPROFILE\.nextfo\smoke\subscription-anytls2.yaml" `
    -FrontType anytls -FrontNamePattern '<operator-supplied>' `
    -OutputDirectory "$env:TEMP\nextfo-core-compare\my-run"

# 4. 单独列出可用前置（仅类型与名称，不含密钥）
& .\New-CoreConfig.ps1 -ExitFile ... -SubscriptionFile ... -OutputDirectory "$env:TEMP\nextfo-core-compare\list" -ListFronts
```

如需校验出口，请在**本地副本**的 JSON 中填写 `expectedEgress`，报告里只保留 SHA256 指纹前 12 位。

## 失败类型

`STARTUP_FAILED` / `CONFIG_INVALID` / `FRONT_FAILED` / `EXIT_FAILED` / `TIMEOUT` / `TLS_FAILED` /
`HTTP_FAILED` / `EXIT_MISMATCH` / `PATH_UNVERIFIED` / `PROCESS_EXITED` / `UNKNOWN_ERROR`。
无法判断故障层级时统一记为 `UNKNOWN_ERROR`，不根据超时现象猜测层级。

## T5 第二轮：AnyTLS 会话参数实验（单参数法）

Mihomo 的 AnyTLS 会话参数是**代理级**字段，单位为**秒**，官方默认
`idle-session-check-interval=30`、`idle-session-timeout=30`、`min-idle-session=0`。
每次只改一个参数，避免无法确定优化来源：

```powershell
& .\New-CoreConfig.ps1 -ExitFile ... -SubscriptionFile ... `
    -FrontType anytls -FrontNamePattern '<operator-supplied>' `
    -OutputDirectory "$env:TEMP\nextfo-core-compare\t5-timeout" `
    -IdleSessionTimeout 60
```

clash-rs v0.10.12 的配置生成器不暴露这些参数，因此该实验只适用于 Mihomo 组。

## 重要限制

- 出口 IP 一致**不能**单独证明双跳链路成立；双跳记录统一标记 `PATH_UNVERIFIED`。
- `curl` 的 `time_connect` 是到本地 SOCKS5 监听的 TCP 建连耗时，不能解释为远端握手耗时。
- T6 高并发只在操作者显式提供自有/授权压测目标时执行；不对公共 IP 检测服务压测。
- T7 长时间稳定性需单独会话执行，本工具默认标记 `SKIPPED`。
- 中断后 `attempts.csv` 保留已完成结果；再次运行会清空该文件，请先备份。
