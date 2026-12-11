$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'material-integrity.ps1')
$repository = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '../..'))
$documents = Read-R4MaterialDocuments $repository
Test-R4MaterialIntegrity $documents.inventory $documents.zstd $documents.lzma $documents.zstdHash $documents.lzmaHash
Test-R4Lua54Integrity $documents.inventory $documents.inventoryHash $documents.lua $documents.luaHash
Test-R4WintunPblBytes (Read-R4WintunPbl $repository)
$supplemental = Read-R4SupplementalNoticeFiles $repository
Test-R4SupplementalNoticeBytes $supplemental.files
$font = Read-R4EmbeddedFont $repository
Test-R4EmbeddedFontBytes $font.files $font.source
Write-Output 'R4 evidence integrity passed (215 registry, 7 workspace, 399 indexed materials; exact Wintun PBL, six supplemental notice assets and embedded-font material bytes/includes). No license clearance or package acceptance.'
