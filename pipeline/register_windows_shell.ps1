<#
.SYNOPSIS
    Register or unregister HKCU (zero-admin) Windows file associations for .aether scenes and .apak game packages.
.EXAMPLE
    powershell -ExecutionPolicy Bypass -File .\register_windows_shell.ps1 -DryRun
    powershell -ExecutionPolicy Bypass -File .\register_windows_shell.ps1 -Install
    powershell -ExecutionPolicy Bypass -File .\register_windows_shell.ps1 -Uninstall
#>
[CmdletBinding()]
param(
    [switch]$DryRun,
    [switch]$Install,
    [switch]$Uninstall,
    [string]$BinDir = "",
    [string]$IconPath = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

if (-not $IconPath) {
    $IconPath = Join-Path $PSScriptRoot "assets\AetherStudio.ico"
}
if (-not $BinDir) {
    $parent = Split-Path -Parent $PSScriptRoot
    if (Test-Path (Join-Path $parent "aether-studio.exe")) {
        $BinDir = $parent
    } elseif ($env:CARGO_TARGET_DIR -and (Test-Path (Join-Path $env:CARGO_TARGET_DIR "release\aether-studio.exe"))) {
        $BinDir = Join-Path $env:CARGO_TARGET_DIR "release"
    } else {
        $BinDir = Join-Path $parent "target\release"
    }
}

if (-not $DryRun -and -not $Install -and -not $Uninstall) {
    $DryRun = $true
}

$studioExe = Join-Path $BinDir "aether-studio.exe"
$playerExe = Join-Path $BinDir "aether-player.exe"

$entries = @(
    @{ Path = "HKCU:\Software\Classes\.aether"; Name = "(Default)"; Value = "AetherEngine.Scene" },
    @{ Path = "HKCU:\Software\Classes\AetherEngine.Scene"; Name = "(Default)"; Value = "Aether Engine Scene" },
    @{ Path = "HKCU:\Software\Classes\AetherEngine.Scene\DefaultIcon"; Name = "(Default)"; Value = "`"$IconPath`",0" },
    @{ Path = "HKCU:\Software\Classes\AetherEngine.Scene\shell\open\command"; Name = "(Default)"; Value = "`"$studioExe`" --scene `"%1`"" },
    @{ Path = "HKCU:\Software\Classes\.apak"; Name = "(Default)"; Value = "AetherEngine.Package" },
    @{ Path = "HKCU:\Software\Classes\AetherEngine.Package"; Name = "(Default)"; Value = "Aether Engine Game Package" },
    @{ Path = "HKCU:\Software\Classes\AetherEngine.Package\DefaultIcon"; Name = "(Default)"; Value = "`"$IconPath`",0" },
    @{ Path = "HKCU:\Software\Classes\AetherEngine.Package\shell\open\command"; Name = "(Default)"; Value = "`"$playerExe`" --pak `"%1`"" }
)

if ($Uninstall) {
    foreach ($root in @(
        "HKCU:\Software\Classes\.aether",
        "HKCU:\Software\Classes\AetherEngine.Scene",
        "HKCU:\Software\Classes\.apak",
        "HKCU:\Software\Classes\AetherEngine.Package"
    )) {
        if ($DryRun) {
            Write-Output "[DRY-RUN] Remove-Item -Recurse -Force $root"
        } elseif (Test-Path $root) {
            Remove-Item -Path $root -Recurse -Force
            Write-Output "Removed $root"
        }
    }
    Write-Output "SHELL_ASSOCIATIONS_UNINSTALLED=1"
    exit 0
}

if (-not (Test-Path $studioExe)) {
    throw "Missing aether-studio.exe at $studioExe"
}
if (-not (Test-Path $playerExe)) {
    throw "Missing aether-player.exe at $playerExe"
}

foreach ($e in $entries) {
    if ($DryRun) {
        Write-Output "[DRY-RUN] Set $($e.Path) [$($e.Name)] = $($e.Value)"
    } else {
        New-Item -Path $e.Path -Force | Out-Null
        Set-ItemProperty -Path $e.Path -Name $e.Name -Value $e.Value
    }
}

Write-Output "SHELL_ASSOCIATIONS_OK=1 (DryRun=$DryRun)"
