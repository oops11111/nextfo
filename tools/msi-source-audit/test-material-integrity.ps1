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
# Supplemental notice fixtures mutate only in-memory byte maps. Fixture setup
# stays outside the validator catch so setup errors cannot count as PASS.
$noticeBaseline = Read-R4SupplementalNoticeFiles $repository
$noticePassed = 0
function Copy-R4SupplementalNoticeFiles($files) {
    $copy = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    foreach ($path in $files.Keys) { $copy.Add($path, [byte[]]$files[$path].Clone()) }
    return ,$copy
}
function Run-NoticeCase([string]$name, $files, [bool]$reject = $true) {
    $failed = $false
    try { Test-R4SupplementalNoticeBytes $files }
    catch { $failed = $true }
    if ($failed -ne $reject) { throw "fixture result mismatch: $name" }
    $script:passed++
    $script:noticePassed++
    Write-Output "PASS $name"
}
Run-NoticeCase 'six supplemental notice repository bytes' $noticeBaseline.files $false
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
$noticePath = 'licenses/deno-MIT.txt'
$noticeChanged[$noticePath][0] = $noticeChanged[$noticePath][0] -bxor 1
Run-NoticeCase 'supplemental notice single-byte mutation' $noticeChanged
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
$noticeBytes = $noticeChanged[$noticePath]
$noticeChanged[$noticePath] = [byte[]]$noticeBytes[0..($noticeBytes.Length - 2)]
Run-NoticeCase 'supplemental notice truncation' $noticeChanged
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
[void]$noticeChanged.Remove($noticePath)
Run-NoticeCase 'supplemental notice missing path' $noticeChanged
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
$noticeChanged.Add('licenses/extra-notice.txt', [byte[]]@(1))
Run-NoticeCase 'supplemental notice unexpected path' $noticeChanged
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
$noticeBytes = [byte[]]$noticeChanged[$noticePath].Clone()
[void]$noticeChanged.Remove($noticePath)
$noticeChanged.Add('licenses/extra-notice.txt', $noticeBytes)
Run-NoticeCase 'supplemental notice same-count unexpected path' $noticeChanged
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
$noticeBytes = [byte[]]$noticeChanged[$noticePath].Clone()
[void]$noticeChanged.Remove($noticePath)
$noticeChanged.Add('LICENSES/DENO-MIT.TXT', $noticeBytes)
Run-NoticeCase 'supplemental notice same-count case alias' $noticeChanged
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
$noticeChanged[$noticePath] = 'not a byte array'
Run-NoticeCase 'supplemental notice wrong value type' $noticeChanged
$noticeChanged = Copy-R4SupplementalNoticeFiles $noticeBaseline.files
$noticeChanged.Add('LICENSES/DENO-MIT.TXT', [byte[]]$noticeChanged[$noticePath].Clone())
Run-NoticeCase 'supplemental notice case alias' $noticeChanged
Write-Output "R4 supplemental notice fixtures: $noticePassed passed; repository bytes only."
# The font/material fixtures mutate byte arrays/keys only; no font parsing or IO writes.
$fontBaseline = Read-R4EmbeddedFont $repository
$fontPassed = 0
function Run-FontCase([string]$name, [scriptblock]$mutate, [bool]$reject = $true) {
    $d = @{ files = [ordered]@{}; source = [byte[]]$fontBaseline.source.Clone() }
    foreach ($key in $fontBaseline.files.Keys) { $d.files[$key] = [byte[]]$fontBaseline.files[$key].Clone() }
    & $mutate $d
    $failed = $false
    try { Test-R4EmbeddedFontBytes $d.files $d.source }
    catch { $failed = $true }
    if ($failed -ne $reject) { throw "fixture result mismatch: $name" }
    $script:passed++
    $script:fontPassed++
    Write-Output "PASS $name"
}
Run-FontCase 'font fixed repository bytes and includes' { param($d) } $false
foreach ($path in (Get-R4FontBindings).Keys) {
    $selected = $path
    Run-FontCase 'font material single-byte mutation' { param($d) $d.files[$selected][0] = $d.files[$selected][0] -bxor 1 }
    Run-FontCase 'font material truncation' { param($d) $v = $d.files[$selected]; $d.files[$selected] = [byte[]]$v[0..($v.Length - 2)] }
    Run-FontCase 'font material missing' { param($d) $d.files.Remove($selected) }
}
foreach ($path in @('crates/nextfo-ui/assets/OFL-1.1-Noto-Sans-CJK.txt', 'crates/nextfo-ui/assets/subset-unicodes.txt')) {
    $selected = $path
    Run-FontCase 'font text CRLF conversion' { param($d)
        $d.files[$selected] = [Text.Encoding]::UTF8.GetBytes([Text.Encoding]::UTF8.GetString($d.files[$selected]).Replace("`n", "`r`n"))
    }
    Run-FontCase 'font text same-length newline mutation' { param($d)
        $index = [Array]::IndexOf($d.files[$selected], [byte]10)
        if ($index -lt 0) { throw 'font text fixture needs LF' }
        $d.files[$selected][$index] = 13
    }
}
foreach ($path in @('../font.ttf', '/font.ttf', 'C:/font.ttf', 'crates\font.ttf', 'crates/nextfo-ui/assets/other.ttf')) {
    $wrongPath = $path
    Run-FontCase 'font unexpected or unsafe path key' { param($d)
        $key = 'crates/nextfo-ui/assets/noto-sans-cjk-sc-subset.ttf'
        $bytes = $d.files[$key]; $d.files.Remove($key); $d.files[$wrongPath] = $bytes
    }
}
Run-FontCase 'font case-different path key' { param($d)
    $key = 'crates/nextfo-ui/assets/noto-sans-cjk-sc-subset.ttf'
    $bytes = $d.files[$key]; $d.files.Remove($key); $d.files[$key.ToUpperInvariant()] = $bytes
}
Run-FontCase 'font duplicate case-alias path' { param($d)
    $files = [Collections.Generic.Dictionary[string, object]]::new([StringComparer]::Ordinal)
    foreach ($key in $d.files.Keys) { $files.Add($key, $d.files[$key]) }
    $key = 'crates/nextfo-ui/assets/noto-sans-cjk-sc-subset.ttf'
    $files.Add($key.ToUpperInvariant(), $files[$key]); $d.files = $files
}
Run-FontCase 'font wrong material mapping' { param($d)
    $d.files['crates/nextfo-ui/assets/OFL-1.1-Noto-Sans-CJK.txt'] = $d.files['crates/nextfo-ui/assets/subset-unicodes.txt']
}
Run-FontCase 'font material is not bytes' { param($d)
    $d.files['crates/nextfo-ui/assets/OFL-1.1-Noto-Sans-CJK.txt'] = 'synthetic'
}
foreach ($name in @('noto-sans-cjk-sc-subset.ttf', 'subset-unicodes.txt')) {
    $selected = $name
    Run-FontCase 'font include redirected' { param($d)
        $d.source = [Text.Encoding]::UTF8.GetBytes([Text.Encoding]::UTF8.GetString($d.source).Replace($selected, 'wrong.synthetic'))
    }
}
Run-FontCase 'font duplicate include declaration' { param($d)
    $d.source = [Text.Encoding]::UTF8.GetBytes([Text.Encoding]::UTF8.GetString($d.source) + "`n" + 'pub const EMBEDDED_CJK: &[u8] = include_bytes!("../assets/noto-sans-cjk-sc-subset.ttf");' + "`n")
}
Run-FontCase 'font include source invalid UTF-8' { param($d) $d.source = [byte[]]@(255) }
Write-Output "R4 embedded-font fixtures: $fontPassed passed; repository identity only."
Write-Output "R4 pure fixtures: $passed passed; no license clearance or package acceptance."
