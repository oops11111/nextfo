# Synthetic in-memory graph only; no Cargo, filesystem fixture or installer.
. (Join-Path $PSScriptRoot 'summarize.ps1')
$deps = @(
    @{name='normal'; pkg='normal'; dep_kinds=@(@{kind=$null; target=$null})}
    @{name='build'; pkg='build'; dep_kinds=@(@{kind='build'; target=$null})}
    @{name='dev'; pkg='dev'; dep_kinds=@(@{kind='dev'; target=$null})}
)
$nodes = @(@{id='root'; deps=$deps})
foreach ($name in @('normal','build','dev')) { $nodes += @{id=$name; deps=@()} }
$graph = Get-AuditSelection @{resolve=@{root='root'; nodes=$nodes}}
if ($graph.selected.Count -ne 3 -or $graph.edges.Count -ne 2) { throw 'wrong_graph_size' }
foreach ($name in @('root','normal','build')) { if (-not $graph.selected.Contains($name)) { throw 'missing_normal_build' } }
if ($graph.selected.Contains('dev')) { throw 'dev_leaked' }
Write-Output 'synthetic_graph_assertions=5; cargo_starts=0'
$fixtureRoot = Join-Path ([IO.Path]::GetTempPath()) 'audit-synthetic-root'
$fixtureFile = Join-Path $fixtureRoot 'LICENSE'
$readFixture = {
    param($p)
    if ($p -eq $fixtureRoot) { return @{Attributes=[IO.FileAttributes]::Directory; PSIsContainer=$true} }
    return @{Attributes=[IO.FileAttributes]::Normal; PSIsContainer=$false}
}
Assert-AuditMaterialPath $fixtureRoot $fixtureFile $readFixture
function Reject-Material($Expected, [scriptblock]$Action) {
    try { & $Action } catch { if ($_.Exception.Message -eq $Expected) { return }; throw }
    throw 'expected_material_rejection'
}
Reject-Material 'license_outside_package' { Assert-AuditMaterialPath $fixtureRoot (Join-Path $fixtureRoot '../LICENSE') $readFixture }
Reject-Material 'license_material_missing' { Assert-AuditMaterialPath $fixtureRoot $fixtureFile { param($p) throw 'synthetic_missing' } }
Reject-Material 'license_link_rejected' { Assert-AuditMaterialPath $fixtureRoot $fixtureFile { param($p) @{Attributes=[IO.FileAttributes]::ReparsePoint; PSIsContainer=$false} } }
Reject-Material 'license_link_rejected' {
    Assert-AuditMaterialPath $fixtureRoot $fixtureFile {
        param($p)
        if ($p -eq $fixtureRoot) { return @{Attributes=[IO.FileAttributes]::Directory; PSIsContainer=$true} }
        return @{Attributes=[IO.FileAttributes]::ReparsePoint; PSIsContainer=$false}
    }
}
Write-Output 'synthetic_material_assertions=5; filesystem_reads=0'
