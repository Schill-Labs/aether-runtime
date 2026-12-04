<#
.SYNOPSIS
    Stage a Windows MSIX + Inno Setup installer layout + opt-in crash minidump collector for Aether Studio.
#>
[CmdletBinding()]
param(
    [string]$Version = "0.1.0",
    [string]$ReleaseDir = "",
    [string]$OutDir = "",
    [string]$Publisher = "CN=Aether Engine Dev Code Signing"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$EngineRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($ReleaseDir)) {
    $ReleaseDir = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR "release" } else { Join-Path (Split-Path $EngineRoot -Parent) "target\release" }
}
if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $EngineRoot "dist-installer\AetherStudio-$Version"
}

$MsixDir = Join-Path $OutDir "msix"
$InnoDir = Join-Path $OutDir "inno"
New-Item -ItemType Directory -Force -Path $MsixDir, $InnoDir | Out-Null

foreach ($exe in @("aether-studio.exe", "aether-host.exe", "aether-player.exe")) {
    $src = Join-Path $ReleaseDir $exe
    if (Test-Path $src) {
        Copy-Item -Path $src -Destination (Join-Path $MsixDir $exe) -Force
        Copy-Item -Path $src -Destination (Join-Path $InnoDir $exe) -Force
    }
}

$AppxManifest = @"
<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
         xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10"
         xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities"
         IgnorableNamespaces="uap rescap">
  <Identity Name="AetherEngine.Studio" Publisher="$Publisher" Version="$Version.0" ProcessorArchitecture="x64" />
  <Properties>
    <DisplayName>Aether Studio</DisplayName>
    <PublisherDisplayName>Aether Engine</PublisherDisplayName>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="10.0.19041.0" MaxVersionTested="10.0.26100.0" />
  </Dependencies>
  <Applications>
    <Application Id="AetherStudio" Executable="aether-studio.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="Aether Studio" Description="0%-Royalty Native 3D Game Engine" BackgroundColor="#1A1A1A" Square150x150Logo="Assets\Square150.png" Square44x44Logo="Assets\Square44.png" />
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"@
[System.IO.File]::WriteAllText((Join-Path $MsixDir "AppxManifest.xml"), $AppxManifest, [System.Text.UTF8Encoding]::new($false))

$InnoScript = @"
[Setup]
AppName=Aether Studio
AppVersion=$Version
DefaultDirName={autopf}\AetherStudio
DefaultGroupName=Aether Studio
OutputBaseFilename=AetherStudio-Setup-$Version-x64
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Files]
Source: "aether-studio.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "aether-host.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "aether-player.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "aether-crash-handler.ps1"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Aether Studio"; Filename: "{app}\aether-studio.exe"; Parameters: "--dx12 --ultra"
Name: "{autodesktop}\Aether Studio"; Filename: "{app}\aether-studio.exe"; Parameters: "--dx12 --ultra"
"@
[System.IO.File]::WriteAllText((Join-Path $InnoDir "AetherStudio.iss"), $InnoScript, [System.Text.UTF8Encoding]::new($false))

$CrashHandler = @'
param([string]$DumpDir = "$env:LOCALAPPDATA\AetherStudio\CrashDumps")
New-Item -ItemType Directory -Force -Path $DumpDir | Out-Null
$meta = @{
  timestamp = (Get-Date).ToString("o")
  os = [System.Environment]::OSVersion.VersionString
  opt_in = ($env:AETHER_CRASH_TELEMETRY -eq "1")
} | ConvertTo-Json
[System.IO.File]::WriteAllText((Join-Path $DumpDir "last_session.json"), $meta)
Write-Output "Crash dump directory ready: $DumpDir"
'@
[System.IO.File]::WriteAllText((Join-Path $InnoDir "aether-crash-handler.ps1"), $CrashHandler, [System.Text.UTF8Encoding]::new($false))

Write-Output "Staged MSIX + Inno installer bundle at: $OutDir"
