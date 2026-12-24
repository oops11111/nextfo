<#
.SYNOPSIS
  Start ONE owned kernel instance, optionally make SOCKS5H probes, stop it, and append a result row.
.DESCRIPTION
  Only processes spawned by this script are ever stopped. The listening port must be free before
  start and must be owned by the spawned PID before any business probe is sent. All probes use
  curl.exe --socks5-hostname with no retry. Compatible with PowerShell 5.1 and 7.x.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string] $Binary,
    [Parameter(Mandatory = $true)][string] $ConfigPath,
    [Parameter(Mandatory = $true)][string] $WorkDirectory,
    [Parameter(Mandatory = $true)][int] $Port,
    [Parameter(Mandatory = $true)][ValidateSet('clashrs', 'mihomo')][string] $Kernel,
    [Parameter(Mandatory = $true)][string] $Scenario,
    [Parameter(Mandatory = $true)][int] $Round,
    [string] $OrderTag = 'A',
    [string] $ProbeUrl = 'https://ifconfig.me/ip',
    [string] $ExpectedEgressFingerprint,
    [int] $TimeoutSeconds = 25,
    [int] $ConnectTimeoutSeconds = 15,
    [int] $StartupTimeoutSeconds = 20,
    [int] $IdleSeconds = 0,
    [int] $Requests = 1,
    [int] $IntervalSeconds = 0,
    [string] $ResultsCsv,
    [switch] $TestConfigOnly
)

Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

function Get-EgressFingerprint {
    param([string] $Value)
    if ([string]::IsNullOrWhiteSpace($Value)) { return 'NOT_CONFIGURED' }
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($Value.Trim())
        return ('egress-' + [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '').Substring(0, 12).ToLowerInvariant())
    } finally { $sha.Dispose() }
}

function Test-PortFree {
    param([int] $P)
    $listener = $null
    try {
        $listener = New-Object System.Net.Sockets.TcpListener ([System.Net.IPAddress]::Loopback), $P
        $listener.Start()
        return $true
    } catch { return $false }
    finally { if ($listener) { $listener.Stop() } }
}

function Test-PortListening {
    param([int] $P, [int] $WaitMs = 300)
    $client = $null
    try {
        $client = New-Object System.Net.Sockets.TcpClient
        $iar = $client.BeginConnect('127.0.0.1', $P, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne($WaitMs, $false)) {
            $client.EndConnect($iar)
            return $true
        }
        return $false
    } catch { return $false }
    finally { if ($client) { $client.Close() } }
}

function Get-PortOwnerVerified {
    param([int] $P, [int] $ProcessId)
    try {
        $conns = @(Get-NetTCPConnection -State Listen -LocalPort $P -ErrorAction Stop)
        return [bool](@($conns | Where-Object { $_.OwningProcess -eq $ProcessId }).Count -gt 0)
    } catch { return $false }
}

function Get-ProcSnapshot {
    param($ProcessObject)
    try {
        if ($null -eq $ProcessObject -or $ProcessObject.HasExited) { return @{ cpu = 0.0; mem = 0.0; exited = $true } }
        return @{ cpu = $ProcessObject.TotalProcessorTime.TotalSeconds; mem = $ProcessObject.WorkingSet64 / 1MB; exited = $false }
    } catch { return @{ cpu = 0.0; mem = 0.0; exited = $true } }
}

