param([switch]$Run, [string]$OutputRoot)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Legacy metadata projection, retained only for historical fixtures. Not an active graph gate.
function Get-AuditSelection($Metadata) {
    $nodes = @{}
    foreach ($node in $Metadata.resolve.nodes) { $nodes[$node.id] = $node }
    $selected = [Collections.Generic.HashSet[string]]::new()
    $pending = [Collections.Generic.Stack[string]]::new()
    $pending.Push($Metadata.resolve.root)
    $edges = [Collections.Generic.List[object]]::new()
    while ($pending.Count -gt 0) {
        $identity = $pending.Pop()
        if (-not $selected.Add($identity)) { continue }
        foreach ($dep in $nodes[$identity].deps) {
            $kinds = @($dep.dep_kinds | Where-Object { $null -eq $_.kind -or $_.kind -eq 'build' })
            if ($kinds.Count -gt 0) {
                $edges.Add([ordered]@{from=$identity; to=$dep.pkg; name=$dep.name; kinds=$kinds})
                $pending.Push($dep.pkg)
            }
        }
    }
    return [pscustomobject]@{selected=$selected; edges=$edges; nodes=$nodes}
}

function Assert-AuditMaterialPath([string]$Root, [string]$Path, [scriptblock]$ReadItem = { param($p) Get-Item -LiteralPath $p -Force -ErrorAction Stop }) {
    $rootPath = [IO.Path]::GetFullPath($Root)
    $filePath = [IO.Path]::GetFullPath($Path)
    $relative = [IO.Path]::GetRelativePath($rootPath, $filePath)
    if ($relative -eq '.' -or $relative -eq '..' -or $relative.StartsWith('../') -or $relative.StartsWith('..\') -or [IO.Path]::IsPathRooted($relative)) { throw 'license_outside_package' }
    $paths = [Collections.Generic.List[string]]::new()
    $paths.Add($rootPath)
    $current = $rootPath
    foreach ($part in ($relative -split '[/\\]')) {
        $current = Join-Path $current $part
        $paths.Add($current)
    }
    for ($i = 0; $i -lt $paths.Count; $i++) {
        try { $item = & $ReadItem $paths[$i] } catch { throw 'license_material_missing' }
        if ($null -eq $item) { throw 'license_material_missing' }
        if (([IO.FileAttributes]$item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { throw 'license_link_rejected' }
        if (($i -lt $paths.Count - 1) -ne [bool]$item.PSIsContainer) { throw 'license_material_wrong_kind' }
    }
}

if (-not $Run) { return } # Dot-source definitions for synthetic tests only.
if ([string]::IsNullOrWhiteSpace($OutputRoot)) { throw 'output_required' }
$output = [IO.Path]::GetFullPath($OutputRoot)
$metadata = Get-Content -LiteralPath (Join-Path $output 'metadata.json') -Raw | ConvertFrom-Json
. (Join-Path $PSScriptRoot 'active-graph.ps1')
$lockPath = Join-Path $PSScriptRoot 'Cargo.lock'
$lockText = [IO.File]::ReadAllText($lockPath)
$treeText = [IO.File]::ReadAllText((Join-Path $output 'tree.txt'))
$graph = Get-ActiveSelection $metadata $treeText $lockText
$lockPackages = @{}
# Cargo-generated lock package identity/checksum fields, not a general TOML parser.
foreach ($block in ($lockText -split '(?m)^\[\[package\]\]\s*$')) {
    $entry = @{}
    foreach ($field in @('name','version','source','checksum')) {
        $match = [regex]::Match($block, '(?m)^' + $field + ' = ("[^\r\n]*")\r?$')
        if ($match.Success) { $entry[$field] = $match.Groups[1].Value | ConvertFrom-Json }
    }
    if ($entry.ContainsKey('name')) {
        $source = if ($entry.ContainsKey('source')) { $entry.source } else { '' }
        $key = $entry.name + '|' + $entry.version + '|' + $source
        if ($lockPackages.ContainsKey($key)) { throw 'duplicate_lock_identity' }
        $lockPackages[$key] = $entry
    }
}
$records = [Collections.Generic.List[object]]::new()
$index = 0
foreach ($package in ($metadata.packages | Sort-Object id)) {
    if (-not $graph.selected.Contains($package.id)) { continue }
    $root = [IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($package.manifest_path))
    $candidates = [Collections.Generic.HashSet[string]]::new()
    foreach ($file in (Get-ChildItem -LiteralPath $root -File)) {
        if ($file.Name -match '^(LICENSE|COPYING|NOTICE|COPYRIGHT)') { [void]$candidates.Add($file.FullName) }
    }
    if ($package.license_file) { [void]$candidates.Add([IO.Path]::GetFullPath((Join-Path $root $package.license_file))) }
    $materials = [Collections.Generic.List[object]]::new()
    $number = 0
    foreach ($path in ($candidates | Sort-Object)) {
        Assert-AuditMaterialPath $root $path
        $destRelative = 'licenses/{0:D3}/{1:D3}-{2}' -f $index,$number,[IO.Path]::GetFileName($path)
        $dest = Join-Path $output $destRelative
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
        [IO.File]::Copy($path, $dest, $false)
        $materials.Add([ordered]@{path=$destRelative; sha256=(Get-FileHash -LiteralPath $dest).Hash; length=(Get-Item -LiteralPath $dest).Length})
        $number++
    }
    $source = if ($null -eq $package.source) { '' } else { $package.source }
    $key = $package.name + '|' + $package.version + '|' + $source
    if (-not $lockPackages.ContainsKey($key)) { throw 'metadata_lock_identity_mismatch' }
    $entry = $lockPackages[$key]
    $checksum = if ($entry.ContainsKey('checksum')) { $entry.checksum } else { $null }
    $records.Add([ordered]@{
        id=$package.id; name=$package.name; version=$package.version; source=$package.source
        checksum=$checksum; license_expression=$package.license; repository=$package.repository
        features=$graph.nodes[$package.id].features; materials=@($materials.ToArray())
        targets=@($package.targets | ForEach-Object { @{kind=$_.kind; name=$_.name} })
    })
    $index++
}
[IO.File]::Copy($lockPath, (Join-Path $output 'Cargo.lock'), $false)
$report = [ordered]@{
    target='x86_64-pc-windows-msvc'; root_default_features=$false
    upstream_rev='a9da33563504e8b9848b8159d95e817aa5cb18d5'
    lock_sha256=(Get-FileHash -LiteralPath $lockPath).Hash
    scope='active_tree_normal_build_package_feature_union'
    tree_contract=@{prefix='none';format='{p}|{f}';no_dedupe=$true;edges=@('normal','build');target='x86_64-pc-windows-msvc'}
    toolchain=@(Get-Content -LiteralPath (Join-Path $output 'toolchain.txt'))
    metadata_sha256=(Get-FileHash -LiteralPath (Join-Path $output 'metadata.json')).Hash
    tree_sha256=(Get-FileHash -LiteralPath (Join-Path $output 'tree.txt')).Hash
    license_compatibility_decided=$false; compiled=$false
    packages=@($records.ToArray()); edges=@($graph.edges | Sort-Object from,to,name)
}
$json = $report | ConvertTo-Json -Depth 30
[IO.File]::WriteAllText((Join-Path $output 'audit.json'), $json + "`n", [Text.UTF8Encoding]::new($false))
