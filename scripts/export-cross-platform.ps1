<#
.SYNOPSIS
    Unified cross-platform standalone game export layout generator for AetherEngine.
.PARAMETER Target
    windows-x64 | linux-x64 | macos-arm64 | android | ios | wasm-webgpu
#>
[CmdletBinding()]
param(
    [ValidateSet("windows-x64", "linux-x64", "macos-arm64", "android", "ios", "wasm-webgpu")]
    [string]$Target = "windows-x64",
    [Parameter(Mandatory = $true)]
    [string]$PakPath,
    [string]$GameName = "AetherGame",
    [string]$OutDir = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $PakPath)) {
    throw "Pak file not found: $PakPath"
}
$EngineRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $EngineRoot "dist-export\$GameName-$Target"
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Copy-Item -LiteralPath $PakPath -Destination (Join-Path $OutDir "$GameName.apak") -Force

$TargetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path (Split-Path $EngineRoot -Parent) "target" }
$backend = switch ($Target) {
    "windows-x64" { "dx12" }
    "linux-x64"   { "vulkan" }
    "macos-arm64" { "metal" }
    "android"     { "vulkan" }
    "ios"         { "metal" }
    "wasm-webgpu" { "webgpu" }
}

if ($Target -eq "windows-x64") {
    $player = Join-Path $TargetRoot "release\aether-player.exe"
    if (Test-Path $player) {
        Copy-Item -LiteralPath $player -Destination (Join-Path $OutDir "$GameName.exe") -Force
    }
    $bat = "@echo off`r`n`"%~dp0$GameName.exe`" --pak `"%~dp0$GameName.apak`" --dx12`r`n"
    [System.IO.File]::WriteAllText((Join-Path $OutDir "Launch_$GameName.bat"), $bat, [System.Text.Encoding]::ASCII)
} else {
    $sh = "#!/usr/bin/env sh`nexec `"`$(dirname `"`$0`")/aether-player`" --pak `"`$(dirname `"`$0`")/$GameName.apak`" --$backend`n"
    [System.IO.File]::WriteAllText((Join-Path $OutDir "launch_$GameName.sh"), $sh, [System.Text.UTF8Encoding]::new($false))
}

$manifest = @{
    game_name = $GameName
    target = $Target
    graphics_backend = $backend
    pak_file = "$GameName.apak"
    royalty_percent = 0
} | ConvertTo-Json -Depth 4
[System.IO.File]::WriteAllText((Join-Path $OutDir "export_manifest.json"), $manifest, [System.Text.UTF8Encoding]::new($false))
Write-Output "Exported $GameName ($Target / $backend) -> $OutDir"