function Invoke-CurlProbe {
    param([int] $P, [string] $Url, [int] $ConnectTimeout, [int] $MaxTime)
    $writeOut = 'http_code=%{http_code} remote_ip=%{remote_ip} time_namelookup=%{time_namelookup} time_connect=%{time_connect} time_appconnect=%{time_appconnect} time_starttransfer=%{time_starttransfer} time_total=%{time_total} size_download=%{size_download}'
    $argLine = '-q -sS --noproxy "" --socks5-hostname 127.0.0.1:' + $P +
               ' --connect-timeout ' + $ConnectTimeout + ' --max-time ' + $MaxTime +
               ' --output NUL --write-out "' + $writeOut + '" "' + $Url + '"'
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = (Get-Command curl.exe).Source
    $psi.Arguments = $argLine
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    $outBuf = New-Object System.Text.StringBuilder
    $errBuf = New-Object System.Text.StringBuilder
    try {
        [void]$proc.Start()
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        if (-not $proc.WaitForExit($MaxTime * 1000 + 5000)) {
            try { $proc.Kill() } catch {}
            return @{ rc = 28; stdout = ''; stderr = 'curl wait exceeded' }
        }
        $stdout = $outTask.GetAwaiter().GetResult()
        $stderr = $errTask.GetAwaiter().GetResult()
        return @{ rc = $proc.ExitCode; stdout = $stdout; stderr = $stderr }
    } catch {
        return @{ rc = -1; stdout = ''; stderr = $_.Exception.Message }
    } finally { if ($proc) { $proc.Dispose() } }
}

function Parse-WriteOut {
    param([string] $Text)
    $map = @{}
    foreach ($part in ($Text -split '\s+')) {
        if ($part -match '^([a-z_]+)=(.*)$') { $map[$Matches[1]] = $Matches[2] }
    }
    return $map
}

function Stop-OwnedProcess {
    param([object] $ProcessObject, [int] $ExpectedPid, [string] $ExpectedPath, [DateTime] $ExpectedStart)
    $mode = 'NONE'
    try {
        $current = Get-Process -Id $ExpectedPid -ErrorAction Stop
        $samePath = ([string]::Equals($current.Path, $ExpectedPath, [StringComparison]::OrdinalIgnoreCase))
        $sameStart = ($current.StartTime -eq $ExpectedStart)
        if (-not ($samePath -and $sameStart)) { return 'REFUSED_IDENTITY_MISMATCH' }
    } catch { return 'ALREADY_GONE' }

    try { $ProcessObject.CloseMainWindow() } catch {}
    if (-not $ProcessObject.WaitForExit(3000)) {
        try { $ProcessObject.Kill() } catch {}
        $mode = 'FORCED_OWNED_PID'
    } else { $mode = 'GRACEFUL_WINDOW_CLOSE' }
    try { $ProcessObject.WaitForExit(3000) | Out-Null } catch {}
    return $mode
}

# ---------------- main ----------------
$startedUtc = [DateTime]::UtcNow
$result = [ordered]@{
    attemptId = $startedUtc.ToString('yyyyMMddHHmmssfff') + '-' + $Kernel + '-' + $Round
    scenario = $Scenario
    kernel = $Kernel
    round = $Round
    orderTag = $OrderTag
    requests = $Requests
    intervalSeconds = $IntervalSeconds
    planned = $Requests
    executed = 0
    success = 0
    failure = 0
    timeout = 0
    exitMismatch = 0
    failureType = ''
    configValid = 'NOT_RUN'
    portOwnership = 'UNVERIFIED'
    startupMs = 0
    firstRequestMs = 0
    avgMs = 0.0
    minMs = 0.0
    maxMs = 0.0
    socksConnectMs = 0.0
    tlsMs = 0.0
    ttfbMs = 0.0
    egressFingerprint = 'NOT_MEASURED'
    egressMatch = 'NA'
    pathVerification = 'PATH_UNVERIFIED'
    processExited = 'false'
    stopMode = 'NONE'
    cpuSecondsDelta = 0.0
    memPeakMb = 0.0
    note = ''
}

if (-not (Test-Path -LiteralPath $Binary -PathType Leaf)) {
    $result.failureType = 'STARTUP_FAILED'; $result.note = 'binary not found'; throw "Binary not found: $Binary"
}
if (-not (Test-Path -LiteralPath $ConfigPath -PathType Leaf)) {
    $result.failureType = 'CONFIG_INVALID'; $result.note = 'config not found'; throw "Config not found: $ConfigPath"
}

# Config validation with the kernel's own -t command.
$testArgs = if ($Kernel -eq 'clashrs') { '-d "' + $WorkDirectory + '" -c "' + $ConfigPath + '" -t' }
            else { '-d "' + $WorkDirectory + '" -f "' + $ConfigPath + '" -t' }
