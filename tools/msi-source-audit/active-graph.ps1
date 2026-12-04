Set-StrictMode -Version Latest

# Pure text/JSON projection. Never load package code or execute Cargo.
function Get-ActiveLock($Text) {
    $result = [Collections.Generic.Dictionary[string,object]]::new([StringComparer]::Ordinal)
    foreach ($block in ($Text -split '(?m)^\[\[package\]\]\s*$')) {
        $entry = @{}
        foreach ($field in @('name','version','source','checksum')) {
            $m = [regex]::Match($block, '(?m)^' + $field + ' = ("[^\r\n]*")\r?$')
            if ($m.Success) { $entry[$field] = $m.Groups[1].Value | ConvertFrom-Json }
        }
        if (-not $entry.ContainsKey('name')) { continue }
        $source = if ($entry.ContainsKey('source')) { $entry.source } else { '' }
        $key = $entry.name + '|' + $entry.version + '|' + $source
        if ($result.ContainsKey($key)) { throw 'active_duplicate_lock_identity' }
        if ($source.StartsWith('registry+') -and
            (-not $entry.ContainsKey('checksum') -or $entry.checksum -cnotmatch '^[0-9a-f]{64}$')) {
            throw 'active_registry_checksum_missing'
        }
        $result[$key] = $entry
    }
    return $result
}

function Get-ActiveSelection($Metadata, [string]$TreeText, [string]$LockText) {
    if ($TreeText.Length -gt 4194304 -or -not $TreeText.EndsWith("`n")) { throw 'active_tree_bound_or_truncated' }
    $lock = Get-ActiveLock $LockText
    $packages = @{}
    foreach ($p in $Metadata.packages) {
        if ($packages.ContainsKey($p.id)) { throw 'active_duplicate_metadata_identity' }
        $packages[$p.id] = $p
    }
    $selected = [Collections.Generic.HashSet[string]]::new()
    $features = @{}
    $first = $true
    foreach ($line in ($TreeText -split "\r?\n")) {
        if ($line -eq '') { continue }
        if ($line.Length -gt 4096) { throw 'active_tree_line_bound' }
        $m = [regex]::Match($line, '^([A-Za-z0-9_-]+) v([^ |]+)(?: \(([^|]*)\))?\|([^|]*)$')
        if (-not $m.Success) { throw 'active_tree_format' }
        $name = $m.Groups[1].Value; $version = $m.Groups[2].Value
        $qualifier = $m.Groups[3].Value
        $candidates = @($Metadata.packages | Where-Object { $_.name -ceq $name -and $_.version -ceq $version })
        # Registry display omits source. Never guess among same-name/version sources.
        if ($qualifier -eq '' -or $qualifier -eq 'proc-macro') {
            $matches = @($candidates)
        } else {
            $matches = @($candidates | Where-Object {
                if ($null -eq $_.source) {
                    $qualifier -ceq [IO.Path]::GetDirectoryName($_.manifest_path)
                } elseif ($_.source.StartsWith('git+')) {
                    $q = [regex]::Match($qualifier, '^(.*)#([0-9a-f]{7,40})$')
                    $s = [regex]::Match($_.source, '^git\+(.*)#([0-9a-f]{40})$')
                    $q.Success -and $s.Success -and $q.Groups[1].Value -ceq $s.Groups[1].Value -and
                        $s.Groups[2].Value.StartsWith($q.Groups[2].Value)
                } else { $false }
            })
        }
        if ($matches.Count -ne 1) { throw 'active_tree_identity_ambiguous_or_missing' }
        $p = $matches[0]
        if ($null -eq $p.source -and $p.id -cne $Metadata.resolve.root) { throw 'active_unapproved_path_dependency' }
        if ($first -and $p.id -cne $Metadata.resolve.root) { throw 'active_tree_root' }
        $first = $false
        if (($qualifier -eq '' -or $qualifier -eq 'proc-macro') -and
            -not ($p.id -ceq $Metadata.resolve.root -and $null -eq $p.source) -and
            ($null -eq $p.source -or -not $p.source.StartsWith('registry+'))) { throw 'active_source_qualifier_required' }
        $source = if ($null -eq $p.source) { '' } else { $p.source }
        $key = $p.name + '|' + $p.version + '|' + $source
        if (-not $lock.ContainsKey($key)) { throw 'active_metadata_lock_identity' }
        if (-not $features.ContainsKey($p.id)) { $features[$p.id] = [Collections.Generic.HashSet[string]]::new() }
        $raw = $m.Groups[4].Value
        if ($raw -ne '') {
            $seen = [Collections.Generic.HashSet[string]]::new()
            foreach ($feature in ($raw -split ',')) {
                if ($feature -cnotmatch '^[A-Za-z0-9_+.-]+$' -or -not $seen.Add($feature)) { throw 'active_feature_format' }
                if ($feature -cnotin @($p.features.PSObject.Properties.Name)) { throw 'active_feature_undeclared' }
                [void]$features[$p.id].Add($feature)
            }
        }
        [void]$selected.Add($p.id)
        if ($selected.Count -gt 4096) { throw 'active_package_bound' }
    }
    if ($selected.Count -lt 2 -or -not $selected.Contains($Metadata.resolve.root)) { throw 'active_tree_empty' }
    $nodes = @{}
    foreach ($id in $selected) { $nodes[$id] = [pscustomobject]@{features=@($features[$id] | Sort-Object)} }
    # No metadata edges are promoted to active edges. Tree is a package/feature union.
    return [pscustomobject]@{selected=$selected; nodes=$nodes; edges=@()}
}

function Get-ActiveRecords($Metadata, [string]$TreeText, [string]$LockText) {
    $graph = Get-ActiveSelection $Metadata $TreeText $LockText
    $lock = Get-ActiveLock $LockText
    $records = @($Metadata.packages | Where-Object {
        $_.id -cne $Metadata.resolve.root -and $graph.selected.Contains($_.id)
    } | Sort-Object name,version,source | ForEach-Object {
        $source = if ($null -eq $_.source) { '' } else { $_.source }
        $entry = $lock[$_.name+'|'+$_.version+'|'+$source]
        [ordered]@{name=$_.name;version=$_.version;source=$_.source
            checksum=$(if($entry.ContainsKey('checksum')){$entry.checksum}else{$null})
            features=@($graph.nodes[$_.id].features)}
    })
    return ,$records
}

function Assert-ActiveRecords($Expected, $Actual) {
    function Normalize($Rows) {
        ConvertTo-Json -InputObject @($Rows | Sort-Object @{Expression={$_.name}},@{Expression={$_.version}},@{Expression={$_.source}} | ForEach-Object {
            [ordered]@{name=$_.name;version=$_.version;source=$_.source;checksum=$_.checksum;features=@($_.features | Sort-Object)}
        }) -Depth 10 -Compress
    }
    if ((Normalize $Expected) -cne (Normalize $Actual)) { throw 'active_package_source_checksum_features_changed' }
}
