# Run from the repository root with PowerShell 7. No system network commands.
$ErrorActionPreference='Stop'
$src=Get-Content 'crates/nextfo-dataplane/src/tun_windows.rs' -Raw
$pattern='(?s)\$up = \$false; \$address = \$false; \$lower = \$false; \$upper = \$false.*?ConvertTo-Json -Compress'
$blocks=[regex]::Matches($src,$pattern)
if ($blocks.Count -ne 2){throw 'expected two probes'}
function Get-NetAdapter {param($Name,[switch]$IncludeHidden,$ErrorAction)
  for($i=0;$i -lt $count;$i++){[pscustomobject]@{Name='nextfo';ifIndex=13;InterfaceOperationalStatus=1}}
}
function Get-NetIPAddress {param($InterfaceIndex,$AddressFamily,$ErrorAction)
  [pscustomobject]@{IPAddress='198.18.0.1';PrefixLength=24;AddressState='Preferred'}
}
function Get-NetRoute {param($InterfaceIndex,$AddressFamily,$ErrorAction,$PolicyStore)
  if($InterfaceIndex -ne 13){throw 'wrong NIC'}
  [pscustomobject]@{DestinationPrefix='0.0.0.0/1';NextHop=$hop}
  if(!$missing){[pscustomobject]@{DestinationPrefix='128.0.0.0/1';NextHop=$hop}}
}
function Get-DnsClientServerAddress {param($InterfaceIndex,$AddressFamily,$ErrorAction)
 [pscustomobject]@{ServerAddresses=@('1.1.1.1')}
}
$n=0
foreach($block in $blocks){
 $body=$block.Value.Replace('{{','{').Replace('}}','}').Replace('{TUN_ADAPTER_NAME}','nextfo').Replace('{gateway}','198.18.0.1').Replace('{prefix}','24').Replace('{egress_index}','7')
 if($body -match '(?im)\b(Remove|Set|New|Add|Invoke)-'){throw 'unexpected action'}
 $probe=[scriptblock]::Create($body)
 foreach($hop in '0.0.0.0','198.18.0.1','192.0.2.1'){
  foreach($count in 0,1,2){
   foreach($missing in $false,$true){
    $result=& $probe | ConvertFrom-Json
    $ok=$count -eq 1 -and $hop -ne '192.0.2.1'
    if($result.lowerRoute -ne $ok -or $result.upperRoute -ne ($ok -and !$missing)){throw "bad result $hop $count $missing"}
    $n++
   }
  }
 }
}
"PASS $n simulated route checks"
