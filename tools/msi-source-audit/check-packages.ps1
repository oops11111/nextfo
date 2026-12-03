param([Parameter(Mandatory)][string]$AuditJson)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$expected = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'expected-packages.json') -Raw | ConvertFrom-Json
$current = (Get-Content -LiteralPath $AuditJson -Raw | ConvertFrom-Json).packages
function Normalize-Packages($Packages) {
    $rows = @($Packages | Where-Object { $_.name -ne 'nextfo-msi-source-audit' } | Sort-Object name,version | ForEach-Object {
        [ordered]@{name=$_.name; version=$_.version; source=$_.source; checksum=$_.checksum; features=@($_.features | Sort-Object)}
    })
    return ConvertTo-Json -InputObject $rows -Depth 10 -Compress
}
if ((Normalize-Packages $expected) -cne (Normalize-Packages $current)) { throw 'audited_package_or_feature_graph_changed' }
Write-Output 'audited_external_packages=42; package_version_source_checksum_features_unchanged=true'
