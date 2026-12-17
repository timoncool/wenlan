param([switch]$Sync)
$ErrorActionPreference='Stop'
$b=$PSScriptRoot
if(Get-Process -Name seppia -ErrorAction SilentlyContinue){throw 'Stop Seppia before loading Giga'}
$env:HF_HOME="$b\models"
$env:WENLAN_DATA_DIR="$b\studios-giga"
$env:WENLAN_HOME="$b\home"
$env:WENLAN_FLAT='1'
$env:WENLAN_TILED='1'
$env:WENLAN_PROFILE_BACKFILL='1'
$env:WENLAN_DB_CACHE_MIB='4096'
$t=Get-Content "$b\cuda\giga.json" -Raw | ConvertFrom-Json
$env:WENLAN_CUDA_LANES=[string]$t.lanes
$env:WENLAN_CUDA_BATCH=[string]$t.batch
$env:RAYON_NUM_THREADS='8'
$env:WENLAN_GIGA=$t.sha
$model="$b\models\compare\giga-test\$($t.name)"
$llama="$HOME\.lmstudio\extensions\backends\llama.cpp-win-x86_64-nvidia-cuda13-avx2-2.86.0\llama-server.exe"
$env:WENLAN_CUDA_LANES='4'
$env:WENLAN_CUDA_BATCH='32'
$env:WENLAN_COMMIT_ROWS='4096'
$env:WENLAN_DOUBLE_BUFFER='2048'
$env:WENLAN_BINARY_BACKFILL='1'
$env:WENLAN_BULK_INSERT='1'
$env:WENLAN_OVERLAP='1'
$exe="$b\cuda\double\wenlan-server.exe"
if(!(Test-Path -LiteralPath $exe)){throw 'Bulk server not staged'}
$marker="$env:WENLAN_DATA_DIR\memorydb\giga-480m-v1"
if((Get-FileHash -LiteralPath $model).Hash -ne $t.sha -or (Get-Content $marker -Raw).Trim() -ne $t.sha){throw 'Giga fingerprint mismatch'}
$stamp=Get-Date -Format yyyyMMdd-HHmmss
$keyfile="$env:WENLAN_DATA_DIR\giga.key"
$env:WENLAN_GIGA_TOKEN=(Get-Content $keyfile -Raw).Trim()
$auth=@{Authorization="Bearer $env:WENLAN_GIGA_TOKEN"}
$url='http://127.0.0.1:18547'
function Get-GigaOwner {
 $sock=Get-NetTCPConnection -LocalPort 18547 -State Listen -ErrorAction SilentlyContinue
 if (!$sock){ return $null }
 $owner=Get-Process -Id $sock.OwningProcess
 if ($owner.Path -ne $llama -or $sock.LocalAddress -ne '127.0.0.1'){throw 'Another process on 18547'}
 return $owner
}
$l=Get-GigaOwner
if(!$l){
 $l=Start-Process -FilePath $llama -WindowStyle Hidden -WorkingDirectory (Split-Path $llama) -ArgumentList @('-m',$model,'--alias',$t.sha,'--api-key-file',$keyfile,'--host','127.0.0.1','--port','18547','--embedding','--no-webui','-kvu','-cb','--pooling','mean','-ngl','99','-ot','^token_embd[.]weight$=CUDA0','-fa','on','-c','32768','-b','8192','-ub','8192','-np','32','-t','8','--no-warmup','--log-verbosity','2') -RedirectStandardOutput "$b\logs\llama-$stamp.out" -RedirectStandardError "$b\logs\llama-$stamp.err" -PassThru
}
for($i=0;$i -lt 60;$i++){
 if($l.HasExited){throw 'llama-server exited; see logs'}
 try{$result=Invoke-RestMethod "$url/v1/embeddings" -Headers $auth -Method Post -ContentType application/json -Body '{"input":["test"],"encoding_format":"float"}' -TimeoutSec 6 -MaximumRedirection 0;break}catch{Start-Sleep -Milliseconds 500}
}
if($result.model -ne $t.sha -or $result.data[0].embedding.Count -ne 1024 -or $l.Modules.ModuleName -notcontains 'ggml-cuda.dll'){throw 'Expected CUDA Giga 1024'}
Write-Output "Giga 1024 CUDA PID=$($l.Id) $($t.name)"
$env:PATH="$b\cuda;$b\bin;"+$env:PATH
$env:ORT_DYLIB_PATH="$b\cuda\onnxruntime.dll"
$api='http://127.0.0.1:7878/api'
try{$health=Invoke-RestMethod "$api/health" -TimeoutSec 3}catch{$health=$null}
if(!$health){
 $p=Start-Process -FilePath $exe -WindowStyle Hidden -WorkingDirectory $b -ArgumentList '--data-dir',$env:WENLAN_DATA_DIR,'--bind-addr','127.0.0.1:7878' -RedirectStandardOutput "$b\logs\giga-$stamp.out" -RedirectStandardError "$b\logs\giga-$stamp.err" -PassThru
}
$statusFailures=0
for($i=0;$i -lt 75;$i++){
 if($p -and $p.HasExited){throw 'Wenlan exited; see logs'}
 try{$health=Invoke-RestMethod "$api/health" -TimeoutSec 4}catch{Start-Sleep -Milliseconds 600;continue}
 if($health.data_root -ne $env:WENLAN_DATA_DIR){throw 'Wrong root'}
 try {
  $status=Invoke-RestMethod "$api/status" -TimeoutSec 10
  $statusFailures=0
 } catch {
  if(++$statusFailures -ge 3){throw}
  Write-Warning "Wenlan status probe failed, retrying existing server ($statusFailures/3)"
  Start-Sleep -Seconds 1
  continue
 }
 if($status.embedding_model.state -eq 'ready'){
  Write-Output "Wenlan ready: $env:WENLAN_DATA_DIR, lanes=$env:WENLAN_CUDA_LANES batch=$env:WENLAN_CUDA_BATCH"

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
  return
 }
 Start-Sleep -Seconds 1
}
throw 'Wenlan Giga not ready'
