<#
.SYNOPSIS
  Generate isolated, single-exit Clash-RS / Mihomo profiles for the Nextfo core comparison.
.DESCRIPTION
  Reads a Nextfo landing file and a Clash-format subscription from OUTSIDE the git repo,
  selects one front node, and writes two minimal profiles to a private temp directory.
  No DIRECT/fallback/group rules are emitted. Secrets never leave the generated profiles.
  Compatible with PowerShell 5.1 and 7.x.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string] $ExitFile,
    [string] $SubscriptionFile,
    [string] $FrontNamePattern,
    [ValidateSet('anytls', 'ss', 'vless', 'hysteria2', 'none')][string] $FrontType = 'anytls',
    [Parameter(Mandatory = $true)][string] $OutputDirectory,
    [int] $ClashRsPort = 17890,
    [int] $MihomoPort = 17891,
    [string] $ExpectedEgress,
    [switch] $ListFronts,
    [switch] $NoSingleHop,
    [switch] $LandingFromSubscription,
    [string] $LandingNamePattern,
    [ValidateSet('anytls', 'ss', 'vless', 'hysteria2', 'none')][string] $LandingType = 'none',
    [int] $IdleSessionCheckInterval = -1,
    [int] $IdleSessionTimeout = -1,
    [int] $MinIdleSession = -1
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

