$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'active-graph.ps1')
$directory = [IO.Path]::GetFullPath('synthetic-root')
$source = 'registry+https://github.com/rust-lang/crates.io-index'
function Package($name, $id, $origin=$source) {
    [pscustomobject]@{name=$name; version='1.0.0'; id=$id; source=$origin; manifest_path=(Join-Path $directory 'Cargo.toml'); features=[pscustomobject]@{std=@();full=@();extra=@();alloc=@()}}
}
$root = Package 'root' 'root' $null
$metadata = [pscustomobject]@{
    packages=@($root,(Package 'active' 'active'),(Package 'optional' 'optional'),(Package 'devonly' 'dev'),(Package 'other-target' 'target'))
    resolve=@{root='root'; nodes=@(
        @{id='root';features=@();deps=@(
            @{pkg='optional';dep_kinds=@(@{kind=$null;target=$null});optional=$true},
            @{pkg='dev';dep_kinds=@(@{kind='dev';target=$null})},
            @{pkg='target';dep_kinds=@(@{kind=$null;target='cfg(unix)'})}
        )},
        @{id='active'; features=@('std','full'); deps=@()}
    )}
}
$lock = @'
[[package]]
name = "root"
version = "1.0.0"
[[package]]
name = "active"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
[[package]]
name = "optional"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
'@
$base = "root v1.0.0 ($directory)|`nactive v1.0.0|std`n"
$count = 0
function Assert-Rejected([scriptblock]$Work) {
    $rejected=$false
    try { & $Work | Out-Null } catch { $rejected=$true }
    if (-not $rejected) { throw 'expected_active_rejection' }
}
# Inactive optional, dev-only and other-target nodes never leak from metadata.
$s=Get-ActiveSelection $metadata $base $lock
if ($s.selected.Count -ne 2 -or $s.selected.Contains('optional') -or $s.selected.Contains('dev') -or $s.selected.Contains('target')) { throw 'inactive_scope' }; $count++
if (($s.nodes.active.features -join ',') -cne 'std') { throw 'metadata_feature_union_leaked' }; $count++
$s=Get-ActiveSelection $metadata ($base.Replace("root v1.0.0 ($directory)|","root v1.0.0|")) $lock
if (-not $s.selected.Contains('root')) { throw 'unqualified_root_missing' }; $count++
$s=Get-ActiveSelection $metadata ($base+"optional v1.0.0|alloc`n") $lock
if (-not $s.selected.Contains('optional')) { throw 'active_optional_missing' }; $count++
$s=Get-ActiveSelection $metadata ($base+"active v1.0.0|extra`n") $lock
if (($s.nodes.active.features -join ',') -cne 'extra,std') { throw 'duplicate_feature_union' }; $count++
foreach ($bad in @($base.TrimEnd(), ($base+"garbage`n"),($base.Replace('|std','|std,std')),($base.Replace('|std','|std (*)')),($base+"active v1.0.0|std|extra`n"),"")) {
    Assert-Rejected { Get-ActiveSelection $metadata $bad $lock }; $count++
}
$ambiguous=[pscustomobject]@{packages=@($metadata.packages)+(Package 'active' 'other-source' 'registry+https://other.invalid/index'); resolve=$metadata.resolve}
Assert-Rejected { Get-ActiveSelection $ambiguous $base $lock }; $count++
Assert-Rejected { Get-ActiveSelection $metadata $base ($lock.Replace('a'*64,'bad')) }; $count++
$gitSource='git+https://example.invalid/repo?rev=' + ('a'*40) + '#' + ('a'*40)
$git=Package 'gitpkg' 'git' $gitSource
$gitMetadata=[pscustomobject]@{packages=@($root,$git);resolve=@{root='root'}}
$gitLock="[[package]]`nname = `"root`"`nversion = `"1.0.0`"`n[[package]]`nname = `"gitpkg`"`nversion = `"1.0.0`"`nsource = `"$gitSource`"`n"
$gitTree="root v1.0.0 ($directory)|`ngitpkg v1.0.0 (https://example.invalid/repo?rev=$('a'*40)#$('a'*8))|`n"
$s=Get-ActiveSelection $gitMetadata $gitTree $gitLock
if (-not $s.selected.Contains('git')) { throw 'git_identity' }; $count++
Assert-Rejected { Get-ActiveSelection $gitMetadata ($gitTree.Replace('#'+('a'*8),'#'+('b'*8))) $gitLock }; $count++
$records=Get-ActiveRecords $metadata $base $lock
Assert-ActiveRecords $records $records; $count++
$changed=@([pscustomobject]@{name='active';version='1.0.0';source=$source;checksum=('b'*64);features=@('std')})
Assert-Rejected { Assert-ActiveRecords $records $changed }; $count++
$changed[0].checksum='a'*64; $changed[0].features=@('std','full')
Assert-Rejected { Assert-ActiveRecords $records $changed }; $count++
Assert-Rejected { Get-ActiveSelection $metadata ($base.Replace('|std','|unlisted')) $lock }; $count++
$two=Get-ActiveRecords $metadata ($base+"optional v1.0.0|alloc`n") $lock
$roundtrip=ConvertTo-Json -InputObject $two -Depth 12 | ConvertFrom-Json
Assert-ActiveRecords $roundtrip @($two[1],$two[0]); $count++
$otherGit=Package 'gitpkg' 'git-other' ($gitSource.Replace('#'+('a'*40),'#'+('a'*8)+('b'*32)))
$ambiguousGit=[pscustomobject]@{packages=@($root,$git,$otherGit);resolve=@{root='root'}}
Assert-Rejected { Get-ActiveSelection $ambiguousGit $gitTree $gitLock }; $count++
Assert-Rejected { Get-ActiveSelection $metadata ($base.Replace($directory,$directory+'-wrong')) $lock }; $count++
Write-Output "active_parser_fixtures=$count; passed=true; synthetic_only=true"