$testProc = Start-Process -FilePath $Binary -ArgumentList $testArgs -NoNewWindow -Wait -PassThru `
    -RedirectStandardOutput (Join-Path $WorkDirectory ([IO.Path]::GetRandomFileName() + '.check.out')) `
    -RedirectStandardError (Join-Path $WorkDirectory ([IO.Path]::GetRandomFileName() + '.check.err'))
$result.configValid = if ($testProc.ExitCode -eq 0) { 'PASS' } else { 'FAIL' }
if ($result.configValid -ne 'PASS') {
    $result.failureType = 'CONFIG_INVALID'
    $result.note = 'kernel -t rejected the generated profile'
    if ($ResultsCsv) { $result | Export-Csv -LiteralPath $ResultsCsv -Append -NoTypeInformation -Encoding UTF8 }
    return [pscustomobject]$result
}
if ($TestConfigOnly) {
    if ($ResultsCsv) { $result | Export-Csv -LiteralPath $ResultsCsv -Append -NoTypeInformation -Encoding UTF8 }
    return [pscustomobject]$result
}

if (-not (Test-PortFree -P $Port)) {
    $result.failureType = 'STARTUP_FAILED'
    $result.note = 'test port already occupied; refusing to kill any existing process'
    if ($ResultsCsv) { $result | Export-Csv -LiteralPath $ResultsCsv -Append -NoTypeInformation -Encoding UTF8 }
    return [pscustomobject]$result
}

$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $Binary
$psi.Arguments = if ($Kernel -eq 'clashrs') {
    '-d "' + $WorkDirectory + '" -c "' + $ConfigPath + '" -l "' + (Join-Path $WorkDirectory 'runtime.log') + '"'
} else {
    '-d "' + $WorkDirectory + '" -f "' + $ConfigPath + '"'
}
$psi.UseShellExecute = $false
$psi.CreateNoWindow = $true
$psi.RedirectStandardOutput = $false
$psi.RedirectStandardError = $false
$proc = New-Object System.Diagnostics.Process
$proc.StartInfo = $psi
try {
    [void]$proc.Start()
} catch {
    $result.failureType = 'STARTUP_FAILED'; $result.note = $_.Exception.Message
    if ($ResultsCsv) { $result | Export-Csv -LiteralPath $ResultsCsv -Append -NoTypeInformation -Encoding UTF8 }
    return [pscustomobject]$result
}
$expectedPid = $proc.Id
try { $expectedPath = $proc.MainModule.FileName } catch { $expectedPath = $Binary }
try { $expectedStart = $proc.StartTime } catch { $expectedStart = $startedUtc }
$snap0 = Get-ProcSnapshot $proc

$ready = $false
$deadline = [DateTime]::UtcNow.AddSeconds($StartupTimeoutSeconds)
while ([DateTime]::UtcNow -lt $deadline) {
    if ($proc.HasExited) { break }
    if (Test-PortListening -P $Port) { $ready = $true; break }
    Start-Sleep -Milliseconds 150
}
$result.startupMs = [math]::Round(([DateTime]::UtcNow - $startedUtc).TotalMilliseconds, 1)

if (-not $ready) {
    $result.failureType = if ($proc.HasExited) { 'PROCESS_EXITED' } else { 'STARTUP_FAILED' }
    $result.processExited = if ($proc.HasExited) { 'true' } else { 'false' }
    $result.stopMode = Stop-OwnedProcess -ProcessObject $proc -ExpectedPid $expectedPid -ExpectedPath $expectedPath -ExpectedStart $expectedStart
    if ($ResultsCsv) { $result | Export-Csv -LiteralPath $ResultsCsv -Append -NoTypeInformation -Encoding UTF8 }
    return [pscustomobject]$result
}

$result.portOwnership = if (Get-PortOwnerVerified -P $Port -ProcessId $expectedPid) { 'VERIFIED' } else { 'UNVERIFIED' }
if ($IdleSeconds -gt 0) { Start-Sleep -Seconds $IdleSeconds }

