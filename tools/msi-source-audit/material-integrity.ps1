# Audit data only. No Cargo, network, dependency-cache access or license decisions.
Set-StrictMode -Version Latest
function Assert-R4($condition, [string]$message) {
    if (-not $condition) { throw "R4 material integrity: $message" }
}
function Test-R4WintunPblBytes([byte[]]$bytes) {
    # Exact committed bytes: no decoding, line-ending normalization or clearance.
    Assert-R4 ($bytes.Length -eq 5347) 'Wintun PBL byte count'
    $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
    Assert-R4 ($hash -ceq '9aaf948856ce8845a762121306039ef09d0eeb4d9e4f4c355647d4081e818087') 'Wintun PBL SHA-256'
}
function Read-R4WintunPbl([string]$repositoryRoot) {
    $root = [IO.Path]::GetFullPath($repositoryRoot)
    $directory = Join-Path $root 'licenses'
    $file = Join-Path $directory 'wintun-prebuilt-binaries-license.txt'
    foreach ($path in @($root, $directory, $file)) {
        Assert-R4 (((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0) 'reparse path rejected'
    }
    return ,([IO.File]::ReadAllBytes($file))
}
# These six supplemental notice assets are fixed repository evidence bytes.
# This check asserts only byte identity; it does not decide license clearance.
function Get-R4SupplementalNoticeBindings {
    $bindings = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    $bindings.Add('licenses/deno-MIT.txt', @(1074, 'f62497fffecc0852960c8d3e6934b9db86d16396e9b604072e923892cae3a588'))
    $bindings.Add('licenses/rust-project-MIT.txt', @(1071, 'c9a75f18b9ab2927829a208fc6aa2cf4e63b8420887ba29cdb265d6619ae82d5'))
    $bindings.Add('licenses/flate2-Rust-BufReader-NOTICE.txt', @(711, '1db8ed621410bbc8b597c1984a40989c966709b73eb8f250e9ed26e4e087b0af'))
    $bindings.Add('licenses/simdutf8-SOURCE-ATTRIBUTION.txt', @(1358, 'aa7f89f0eefedf9f570ac05c8c6902557e4face9eab5729a5ae2afede48df247'))
    $bindings.Add('licenses/cfb-uppercase-SOURCE-ATTRIBUTION.txt', @(795, '9a1b9f23d3acbca45050c19a9f3e8d1c24e95c22dfa1550463c16aa154b8d93b'))
    $bindings.Add('licenses/icu4x-Unicode-3.0.txt', @(2195, 'f367c1b8e1aa262435251e442901da4607b4650e0e63a026f5044473ecfb90f2'))
    return $bindings
}
function Read-R4SupplementalNoticeFiles([string]$repositoryRoot) {
    $root = [IO.Path]::GetFullPath($repositoryRoot)
    $files = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    foreach ($relative in (Get-R4SupplementalNoticeBindings).Keys) {
        $path = $root
        foreach ($part in @('') + $relative.Split('/')) {
            if ($part.Length -gt 0) { $path = Join-Path $path $part }
            Assert-R4 (((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0) 'supplemental notice reparse path rejected'
        }
        $files.Add($relative, [IO.File]::ReadAllBytes($path))
    }
    return @{ files = $files }
}
function Test-R4SupplementalNoticeBytes($files) {
    $expected = Get-R4SupplementalNoticeBindings
    Assert-R4 ($files -is [Collections.IDictionary]) 'supplemental notice map required'
    Assert-R4 ($files.Count -eq $expected.Count) 'supplemental notice map cardinality'
    foreach ($path in $files.Keys) { Assert-R4 ($expected.ContainsKey([string]$path)) 'unexpected supplemental notice path' }
    foreach ($path in $expected.Keys) {
        Assert-R4 ($files.ContainsKey($path)) 'missing supplemental notice path'
        $bytes = $files[$path]
        Assert-R4 ($bytes -is [byte[]]) 'supplemental notice byte array required'
        Assert-R4 ($bytes.Length -eq $expected[$path][0]) 'supplemental notice byte count'
        $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
        Assert-R4 ($hash -ceq $expected[$path][1]) 'supplemental notice SHA-256'
    }
}
# Fixed repository material, not a final payload manifest or upstream provenance.
function Get-R4FontBindings {
    return @{
        'crates/nextfo-ui/assets/noto-sans-cjk-sc-subset.ttf' = @(70848, 'eb06229212c39b89e2fe10051aed7fe54f3f83a5963b3d4abae41aa489ba6834')
        'crates/nextfo-ui/assets/OFL-1.1-Noto-Sans-CJK.txt' = @(4301, '6a73f9541c2de74158c0e7cf6b0a58ef774f5a780bf191f2d7ec9cc53efe2bf2')
        'crates/nextfo-ui/assets/subset-unicodes.txt' = @(3038, '3371dbdc8297bc9bbbb844958da6b6089a4ac46464e54d01f80e86af954ba2da')
    }
}
function Test-R4EmbeddedFontBytes($files, [byte[]]$sourceBytes) {
    $expected = Get-R4FontBindings
    Assert-R4Keys $files @($expected.Keys) @($expected.Keys)
    foreach ($path in $expected.Keys) {
        $bytes = $files[$path]
        Assert-R4 ($bytes -is [byte[]]) 'font material byte array required'
        Assert-R4 ($bytes.Length -eq $expected[$path][0]) 'font material byte count'
        $hash = [Convert]::ToHexString([Security.Cryptography.SHA256]::HashData($bytes)).ToLowerInvariant()
        Assert-R4 ($hash -ceq $expected[$path][1]) 'font material SHA-256'
    }
    $source = [Text.UTF8Encoding]::new($false, $true).GetString($sourceBytes)
    foreach ($binding in @(
        @('EMBEDDED_CJK', 'pub const EMBEDDED_CJK: &[u8] = include_bytes!("../assets/noto-sans-cjk-sc-subset.ttf");'),
        @('EMBEDDED_CJK_UNICODES', 'pub const EMBEDDED_CJK_UNICODES: &str = include_str!("../assets/subset-unicodes.txt");')
    )) {
        $declarations = [regex]::Matches($source, ('(?m)^pub const ' + $binding[0] + ':'))
        $exact = [regex]::Matches($source, ('(?m)^' + [regex]::Escape($binding[1]) + '$'))
        Assert-R4 ($declarations.Count -eq 1 -and $exact.Count -eq 1) 'font include relationship'
    }
}
function Read-R4EmbeddedFont([string]$repositoryRoot) {
    $root = [IO.Path]::GetFullPath($repositoryRoot)
    $files = [ordered]@{}
    $sourcePath = 'crates/nextfo-ui/src/fonts.rs'
    # Every read path is a constant; no manifest/input can select another file.
    foreach ($relative in @(@((Get-R4FontBindings).Keys) + $sourcePath)) {
        $path = $root
        foreach ($part in @('') + $relative.Split('/')) {
            if ($part.Length -gt 0) { $path = Join-Path $path $part }
            Assert-R4 (((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) -eq 0) 'font reparse path rejected'
        }
        $bytes = [IO.File]::ReadAllBytes($path)
        if ($relative -ceq $sourcePath) { $source = $bytes }
        else { $files[$relative] = $bytes }
    }
    return @{ files = $files; source = $source }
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
function Test-R4Lua54Integrity($inventory, [string]$inventoryHash, $lua, [string]$luaHash) {
    Assert-R4 ($luaHash -ceq '5edda19f4c184adba3f911ecc6ad813622cefc84248ecdbbc5d5a7916bd4d48d') 'reviewed Lua54 manifest digest'
    Assert-R4Keys $lua @('schema','target','inventory_sha256','selection','packages','c_inputs','header_context','control_inputs','materials') @('schema','target','inventory_sha256','selection','packages','c_inputs','header_context','control_inputs','materials')
    Assert-R4 ($lua.schema -ceq 'r4-lua54-static-inputs-v1' -and $lua.target -ceq 'x86_64-pc-windows-msvc') 'Lua54 schema/target'
    Assert-R4Hash $inventoryHash
    Assert-R4 ($lua.inventory_sha256 -ceq $inventoryHash) 'Lua54 inventory digest chain'
    $s = $lua.selection
    Assert-R4Keys $s @('consumer','mlua_sys_features','native_version','native_directory','luajit_native_builder_selected','scope') @('consumer','mlua_sys_features','native_version','native_directory','luajit_native_builder_selected','scope')
    Assert-R4 ($s.consumer -ceq 'embala-setup-runtime' -and $s.native_version -ceq 'Lua54' -and $s.native_directory -ceq 'lua-5.4.9') 'Lua54 branch identity'
    Assert-R4 ($s.mlua_sys_features.Count -eq 4 -and (($s.mlua_sys_features | Sort-Object) -join ',') -ceq 'lua-src,lua54,luajit-src,vendored') 'Lua54 feature selection'
    Assert-R4 ($s.luajit_native_builder_selected -is [bool] -and -not $s.luajit_native_builder_selected) 'LuaJIT builder not selected'
    $bindings = @{
        'mlua-sys' = @('0.13.0','a186d461c7772aed4cb0a9fa1d1899121c6450e7','mlua-sys')
        'lua-src' = @('551.0.2','3c65a4674fd25a89fb924538ce7fe1c89c64a71b','')
        'luajit-src' = @('210.7.5+63c8f1a','15ffcaec5a840723d9ad6afbce35d771575189f3','')
    }
    Assert-R4 ($lua.packages.Count -eq 3) 'Lua package count'
    $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
    foreach ($p in $lua.packages) {
        Assert-R4Keys $p @('name','version','source','lock_checksum','observed_archive_sha256','manifest_sha256','vcs_commit','path_in_vcs','vcs_metadata_sha256','manifest_build') @('name','version','source','lock_checksum','observed_archive_sha256','manifest_sha256','vcs_commit','path_in_vcs','vcs_metadata_sha256','manifest_build')
        Assert-R4 ($bindings.ContainsKey($p.name) -and $seen.Add($p.name)) 'Lua package identity'
        $expected = $bindings[$p.name]
        Assert-R4 ($p.version -ceq $expected[0] -and $p.vcs_commit -ceq $expected[1] -and $p.path_in_vcs -ceq $expected[2]) 'Lua archive VCS binding'
        $r = @($inventory.registry_packages | Where-Object { $_.name -ceq $p.name -and $_.version -ceq $p.version })
        Assert-R4 ($r.Count -eq 1) 'Lua package inventory identity'
        foreach ($k in @('source','lock_checksum','observed_archive_sha256','manifest_sha256')) { Assert-R4 ($p[$k] -ceq $r[0][$k]) 'Lua package inventory mismatch' }
        foreach ($k in @('lock_checksum','observed_archive_sha256','manifest_sha256','vcs_metadata_sha256')) { Assert-R4Hash $p[$k] }
        if ($p.name -ceq 'mlua-sys') { Assert-R4 ($p.manifest_build -ceq 'build/main.rs') 'mlua build entry' }
        else { Assert-R4 ($p.manifest_build -is [bool] -and -not $p.manifest_build) 'source crate has no automatic build script' }
    }
    $paths = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($g in @(@('c_inputs',32,'c-input','header points to lua.h notice; no GPL/LGPL marker observed'),@('header_context',27,'header-context','directory context only; not preprocessor closure'),@('control_inputs',4,'control','static source selection only'),@('materials',3,'material',$null))) {
        Assert-R4 ($lua[$g[0]].Count -eq $g[1]) 'Lua group cardinality'
        foreach ($f in $lua[$g[0]]) {
            Assert-R4Keys $f @('archive_package','path','bytes','sha256','kind','observation') @('archive_package','path','bytes','sha256','kind','observation')
            Assert-R4Path $f.path; Assert-R4Hash $f.sha256
            Assert-R4 ($f.bytes -is [int] -or $f.bytes -is [long]) 'Lua file byte count type'
            Assert-R4 ($f.bytes -gt 0 -and $bindings.ContainsKey($f.archive_package) -and $f.kind -ceq $g[2]) 'Lua file identity/kind'
            Assert-R4 ($paths.Add("$($g[0])/$($f.archive_package)/$($f.path)")) 'Lua duplicate file'
            if ($g[0] -in @('c_inputs','header_context')) {
                $extension = if ($g[0] -eq 'c_inputs') { 'c' } else { 'h' }
                Assert-R4 ($f.archive_package -ceq 'lua-src' -and $f.path -cmatch "^lua-5\.4\.9/[a-z0-9]+\.$extension$") 'Lua source-directory membership'
                Assert-R4 ($f.observation -ceq $g[3]) 'Lua bounded observation'
            } elseif ($g[0] -eq 'control_inputs') {
                Assert-R4 ($f.observation -ceq $g[3]) 'Lua control observation'
            } else {
                $allowed = @('package-root MIT material; distinct from Lua source notice','Lua.org/PUC-Rio MIT notice in header','build-dependency package material; native builder not selected')
                Assert-R4 ($f.observation -cin $allowed) 'Lua material observation'
            }
        }
    }
    $controls = @($lua.control_inputs | ForEach-Object { "$($_.archive_package)/$($_.path)" })
    foreach ($path in @('lua-src/src/lib.rs','mlua-sys/build/find_vendored.rs','mlua-sys/build/main.rs','mlua-sys/build/main_inner.rs')) { Assert-R4 ($controls -ccontains $path) 'Lua control paths' }
    $materials = @($lua.materials | ForEach-Object { "$($_.archive_package)/$($_.path)" })
    foreach ($path in @('lua-src/LICENSE','lua-src/lua-5.4.9/lua.h','luajit-src/LICENSE')) { Assert-R4 ($materials -ccontains $path) 'Lua material scopes' }
    foreach ($m in $lua.materials) {
        if ($m.path -ceq 'lua-5.4.9/lua.h') {
            $header = @($lua.header_context | Where-Object path -CEQ $m.path)
            Assert-R4 ($header.Count -eq 1 -and $header[0].sha256 -ceq $m.sha256 -and $header[0].bytes -eq $m.bytes) 'Lua notice/header consistency'
        } else {
            $r = @($inventory.registry_packages | Where-Object name -CEQ $m.archive_package)[0]
            $material = @($r.materials | Where-Object path -CEQ $m.path)
            Assert-R4 ($material.Count -eq 1 -and $material[0].sha256 -ceq $m.sha256 -and $material[0].bytes -eq $m.bytes) 'Lua root material inventory consistency'
        }
    }
}
function Read-R4MaterialDocuments([string]$repositoryRoot) {
    $root = [IO.Path]::GetFullPath($repositoryRoot)
    $report = Join-Path $root 'docs/reports'
    $docs = @{}
    foreach ($pair in @(@('inventory','release-r4-cli-source-material-facts.json'),@('zstd','release-r4-zstd-static-inputs.json'),@('lzma','release-r4-lzma-static-c-inputs.json'),@('lua','release-r4-lua54-static-inputs.json'))) {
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
