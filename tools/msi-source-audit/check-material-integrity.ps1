$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'material-integrity.ps1')
$repository = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$documents = Read-R4MaterialDocuments $repository
Test-R4MaterialIntegrity $documents.inventory $documents.zstd $documents.lzma $documents.zstdHash $documents.lzmaHash
Test-R4Lua54Integrity $documents.inventory $documents.inventoryHash $documents.lua $documents.luaHash
Test-R4WintunPblBytes (Read-R4WintunPbl $repository)
Write-Output 'R4 evidence integrity passed (215 registry, 7 workspace, 399 materials; exact Wintun PBL bytes). No license clearance or package acceptance.'