$times = New-Object System.Collections.Generic.List[double]
$first = $true
try {
    for ($i = 1; $i -le $Requests; $i++) {
        if ($proc.HasExited) { $result.processExited = 'true'; $result.failureType = 'PROCESS_EXITED'; break }
        $probe = Invoke-CurlProbe -P $Port -Url $ProbeUrl -ConnectTimeout $ConnectTimeoutSeconds -MaxTime $TimeoutSeconds
        $result.executed++
        $w = Parse-WriteOut $probe.stdout
        $total = 0.0
        [void][double]::TryParse($w['time_total'], [ref]$total)
        if ($total -gt 0) { $times.Add($total * 1000) }
        if ($first) {
            $result.firstRequestMs = [math]::Round($total * 1000, 1)
            $socks = 0.0; $app = 0.0; $ttfb = 0.0
            [void][double]::TryParse($w['time_connect'], [ref]$socks)
            [void][double]::TryParse($w['time_appconnect'], [ref]$app)
            [void][double]::TryParse($w['time_starttransfer'], [ref]$ttfb)
            $result.socksConnectMs = [math]::Round($socks * 1000, 1)
            $result.tlsMs = [math]::Round(($app - $socks) * 1000, 1)
            $result.ttfbMs = [math]::Round(($ttfb - $app) * 1000, 1)
            $first = $false
        }
        if ($w.ContainsKey('remote_ip')) { $result.egressFingerprint = Get-EgressFingerprint $w['remote_ip'] }

        $code = ''
        if ($w.ContainsKey('http_code')) { $code = $w['http_code'] }
        $ok = ($probe.rc -eq 0 -and $code -match '^2\d\d$')
        if ($ExpectedEgressFingerprint -and $ExpectedEgressFingerprint -ne 'NOT_CONFIGURED') {
            if ($result.egressFingerprint -eq $ExpectedEgressFingerprint) { $result.egressMatch = 'YES' }
            else { $result.egressMatch = 'NO'; $ok = $false; $result.exitMismatch++ }
        }
        if ($ok) { $result.success++ } else {
            $result.failure++
            if ($probe.rc -eq 28) { $result.timeout++; $result.failureType = 'TIMEOUT' }
            elseif ($probe.rc -in @(35, 51, 58, 60, 77, 90)) { $result.failureType = 'TLS_FAILED' }
            elseif ($code -match '^[45]\d\d$') { $result.failureType = 'HTTP_FAILED' }
            elseif ($result.exitMismatch -gt 0) { $result.failureType = 'EXIT_MISMATCH' }
            else { $result.failureType = 'UNKNOWN_ERROR' }
            $result.note = 'curl_rc=' + $probe.rc + ' http_code=' + $code
        }
        if ($i -lt $Requests -and $IntervalSeconds -gt 0) { Start-Sleep -Seconds $IntervalSeconds }
    }
} finally {
    $snap1 = Get-ProcSnapshot $proc
    $result.cpuSecondsDelta = [math]::Round([math]::Max(0, $snap1.cpu - $snap0.cpu), 3)
    $result.memPeakMb = [math]::Round([math]::Max($snap0.mem, $snap1.mem), 1)
    if ($proc.HasExited -and -not $result.processExited) { $result.processExited = 'true'; if (-not $result.failureType) { $result.failureType = 'PROCESS_EXITED' } }
    $result.stopMode = Stop-OwnedProcess -ProcessObject $proc -ExpectedPid $expectedPid -ExpectedPath $expectedPath -ExpectedStart $expectedStart
    $proc.Dispose()
}

if ($times.Count -gt 0) {
    $sorted = @($times | Sort-Object)
    $result.avgMs = [math]::Round(($times | Measure-Object -Average).Average, 1)
    $result.minMs = [math]::Round($sorted[0], 1)
    $result.maxMs = [math]::Round($sorted[$sorted.Count - 1], 1)
}
if ($result.failure -eq 0 -and $result.executed -gt 0) { $result.failureType = 'NONE' }

if ($ResultsCsv) { $result | Export-Csv -LiteralPath $ResultsCsv -Append -NoTypeInformation -Encoding UTF8 }
return [pscustomobject]$result
