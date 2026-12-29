# Package only a verified archive and freshly built host files. No installation.
param(
    [Parameter(Mandatory)][string]$OutputRoot,
    [Parameter(Mandatory)][string]$Archive,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string]$Sha256
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$stage = (Resolve-Path -LiteralPath $OutputRoot).Path
if ($Archive -match '^https://') {
    $uri = [uri]$Archive
    if ($uri.UserInfo -or $uri.Query -or $uri.Fragment) { throw 'Use a public HTTPS asset without credentials' }
    $Archive = Join-Path $stage 'inputs.zip'
    Invoke-WebRequest -Uri $uri -OutFile $Archive
}
if ((Get-FileHash -LiteralPath $Archive).Hash -ne $Sha256) { throw 'Package input SHA-256 mismatch' }
$pin = (Get-Content "$PSScriptRoot/sidecar.sha256" -Raw).Trim()
$commit = (Get-Content "$stage/commit.txt" -Raw).Trim()
if ($commit -ne (git rev-parse HEAD)) { throw 'Host commit mismatch' }
$inputDir = New-Item -ItemType Directory -Path "$stage/input"
$zip = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath $Archive).Path)
try {
    $paths = foreach ($entry in $zip.Entries) {
        $name = $entry.FullName
        if ($name -cnotmatch '^(LICENSE|clash-rs\.exe|licenses/[\w./+-]+)$' -or $name.Contains('..')) {
            throw 'Unexpected archive entry'
        }
        $name
    }
} finally { $zip.Dispose() }
[IO.Compression.ZipFile]::ExtractToDirectory((Resolve-Path -LiteralPath $Archive).Path, $inputDir.FullName)
if ((Get-FileHash "$stage/input/clash-rs.exe").Hash -ne $pin) { throw 'Sidecar pin mismatch' }
if ((Get-FileHash "$stage/input/LICENSE").Hash -ne (Get-FileHash LICENSE).Hash) { throw 'Project license mismatch' }
foreach ($file in 'runtime-NOTICE.md','ui-cli-recipient-materials/NOTICE.md','fix14-sidecar/NOTICE.md','recipient-materials/wintun/LICENSE.txt') {
    if (!(Get-Item -LiteralPath "$stage/input/licenses/$file").Length) { throw 'Empty license material' }
}
foreach ($bin in 'nextfo-cli.exe','nextfo-ui.exe') {
    Copy-Item -LiteralPath "$stage/host/$bin" -Destination $inputDir.FullName
}
@("Unsigned Nextfo Windows x64 build $commit", "clash-rs SHA-256 $pin",
  'Historical notice references identify earlier builds. This build is for testing only.') |
    Set-Content "$stage/input/BUILD.txt" -Encoding ascii
$paths = @($paths) + @('nextfo-cli.exe','nextfo-ui.exe','BUILD.txt')
$paths | Set-Content "$stage/list.txt" -Encoding utf8NoBOM
Push-Location $stage
try {
    ./make.exe Nextfo-Fix20-x64.msi
    ./verify.exe
    New-Item -ItemType Directory expanded | Out-Null
    expand.exe -F:* readback.cab expanded | Out-Null
    if (@(Get-ChildItem expanded -File).Count -ne $paths.Count) { throw 'CAB count mismatch' }
    for ($i = 0; $i -lt $paths.Count; $i++) {
        if ((Get-FileHash -LiteralPath "input/$($paths[$i])").Hash -ne (Get-FileHash "expanded/F$($i+1)").Hash) {
            throw "CAB member mismatch at index $i"
        }
    }
    Write-Output "Verified $($paths.Count) CAB members"
    $out = New-Item -ItemType Directory package
    $msi = Copy-Item Nextfo-Fix20-x64.msi "$($out.FullName)/Nextfo-x64-$commit.msi" -PassThru
    $updater = Join-Path $out.FullName 'Nextfo-Update.exe'
    $old = $env:NEXTFO_UPDATE_MSI
    try {
        $env:NEXTFO_UPDATE_MSI = $msi.FullName
        rustc --edition 2021 -D warnings -C target-feature=+crt-static -O "$PSScriptRoot/update.rs" -o $updater -C "link-arg=$stage/Nextfo.res"
    } finally { $env:NEXTFO_UPDATE_MSI = $old }
    $probe = Start-Process -FilePath $updater -ArgumentList '--verify-only' -WindowStyle Hidden -Wait -PassThru
    if ($probe.ExitCode -ne 0) { throw 'Embedded update verification failed' }
    @("$((Get-FileHash $msi.FullName).Hash)  $($msi.Name)",
      "$((Get-FileHash $updater).Hash)  Nextfo-Update.exe") | Set-Content package/SHA256SUMS.txt -Encoding ascii
} finally { Pop-Location }
