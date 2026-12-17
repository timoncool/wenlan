param([ValidateSet('Read','Bulk','Status')][string]$Mode='Status',[switch]$Sync)
$ErrorActionPreference='Stop'
$b=$PSScriptRoot
$api='http://127.0.0.1:7878/api'
$read="$b\cuda\giga\wenlan-server.exe"
$bulk="$b\cuda\double\wenlan-server.exe"
if($Sync -and $Mode -ne 'Bulk'){throw 'Sync requires Bulk mode'}
$ownerId=(Get-NetTCPConnection -LocalPort 7878 -State Listen -ErrorAction SilentlyContinue).OwningProcess
if($ownerId){
 $h=Invoke-RestMethod "$api/health" -TimeoutSec 25
 $proc=Get-Process -Id $ownerId
 if($h.data_root -ne "$b\studios-giga" -or $proc.Path -notin @($read,$bulk)){throw 'Unexpected Wenlan instance'}
 $current=if($proc.Path -eq $bulk){'Bulk'}else{'Read'}
 if($Mode -eq 'Status'){
  [pscustomobject]@{Server=$proc.Path;Root=$h.data_root;Mode=$current;Pid=$ownerId}
  return
 }
 if($current -ne $Mode){
  if(!(Test-Path -LiteralPath $read) -or !(Test-Path -LiteralPath $bulk)){throw 'Missing server build'}
  if($Mode -eq 'Read'){
   python -c "import sqlite3,sys; c=sqlite3.connect('file:F:/AI/Wenlan/studios-giga/memorydb/origin_memory.db?mode=ro',uri=True);sys.exit(int(c.execute('SELECT EXISTS(SELECT 1 FROM memories WHERE embedding IS NULL)').fetchone()[0]))"
   if($LASTEXITCODE -ne 0){throw 'Index not complete; Bulk remains active'}
  }
  Invoke-RestMethod "$api/shutdown" -Method Post -Headers @{'x-wenlan-expected-root'=$h.data_root_identity} -TimeoutSec 120
  if(!$proc.WaitForExit(180000)){throw 'Previous process did not exit'}
 }
}elseif($Mode -eq 'Status'){Write-Output 'Stopped';return}
if($Mode -eq 'Bulk'){& "$b\Start-Wenlan-Bulk.ps1" -Sync:$Sync}
else{& "$b\Start-Wenlan.ps1"}
