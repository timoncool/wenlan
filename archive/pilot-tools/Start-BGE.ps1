$ErrorActionPreference = 'Stop'
$b = $PSScriptRoot
$env:WENLAN_DATA_DIR = "$b\library"
$env:WENLAN_HOME = "$b\home"
$env:HF_HOME = "$b\models"
$env:PATH = "$b\bin;" + $env:PATH
function Test-WenlanStudios {
    try { $s = Invoke-RestMethod http://127.0.0.1:7878/api/health -TimeoutSec 4 }
    catch { return $false }
    if ($s.data_root -ne $env:WENLAN_DATA_DIR) { throw 'Another server is on port 7878' }
    return $true
}
if (!(Test-WenlanStudios)) {
    $stamp = Get-Date -Format yyyyMMdd-HHmmss
    $process = Start-Process -WindowStyle Hidden -FilePath "$b\bin\wenlan-server.exe" -WorkingDirectory $b -ArgumentList '--data-dir',"$b\library",'--bind-addr','127.0.0.1:7878' -RedirectStandardOutput "$b\logs\$stamp.out" -RedirectStandardError "$b\logs\$stamp.err" -PassThru
    foreach ($i in 1..60) {
        Start-Sleep -Seconds 1
        if (Test-WenlanStudios) { break }
        if ($process.HasExited) { throw "Start failed, see logs\$stamp.err" }
    }
    if (!(Test-WenlanStudios)) { throw 'Server is not ready' }
}
Write-Output 'Wenlan: http://127.0.0.1:7878'
