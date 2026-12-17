from verify_v3 import *
import subprocess
p=b/'Start-Wenlan.ps1'
t=p.read_text('utf-8-sig')
assert '$b=$PSScriptRoot' in t
rep=r'''$env:WENLAN_CUDA_LANES='4'
$env:WENLAN_CUDA_BATCH='32'
$env:WENLAN_COMMIT_ROWS='4096'
$env:WENLAN_DOUBLE_BUFFER='1024'
$env:WENLAN_BINARY_BACKFILL='1'
$env:WENLAN_BULK_INSERT='1'
$env:WENLAN_OVERLAP='1'
$exe="$b\cuda\double\wenlan-server.exe"
if(!(Test-Path -LiteralPath $exe)){throw 'Bulk server not staged'}'''
old=r'$exe="$b\cuda\giga\wenlan-server.exe"'
assert t.count(old)==1
t=t.replace(old,rep)
code=r'''
if ($Sync) {
 $ownerId=(Get-NetTCPConnection -LocalPort 7878 -State Listen).OwningProcess
 if ((Get-Process -Id $ownerId).Path -ne $exe){throw 'Another Wenlan build is active; no sync performed'}
 $cfg=Get-Content "$b\studios-giga\config.json" -Raw | ConvertFrom-Json
 $vault=@($cfg.sources | Where-Object id -eq 'obsidian-studios')
 if($vault.Count -ne 1 -or $vault[0].path -ne "$b\studios" -or !(Test-Path -LiteralPath "$b\studios\knowledge-v3")){throw 'Source mismatch; no sync performed'}
 $result=Invoke-RestMethod -Method Post "$api/sources/obsidian-studios/sync" -TimeoutSec 14400
 $result | ConvertTo-Json -Depth 8 | Set-Content "$b\audit\sync-$stamp.json"
 $result|Select-Object files_found,skipped,errors,ingested
 if($result.errors -or $result.skipped_files.Count){throw 'Inspect import details in audit folder'}
}
'''
assert t.count('  return\n')==1
t='param([switch]$Sync)\n'+t.replace('  return\n',code+'  return\n')
q=P('kb-audit-1216/Start-Wenlan-Bulk.ps1')
q.write_text(t,'utf8')
