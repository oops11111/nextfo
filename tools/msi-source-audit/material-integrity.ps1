# Audit data only. No Cargo, network, cache/source reads, or license decisions.
Set-StrictMode -Version Latest
function Assert-R4($condition, [string]$message) {
    if (-not $condition) { throw "R4 material integrity: $message" }
}
function Assert-R4Keys($value, [string[]]$allowed, [string[]]$required) {
    Assert-R4 ($value -is [System.Collections.IDictionary]) 'object required'
    foreach ($key in $value.Keys) { Assert-R4 ($key -cin $allowed) "unexpected field $key" }
    foreach ($key in $required) { Assert-R4 ($value.Contains($key)) "missing field $key" }
}
function Assert-R4Hash($value) {
    Assert-R4 ($value -is [string] -and $value -cmatch '^[0-9a-f]{64}$') 'lowercase SHA-256 required'
}
function Assert-R4Path($value) {
    Assert-R4 ($value -is [string] -and $value.Length -gt 0) 'relative path required'
    Assert-R4 ($value -notmatch '[\\:%?#\x00-\x1f]' -and -not $value.StartsWith('/')) 'unsafe relative path'
    foreach ($part in $value.Split('/')) {
        Assert-R4 ($part -notin @('', '.', '..') -and $part -notmatch '[. ]$') 'unsafe path segment'
    }
}
function Assert-R4Rows($rows, [string[]]$extraKeys = @()) {
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($row in $rows) {
        Assert-R4Keys $row (@('path','bytes','sha256') + $extraKeys) (@('path','bytes','sha256') + $extraKeys)
        Assert-R4Path $row.path
        Assert-R4 ($seen.Add($row.path)) 'duplicate/case-colliding material path'
        Assert-R4Hash $row.sha256
        Assert-R4 ($row.bytes -is [long] -or $row.bytes -is [int]) 'integer byte count required'
        Assert-R4 ($row.bytes -ge 0) 'negative byte count'
    }
}
function Test-R4MaterialIntegrity($inventory, $zstd, $lzma, [string]$zstdHash, [string]$lzmaHash) {
    Assert-R4Keys $inventory @('schema','nextfo_base','embala_commit','upstream_lock_sha256','graph_run','graph_artifact','graph_artifact_digest','graph_root_counts','scope','registry_packages','workspace_packages','workspace_root_license_sha256') @('schema','nextfo_base','embala_commit','upstream_lock_sha256','graph_run','graph_artifact','graph_artifact_digest','graph_root_counts','scope','registry_packages','workspace_packages','workspace_root_license_sha256')
    Assert-R4 ($inventory.schema -ceq 'r4-cli-setup-source-material-facts-v1') 'inventory schema'
    foreach ($key in @('nextfo_base','embala_commit')) { Assert-R4 ($inventory[$key] -cmatch '^[0-9a-f]{40}$') 'commit identity' }
    foreach ($key in @('upstream_lock_sha256','graph_artifact_digest','workspace_root_license_sha256')) { Assert-R4Hash $inventory[$key] }
    Assert-R4 ($inventory.embala_commit -ceq 'a9da33563504e8b9848b8159d95e817aa5cb18d5') 'fixed embala revision'
    Assert-R4 ($inventory.registry_packages.Count -eq 215 -and $inventory.workspace_packages.Count -eq 7) 'package counts'
    Assert-R4Keys $inventory.graph_root_counts @('embala','embala-setup','embala-setup-runtime') @('embala','embala-setup','embala-setup-runtime')
    foreach ($pair in @(@('embala',206,206),@('embala-setup',89,92),@('embala-setup-runtime',59,59))) {
        $actual = $inventory.graph_root_counts[$pair[0]]
        Assert-R4 ($actual.Count -eq 2 -and $actual[0] -eq $pair[1] -and $actual[1] -eq $pair[2]) 'root graph counts'
    }
    $ids = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    $dev = @(); $materialCount = 0; $special = @{}
    $registryKeys = @('name','version','scope','source','archive_bytes','manifest_sha256','license','license_file','materials','status','official_archive_url','lock_checksum','observed_archive_sha256','exact_vcs_root_followup','static_selection_followup')
    foreach ($row in $inventory.registry_packages) {
        Assert-R4Keys $row $registryKeys ($registryKeys | Where-Object { $_ -notin @('exact_vcs_root_followup','static_selection_followup') })
        Assert-R4 ($row.name -cmatch '^[a-zA-Z0-9_-]+$' -and $row.version -cmatch '^[0-9][a-zA-Z0-9.+-]*$') 'package name/version'
        Assert-R4 ($row.source -ceq 'registry+https://github.com/rust-lang/crates.io-index') 'registry source'
        Assert-R4 ($ids.Add("$($row.source)#$($row.name)@$($row.version)")) 'duplicate package identity'
        Assert-R4 ($row.scope -cin @('production','dev_only')) 'scope enum'
        if ($row.scope -ceq 'dev_only') { $dev += "$($row.name)@$($row.version)" }
        foreach ($key in @('manifest_sha256','lock_checksum','observed_archive_sha256')) { Assert-R4Hash $row[$key] }
        Assert-R4 ($row.lock_checksum -ceq $row.observed_archive_sha256) 'archive/lock digest mismatch'
        Assert-R4 ($row.archive_bytes -is [long] -or $row.archive_bytes -is [int]) 'archive size type'
        Assert-R4 ($row.archive_bytes -gt 0) 'archive size'
        Assert-R4 ($row.status -ceq 'identity-and-material-observed-not-cleared') 'status must retain not-cleared'
        Assert-R4 ($row.license -is [string] -and $row.license.Length -gt 0 -and $row.license.Length -le 200 -and $row.license -cmatch '^[a-zA-Z0-9 .()+/-]+$') 'bounded license declaration required'
        if ($null -ne $row.license_file) { Assert-R4Path $row.license_file }
        $url = "https://static.crates.io/crates/$($row.name)/$($row.name)-$($row.version).crate"
        Assert-R4 ($row.official_archive_url -ceq $url) 'official archive URL identity'
        Assert-R4Rows $row.materials
        $materialCount += $row.materials.Count
        $special["$($row.name)@$($row.version)"] = $row
        if ($row.Contains('exact_vcs_root_followup')) {
            Assert-R4 ($row.name -ceq 'mlua-sys' -and $row.version -ceq '0.13.0') 'unexpected VCS exception'
            $f = $row.exact_vcs_root_followup
            Assert-R4Keys $f @('commit','path_in_vcs','license_path','scope','license','url','license_git_blob','license_sha256','license_bytes','archive_original_manifest_git_blob') @('commit','path_in_vcs','license_path','scope','license','url','license_git_blob','license_sha256','license_bytes','archive_original_manifest_git_blob')
            Assert-R4Path $f.path_in_vcs; Assert-R4Path $f.license_path; Assert-R4Hash $f.license_sha256
            Assert-R4 ($f.commit -ceq 'a186d461c7772aed4cb0a9fa1d1899121c6450e7' -and $f.path_in_vcs -ceq 'mlua-sys' -and $f.license_path -ceq 'LICENSE') 'VCS binding'
            Assert-R4 ($f.url -ceq "https://github.com/mlua-rs/mlua/blob/$($f.commit)/LICENSE") 'VCS URL'
            Assert-R4 ($f.scope -ceq 'repository-root; not included in published archive' -and $f.license -ceq $row.license -and $f.license_bytes -eq 1182) 'VCS material context'
            foreach ($k in @('license_git_blob','archive_original_manifest_git_blob')) { Assert-R4 ($f[$k] -cmatch '^[0-9a-f]{40}$') 'Git blob' }
        }
        if ($row.materials.Count -eq 0) { Assert-R4 ($row.Contains('exact_vcs_root_followup')) 'missing material without exact follow-up' }
        if ($row.Contains('static_selection_followup')) { Assert-R4 ($row.name -ceq 'zstd-sys') 'unexpected static follow-up' }
    }
    Assert-R4 ($materialCount -eq 399) 'material count'
    Assert-R4 (($dev | Sort-Object) -join ',' -ceq 'fastrand@2.5.0,once_cell@1.21.4,tempfile@3.27.0') 'dev-only identities'
    $workspaceNames = @()
    foreach ($row in $inventory.workspace_packages) {
        Assert-R4Keys $row @('name','version_workspace','license_workspace','materials') @('name','version_workspace','license_workspace','materials')
        $workspaceNames += $row.name
        foreach ($key in @('version_workspace','license_workspace')) {
            Assert-R4Keys $row[$key] @('workspace') @('workspace')
            Assert-R4 ($row[$key].workspace -is [bool] -and $row[$key].workspace) 'workspace inheritance'
        }
        Assert-R4Rows $row.materials
        $expectedMaterials = if ($row.name -cin @('embala','embala-msi','embala-nupkg','embala-pkg')) { 1 } else { 0 }
        Assert-R4 ($row.materials.Count -eq $expectedMaterials) 'workspace material cardinality'
        foreach ($m in $row.materials) {
            Assert-R4 ($m.path -ceq "crates/$($row.name)/LICENSE" -and $m.sha256 -ceq $inventory.workspace_root_license_sha256 -and $m.bytes -eq 1073) 'workspace material scope/digest'
        }
    }
    Assert-R4 (($workspaceNames | Sort-Object) -join ',' -ceq 'embala,embala-msi,embala-nupkg,embala-pkg,embala-setup,embala-setup-overlay,embala-setup-runtime') 'workspace identities'
    Assert-R4Hash $zstdHash; Assert-R4Hash $lzmaHash
    Assert-R4 ($lzmaHash -ceq '2fa34480fa876528c019d6e9ecdd68bbbc9f8d83b7c8c22ce9f9b62d02e0d948') 'fixed lzma manifest digest'
    Assert-R4 ($lzma.Count -eq 73) 'lzma count'
    $paths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($path in $lzma) { Assert-R4Path $path; Assert-R4 ($paths.Add($path) -and $path.StartsWith('xz-5.2/src/') -and $path.EndsWith('.c')) 'lzma input identity' }
    Assert-R4Keys $zstd @('schema','package','archive_sha256','target','selected_features','assumptions','selection','c_inputs','header_context','rust_inputs','control_and_materials') @('schema','package','archive_sha256','target','selected_features','assumptions','selection','c_inputs','header_context','rust_inputs','control_and_materials')
    Assert-R4 ($zstd.schema -ceq 'r4-zstd-static-inputs-v1' -and $zstd.package -ceq 'zstd-sys-2.2.0+zstd.1.6.0' -and $zstd.target -ceq 'x86_64-pc-windows-msvc') 'zstd selection identity'
    Assert-R4 ($zstd.selected_features.Count -eq 1 -and $zstd.selected_features[0] -ceq 'std') 'zstd features'
    $zrow = $special['zstd-sys@2.2.0+zstd.1.6.0']; $follow = $zrow.static_selection_followup
    Assert-R4 ($zstd.archive_sha256 -ceq $zrow.lock_checksum) 'zstd archive chain'
    Assert-R4Keys $follow @('source_input_manifest','source_input_manifest_sha256','selected_features','target','selected_c_inputs','header_context_files','conclusion','environment_limit') @('source_input_manifest','source_input_manifest_sha256','selected_features','target','selected_c_inputs','header_context_files','conclusion','environment_limit')
    Assert-R4Path $follow.source_input_manifest
    Assert-R4 ($follow.source_input_manifest -ceq 'release-r4-zstd-static-inputs.json' -and $follow.source_input_manifest_sha256 -ceq $zstdHash) 'repository manifest digest chain'
    Assert-R4 ($follow.target -ceq $zstd.target -and $follow.selected_features.Count -eq 1 -and $follow.selected_features[0] -ceq 'std') 'cross-reference target/features'
    $paths.Clear()
    $groups = @(@('c_inputs',25,'c-input'),@('header_context',38,'header-context'),@('rust_inputs',2,'rust-input'),@('control_and_materials',7,'control/material'))
    foreach ($group in $groups) {
        $rows = $zstd[$group[0]]
        Assert-R4 ($rows.Count -eq $group[1]) 'zstd group count'
        Assert-R4Rows $rows @('kind','license_observation')
        foreach ($m in $rows) {
            Assert-R4 ($paths.Add($m.path) -and $m.kind -ceq $group[2]) 'zstd duplicate/kind'
            $observation = if ($group[2] -in @('c-input','header-context')) { 'file header offers BSD-style OR GPLv2' } else { 'scope described in report' }
            Assert-R4 ($m.license_observation -ceq $observation) 'bounded observation label'
        }
    }
    Assert-R4 ($follow.selected_c_inputs -eq 25 -and $follow.header_context_files -eq 38) 'follow-up counts'
    foreach ($material in $zrow.materials) {
        $matches = @($zstd.control_and_materials | Where-Object path -CEQ $material.path)
        Assert-R4 ($matches.Count -eq 1 -and $matches[0].sha256 -ceq $material.sha256 -and $matches[0].bytes -eq $material.bytes) 'material cross-reference'
    }
    $manifest = @($zstd.control_and_materials | Where-Object path -CEQ 'Cargo.toml')
    Assert-R4 ($manifest.Count -eq 1 -and $manifest[0].sha256 -ceq $zrow.manifest_sha256) 'manifest cross-reference'
}
function Read-R4MaterialDocuments([string]$repositoryRoot) {
    $root = [IO.Path]::GetFullPath($repositoryRoot)
    $report = Join-Path $root 'docs/reports'
    $docs = @{}
    foreach ($pair in @(@('inventory','release-r4-cli-source-material-facts.json'),@('zstd','release-r4-zstd-static-inputs.json'),@('lzma','release-r4-lzma-static-c-inputs.json'))) {
        # Fixed names only: no data-provided path is opened or followed.
        $file = Join-Path $report $pair[1]
        foreach ($path in @($root,(Join-Path $root 'docs'),$report,$file)) {
            Assert-R4 (((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0) 'reparse path rejected'
        }
        $bytes = [IO.File]::ReadAllBytes($file)
        Assert-R4 (-not ($bytes.Length -ge 3 -and $bytes[0] -eq 239 -and $bytes[1] -eq 187 -and $bytes[2] -eq 191)) 'BOM'
        $text = [Text.UTF8Encoding]::new($false,$true).GetString($bytes)
        Assert-R4 (-not $text.Contains("`r")) 'canonical LF required'
        $docs[$pair[0]] = ConvertFrom-Json -InputObject $text -AsHashtable
        $docs["$($pair[0])Hash"] = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
    }
    return $docs
}
