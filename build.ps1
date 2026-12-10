# Builds resume-score-agent with MSVC link.exe + xwin-fetched Windows SDK/CRT libs.
# Usage: powershell -ExecutionPolicy Bypass -File .\build.ps1 [--run] [cargo args]
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

$run = $false
if ($args -contains '--run') {
    $run = $true
    $args = @($args | Where-Object { $_ -ne '--run' })
}

$test = $false
if ($args -contains '--test') {
    $test = $true
    $args = @($args | Where-Object { $_ -ne '--test' })
}

$vc = "C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if (!(Test-Path $vc)) { throw "vcvars64.bat not found at $vc" }

# 1. Import the VS build environment (PATH -> link.exe, INCLUDE/LIB for cl.exe).
cmd /c "`"$vc`" >nul && set" | ForEach-Object {
    if ($_ -match '^([^=]+)=(.*)$') {
        Set-Item -Path "env:$($matches[1])" -Value $matches[2] -ErrorAction SilentlyContinue
    }
}

# 2. Point INCLUDE/LIB at the xwin-splatted Windows SDK + CRT (no admin needed).
$xwin = "C:\Users\saiga\.xwin\splat"
$sdkInc = "$xwin\sdk\include"
$sdkLibUm = "$xwin\sdk\lib\um\x86_64"
$sdkLibUcrt = "$xwin\sdk\lib\ucrt\x86_64"
$crtLib = "$xwin\crt\lib\x86_64"
$crtInc = "$xwin\crt\include"

foreach ($p in @($sdkInc, $sdkLibUm, $sdkLibUcrt)) {
    if (!(Test-Path $p)) { throw "xwin splat path missing: $p (run xwin splat first)" }
}

$env:LIB = "$sdkLibUm;$sdkLibUcrt;$crtLib;" + $env:LIB
$env:INCLUDE = "$sdkInc\um;$sdkInc\shared;$sdkInc\ucrt;$sdkInc\winrt;$sdkInc\cppwinrt;$crtInc;" + $env:INCLUDE

Write-Host "LIB     = $env:LIB"
Write-Host "INCLUDE = $($env:INCLUDE.Split(';')[0..4] -join ';')"

# 3. Build. Keep the target dir off OneDrive (sync locks break some build scripts).
if (!$env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = "C:\Users\saiga\.build-cache\resume-score-agent\target" }
$cargo = "$env:USERPROFILE\.cargo\bin\cargo.exe"
if ($test) {
    & $cargo test @args
    exit $LASTEXITCODE
}
& $cargo build --release @args
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# 4. Optional: --run starts the server.
if ($run) {
    $exe = Join-Path $env:CARGO_TARGET_DIR "release\resume-score-agent.exe"
    if (!(Test-Path $exe)) { throw "built binary missing: $exe" }
    Write-Host "Starting $exe -> http://127.0.0.1:3000"
    & $exe
    exit $LASTEXITCODE
}
exit 0
