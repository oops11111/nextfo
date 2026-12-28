# Run in PowerShell 7 from the repository root with the Windows x64 SDK.
param([Parameter(Mandatory)][string]$OutputRoot)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
$env:RUSTFLAGS = '-D warnings -C target-feature=+crt-static'
$env:NEXTFO_BUILD_CLASH_RS_SHA256 = (Get-Content "$PSScriptRoot/sidecar.sha256" -Raw).Trim()
$stage = (New-Item -ItemType Directory -Path $OutputRoot).FullName
$hostDir = New-Item -ItemType Directory -Path "$stage/host"
$rc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\rc.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
if (!$rc) { throw 'Windows SDK x64 resource compiler missing' }
Push-Location $PSScriptRoot
try {
    & $rc.FullName /nologo /fo "$stage/Nextfo.res" Nextfo.rc
} finally { Pop-Location }
foreach ($bin in 'nextfo-cli','nextfo-ui') {
    cargo rustc --locked --release -p $bin --bin $bin -- -C "link-arg=$stage/Nextfo.res"
    Copy-Item -LiteralPath "target/release/$bin.exe" -Destination $hostDir.FullName
}
cargo build --release --locked -p nextfo-service --example msi_remove
Copy-Item -LiteralPath target/release/examples/msi_remove.dll -Destination $stage
Copy-Item -LiteralPath "$PSScriptRoot/Nextfo.ico" -Destination $stage
foreach ($tool in 'make','verify') {
    rustc --edition 2021 -D warnings -C target-feature=+crt-static -O "$PSScriptRoot/$tool.rs" -o "$stage/$tool.exe"
}
git rev-parse HEAD | Set-Content "$stage/commit.txt" -Encoding ascii
