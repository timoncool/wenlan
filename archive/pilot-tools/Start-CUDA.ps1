$ErrorActionPreference='Stop'
$b=$PSScriptRoot
$env:HF_HOME="$b\models"
$env:WENLAN_DATA_DIR="$b\studios-gpu"
$env:WENLAN_FLAT='1'
$env:WENLAN_TILED='1'
$env:WENLAN_PROFILE_BACKFILL='1'
$env:WENLAN_DB_CACHE_MIB='4096'
$env:WENLAN_KASYA_DIR="$b\models\compare\Kasya-embed-150M"
$env:WENLAN_EMBED_CPU='0'
foreach ($file in @("$b\cuda\wenlan_flat.dll","$env:WENLAN_KASYA_DIR\retrieval.onnx","$env:WENLAN_DATA_DIR\memorydb\kasya-150m-v1")) {
 if (!(Test-Path -LiteralPath $file)) { throw "Missing: $file" }
}
$env:WENLAN_HOME="$b\home"
$env:ORT_DYLIB_PATH="$b\cuda\onnxruntime.dll"
$env:PATH="$b\cuda;$b\bin;"+$env:PATH
$tuning=Get-Content -Raw "$b\cuda\tuning.json" | ConvertFrom-Json
$env:WENLAN_CUDA_BATCH=[string]$tuning.batch
$env:WENLAN_CUDA_LANES=[string]$tuning.lanes
$env:RAYON_NUM_THREADS='8'
$url='http://127.0.0.1:7878/api'
$exe="$b\cuda\wenlan-server.exe"
foreach($file in @($exe,$env:ORT_DYLIB_PATH,"$b\cuda\onnxruntime_providers_cuda.dll","$b\cuda\onnxruntime_providers_shared.dll")) {
 if (!(Test-Path -LiteralPath $file)) { throw "Missing: $file" }
}
function Get-WenlanGpuHealth {
 try { $r=Invoke-RestMethod "$url/health" -TimeoutSec 5 } catch { return $false }
 if ($r.data_root -ne $env:WENLAN_DATA_DIR) {throw 'Wrong server on port 7878'}
 return $true
}
if (!(Get-WenlanGpuHealth)) {
 $stamp=Get-Date -Format yyyyMMdd-HHmmss
 $p=Start-Process -FilePath $exe -WorkingDirectory $b -WindowStyle Hidden -ArgumentList '--data-dir',$env:WENLAN_DATA_DIR,'--bind-addr','127.0.0.1:7878' -RedirectStandardOutput "$b\logs\cuda-$stamp.out" -RedirectStandardError "$b\logs\cuda-$stamp.err" -PassThru
}
for ($i=0;$i -lt 90;$i++){
 if ($p -and $p.HasExited){throw 'Server exited. See logs.'}
 if(Get-WenlanGpuHealth){
  $server=Get-Process wenlan-server | Where-Object Path -eq $exe
  if(!$server){throw 'Non-CUDA server already running'}
  if((Invoke-RestMethod "$url/status" -TimeoutSec 15).embedding_model.state -eq 'ready' -and $server.Modules.ModuleName -contains 'onnxruntime_providers_cuda.dll'){
   Write-Output "Wenlan CUDA: http://127.0.0.1:7878 PID=$($server.Id) lanes=$env:WENLAN_CUDA_LANES batch=$env:WENLAN_CUDA_BATCH"
   return
  }
 }
 Start-Sleep -Seconds 1
}
throw 'CUDA embedding provider not ready; check logs.'
