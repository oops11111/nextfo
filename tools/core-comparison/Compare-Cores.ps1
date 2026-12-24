<#
.SYNOPSIS
  Orchestrate the Nextfo clash-rs vs Mihomo comparison and emit redacted reports.
.DESCRIPTION
  Modes: selfcheck (config validation only), quick, standard, full.
  Long-duration stages (T6/T7) never run unless explicitly enabled.
  Compatible with PowerShell 5.1 and 7.x. Never modifies system proxy, DNS, routes, TUN or firewall.
#>
[CmdletBinding()]
param(
    [string] $ConfigPath = (Join-Path $PSScriptRoot 'config.example.json'),
    [ValidateSet('selfcheck', 'quick', 'standard', 'full')][string] $Mode = 'quick',
    [string] $ResultsDirectory = (Join-Path (Join-Path $PSScriptRoot '..\..') 'reports\core-comparison'),
    [int] $RoundsOverride,
    [string[]] $ScenariosOverride,
    [int[]] $IdleSecondsList = @(10, 30),
    [int[]] $T4Intervals = @(1),
    [int] $T4Requests = 100,
    [switch] $AppendResults,
    [string] $ScenarioLabel = '',
    [switch] $EnableLongRun,
    [string] $LoadTestUrl
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

function Expand-NextfoPath {
    param([string] $Path)
    if ([string]::IsNullOrWhiteSpace($Path)) { return $Path }
    $p = $Path -replace '%USERPROFILE%', $env:USERPROFILE
    $p = $p -replace '\$env:USERPROFILE', $env:USERPROFILE
    return [System.Environment]::ExpandEnvironmentVariables($p)
}

function Get-FileFingerprint {
    param([string] $Path)
    if (-not $Path -or -not (Test-Path -LiteralPath $Path -PathType Leaf)) { return 'NOT_FOUND' }
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Get-KernelVersionLine {
    param([string] $Path)
    if (-not $Path -or -not (Test-Path -LiteralPath $Path -PathType Leaf)) { return 'NOT_FOUND' }
    try { return (( & $Path -v 2>&1 | Select-Object -First 1 ) -as [string]).Trim() } catch { return 'UNKNOWN' }
}

function Get-EgressFingerprint {
    param([string] $Value)
    if ([string]::IsNullOrWhiteSpace($Value)) { return 'NOT_CONFIGURED' }
    if ($Value -match '^egress-[0-9a-f]{12}$') { return $Value }
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($Value.Trim())
        return ('egress-' + [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '').Substring(0, 12).ToLowerInvariant())
    } finally { $sha.Dispose() }
}

function Write-SkippedRow {
    param([string] $Stage, [string] $Reason, [string] $Csv)
    $row = [ordered]@{
        attemptId = 'SKIP-' + $Stage; scenario = $Stage; kernel = 'NA'; round = 0; orderTag = 'NA'
        requests = 0; intervalSeconds = 0; planned = 0; executed = 0; success = 0; failure = 0; timeout = 0
        exitMismatch = 0; failureType = 'SKIPPED'; configValid = 'NA'; portOwnership = 'NA'; startupMs = 0
        firstRequestMs = 0; avgMs = 0; minMs = 0; maxMs = 0; socksConnectMs = 0; tlsMs = 0; ttfbMs = 0
        egressFingerprint = 'NA'; egressMatch = 'NA'; pathVerification = 'PATH_UNVERIFIED'
        processExited = 'false'; stopMode = 'NONE'; cpuSecondsDelta = 0; memPeakMb = 0; note = $Reason
    }
    $row | Export-Csv -LiteralPath $Csv -Append -NoTypeInformation -Encoding UTF8
}

function New-Summary {
    param([string] $Csv, [string] $OutCsv)
    if (-not (Test-Path -LiteralPath $Csv)) { return }
    $rows = @(Import-Csv -LiteralPath $Csv)
    $groups = $rows | Where-Object { $_.failureType -ne 'SKIPPED' } | Group-Object -Property { $_.scenario + '|' + $_.kernel + '|' + $_.orderTag }
    $summary = New-Object System.Collections.Generic.List[object]
    foreach ($g in $groups) {
        $r = @($g.Group)
        $planned = 0; $executed = 0; $success = 0; $failure = 0; $timeout = 0; $mismatch = 0
        foreach ($x in $r) {
            $planned += [int]$x.planned; $executed += [int]$x.executed; $success += [int]$x.success
            $failure += [int]$x.failure; $timeout += [int]$x.timeout; $mismatch += [int]$x.exitMismatch
        }
        $times = @($r | ForEach-Object { [double]$_.firstRequestMs } | Where-Object { $_ -gt 0 } | Sort-Object)
        $p50 = 0.0; $p95 = 0.0; $p99 = 0.0
        if ($times.Count -gt 0) {
            $p50 = $times[[math]::Floor(($times.Count - 1) * 0.50)]
            $p95 = $times[[math]::Floor(($times.Count - 1) * 0.95)]
            $p99 = $times[[math]::Floor(($times.Count - 1) * 0.99)]
        }
        $runs = @($r | Where-Object { [int]$_.round -gt 0 })
        $maxStreak = 0; $streak = 0
        foreach ($a in $runs) {
            if ([int]$a.success -eq 0) { $streak++; if ($streak -gt $maxStreak) { $maxStreak = $streak } }
            else { $streak = 0 }
        }
        $starts = @($r | ForEach-Object { [double]$_.startupMs } | Where-Object { $_ -gt 0 })
        $summary.Add([pscustomobject]@{
            scenario = $g.Group[0].scenario; kernel = $g.Group[0].kernel; orderTag = $g.Group[0].orderTag
            planned = $planned; executed = $executed; success = $success; failure = $failure; timeout = $timeout
            successRate = if ($executed -gt 0) { [math]::Round(100.0 * $success / $executed, 2) } else { 0 }
            exitMismatch = $mismatch
            avgFirstRequestMs = if ($starts.Count) { [math]::Round((($r | ForEach-Object { [double]$_.firstRequestMs } | Where-Object { $_ -gt 0 } | Measure-Object -Average).Average), 1) } else { 0 }
            p50Ms = [math]::Round($p50, 1); p95Ms = [math]::Round($p95, 1); p99Ms = [math]::Round($p99, 1)
            avgStartupMs = if ($starts.Count) { [math]::Round((($starts | Measure-Object -Average).Average), 1) } else { 0 }
            maxConsecutiveFailures = $maxStreak
            pathVerified = 'NO (exit IP alone is not path proof)'
        })
    }
    $summary | Export-Csv -LiteralPath $OutCsv -NoTypeInformation -Encoding UTF8
}

function New-MarkdownReport {
    param([string] $SummaryCsv, [string] $AttemptsCsv, [string] $OutPath, [object] $EnvInfo, [string] $ModeName)
    $rows = @(Import-Csv -LiteralPath $SummaryCsv)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('# clash-rs 与 Mihomo 链式代理对照测试报告')
    $lines.Add('')
    $lines.Add('本报告所有节点地址、认证信息、完整 IP 与原始日志均已省略；出口仅以 SHA256 指纹前 12 位表示。')
    $lines.Add('')
    $lines.Add('## 环境与版本')
    $lines.Add('')
    $lines.Add('| 项目 | 值 |')
    $lines.Add('| --- | --- |')
    $lines.Add('| 测试模式 | ' + $ModeName + ' |')
    $lines.Add('| 测试时间(UTC) | ' + $EnvInfo.startedAtUtc + ' |')
    $lines.Add('| 操作系统 | ' + $EnvInfo.os + ' |')
    $lines.Add('| PowerShell | ' + $EnvInfo.powerShell + ' |')
    $lines.Add('| clash-rs | ' + $EnvInfo.clashRs.version + '；SHA256 ' + $EnvInfo.clashRs.sha256.Substring(0, 16) + '… |')
    $lines.Add('| Mihomo | ' + $EnvInfo.mihomo.version + '；SHA256 ' + $EnvInfo.mihomo.sha256.Substring(0, 16) + '… |')
    $lines.Add('| 期望出口指纹 | ' + $EnvInfo.egressFingerprint + ' |')
    $lines.Add('')
    $lines.Add('## 参数映射差异')
    $lines.Add('')
    foreach ($d in $EnvInfo.parameterDeltas) { $lines.Add('- ' + $d) }
    $lines.Add('')
    $lines.Add('## 成功率与延迟对照')
    $lines.Add('')
    $lines.Add('| 场景 | 内核 | 顺序 | 计划 | 执行 | 成功 | 成功率% | 超时 | 出口不匹配 | 平均首请求ms | P95ms |')
    $lines.Add('| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |')
    foreach ($r in $rows) {
        $lines.Add('| ' + $r.scenario + ' | ' + $r.kernel + ' | ' + $r.orderTag + ' | ' + $r.planned + ' | ' + $r.executed + ' | ' +
                   $r.success + ' | ' + $r.successRate + ' | ' + $r.timeout + ' | ' + $r.exitMismatch + ' | ' +
                   $r.avgFirstRequestMs + ' | ' + $r.p95Ms + ' |')
    }
    $lines.Add('')
    $lines.Add('## 失败类型分布')
    $lines.Add('')
    $attempts = @(Import-Csv -LiteralPath $AttemptsCsv)
    $failureGroups = @($attempts | Where-Object { $_.failureType -notin @('NONE', 'SKIPPED', '') } | Group-Object failureType)
    if ($failureGroups.Count -eq 0) { $lines.Add('无失败记录。') }
    else {
        $lines.Add('| 失败类型 | 次数 |')
        $lines.Add('| --- | ---: |')
        foreach ($g in $failureGroups) { $lines.Add('| ' + $g.Name + ' | ' + $g.Count + ' |') }
    }
    $lines.Add('')
    $lines.Add('## 测试限制')
    $lines.Add('')
    $lines.Add('- 出口 IP 指纹一致只能证明出口相同，**不能单独证明双跳链路成立**；所有双跳记录的 pathVerification 均为 PATH_UNVERIFIED。')
    $lines.Add('- curl 的 `time_connect` 是到本地 SOCKS5 监听的 TCP 建连耗时，不是远端代理握手耗时。')
    $lines.Add('- 未开启 TUN、系统代理、DNS 改写、路由或防火墙变更；未触碰非本次测试启动的代理进程。')
    $lines.Add('- 高并发与 30 分钟/2 小时耐久测试默认不执行，需显式启用；未执行项在 attempts.csv 中标记为 SKIPPED。')
    $lines.Add('- 样本量有限时，成功率置信区间较宽，不能据此认定已达到 99% 目标。')
    [System.IO.File]::WriteAllLines($OutPath, $lines.ToArray(), (New-Object System.Text.UTF8Encoding($false)))
}

function New-Recommendation {
    param([string] $SummaryCsv, [string] $OutPath, [object] $EnvInfo)
    $rows = @(Import-Csv -LiteralPath $SummaryCsv)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('# 内核选型建议')
    $lines.Add('')
    $lines.Add('## 准入条件')
    $lines.Add('')
    $lines.Add('- 许可证合规：需由法务确认 clash-rs 及其无许可证依赖（sock2proc）的分发限制，Mihomo 遵守 MIT 及其依赖许可。')
    $lines.Add('- 禁止意外直连：本次工具的 generated profile 只有单条 MATCH 规则与唯一出口；实机 PATH_UNVERIFIED 表示尚未取得服务端日志级路径证明。')
    $lines.Add('')
    $lines.Add('## 加权评分（仅基于已实际执行的测试）')
    $lines.Add('')
    $lines.Add('| 指标 | 权重 | 数据来源 |')
    $lines.Add('| --- | ---: | --- |')
    $lines.Add('| 双跳连接成功率 | 30% | attempts.csv / summary.csv |')
    $lines.Add('| 长时间运行稳定性 | 20% | T7（未执行则不计分） |')
    $lines.Add('| 空闲恢复能力 | 15% | T5 |')
    $lines.Add('| 延迟及并发性能 | 15% | T6（未执行则不计分） |')
    $lines.Add('| 防降级及错误处理 | 10% | T8 |')
    $lines.Add('| CPU/内存/资源释放 | 5% | attempts.csv |')
    $lines.Add('| 维护及集成成本 | 5% | 源码调查 |')
    $lines.Add('')
    $double = @($rows | Where-Object { $_.scenario -like '*anytls*' })
    if ($double.Count -eq 0) {
        $lines.Add('当前无双跳实测数据，**不建议依据本次运行作出内核替换决定**。')
    } else {
        $lines.Add('双跳场景实测摘要（成功率%）：')
        $lines.Add('')
        $lines.Add('| 内核 | 场景 | 成功率% |')
        $lines.Add('| --- | --- | ---: |')
        foreach ($r in $double) { $lines.Add('| ' + $r.kernel + ' | ' + $r.scenario + ' | ' + $r.successRate + ' |') }
        $lines.Add('')
        $lines.Add('结论需在完成 T3/T5/T7/T8 并确认路径后作出；当前仅可作为初步参考。')
    }
    $lines.Add('')
    $lines.Add('## 后续开发方案')
    $lines.Add('')
    $lines.Add('1. 先修复/验证前置 AnyTLS 会话参数与网络环境，再考虑更换内核。')
    $lines.Add('2. 若 Mihomo 在同等样本下显著优于 clash-rs，再设计 MihomoSidecar：独立进程、临时配置、仅本地 SOCKS5、单出口规则、受控停止。')
    $lines.Add('3. 不修改 main 分支现有业务代码；集成方案另开实验分支评审。')
    [System.IO.File]::WriteAllLines($OutPath, $lines.ToArray(), (New-Object System.Text.UTF8Encoding($false)))
}

# ---------------- main ----------------
if (-not (Test-Path -LiteralPath $ConfigPath -PathType Leaf)) { throw "Config not found: $ConfigPath" }
$cfg = Get-Content -LiteralPath $ConfigPath -Raw -Encoding UTF8 | ConvertFrom-Json
$resultsDir = [System.IO.Path]::GetFullPath((Expand-NextfoPath $ResultsDirectory))
if (-not (Test-Path -LiteralPath $resultsDir)) { New-Item -ItemType Directory -Path $resultsDir -Force | Out-Null }
$attemptsCsv = Join-Path $resultsDir 'attempts.csv'
$summaryCsv = Join-Path $resultsDir 'summary.csv'
$startedAt = [DateTime]::UtcNow
$runId = 'M3-' + $startedAt.ToString('yyyyMMdd-HHmmss')
$workRoot = Join-Path ([System.IO.Path]::GetTempPath()) ('nextfo-core-compare\' + $runId)
New-Item -ItemType Directory -Path $workRoot -Force | Out-Null
if (-not $AppendResults) {
    if (Test-Path -LiteralPath $attemptsCsv) { Remove-Item -LiteralPath $attemptsCsv -Force }
    if (Test-Path -LiteralPath $summaryCsv) { Remove-Item -LiteralPath $summaryCsv -Force }
}

$clashBin = Expand-NextfoPath $cfg.clashRsBinary
$mihomoBin = Expand-NextfoPath $cfg.mihomoBinary
$egressFp = Get-EgressFingerprint $cfg.expectedEgress
$envInfo = [ordered]@{
    startedAtUtc = $startedAt.ToString('o')
    runId = $runId
    os = [System.Environment]::OSVersion.VersionString
    powerShell = $PSVersionTable.PSVersion.ToString()
    mode = $Mode
    clashRs = [ordered]@{ version = (Get-KernelVersionLine $clashBin); sha256 = (Get-FileFingerprint $clashBin); pathKind = 'operator-supplied' }
    mihomo = [ordered]@{ version = (Get-KernelVersionLine $mihomoBin); sha256 = (Get-FileFingerprint $mihomoBin); pathKind = 'operator-supplied' }
    egressFingerprint = $egressFp
    probeUrl = $cfg.probeUrl
    ports = [ordered]@{ clashrs = [int]$cfg.portClashRs; mihomo = [int]$cfg.portMihomo }
    parameterDeltas = @()
    limitations = @('PATH_UNVERIFIED for all chained scenarios', 'no system proxy/DNS/route/TUN/firewall changes', 'long-run and high-concurrency stages are opt-in')
}
$envInfo | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $resultsDir 'environment.json') -Encoding UTF8

$rawScenarios = if ($ScenariosOverride) { $ScenariosOverride } else { @('ss-single', 'anytls-ss') }
$scenarios = if ($ScenarioLabel) { @($rawScenarios | ForEach-Object { $ScenarioLabel + '-' + $_ }) } else { $rawScenarios }
$rounds = if ($RoundsOverride) { $RoundsOverride } else { [int]$cfg.rounds }
$frontPattern = if ($cfg.frontNamePattern) { [string]$cfg.frontNamePattern } else { '' }
$kernelMap = @(
    @{ key = 'clashrs'; binary = $clashBin; port = [int]$cfg.portClashRs },
    @{ key = 'mihomo'; binary = $mihomoBin; port = [int]$cfg.portMihomo }
)

# The generated profiles hold node credentials; remove them however the run ends.
try {
$generated = @{}
foreach ($s in $scenarios) {
    $sDir = Join-Path $workRoot $s
    New-Item -ItemType Directory -Path $sDir -Force | Out-Null
    $frontType = if ($s -match 'anytls') { 'anytls' } elseif ($s -match 'vless') { 'vless' } elseif ($s -match 'hy2|hysteria') { 'hysteria2' } elseif ($s -match 'ss-ss') { 'ss' } else { 'none' }
    $pattern = if ($s -match 'anytls' -and $frontPattern) { $frontPattern } else { '' }
    & (Join-Path $PSScriptRoot 'New-CoreConfig.ps1') -ExitFile $cfg.exitFile -SubscriptionFile $cfg.subscriptionFile `
        -FrontType $frontType -FrontNamePattern $pattern -OutputDirectory $sDir `
        -ClashRsPort ([int]$cfg.portClashRs) -MihomoPort ([int]$cfg.portMihomo) `
        -ExpectedEgress $cfg.expectedEgress | Out-Null
    $meta = Get-Content -LiteralPath (Join-Path $sDir 'metadata.json') -Raw -Encoding UTF8 | ConvertFrom-Json
    foreach ($d in $meta.parameterDeltas) { if ($envInfo.parameterDeltas -notcontains $d) { $envInfo.parameterDeltas += $d } }
    $generated[$s] = @{ dir = $sDir; meta = $meta }
}
$envInfo | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $resultsDir 'environment.json') -Encoding UTF8

try {
    foreach ($s in $scenarios) {
        foreach ($k in $kernelMap) {
            $info = $generated[$s]
            $configPath = @($info.meta.profiles | Where-Object { $_.target -eq $k.key })[0].configPath
            $cfgResult = & (Join-Path $PSScriptRoot 'Test-Connection.ps1') -Binary $k.binary -ConfigPath $configPath -WorkDirectory $info.dir `
                -Port $k.port -Kernel $k.key -Scenario $s -Round 0 -OrderTag 'CFG' -ResultsCsv $attemptsCsv -TestConfigOnly
            Write-Host ('[CONFIG] ' + $s + ' / ' + $k.key + ' -> ' + $cfgResult.configValid)
        }
    }
    if ($Mode -eq 'selfcheck') { throw '__SELFCHECK_DONE__' }

    $pattern = @('A', 'B', 'B', 'A')
    foreach ($s in $scenarios) {
        for ($i = 1; $i -le $rounds; $i++) {
            $slot = $pattern[($i - 1) % 4]
            $key = if ($slot -eq 'A') { 'clashrs' } else { 'mihomo' }
            $k = @($kernelMap | Where-Object { $_.key -eq $key })[0]
            $info = $generated[$s]
            $configPath = @($info.meta.profiles | Where-Object { $_.target -eq $key })[0].configPath
            $r = & (Join-Path $PSScriptRoot 'Test-Connection.ps1') -Binary $k.binary -ConfigPath $configPath -WorkDirectory $info.dir `
                -Port $k.port -Kernel $key -Scenario $s -Round $i -OrderTag $slot -ProbeUrl $cfg.probeUrl `
                -ExpectedEgressFingerprint $egressFp -TimeoutSeconds ([int]$cfg.timeoutSeconds) `
                -ConnectTimeoutSeconds ([int]$cfg.connectTimeoutSeconds) -ResultsCsv $attemptsCsv
            Write-Host ('[RUN] ' + $s + ' / ' + $key + ' round ' + $i + ' -> ' + $r.failureType + ' ' + $r.firstRequestMs + 'ms')
        }
    }
    if ($Mode -in @('standard', 'full')) {
        foreach ($s in $scenarios) {
            foreach ($k in $kernelMap) {
                $info = $generated[$s]
                $configPath = @($info.meta.profiles | Where-Object { $_.target -eq $k.key })[0].configPath
                foreach ($interval in $T4Intervals) {
                    & (Join-Path $PSScriptRoot 'Test-Connection.ps1') -Binary $k.binary -ConfigPath $configPath -WorkDirectory $info.dir `
                        -Port $k.port -Kernel $k.key -Scenario ($s + '-T4-i' + $interval) -Round 1 -ProbeUrl $cfg.probeUrl `
                        -ExpectedEgressFingerprint $egressFp -Requests $T4Requests -IntervalSeconds $interval -ResultsCsv $attemptsCsv | Out-Null
                }
                foreach ($idle in $IdleSecondsList) {
                    & (Join-Path $PSScriptRoot 'Test-Connection.ps1') -Binary $k.binary -ConfigPath $configPath -WorkDirectory $info.dir `
                        -Port $k.port -Kernel $k.key -Scenario ($s + '-T5-idle' + $idle) -Round 1 -ProbeUrl $cfg.probeUrl `
                        -ExpectedEgressFingerprint $egressFp -IdleSeconds $idle -ResultsCsv $attemptsCsv | Out-Null
                }
            }
        }
    }
    if ($LoadTestUrl) {
        foreach ($s in $scenarios) {
            foreach ($k in $kernelMap) {
                $info = $generated[$s]
                $configPath = @($info.meta.profiles | Where-Object { $_.target -eq $k.key })[0].configPath
                & (Join-Path $PSScriptRoot 'Test-Connection.ps1') -Binary $k.binary -ConfigPath $configPath -WorkDirectory $info.dir `
                    -Port $k.port -Kernel $k.key -Scenario ($s + '-T6') -Round 1 -ProbeUrl $LoadTestUrl `
                    -ExpectedEgressFingerprint $egressFp -Requests 50 -ResultsCsv $attemptsCsv | Out-Null
            }
        }
    } else {
        Write-SkippedRow -Stage 'T6-concurrency' -Reason 'no operator-supplied load-test target; public IP checkers are not load-tested' -Csv $attemptsCsv
    }
    if ($EnableLongRun) {
        Write-SkippedRow -Stage 'T7-longrun' -Reason 'enable requested but not executed in this run; use a dedicated long-running session' -Csv $attemptsCsv
    } else {
        Write-SkippedRow -Stage 'T7-longrun' -Reason 'not enabled (30min/2h/8h); requires dedicated session' -Csv $attemptsCsv
    }
    Write-SkippedRow -Stage 'T8-fault-injection' -Reason 'requires isolated fault configs; not executed in this run' -Csv $attemptsCsv
} catch {
    if ($_.Exception.Message -ne '__SELFCHECK_DONE__') { throw }
} finally {
    New-Summary -Csv $attemptsCsv -OutCsv $summaryCsv
    New-MarkdownReport -SummaryCsv $summaryCsv -AttemptsCsv $attemptsCsv -OutPath (Join-Path $resultsDir 'comparison.md') -EnvInfo $envInfo -ModeName $Mode
    New-Recommendation -SummaryCsv $summaryCsv -OutPath (Join-Path $resultsDir 'recommendation.md') -EnvInfo $envInfo
    Write-Host ('Reports: ' + $resultsDir)
}
} finally {
    Get-ChildItem -LiteralPath $workRoot -Recurse -File -ErrorAction SilentlyContinue |
        Where-Object { $_.Name -in @('clashrs.yaml', 'mihomo.yaml') } |
        Remove-Item -Force -ErrorAction SilentlyContinue
}
