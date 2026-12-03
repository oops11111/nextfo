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