function Test-OutsideGitRepo {
    param([string] $Path)
    $full = [System.IO.Path]::GetFullPath($Path)
    if (-not $full.StartsWith([System.IO.Path]::GetTempPath(), [StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to write node-bearing config outside the system temp directory: $full"
    }
    return $full
}

function Split-FlowItems {
    param([string] $Text)
    $items = New-Object System.Collections.Generic.List[string]
    $buf = New-Object System.Text.StringBuilder
    $quote = [char]0
    $depth = 0
    foreach ($ch in $Text.ToCharArray()) {
        if ($quote -ne [char]0) {
            [void]$buf.Append($ch)
            if ($ch -eq $quote) { $quote = [char]0 }
            continue
        }
        if ($ch -eq "'" -or $ch -eq '"') { $quote = $ch; [void]$buf.Append($ch); continue }
        if ($ch -eq '{' -or $ch -eq '[') { $depth++; [void]$buf.Append($ch); continue }
        if ($ch -eq '}' -or $ch -eq ']') { $depth--; [void]$buf.Append($ch); continue }
        if ($ch -eq ',' -and $depth -eq 0) { $items.Add($buf.ToString().Trim()); [void]$buf.Clear(); continue }
        [void]$buf.Append($ch)
    }
    if ($buf.Length -gt 0) { $items.Add($buf.ToString().Trim()) }
    return $items
}

function Convert-FlowValue {
    param([string] $Raw)
    $v = $Raw.Trim()
    if ($v.Length -ge 2) {
        if (($v.StartsWith("'") -and $v.EndsWith("'")) -or ($v.StartsWith('"') -and $v.EndsWith('"'))) {
            return $v.Substring(1, $v.Length - 2).Replace("''", "'")
        }
    }
    return $v
}

function Read-SubscriptionNodes {
    param([string] $Path)
    if ([string]::IsNullOrWhiteSpace($Path)) { return @() }
    $lines = Get-Content -LiteralPath $Path -Encoding UTF8
    $nodes = New-Object System.Collections.Generic.List[object]
    $inProxies = $false
    foreach ($line in $lines) {
        if ($line -match '^proxies\s*:') { $inProxies = $true; continue }
        if ($inProxies -and $line -match '^[a-zA-Z][a-zA-Z0-9_-]*\s*:') { $inProxies = $false }
        if (-not $inProxies) { continue }
        if ($line -notmatch '^\s*-\s*\{') { continue }
        $body = $line -replace '^\s*-\s*\{', '' -replace '\}\s*$', ''
        $map = @{}
        foreach ($item in (Split-FlowItems -Text $body)) {
            $idx = $item.IndexOf(':')
            if ($idx -lt 1) { continue }
            $key = $item.Substring(0, $idx).Trim()
            $val = Convert-FlowValue -Raw $item.Substring($idx + 1)
            $map[$key] = $val
        }
        if (-not $map.ContainsKey('type')) { continue }
        $map['_index'] = $nodes.Count
        $nodes.Add([pscustomobject]$map)
    }
    return $nodes
}

function Read-ExitLanding {
    param([string] $Path)
    $map = @{}
    $inLanding = $false
    foreach ($line in (Get-Content -LiteralPath $Path -Encoding UTF8)) {
        if ($line -match '^landing\s*:\s*$') { $inLanding = $true; continue }
        if ($inLanding -and $line -match '^\S') { $inLanding = $false }
        if (-not $inLanding) { continue }
        if ($line -match '^\s+([A-Za-z0-9_-]+)\s*:\s*(.*?)\s*$') {
            $map[$Matches[1]] = Convert-FlowValue -Raw $Matches[2]
        }
    }
    return $map
}

function Protect-YamlValue {
    param([string] $Value)
    if ($null -eq $Value) { return "''" }
    return "'" + $Value.Replace("'", "''") + "'"
}

function New-ProxyBlock {
    param([hashtable] $Fields, [ValidateSet('clashrs', 'mihomo')][string] $Target, [string] $ViaName,
          [int] $CheckInterval = -1, [int] $IdleTimeout = -1, [int] $MinIdle = -1)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('  - name: ' + (Protect-YamlValue $Fields.name))
    $lines.Add('    type: ' + (Protect-YamlValue $Fields.type))
    $lines.Add('    server: ' + (Protect-YamlValue $Fields.server))
    $lines.Add('    port: ' + [int]$Fields.port)

    switch ($Fields.type.ToLowerInvariant()) {
        'anytls' {
            $lines.Add('    password: ' + (Protect-YamlValue $Fields.password))
            if ($Fields.ContainsKey('sni') -and $Fields.sni) { $lines.Add('    sni: ' + (Protect-YamlValue $Fields.sni)) }
            if ($Fields.ContainsKey('skip-cert-verify')) { $lines.Add('    skip-cert-verify: ' + ($Fields['skip-cert-verify'].ToString().ToLowerInvariant())) }
            # A flow-style source value keeps its brackets; strip them so the list is not nested.
            if ($Fields.ContainsKey('alpn') -and $Fields.alpn) { $lines.Add('    alpn: [' + (([string]($Fields.alpn -join ', ')).Trim().TrimStart('[').TrimEnd(']')) + ']') }
            if ($Fields.ContainsKey('udp')) { $lines.Add('    udp: ' + ($Fields.udp.ToString().ToLowerInvariant())) }
            if ($Target -eq 'mihomo') {
                if ($CheckInterval -ge 0) { $lines.Add('    idle-session-check-interval: ' + $CheckInterval) }
                if ($IdleTimeout -ge 0) { $lines.Add('    idle-session-timeout: ' + $IdleTimeout) }
                if ($MinIdle -ge 0) { $lines.Add('    min-idle-session: ' + $MinIdle) }
            }
        }
        'ss' {
            $lines.Add('    cipher: ' + (Protect-YamlValue $Fields.cipher))
            $lines.Add('    password: ' + (Protect-YamlValue $Fields.password))
            $lines.Add('    udp: false')
        }
        'vless' {
            $lines.Add('    uuid: ' + (Protect-YamlValue $Fields.uuid))
            $lines.Add('    tls: ' + ($Fields.ContainsKey('tls') -and $Fields.tls -eq 'true').ToString().ToLowerInvariant())
            $sniKey = if ($Target -eq 'mihomo') { 'servername' } else { 'server-name' }
            if ($Fields.ContainsKey('servername') -and $Fields.servername) { $lines.Add('    ' + $sniKey + ': ' + (Protect-YamlValue $Fields.servername)) }
            if ($Fields.ContainsKey('flow') -and $Fields.flow) { $lines.Add('    flow: ' + (Protect-YamlValue $Fields.flow)) }
            $lines.Add('    network: tcp')
            if ($Fields.ContainsKey('reality-opts') -and $Fields['reality-opts'] -match 'public-key\s*:\s*([^,}\s]+)') {
                $publicKey = $Matches[1].Trim("'", '"')
                # short-id belongs inside reality-opts; subscriptions carry it there,
                # exit files pass it as a separate field.
                $shortId = if ($Fields.ContainsKey('short-id')) { [string]$Fields['short-id'] } else { '' }
                if (-not $shortId -and $Fields['reality-opts'] -match 'short-id\s*:\s*([^,}\s]+)') { $shortId = $Matches[1].Trim("'", '"') }
                $lines.Add('    reality-opts:')
                $lines.Add('      public-key: ' + (Protect-YamlValue $publicKey))
                if ($shortId) { $lines.Add('      short-id: ' + (Protect-YamlValue $shortId)) }
            }
            if ($Target -eq 'mihomo' -and $Fields.ContainsKey('client-fingerprint') -and $Fields['client-fingerprint']) {
                $lines.Add('    client-fingerprint: ' + (Protect-YamlValue $Fields['client-fingerprint']))
            }
            $lines.Add('    udp: false')
        }
        'hysteria2' {
            $lines.Add('    password: ' + (Protect-YamlValue $Fields.password))
            if ($Fields.ContainsKey('sni') -and $Fields.sni) { $lines.Add('    sni: ' + (Protect-YamlValue $Fields.sni)) }
            if ($Fields.ContainsKey('skip-cert-verify')) { $lines.Add('    skip-cert-verify: ' + ($Fields['skip-cert-verify'].ToString().ToLowerInvariant())) }
            $lines.Add('    udp: false')
        }
        default { throw "Unsupported front type for profile generation: $($Fields.type)" }
    }
    if ($ViaName) {
        if ($Target -eq 'clashrs') { $lines.Add('    connect-via: ' + (Protect-YamlValue $ViaName)) }
        else { $lines.Add('    dialer-proxy: ' + (Protect-YamlValue $ViaName)) }
    }
    return $lines
}

function New-ProfileText {
    param([int] $Port, [object[]] $ProxyBlocks, [string] $ExitName, [string] $Target)
    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('# Nextfo core-comparison profile. Contains secrets. Keep outside git.')
    $lines.Add('socks-port: ' + $Port)
    $lines.Add('bind-address: 127.0.0.1')
    $lines.Add('allow-lan: false')
    $lines.Add('mode: rule')
    $lines.Add('log-level: info')
    $lines.Add('ipv6: false')
    $lines.Add('proxies:')
    foreach ($block in $ProxyBlocks) { foreach ($l in $block) { $lines.Add($l) } }
    $lines.Add('rules:')
    $lines.Add('  - MATCH,' + $ExitName)
    return ($lines -join "`n") + "`n"
}

function Get-EgressFingerprint {
    param([string] $Value)
    if ([string]::IsNullOrWhiteSpace($Value)) { return 'NOT_CONFIGURED' }
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        $bytes = [System.Text.Encoding]::UTF8.GetBytes($Value.Trim())
        return ('egress-' + [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '').Substring(0, 12).ToLowerInvariant())
    } finally { $sha.Dispose() }
}

# ---------------- main ----------------
$exitPath = Expand-NextfoPath $ExitFile
if (-not (Test-Path -LiteralPath $exitPath -PathType Leaf)) { throw "Exit file not found: $exitPath" }
$landing = Read-ExitLanding -Path $exitPath
$subPath = Expand-NextfoPath $SubscriptionFile
$nodes = if ($subPath) { Read-SubscriptionNodes -Path $subPath } else { @() }

if ($LandingFromSubscription) {
    if ($nodes.Count -eq 0) { throw 'LandingFromSubscription requires -SubscriptionFile with proxy entries' }
    $candidates = @($nodes | Where-Object { $_.type -eq $LandingType })
    if ($LandingNamePattern) {
        $matched = @($candidates | Where-Object { $_.name -like "*$LandingNamePattern*" })
        if ($matched.Count -gt 0) { $candidates = $matched }
    }
    if ($candidates.Count -eq 0) { throw "No subscription landing of type '$LandingType' matched pattern '$LandingNamePattern'" }
    $node = $candidates[0]
    $exitFields = @{}
    foreach ($k in $node.PSObject.Properties.Name) { if (-not $k.StartsWith('_')) { $exitFields[$k] = $node.$k } }
    $exitFields['name'] = 'nextfo-exit'
    $exitFields['type'] = $node.type
    $exitFields['port'] = [int]$node.port
    if ($node.type -eq 'ss') { $exitFields['cipher'] = $node.cipher }
    if ($node.type -eq 'vless') {
        $exitFields['tls'] = if ($node.PSObject.Properties.Name -contains 'tls') { $node.tls.ToString().ToLowerInvariant() } else { 'false' }
        $exitFields['servername'] = if ($node.PSObject.Properties.Name -contains 'servername') { $node.servername } else { '' }
    }
    if ($node.type -eq 'hysteria2' -and -not ($node.PSObject.Properties.Name -contains 'password')) {
        $exitFields['password'] = $node.auth
    }
    $landingNodeIndex = $node._index
} else {
    $exitFields = @{
        name = 'nextfo-exit'
        type = $landing.protocol.ToLowerInvariant()
        server = $landing.server
        port = [int]$landing.port
    }
    if ($exitFields.type -eq 'ss-aead') { $exitFields.type = 'ss' }
    if ($exitFields.type -eq 'ss') {
        $exitFields['cipher'] = $landing.method
        $exitFields['password'] = $landing.password
    } elseif ($exitFields.type -in @('vless', 'vless-reality')) {
        $exitFields['type'] = 'vless'
        $exitFields['uuid'] = $landing.uuid
        $exitFields['tls'] = 'true'
        $exitFields['servername'] = $landing.server_name
        $exitFields['flow'] = if ($landing.ContainsKey('flow')) { $landing.flow } else { 'xtls-rprx-vision' }
        $exitFields['reality-opts'] = 'public-key: ' + $landing.public_key
        $exitFields['short-id'] = $landing.short_id
    } else { throw "Landing protocol not supported for connect profiles: $($exitFields.type)" }
    $landingNodeIndex = -1
}

if ($ListFronts) {
    $nodes | Where-Object { $_.type -match '^(anytls|ss|vless|hysteria2)$' } | ForEach-Object {
        $node = $_
        [pscustomobject]@{ index = $node._index; type = $node.type; name = $node.name }
    } | Format-Table -AutoSize | Out-String | Write-Output
    return
}

$outDir = Test-OutsideGitRepo $OutputDirectory
if (-not (Test-Path -LiteralPath $outDir)) { New-Item -ItemType Directory -Path $outDir -Force | Out-Null }

$front = $null
if ($FrontType -ne 'none' -and $nodes.Count -gt 0) {
    $candidates = @($nodes | Where-Object { $_.type -eq $FrontType })
    if ($FrontNamePattern) {
        $matched = @($candidates | Where-Object { $_.name -like "*$FrontNamePattern*" })
        if ($matched.Count -gt 0) { $candidates = $matched }
    }
    if ($candidates.Count -eq 0) { throw "No usable front of type '$FrontType' matched pattern '$FrontNamePattern'" }
    $front = $candidates[0]
}

$frontName = if ($front) { 'nextfo-front' } else { $null }
$deltas = New-Object System.Collections.Generic.List[string]
if ($front -and $front.type -eq 'vless' -and ($front.PSObject.Properties.Name -contains 'client-fingerprint')) {
    $deltas.Add('client-fingerprint: present in source node; emitted only for Mihomo (clash-rs v0.10.12 does not support it)')
}
$deltas.Add('chain field: connect-via (clash-rs) vs dialer-proxy (Mihomo); semantically equivalent front-reference fields')

$results = @()
$profiles = @(
    @{ target = 'clashrs'; port = $ClashRsPort; file = 'clashrs.yaml' },
    @{ target = 'mihomo'; port = $MihomoPort; file = 'mihomo.yaml' }
)
foreach ($p in $profiles) {
    $blocks = New-Object System.Collections.Generic.List[object]
    if ($front) {
        $ff = @{}
        foreach ($k in $front.PSObject.Properties.Name) { if (-not $k.StartsWith('_')) { $ff[$k] = $front.$k } }
        $ff['name'] = $frontName
        $blocks.Add((New-ProxyBlock -Fields $ff -Target $p.target -CheckInterval $IdleSessionCheckInterval -IdleTimeout $IdleSessionTimeout -MinIdle $MinIdleSession))
    }
    $blocks.Add((New-ProxyBlock -Fields $exitFields -Target $p.target -ViaName $frontName))
    $text = New-ProfileText -Port $p.port -ProxyBlocks $blocks.ToArray() -ExitName 'nextfo-exit' -Target $p.target
    $path = Join-Path $outDir $p.file
    [System.IO.File]::WriteAllText($path, $text, (New-Object System.Text.UTF8Encoding($false)))
    $results += [pscustomobject]@{
        target = $p.target
        configPath = $path
        port = $p.port
        chain = if ($front) { "$($front.type)->$($exitFields.type)" } else { "$($exitFields.type) single-hop" }
    }
}

$metadata = [ordered]@{
    generatedAtUtc = [DateTime]::UtcNow.ToString('o')
    runId = [System.IO.Path]::GetFileName($outDir)
    exitProtocol = $exitFields.type
    exitNodeIndex = $landingNodeIndex
    frontType = if ($front) { $front.type } else { 'NONE' }
    frontIndex = if ($front) { $front._index } else { -1 }
    frontServerFingerprint = if ($front) { Get-EgressFingerprint $front.server } else { 'NONE' }
    exitServerFingerprint = Get-EgressFingerprint $exitFields.server
    egressFingerprint = Get-EgressFingerprint $ExpectedEgress
    parameterDeltas = $deltas.ToArray()
    profiles = $results
}
$metaPath = Join-Path $outDir 'metadata.json'
$metadata | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $metaPath -Encoding UTF8

$results | Format-Table -AutoSize | Out-String | Write-Output
Write-Output ("Metadata: " + $metaPath)
