# Refreshes the three static README screenshots (see capture.md).
# Usage:  powershell -NoProfile -File docs\screens\refresh.ps1
# live.png is captured by hand against a real session (see capture.md).

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
Set-Location $repo

cargo build -p ucal-app
if ($LASTEXITCODE -ne 0) { throw "build failed" }

function Capture($page, $light, $out) {
    $tmp = New-Item -ItemType Directory (Join-Path $env:TEMP ("ucal-shots-" + [guid]::NewGuid()))
    $env:LOCALAPPDATA = $tmp.FullName
    $env:UCAL_ENGINE = "prototype"
    $env:UCAL_SHOT_PAGE = $page
    if ($light) { $env:UCAL_SHOT_LIGHT = "1" } else { Remove-Item Env:UCAL_SHOT_LIGHT -ErrorAction SilentlyContinue }
    Start-Process -FilePath ".\target\debug\ucal-app.exe"
    Start-Sleep -Seconds 7
    & "$repo\artifacts\screens\shot.ps1" -Out $out
    Stop-Process -Name ucal-app -ErrorAction SilentlyContinue
    Copy-Item "$repo\artifacts\screens\$out" "$repo\docs\screens\$out" -Force
}

Capture "live"      $false "sessions.png"
Capture "compare"   $false "compare.png"
Capture "overview"  $false "overview.png"
Capture "settings"  $true  "settings-light.png"

Remove-Item Env:UCAL_SHOT_PAGE -ErrorAction SilentlyContinue
Remove-Item Env:UCAL_SHOT_LIGHT -ErrorAction SilentlyContinue
Remove-Item Env:UCAL_ENGINE -ErrorAction SilentlyContinue
Write-Output "docs/screens refreshed: sessions.png, compare.png, overview.png, settings-light.png"
