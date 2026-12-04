param([Parameter(Mandatory)][string]$AuditJson)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'active-graph.ps1')
$baseline = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'active-packages.json') -Raw | ConvertFrom-Json
$current = Get-Content -LiteralPath $AuditJson -Raw | ConvertFrom-Json
if ($baseline.schema -cne 'windows-x64-active-tree-v1' -or $current.scope -cne 'active_tree_normal_build_package_feature_union' -or $current.target -cne $baseline.target) { throw 'active_contract_mismatch' }
if ($current.tree_contract.prefix -cne 'none' -or $current.tree_contract.format -cne '{p}|{f}' -or -not $current.tree_contract.no_dedupe -or ($current.tree_contract.edges -join ',') -cne 'normal,build') { throw 'active_tree_contract_mismatch' }
if ($current.lock_sha256.ToLowerInvariant() -cne $baseline.lock_sha256) { throw 'active_lock_hash_changed' }
if ((Get-FileHash -LiteralPath (Join-Path $PSScriptRoot 'expected-packages.json')).Hash.ToLowerInvariant() -cne $baseline.legacy_expected_sha256) { throw 'legacy_projection_bytes_changed' }
Assert-ActiveRecords $baseline.packages @($current.packages | Where-Object { $_.name -ne 'nextfo-msi-source-audit' })
Write-Output "audited_active_external_packages=$($baseline.packages.Count); source_checksum_features_unchanged=true; legacy_not_release_gate=true"
