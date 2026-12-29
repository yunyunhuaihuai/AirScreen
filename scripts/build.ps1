param(
    [string]$ApolloDir = $env:APOLLO_DIR,
    [switch]$TestOnly
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path $PSScriptRoot -Parent)

function Assert-BuildSuccess {
    if ($LASTEXITCODE -ne 0) { throw "Command failed ($LASTEXITCODE)" }
}

if ($ApolloDir -or !(Test-Path 'core-bundle\airscreen-core.exe')) {
    & "$PSScriptRoot\stage-core.ps1" -ApolloDir $ApolloDir
}
if (Test-Path 'core-bundle\config') {
    throw 'Refusing to bundle runtime configuration. Use a clean core-bundle directory.'
}

if (!(Test-Path 'node_modules\.bin\tauri.cmd')) {
    npm.cmd ci --no-audit --no-fund
    Assert-BuildSuccess
}

Write-Host '=== 1/5 Node layout tests ==='
npm.cmd test
Assert-BuildSuccess

Write-Host '=== 2/5 Rust probe & core tests ==='
cargo test --manifest-path probe/Cargo.toml
Assert-BuildSuccess
cargo test --manifest-path src-tauri/Cargo.toml
Assert-BuildSuccess

Write-Host '=== 3/5 Frontend build & UI replay ==='
npm.cmd run build
Assert-BuildSuccess
node tests/render.mjs
Assert-BuildSuccess

if ($TestOnly) { return }

Write-Host '=== 4/5 Tauri release & NSIS bundle ==='
node_modules\.bin\tauri.cmd build --bundles nsis
Assert-BuildSuccess

Write-Host '=== 5/5 Assemble portable bundle & SHA256SUMS ==='
$bin = 'src-tauri\target\release'
$portable = 'release\AirScreen'
if (Test-Path $portable) { Remove-Item -LiteralPath $portable -Recurse -Force }
New-Item -Path $portable -ItemType Directory -Force | Out-Null

Copy-Item -LiteralPath "$bin\AirScreen.exe" -Destination $portable -Force
if (Test-Path "$bin\WebView2Loader.dll") {
    Copy-Item -LiteralPath "$bin\WebView2Loader.dll" -Destination $portable -Force
}
Set-Content -LiteralPath "$portable\portable.flag" -Value 'AirScreen portable mode' -Encoding ASCII
Copy-Item -LiteralPath 'core-bundle' -Destination "$portable\core" -Recurse -Force
if (Test-Path "$portable\core\config") {
    Remove-Item -LiteralPath "$portable\core\config" -Recurse -Force
}
Copy-Item -LiteralPath 'LICENSE', 'THIRD_PARTY_NOTICES.md' -Destination $portable -Force
Copy-Item -LiteralPath 'licenses' -Destination "$portable\licenses" -Recurse -Force

$setup = Get-ChildItem -LiteralPath "$bin\bundle\nsis" -Filter '*_x64-setup.exe' |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
if (!$setup) { throw 'Missing x64 NSIS setup' }
Copy-Item -LiteralPath $setup.FullName -Destination 'release\AirScreen-Setup.exe' -Force

if (Test-Path 'release\AirScreen-Portable.zip') { Remove-Item -LiteralPath 'release\AirScreen-Portable.zip' -Force }
Compress-Archive -LiteralPath $portable -DestinationPath 'release\AirScreen-Portable.zip' -Force

Get-ChildItem 'release' -File | Where-Object { $_.Extension -in '.exe', '.zip' } |
    Get-FileHash -Algorithm SHA256 |
    ForEach-Object { $_.Hash + '  ' + (Split-Path $_.Path -Leaf) } |
    Set-Content -Encoding ASCII 'release\SHA256SUMS.txt'

Get-Content 'release\SHA256SUMS.txt'
