param(
    [string]$ApolloDir = $env:APOLLO_DIR,
    [string]$TargetDir = ''
)
$ErrorActionPreference = 'Stop'
if ([string]::IsNullOrWhiteSpace($ApolloDir)) { throw 'Specify -ApolloDir or set APOLLO_DIR to your Apollo folder.' }
$root = Split-Path $PSScriptRoot -Parent
if ([string]::IsNullOrWhiteSpace($TargetDir)) {
    $TargetDir = Join-Path $root 'core-bundle'
}

$required = @(
    'sunshine.exe',
    'zlib1.dll',
    'assets\apps.json',
    'assets\shaders',
    'tools\dxgi-info.exe',
    'drivers\sudovda\SudoVDA.inf'
)
foreach ($rel in $required) {
    $full = Join-Path $ApolloDir $rel
    if (!(Test-Path -LiteralPath $full)) {
        throw "Missing required Apollo payload: $full"
    }
}

New-Item -ItemType Directory -Path $TargetDir -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $TargetDir 'assets') -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $TargetDir 'tools') -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $TargetDir 'drivers\sudovda') -Force | Out-Null

Copy-Item -LiteralPath (Join-Path $ApolloDir 'sunshine.exe') -Destination (Join-Path $TargetDir 'airscreen-core.exe') -Force
Copy-Item -LiteralPath (Join-Path $ApolloDir 'zlib1.dll') -Destination (Join-Path $TargetDir 'zlib1.dll') -Force
Copy-Item -LiteralPath (Join-Path $ApolloDir 'tools\dxgi-info.exe') -Destination (Join-Path $TargetDir 'tools\dxgi-info.exe') -Force

# Copy assets (shaders + app definitions + icons; exclude assets/web since AirScreen replaces the web UI)
$srcAssets = Join-Path $ApolloDir 'assets'
$dstAssets = Join-Path $TargetDir 'assets'
Get-ChildItem -LiteralPath $srcAssets | Where-Object { $_.Name -ne 'web' } | ForEach-Object {
    $dest = Join-Path $dstAssets $_.Name
    if ($_.PSIsContainer) {
        if (Test-Path -LiteralPath $dest) { Remove-Item -LiteralPath $dest -Recurse -Force }
        Copy-Item -LiteralPath $_.FullName -Destination $dest -Recurse -Force
    } else {
        Copy-Item -LiteralPath $_.FullName -Destination $dest -Force
    }
}

# Copy SudoVDA driver package
Copy-Item -Path (Join-Path $ApolloDir 'drivers\sudovda\*') -Destination (Join-Path $TargetDir 'drivers\sudovda') -Recurse -Force

Write-Host "Staged AirScreen core bundle into $TargetDir"
