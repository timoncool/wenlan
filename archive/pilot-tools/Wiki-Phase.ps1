param([ValidateSet('Check','Pause','Restore','Verify')]$Phase,[int]$WorkerPid)
$ErrorActionPreference='Stop'
$b=$PSScriptRoot
$api='http://127.0.0.1:7878/api'
function Get-LocalListener([int]$Port) {
 $listeners=@(Get-NetTCPConnection -LocalPort $Port -State Listen -ErrorAction SilentlyContinue)
 if($listeners.Count -ne 1 -or $listeners[0].LocalAddress -ne '127.0.0.1'){throw "Expected one loopback listener at $Port"}
 Get-Process -Id $listeners[0].OwningProcess
}
if($Phase -eq 'Restore'){
 if(!(Get-Command Get-FileHash -ErrorAction SilentlyContinue)){
  function Get-FileHash([string]$LiteralPath){
   $stream=[IO.File]::OpenRead($LiteralPath)
   $sha=[Security.Cryptography.SHA256]::Create()
   try{[pscustomobject]@{Hash=[BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','')}}
   finally{$sha.Dispose();$stream.Dispose()}
  }
 }
 & "$b\Start-Wenlan.ps1"
 return
}
if($Phase -eq 'Verify'){
 if((Get-LocalListener 8181).Id -ne $WorkerPid){throw 'Wrong worker'}
 if(Get-NetTCPConnection -LocalPort 18547 -State Listen -ErrorAction SilentlyContinue){throw 'Giga active'}
 return
}
if(Get-Process seppia -ErrorAction SilentlyContinue){throw 'Other Seppia active'}
$h=Invoke-RestMethod "$api/health" -TimeoutSec 10
if($h.data_root -ne "$b\studios-giga" -or !$h.data_root_identity){throw 'Wrong root'}
$pr=Get-LocalListener 7878
if($pr.Path -ne "$b\cuda\giga\wenlan-server.exe"){throw 'Read mode required'}
$l=Get-LocalListener 18547
$cmd=(Get-CimInstance Win32_Process -Filter "ProcessId=$($l.Id)").CommandLine
if($l.Path -ne "$HOME\.lmstudio\extensions\backends\llama.cpp-win-x86_64-nvidia-cuda13-avx2-2.86.0\llama-server.exe" -or !$cmd.Contains("$b\models\compare\giga-test\") -or !$cmd.Contains("$b\studios-giga\giga.key")){throw 'Unexpected worker'}
if((Invoke-RestMethod "$api/status" -TimeoutSec 15).queue.state -ne 'idle'){throw 'Import in progress'}
if($Phase -eq 'Check'){return}
Invoke-RestMethod "$api/shutdown" -Method Post -Headers @{'x-wenlan-expected-root'=$h.data_root_identity} -TimeoutSec 90|Out-Null
if(!$pr.WaitForExit(120000)){throw 'Read daemon still running'}
if(!$l.HasExited -and (Get-LocalListener 18547).Id -eq $l.Id){$l.Kill();$l.WaitForExit()}
