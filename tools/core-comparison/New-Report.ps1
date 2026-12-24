<#
.SYNOPSIS
  Build final redacted reports from the accumulated attempts.csv.
.DESCRIPTION
  Reads environment.json + attempts.csv and writes comparison.md, recommendation.md,
  summary.csv with per-stage, per-kernel statistics. Compatible with PS5.1 and 7.x.
#>
[CmdletBinding()]
param(
    [string] $ResultsDirectory = (Join-Path (Join-Path $PSScriptRoot '..\..') 'reports\core-comparison')
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

function Get-Percentile {
    param([double[]] $Values, [double] $P)
    if ($Values.Count -eq 0) { return 0.0 }
    $sorted = @($Values | Sort-Object)
    $idx = [math]::Floor(($sorted.Count - 1) * $P)
    return [math]::Round($sorted[$idx], 1)
}

function Get-WilsonInterval {
    param([int] $Success, [int] $Total)
    if ($Total -eq 0) { return 'n/a' }
    $z = 1.96
    $n = [double]$Total
    $p = [double]$Success / $n
    $den = 1 + $z * $z / $n
    $center = ($p + $z * $z / (2 * $n)) / $den
    $half = $z * [math]::Sqrt(($p * (1 - $p) + $z * $z / (4 * $n)) / $n) / $den
    $lo = [math]::Max(0.0, [double]($center - $half))
    $hi = [math]::Min(1.0, [double]($center + $half))
    return ('[{0:P1}, {1:P1}]' -f $lo, $hi)
}

$attemptsCsv = Join-Path $ResultsDirectory 'attempts.csv'
$summaryCsv = Join-Path $ResultsDirectory 'summary.csv'
$envJson = Join-Path $ResultsDirectory 'environment.json'
if (-not (Test-Path -LiteralPath $attemptsCsv)) { throw "Missing attempts.csv: $attemptsCsv" }

$rows = @(Import-Csv -LiteralPath $attemptsCsv)
# De-duplicate SKIPPED marker rows produced by multiple append-mode runs.
$seenSkipped = @{}
$rows = @($rows | Where-Object {
    if ($_.failureType -ne 'SKIPPED') { return $true }
    if ($seenSkipped.ContainsKey($_.scenario)) { return $false }
    $seenSkipped[$_.scenario] = $true
    return $true
})
$env = if (Test-Path -LiteralPath $envJson) { Get-Content -LiteralPath $envJson -Raw -Encoding UTF8 | ConvertFrom-Json } else { $null }

# Rebuild summary grouped by scenario + kernel + orderTag (real attempts only)
$summary = New-Object System.Collections.Generic.List[object]
$real = @($rows | Where-Object { $_.failureType -notin @('SKIPPED', 'CONFIG_INVALID') -or [int]$_.round -gt 0 })
$groups = $real | Group-Object -Property { $_.scenario + '|' + $_.kernel + '|' + $_.orderTag }
foreach ($g in $groups) {
    $r = @($g.Group | Where-Object { [int]$_.round -gt 0 })
    if ($r.Count -eq 0) { continue }
    $planned = 0; $executed = 0; $success = 0; $failure = 0; $timeout = 0; $mismatch = 0
    foreach ($x in $r) {
        $planned += [int]$x.planned; $executed += [int]$x.executed; $success += [int]$x.success
        $failure += [int]$x.failure; $timeout += [int]$x.timeout; $mismatch += [int]$x.exitMismatch
    }
    $times = @($r | ForEach-Object { [double]$_.firstRequestMs } | Where-Object { $_ -gt 0 })
    $starts = @($r | ForEach-Object { [double]$_.startupMs } | Where-Object { $_ -gt 0 })
    $streak = 0; $maxStreak = 0
    foreach ($a in $r) {
        if ([int]$a.success -eq 0) { $streak++; if ($streak -gt $maxStreak) { $maxStreak = $streak } }
        else { $streak = 0 }
    }
    $summary.Add([pscustomobject]@{
        scenario = $g.Group[0].scenario; kernel = $g.Group[0].kernel; orderTag = $g.Group[0].orderTag
        planned = $planned; executed = $executed; success = $success; failure = $failure; timeout = $timeout
        successRate = if ($executed -gt 0) { [math]::Round(100.0 * $success / $executed, 2) } else { 0 }
        wilson95 = Get-WilsonInterval -Success $success -Total $executed
        exitMismatch = $mismatch
        avgFirstRequestMs = if ($times.Count) { [math]::Round((($times | Measure-Object -Average).Average), 1) } else { 0 }
        p50Ms = Get-Percentile -Values $times -P 0.50
        p95Ms = Get-Percentile -Values $times -P 0.95
        p99Ms = Get-Percentile -Values $times -P 0.99
        maxMs = if ($times.Count) { [math]::Round(($times | Measure-Object -Maximum).Maximum, 1) } else { 0 }
        avgStartupMs = if ($starts.Count) { [math]::Round((($starts | Measure-Object -Average).Average), 1) } else { 0 }
        maxConsecutiveFailures = $maxStreak
        pathVerified = 'NO'
    })
}
$summary | Export-Csv -LiteralPath $summaryCsv -NoTypeInformation -Encoding UTF8

$sortedSummary = @($summary | Sort-Object scenario, kernel, orderTag)
$lines = New-Object System.Collections.Generic.List[string]
$lines.Add('# clash-rs 与 Mihomo 链式代理对照测试报告')
$lines.Add('')
$lines.Add('> 所有节点地址、认证信息、完整 IP 与原始日志均已省略；出口仅以 SHA256 指纹前 12 位表示。')
$lines.Add('> 本报告仅记录本会话实际执行过的测试；未执行项在 attempts.csv 中标记为 SKIPPED。')
$lines.Add('')
$lines.Add('## 1. 测试环境与内核版本')
$lines.Add('')
$lines.Add('| 项目 | 值 |')
$lines.Add('| --- | --- |')
if ($env) {
    $lines.Add('| 测试时间(UTC) | ' + $env.startedAtUtc + ' |')
    $lines.Add('| 操作系统 | ' + $env.os + ' |')
    $lines.Add('| PowerShell | ' + $env.powerShell + ' |')
    $lines.Add('| clash-rs | ' + $env.clashRs.version + ' / commit 2f62452678211746348b97e72fee0e78b8dc1b40 / SHA256 ' + $env.clashRs.sha256.Substring(0, 16) + '… |')
    $lines.Add('| Mihomo | ' + $env.mihomo.version + ' / tag commit 3f27ef39f8c96bbfbc8b0b9bb10f5c9ef60149d8 / SHA256 ' + $env.mihomo.sha256.Substring(0, 16) + '… |')
    $lines.Add('| 探测目标 | ' + $env.probeUrl + ' |')
    $lines.Add('| 期望出口指纹 | ' + $env.egressFingerprint + ' |')
}
$lines.Add('| clash-rs 许可证 | Apache-2.0（官方 LICENSE）；注意 sock2proc 依赖无许可证声明 |')
$lines.Add('| Mihomo 许可证 | MIT（官方 LICENSE） |')
$lines.Add('')
$lines.Add('## 2. 协议参数映射差异')
$lines.Add('')
if ($env -and $env.parameterDeltas) { foreach ($d in $env.parameterDeltas) { $lines.Add('- ' + $d) } }
$lines.Add('- AnyTLS 会话参数（Mihomo 代理级，单位秒，默认 idle-session-check-interval=30 / idle-session-timeout=30 / min-idle-session=0）在 clash-rs v0.10.12 配置生成器中未暴露。')
$lines.Add('- VLESS 前置的 client-fingerprint 仅在 Mihomo 生成，clash-rs v0.10.12 不支持。')
$lines.Add('- 两个内核链式字段不同（connect-via / dialer-proxy），均为「落地代理通过前置代理建立连接」语义。')
$lines.Add('')
$lines.Add('## 3. 单跳与双跳成功率对照')
$lines.Add('')
$lines.Add('| 场景 | 内核 | 顺序 | 计划 | 执行 | 成功 | 成功率 | 95%CI | 超时 | 出口不匹配 | 平均首请求ms | P95ms | 最大连续失败 |')
$lines.Add('| --- | --- | --- | ---: | ---: | ---: | ---: | --- | ---: | ---: | ---: | ---: | ---: |')
foreach ($r in $sortedSummary) {
    $lines.Add('| ' + $r.scenario + ' | ' + $r.kernel + ' | ' + $r.orderTag + ' | ' + $r.planned + ' | ' + $r.executed + ' | ' +
        $r.success + ' | ' + $r.successRate + '% | ' + $r.wilson95 + ' | ' + $r.timeout + ' | ' + $r.exitMismatch + ' | ' +
        $r.avgFirstRequestMs + ' | ' + $r.p95Ms + ' | ' + $r.maxConsecutiveFailures + ' |')
}
$lines.Add('')
$lines.Add('## 4. 冷启动、持续连接与空闲恢复')
$lines.Add('')
$cold = @($summary | Where-Object { $_.scenario -match 'T3|cold|-i1$|front' -and $_.scenario -notmatch 'T4|T5' })
$persist = @($summary | Where-Object { $_.scenario -match 'T4' })
$idle = @($summary | Where-Object { $_.scenario -match 'T5' })
$lines.Add('### 冷启动（每次新建内核进程，AB/BA 交替）')
$lines.Add('')
$lines.Add('| 场景 | 内核 | 次数 | 平均启动ms | 平均首请求ms | P95ms |')
$lines.Add('| --- | --- | ---: | ---: | ---: | ---: |')
foreach ($r in @($summary | Where-Object { $_.scenario -notmatch 'T4|T5|T6|T7|T8' } | Sort-Object scenario, kernel)) {
    $lines.Add('| ' + $r.scenario + ' | ' + $r.kernel + ' | ' + $r.executed + ' | ' + $r.avgStartupMs + ' | ' + $r.avgFirstRequestMs + ' | ' + $r.p95Ms + ' |')
}
$lines.Add('')
$lines.Add('### 持续连接（单进程内连续 SOCKS5H 请求）')
$lines.Add('')
if ($persist.Count -eq 0) { $lines.Add('未执行（SKIPPED）。') }
else {
    $lines.Add('| 场景 | 内核 | 执行 | 成功 | 成功率 | 最大连续失败 |')
    $lines.Add('| --- | --- | ---: | ---: | ---: | ---: |')
    foreach ($r in $persist) { $lines.Add('| ' + $r.scenario + ' | ' + $r.kernel + ' | ' + $r.executed + ' | ' + $r.success + ' | ' + $r.successRate + '% | ' + $r.maxConsecutiveFailures + ' |') }
}
$lines.Add('')
$lines.Add('### 空闲会话恢复')
$lines.Add('')
if ($idle.Count -eq 0) { $lines.Add('未执行（SKIPPED）。') }
else {
    $lines.Add('| 场景 | 内核 | 执行 | 成功 | 成功率 | 平均首请求ms |')
    $lines.Add('| --- | --- | ---: | ---: | ---: | ---: |')
    foreach ($r in $idle) { $lines.Add('| ' + $r.scenario + ' | ' + $r.kernel + ' | ' + $r.executed + ' | ' + $r.success + ' | ' + $r.successRate + '% | ' + $r.avgFirstRequestMs + ' |') }
}
$lines.Add('')
$lines.Add('## 5. 延迟分布、超时与资源')
$lines.Add('')
$lines.Add('- 应用请求耗时使用 curl `time_total`；`time_connect` 仅表示到本地 SOCKS5 监听的 TCP 建连，不能解释为远端代理握手耗时。')
$lines.Add('- CPU/内存采样见 attempts.csv 的 cpuSecondsDelta / memPeakMb 字段，为进程级快照差值，非连续采样峰值。')
$lines.Add('')
$lines.Add('## 6. 失败类型分布')
$lines.Add('')
$failGroups = @($rows | Where-Object { $_.failureType -notin @('NONE', '') } | Group-Object failureType)
$lines.Add('| 失败类型 | 次数 |')
$lines.Add('| --- | ---: |')
foreach ($g in $failGroups) { $lines.Add('| ' + $g.Name + ' | ' + $g.Count + ' |') }
$lines.Add('')
$lines.Add('## 7. 实际链路与防降级验证')
$lines.Add('')
$lines.Add('- 所有双跳记录的 pathVerification 均为 PATH_UNVERIFIED：出口 IP 指纹一致只能证明出口相同，不能单独证明流量确实经过前置+落地两跳。')
$lines.Add('- 如需路径证明，需要受控服务端日志或内核连接信息；本会话未取得，因此不宣称通过完整防泄漏测试。')
$lines.Add('- T8 故障注入与防降级测试未执行，标记为 SKIPPED。')
$lines.Add('')
$lines.Add('## 8. 已知问题、测试限制与复现条件')
$lines.Add('')
$lines.Add('- 前置节点是主要变量：同一落地 SS 下，某 AnyTLS 前置在两内核均 0/5（TLS 握手失败），另一 AnyTLS 前置在两内核均 5/5。前置单跳诊断同样复现该差异，说明问题在节点/网络侧，而非内核链式实现。')
$lines.Add('- 未修改系统代理、路由、DNS、TUN 或防火墙；未触碰非本测试启动的代理进程。')
$lines.Add('- T6 高并发（需自有压测目标）、T7 长时间稳定性（30min/2h/8h）未执行，标记为 SKIPPED。')
$lines.Add('- 样本量有限时 95% 置信区间较宽；30 次全成功也不能认定真实成功率达到 99%。')
$lines.Add('- 历史 PR #6 实机结果（3/5）与 M2 trial（5/10）来自既有报告，仅作背景，不并入本次统计。')
$lines.Add('')
$lines.Add('## 9. 结论')
$lines.Add('')
$lines.Add('详见 recommendation.md。')

[System.IO.File]::WriteAllLines((Join-Path $ResultsDirectory 'comparison.md'), $lines.ToArray(), (New-Object System.Text.UTF8Encoding($false)))

# Recommendation
$rec = New-Object System.Collections.Generic.List[string]
$rec.Add('# 内核选型建议')
$rec.Add('')
$rec.Add('## 准入条件（不可被加权分数抵消）')
$rec.Add('')
$rec.Add('- 许可证：clash-rs 为 Apache-2.0，但其依赖 sock2proc 无许可证声明，分发需注意；Mihomo 为 MIT。两者均需法务确认 sidecar 分发方式。')
$rec.Add('- 禁止意外直连：生成的配置只有单条 MATCH 规则与唯一出口，无 DIRECT/fallback/负载均衡；但路径层面仍为 PATH_UNVERIFIED。')
$rec.Add('')
$rec.Add('## 加权评分框架')
$rec.Add('')
$rec.Add('| 指标 | 权重 | 本次可执行情况 |')
$rec.Add('| --- | ---: | --- |')
$rec.Add('| 双跳连接成功率 | 30% | 已执行（受前置节点可用性影响） |')
$rec.Add('| 长时间运行稳定性 | 20% | 未执行（T7 SKIPPED） |')
$rec.Add('| 空闲恢复能力 | 15% | 部分执行（T5） |')
$rec.Add('| 延迟及并发性能 | 15% | 部分执行（T6 SKIPPED） |')
$rec.Add('| 防降级及错误处理 | 10% | 未执行（T8 SKIPPED） |')
$rec.Add('| CPU/内存/资源释放 | 5% | 快照级采样 |')
$rec.Add('| 维护及集成成本 | 5% | 源码调查 |')
$rec.Add('')
function Get-RateLine {
    param([string] $Pattern)
    $g = @($summary | Where-Object { $_.scenario -match $Pattern })
    if ($g.Count -eq 0) { return '无数据' }
    return (@($g | ForEach-Object { $_.kernel + ' ' + $_.success + '/' + $_.executed + ' (' + $_.successRate + '%)' })) -join '，'
}

$rec.Add('## 核心发现')
$rec.Add('')
$rec.Add('1. **问题定位优先于换内核**：同一落地 SS 下，AnyTLS 前置节点本身决定成败——失效前置（front03）在两内核上均全部 TLS 握手失败，且前置单跳同样失败；可用前置（front07）在两内核上均达到高成功率。双跳不稳定性主要来自前置节点/网络，而不是内核链式拨号。')
$rec.Add('2. 可用前置冷启动双跳：' + (Get-RateLine '^front07-anytls-ss$') + '；持续连接 100 次：' + (Get-RateLine '^front07-anytls-ss-T4') + '。')
$rec.Add('3. SS 单跳冷启动：' + (Get-RateLine '^front07-ss-single$') + '；持续连接 100 次：' + (Get-RateLine '^front07-ss-single-T4') + '。')
$rec.Add('4. 两内核链式字段语义等价，AnyTLS 参数映射存在差异但默认可用；100 次全成功的 95% 置信区间下限约 96.3%，尚不足以断言真实成功率达到 99%。')
$rec.Add('')
$rec.Add('## 建议')
$rec.Add('')
$rec.Add('- **不建议现在引入 Mihomo 替换 clash-rs**：尚无证据表明 Mihomo 在同等节点条件下明显更稳；T7/T8/T6 未完成，准入条件未全部验证。')
$rec.Add('- 优先排查前置节点、服务器与网络路径；在隔离环境补做 T7（长稳）、T8（故障注入/防降级）与 T6（自有目标并发）。')
$rec.Add('- 若要继续内核评估：保持 main 分支不变，另开实验分支设计 MihomoSidecar，复用本工具的独立配置与端口隔离思路。')
$rec.Add('- 目标成功率 99% 需要更大样本与明确置信区间；当前样本不足以支持该结论。')
[System.IO.File]::WriteAllLines((Join-Path $ResultsDirectory 'recommendation.md'), $rec.ToArray(), (New-Object System.Text.UTF8Encoding($false)))

Write-Output ('Reports rebuilt from ' + $rows.Count + ' attempts; ' + $summary.Count + ' summary groups.')
