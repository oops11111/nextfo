$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'material-integrity.ps1')
$repository = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$baseline = Read-R4MaterialDocuments $repository
# Synthetic mutations of in-memory copies preserve real schema/field shapes.
# No test writes files, reads archives, starts Cargo/processes or calls native APIs.
$passed = 0
function Run-Case([string]$name, [scriptblock]$mutate, [bool]$reject = $true) {
    $d = ConvertFrom-Json -InputObject ($baseline | ConvertTo-Json -Depth 40) -AsHashtable
    & $mutate $d
    $failed = $false
    try {
        Test-R4MaterialIntegrity $d.inventory $d.zstd $d.lzma $d.zstdHash $d.lzmaHash
        Test-R4Lua54Integrity $d.inventory $d.inventoryHash $d.lua $d.luaHash
    }
    catch { $failed = $true }
    if ($failed -ne $reject) { throw "fixture result mismatch: $name" }
    $script:passed++
    Write-Output "PASS $name"
}
Run-Case 'committed valid snapshot' { param($d) } $false
Run-Case 'object key order irrelevant' {
    param($d)
    $original = $d.inventory.registry_packages[0]; $keys = @($original.Keys)
    [array]::Reverse($keys); $reordered = [ordered]@{}
    foreach ($key in $keys) { $reordered[$key] = $original[$key] }
    $d.inventory.registry_packages[0] = $reordered
} $false
Run-Case 'duplicate package identity' { param($d) $d.inventory.registry_packages[1] = $d.inventory.registry_packages[0] }
Run-Case 'bad observed hash' { param($d) $d.inventory.registry_packages[0].observed_archive_sha256 = 'a' * 64 }
Run-Case 'malformed digest' { param($d) $d.inventory.registry_packages[0].lock_checksum = 'ABC' }
Run-Case 'wrong registry source' { param($d) $d.inventory.registry_packages[0].source = 'git+https://example.invalid/repo' }
Run-Case 'wrong archive URL' { param($d) $d.inventory.registry_packages[0].official_archive_url = 'https://example.invalid/file' }
Run-Case 'scope missing' { param($d) $d.inventory.registry_packages[0].Remove('scope') }
Run-Case 'invalid scope' { param($d) $d.inventory.registry_packages[0].scope = 'released' }
Run-Case 'production mislabeled dev' { param($d) $d.inventory.registry_packages[0].scope = 'dev_only' }
Run-Case 'cleared status rejected' { param($d) $d.inventory.registry_packages[0].status = 'license-cleared' }
Run-Case 'text excerpt rejected' { param($d) $d.inventory.registry_packages[0].materials[0].first_lines = 'synthetic forbidden text' }
Run-Case 'unknown top-level field' { param($d) $d.inventory.raw_text = 'synthetic' }
Run-Case 'negative bytes' { param($d) $d.inventory.registry_packages[0].materials[0].bytes = -1 }
Run-Case 'noninteger bytes' { param($d) $d.inventory.registry_packages[0].materials[0].bytes = '10' }
Run-Case 'duplicate material' { param($d) $d.inventory.registry_packages[0].materials[1] = $d.inventory.registry_packages[0].materials[0] }
Run-Case 'case collision' { param($d) $d.inventory.registry_packages[0].materials[1].path = $d.inventory.registry_packages[0].materials[0].path.ToLowerInvariant() }
foreach ($path in @('../LICENSE','/LICENSE','C:/LICENSE','C:\LICENSE','folder\LICENSE','folder/../LICENSE','folder//LICENSE','./LICENSE','folder/%2e%2e/LICENSE','folder/NAME.')) {
    $unsafe = $path
    Run-Case "unsafe material path $path" { param($d) $d.inventory.registry_packages[0].materials[0].path = $unsafe }
}
Run-Case 'unexpected empty materials' { param($d) $d.inventory.registry_packages[0].materials = @() }
Run-Case 'VCS exception source mismatch' { param($d) ($d.inventory.registry_packages | Where-Object name -EQ 'mlua-sys').exact_vcs_root_followup.commit = 'a' * 40 }
Run-Case 'workspace identity duplicate' { param($d) $d.inventory.workspace_packages[1].name = $d.inventory.workspace_packages[0].name }
Run-Case 'workspace inheritance missing' { param($d) $d.inventory.workspace_packages[0].license_workspace.workspace = $false }
Run-Case 'workspace material removed' { param($d) $d.inventory.workspace_packages[0].materials = @() }
Run-Case 'VCS context missing scope' { param($d) ($d.inventory.registry_packages | Where-Object name -EQ 'mlua-sys').exact_vcs_root_followup.Remove('scope') }
Run-Case 'workspace material digest mismatch' { param($d) $d.inventory.workspace_packages[0].materials[0].sha256 = 'b' * 64 }
Run-Case 'graph counts drift' { param($d) $d.inventory.graph_root_counts.embala[0] = 205 }
Run-Case 'lzma digest drift' { param($d) $d.lzmaHash = '0' * 64 }
Run-Case 'lzma traversal' { param($d) $d.lzma[0] = '../fake.c' }
Run-Case 'lzma duplicate' { param($d) $d.lzma[1] = $d.lzma[0] }
Run-Case 'zstd digest chain drift' { param($d) $d.zstdHash = '0' * 64 }
Run-Case 'zstd input link traversal' { param($d) ($d.inventory.registry_packages | Where-Object name -EQ 'zstd-sys').static_selection_followup.source_input_manifest = '../release-r4-zstd-static-inputs.json' }
Run-Case 'zstd archive mismatch' { param($d) $d.zstd.archive_sha256 = '0' * 64 }
Run-Case 'zstd feature drift' { param($d) $d.zstd.selected_features = @('std','legacy') }
Run-Case 'zstd count drift' { param($d) $d.zstd.c_inputs = @($d.zstd.c_inputs[1..24]) }
Run-Case 'zstd cross-group duplicate' { param($d) $d.zstd.rust_inputs[0].path = $d.zstd.c_inputs[0].path }
Run-Case 'zstd wrong kind' { param($d) $d.zstd.c_inputs[0].kind = 'header-context' }
Run-Case 'zstd raw text label' { param($d) $d.zstd.c_inputs[0].license_observation = 'synthetic long license text' }
Run-Case 'zstd material digest cross-reference' { param($d) ($d.zstd.control_and_materials | Where-Object path -CEQ 'LICENSE').sha256 = '0' * 64 }
Run-Case 'zstd manifest digest cross-reference' { param($d) ($d.zstd.control_and_materials | Where-Object path -CEQ 'Cargo.toml').sha256 = '0' * 64 }
Run-Case 'Lua digest drift' { param($d) $d.luaHash = '0' * 64 }
Run-Case 'Lua inventory chain drift' { param($d) $d.lua.inventory_sha256 = '0' * 64 }
Run-Case 'Lua wrong package' { param($d) $d.lua.packages[0].name = 'lua-other' }
Run-Case 'Lua duplicate package' { param($d) $d.lua.packages[1] = $d.lua.packages[0] }
Run-Case 'Lua wrong version' { param($d) $d.lua.packages[1].version = '551.0.1' }
Run-Case 'Lua wrong commit' { param($d) $d.lua.packages[1].vcs_commit = 'a' * 40 }
Run-Case 'Lua wrong source' { param($d) $d.lua.packages[1].source = 'git+https://example.invalid/source' }
Run-Case 'Lua archive mismatch' { param($d) $d.lua.packages[1].observed_archive_sha256 = '0' * 64 }
Run-Case 'Lua wrong VCS path' { param($d) $d.lua.packages[1].path_in_vcs = 'subdir' }
Run-Case 'Lua build false changed' { param($d) $d.lua.packages[1].manifest_build = 'build.rs' }
Run-Case 'LuaJIT native branch incorrectly selected' { param($d) $d.lua.selection.luajit_native_builder_selected = $true }
Run-Case 'Lua feature branch drift' { param($d) $d.lua.selection.mlua_sys_features = @('lua-src','luajit','luajit-src','vendored') }
Run-Case 'Lua traversal' { param($d) $d.lua.c_inputs[0].path = '../fake.c' }
Run-Case 'Lua absolute path' { param($d) $d.lua.c_inputs[0].path = 'C:/fake.c' }
Run-Case 'Lua duplicate input' { param($d) $d.lua.c_inputs[1] = $d.lua.c_inputs[0] }
Run-Case 'Lua C count drift' { param($d) $d.lua.c_inputs = @($d.lua.c_inputs[1..31]) }
Run-Case 'Lua header mislabeled actual include' { param($d) $d.lua.header_context[0].kind = 'preprocessor-proof' }
Run-Case 'Lua text fragment field' { param($d) $d.lua.c_inputs[0].first_lines = 'synthetic forbidden text' }
Run-Case 'Lua wrong observation' { param($d) $d.lua.c_inputs[0].observation = 'license cleared' }
Run-Case 'Lua bad hash format' { param($d) $d.lua.c_inputs[0].sha256 = 'not-a-hash' }
Run-Case 'Lua root material drift' { param($d) $d.lua.materials[0].sha256 = '0' * 64 }
Run-Case 'Lua header notice mismatch' { param($d) $d.lua.materials[1].sha256 = '0' * 64 }
# Reuse the fixed repository bytes; mutations below stay exclusively in memory.
$pbl = Read-R4WintunPbl $repository
function Run-PblCase([string]$name, [byte[]]$bytes, [bool]$reject = $true) {
    $failed = $false
    try { Test-R4WintunPblBytes $bytes }
    catch { $failed = $true }
    if ($failed -ne $reject) { throw "fixture result mismatch: $name" }
    $script:passed++
    Write-Output "PASS $name"
}
Run-PblCase 'Wintun PBL fixed expected bytes' $pbl $false
$changed = [byte[]]$pbl.Clone()
$changed[0] = $changed[0] -bxor 1
Run-PblCase 'Wintun PBL single-byte mutation' $changed
Run-PblCase 'Wintun PBL truncation' ([byte[]]$pbl[0..($pbl.Length - 2)])
$crlf = [Text.Encoding]::UTF8.GetBytes([Text.Encoding]::UTF8.GetString($pbl).Replace("`n", "`r`n"))
Run-PblCase 'Wintun PBL CRLF conversion' $crlf
$changed = [byte[]]$pbl.Clone()
$newline = [Array]::IndexOf($changed, [byte]10)
if ($newline -lt 0) { throw 'fixed PBL fixture has no LF' }
$changed[$newline] = 13
Run-PblCase 'Wintun PBL same-length newline mutation' $changed
Write-Output "R4 pure fixtures: $passed passed; no license clearance or package acceptance."
