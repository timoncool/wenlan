[CmdletBinding()]
param([int]$DigestProcessId, [switch]$ValidateOnly)
$ErrorActionPreference='Stop'
$b='F:\AI\Wenlan'
$stage="$b\wiki-stage"
$digest="$stage\digest-v4"
$worker="$b\bin\worker.json"
$cli="$b\target\release\wenlan.exe"
$env:WENLAN_DATA_DIR="$b\studios-giga"
$env:WENLAN_HOME="$b\home"
$env:HF_HOME="$b\models"
$env:PATH="$b\bin;$env:PATH;C:\Program Files\Git\usr\bin"
$env:TEMP="$b\tmp"
$env:TMP=$env:TEMP
$env:LIBCLANG_PATH="$b\tools\clang\native"
$env:CMAKE_BUILD_PARALLEL_LEVEL='1'
$env:CARGO_PROFILE_RELEASE_LTO='false'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS='64'
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL='1'
$env:CARGO_PROFILE_RELEASE_DEBUG='0'
$stamp=Get-Date -Format yyyyMMdd-HHmmss
foreach($file in @($worker,"$digest\digest-jobs.json","$digest\sources-v2.jsonl","$b\fork\crates\wenlan-cli\src\commands\review.rs","$b\fork\tools\studio-ingest\Cargo.toml")){
 if(!(Test-Path -LiteralPath $file -PathType Leaf)){throw "missing: $file"}
}
if($DigestProcessId){
 $p=Get-Process -Id $DigestProcessId -ErrorAction SilentlyContinue
 if($p -and $p.Path -ne $cli){throw 'unexpected digest process'}
 if($p){
  Write-Output "waiting for $DigestProcessId"
  if(!$ValidateOnly){$p.WaitForExit()}
 }
}
if($ValidateOnly){Write-Output 'validated';return}
if((Get-Process -Name wenlan,seppia -ErrorAction SilentlyContinue) -or (Test-Path "$digest\PAUSE")){throw 'busy or paused'}
Set-Location "$b\fork"
$env:CARGO_TARGET_DIR="$b\target"
cargo build --locked --offline --release -p wenlan -p wenlan-server --bin wenlan -j 8
if($LASTEXITCODE){throw 'build failed'}
$base=@('repo','synthesize','--root',"$b\studios",'--project','Studios','--profile','iq4','--preset','extract','--corpus','--chars','32000','--worker',$worker)
$count=(Get-ChildItem -LiteralPath "$digest\briefs" -Filter '*.json' -File).Count
if($count -lt 1194){
 Write-Output "resuming missing batches from $count"
 & $cli @base --out $digest --projection "$stage\corpus-v2\unique-v1.jsonl"
 if($LASTEXITCODE){throw 'unresolved extraction errors'}
}
$env:CARGO_TARGET_DIR="$PSScriptRoot\ingest\target"
cargo build --release --locked --offline --manifest-path "$b\fork\tools\studio-ingest\Cargo.toml" --bin evidence
if($LASTEXITCODE){throw 'evidence build failed'}
$ledger="$digest\ledger-$stamp.jsonl"
& "$env:CARGO_TARGET_DIR\release\evidence.exe" $b $ledger
if($LASTEXITCODE){throw 'evidence validation failed'}
$summary=Get-Content -LiteralPath $ledger -Encoding utf8 -Tail 1|ConvertFrom-Json
if($summary.completed -ne 1194 -or $summary.claims -le 0){throw 'incomplete ledger'}
Write-Output "validated $ledger"
$review="$stage\review-v2"
& $cli @base --out $review --review $ledger --batches 4
if($LASTEXITCODE){throw 'inspect first reviews'}
Write-Output "review sample ready: $review"
