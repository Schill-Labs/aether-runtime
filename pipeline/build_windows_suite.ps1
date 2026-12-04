<#
.SYNOPSIS
    Build the full Aether Windows Suite:
      1) Portable Windows App Bundle (all 5 release EXEs + pipeline + DCC bridges + studio assets + launchers)
      2) Real compiled Inno Setup 6 Windows x64 Installer (AetherStudio-Setup-<Version>-x64.exe)
      3) Real compiled Windows 11 MSIX Package (AetherStudio-<Version>-x64.msix via makeappx.exe)
      4) SHA256SUMS.txt + SUITE_MANIFEST.json
    Writes strictly to dist-windows\ (gitignored).
#>
[CmdletBinding()]
param(
    [string]$Version = "1.0.2",
    [string]$EngineDir = "",
    [string]$ReleaseDir = "",
    [string]$OutRoot = "",
    [string]$Publisher = "CN=Aether Engine Dev"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$PipelineDir = $PSScriptRoot
if (-not $EngineDir) {
    $parent = Split-Path -Parent $PipelineDir
    if (Test-Path (Join-Path $parent "Cargo.toml")) {
        $EngineDir = $parent
    } elseif (Test-Path (Join-Path $parent "engine\Cargo.toml")) {
        $EngineDir = Join-Path $parent "engine"
    } else {
        $EngineDir = $parent
    }
}
$AetherRoot = Split-Path -Parent $EngineDir

if (-not $ReleaseDir) {
    $candidates = @()
    if ($env:CARGO_TARGET_DIR) { $candidates += (Join-Path $env:CARGO_TARGET_DIR "release") }
    $candidates += (Join-Path $EngineDir "target\release")
    $candidates += (Join-Path $AetherRoot "target\release")
    foreach ($c in $candidates) {
        if (Test-Path (Join-Path $c "aether-studio.exe")) {
            $ReleaseDir = $c
            break
        }
    }
    if (-not $ReleaseDir) { $ReleaseDir = Join-Path $EngineDir "target\release" }
}

if (-not $OutRoot) {
    $OutRoot = Join-Path $EngineDir "dist-windows\AetherSuite-$Version"
}

$VenvPy = @(
    (Join-Path $EngineDir ".venv312\Scripts\python.exe"),
    (Join-Path $AetherRoot ".venv312\Scripts\python.exe")
) | Where-Object { Test-Path $_ } | Select-Object -First 1

$PortableDir = Join-Path $OutRoot "portable"
$MsixStageDir = Join-Path $OutRoot "msix-stage"
$InnoStageDir = Join-Path $OutRoot "inno-stage"

if (Test-Path $OutRoot) {
    Remove-Item -LiteralPath $OutRoot -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $PortableDir, $MsixStageDir, $InnoStageDir | Out-Null

# 1. Generate or reuse Windows ICO + MSIX PNG icons
$IconDir = Join-Path $PipelineDir "assets"
$HasPrebuiltIcons = (Test-Path (Join-Path $IconDir "AetherStudio.ico")) -and (Test-Path (Join-Path $IconDir "Square150.png"))
if ($VenvPy) {
    & $VenvPy (Join-Path $PipelineDir "generate_app_icons.py") --out-dir $IconDir | Out-Null
    if ($LASTEXITCODE -ne 0 -and -not $HasPrebuiltIcons) { throw "Failed to generate Windows icons" }
} elseif (-not $HasPrebuiltIcons) {
    & python (Join-Path $PipelineDir "generate_app_icons.py") --out-dir $IconDir | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Failed to generate Windows icons" }
}

# 2. Populate portable bundle
$RequiredExes = @("aether-studio.exe", "aether-host.exe", "aether-player.exe", "aether-cook.exe")
$OptionalExes = @("aether-bench.exe")
$Exes = @()
foreach ($exe in $RequiredExes) {
    $src = Join-Path $ReleaseDir $exe
    if (-not (Test-Path $src)) { throw "Missing release binary: $src" }
    Copy-Item $src (Join-Path $PortableDir $exe) -Force
    Copy-Item $src (Join-Path $MsixStageDir $exe) -Force
    Copy-Item $src (Join-Path $InnoStageDir $exe) -Force
    $Exes += $exe
}
foreach ($exe in $OptionalExes) {
    $src = Join-Path $ReleaseDir $exe
    if (Test-Path $src) {
        Copy-Item $src (Join-Path $PortableDir $exe) -Force
        Copy-Item $src (Join-Path $MsixStageDir $exe) -Force
        Copy-Item $src (Join-Path $InnoStageDir $exe) -Force
        $Exes += $exe
    }
}

$GltfVal = Join-Path $AetherRoot ".tools\bin\gltf_validator.exe"
if (Test-Path $GltfVal) {
    foreach ($dest in @($PortableDir, $InnoStageDir, $MsixStageDir)) {
        New-Item -ItemType Directory -Force -Path (Join-Path $dest "tools") | Out-Null
        Copy-Item $GltfVal (Join-Path $dest "tools\gltf_validator.exe") -Force
    }
}

# Copy pipeline + scripts + studio assets + plugin sample + docs/licenses
foreach ($dest in @($PortableDir, $InnoStageDir, $MsixStageDir)) {
    Copy-Item $PipelineDir (Join-Path $dest "pipeline") -Recurse -Force
    Remove-Item (Join-Path $dest "pipeline\tool_manifest.json") -Force -ErrorAction SilentlyContinue
    Get-ChildItem (Join-Path $dest "pipeline") -Recurse -Directory -Filter "__pycache__" -ErrorAction SilentlyContinue |
        Remove-Item -Recurse -Force -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force -Path (Join-Path $dest "scripts"), (Join-Path $dest "examples\plugins") | Out-Null
    foreach ($sc in @("blender_export_headless.py", "mcp_blender_bridge.py", "vo_facs_worker.py")) {
        $sp = Join-Path $EngineDir "scripts\$sc"
        if (Test-Path $sp) { Copy-Item $sp (Join-Path $dest "scripts\$sc") -Force }
    }
    $samplePlugin = Join-Path $EngineDir "examples\plugins\hello_aether_plugin.rs"
    if (Test-Path $samplePlugin) { Copy-Item $samplePlugin (Join-Path $dest "examples\plugins\hello_aether_plugin.rs") -Force }
    foreach ($doc in @("README.md", "LICENSE-MIT", "LICENSE-APACHE")) {
        $dp = Join-Path $EngineDir $doc
        if (Test-Path $dp) { Copy-Item $dp (Join-Path $dest $doc) -Force }
    }
    $studioAssetsSrc = Join-Path $EngineDir "public\scenes"
    if (Test-Path $studioAssetsSrc) {
        Copy-Item $studioAssetsSrc (Join-Path $dest "assets\scenes") -Recurse -Force
    }
}

# Double-click Windows launchers in portable & Inno stage (single-quoted here-strings prevent quote loss)
$LaunchStudio = (@'
@echo off
cd /d "%~dp0"
start "" "%~dp0aether-studio.exe" --dx12 --ray-shadows --ultra %*
'@ -replace "`r?`n", "`r`n") + "`r`n"

$LaunchHost = (@'
@echo off
cd /d "%~dp0"
"%~dp0aether-host.exe" --http 127.0.0.1:8088 --dx12 --ray-shadows --taa %*
'@ -replace "`r?`n", "`r`n") + "`r`n"

$LaunchDoctor = (@'
@echo off
cd /d "%~dp0"
call "%~dp0pipeline\aether-pipeline.cmd" doctor
pause
'@ -replace "`r?`n", "`r`n") + "`r`n"

$LaunchNew = (@'
@echo off
set /p PNAME=New Aether game project name: 
if "%PNAME%"=="" exit /b 0
call "%~dp0pipeline\aether-pipeline.cmd" new-project "%PNAME%" --dir "%USERPROFILE%\Documents\AetherProjects"
pause
'@ -replace "`r?`n", "`r`n") + "`r`n"

foreach ($dest in @($PortableDir, $InnoStageDir)) {
    [System.IO.File]::WriteAllText((Join-Path $dest "Launch Aether Studio.cmd"), $LaunchStudio)
    [System.IO.File]::WriteAllText((Join-Path $dest "Start Local Agent Host.cmd"), $LaunchHost)
    [System.IO.File]::WriteAllText((Join-Path $dest "Aether Pipeline Doctor.cmd"), $LaunchDoctor)
    [System.IO.File]::WriteAllText((Join-Path $dest "New Aether Game Project.cmd"), $LaunchNew)
}

# 2b. Package Portable Zip archive
$ZipPath = Join-Path $OutRoot "AetherEngine-v$Version-windows-x64.zip"
if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path (Join-Path $PortableDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal

# 3. Build real Windows .msix package via Windows 11 SDK makeappx.exe
$MsixAssetsDir = Join-Path $MsixStageDir "Assets"
New-Item -ItemType Directory -Force -Path $MsixAssetsDir | Out-Null
Copy-Item (Join-Path $IconDir "*.png") $MsixAssetsDir -Force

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
  <Resources>
    <Resource Language="en-us" />
  </Resources>
  <Applications>
    <Application Id="AetherStudio" Executable="aether-studio.exe" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="Aether Studio" Description="0%-Royalty Native Rust 3D Game Engine &amp; Editor" BackgroundColor="#121620" Square150x150Logo="Assets\Square150.png" Square44x44Logo="Assets\Square44.png">
        <uap:DefaultTile Wide310x150Logo="Assets\Wide310x150.png" />
      </uap:VisualElements>
      <Extensions>
        <uap:Extension Category="windows.fileTypeAssociation">
          <uap:FileTypeAssociation Name="aetherscene">
            <uap:DisplayName>Aether Engine Scene</uap:DisplayName>
            <uap:SupportedFileTypes>
              <uap:FileType>.aether</uap:FileType>
            </uap:SupportedFileTypes>
          </uap:FileTypeAssociation>
        </uap:Extension>
      </Extensions>
    </Application>
  </Applications>
  <Capabilities>
    <rescap:Capability Name="runFullTrust" />
  </Capabilities>
</Package>
"@
[System.IO.File]::WriteAllText((Join-Path $MsixStageDir "AppxManifest.xml"), $AppxManifest, [System.Text.UTF8Encoding]::new($false))

$MakeAppx = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin" -Recurse -Filter "makeappx.exe" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -like "*\x64\*" } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName

$MsixPath = Join-Path $OutRoot "AetherStudio-$Version-x64.msix"
if ($MakeAppx) {
    & $MakeAppx pack /d $MsixStageDir /p $MsixPath /o | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "makeappx.exe failed with exit code $LASTEXITCODE" }
} else {
    Write-Warning "makeappx.exe not found; skipped .msix packing"
}

# 4. Build real Windows .exe Installer via Inno Setup 6 ISCC.exe
$IssPath = Join-Path $OutRoot "AetherStudio.iss"
$InnoScript = @"
[Setup]
AppName=Aether Studio
AppVersion=$Version
AppPublisher=Aether Engine
DefaultDirName={autopf}\AetherStudio
DefaultGroupName=Aether Studio
OutputDir=$OutRoot
OutputBaseFilename=AetherStudio-Setup-$Version-x64
SetupIconFile=$IconDir\AetherStudio.ico
Compression=lzma2/fast
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequiredOverridesAllowed=dialog
ChangesAssociations=yes

[Tasks]
Name: "desktopicon"; Description: "Create a &desktop shortcut"; GroupDescription: "Additional icons:"
Name: "fileassoc"; Description: "Associate .aether scenes and .apak game packages"; GroupDescription: "Windows integration:"

[Files]
Source: "$InnoStageDir\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\Aether Studio"; Filename: "{app}\aether-studio.exe"; Parameters: "--dx12"; IconFilename: "{app}\pipeline\assets\AetherStudio.ico"
Name: "{group}\Aether Pipeline Doctor"; Filename: "{app}\Aether Pipeline Doctor.cmd"; IconFilename: "{app}\pipeline\assets\AetherStudio.ico"
Name: "{group}\New Aether Game Project"; Filename: "{app}\New Aether Game Project.cmd"; IconFilename: "{app}\pipeline\assets\AetherStudio.ico"
Name: "{autodesktop}\Aether Studio"; Filename: "{app}\aether-studio.exe"; Parameters: "--dx12"; IconFilename: "{app}\pipeline\assets\AetherStudio.ico"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Software\Classes\.aether"; ValueType: string; ValueName: ""; ValueData: "AetherEngine.Scene"; Flags: uninsdeletevalue; Tasks: fileassoc
Root: HKCU; Subkey: "Software\Classes\AetherEngine.Scene"; ValueType: string; ValueName: ""; ValueData: "Aether Engine Scene"; Flags: uninsdeletekey; Tasks: fileassoc
Root: HKCU; Subkey: "Software\Classes\AetherEngine.Scene\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\pipeline\assets\AetherStudio.ico,0"; Tasks: fileassoc
Root: HKCU; Subkey: "Software\Classes\AetherEngine.Scene\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\aether-studio.exe"" --scene ""%1"""; Tasks: fileassoc
Root: HKCU; Subkey: "Software\Classes\.apak"; ValueType: string; ValueName: ""; ValueData: "AetherEngine.Package"; Flags: uninsdeletevalue; Tasks: fileassoc
Root: HKCU; Subkey: "Software\Classes\AetherEngine.Package"; ValueType: string; ValueName: ""; ValueData: "Aether Engine Game Package"; Flags: uninsdeletekey; Tasks: fileassoc
Root: HKCU; Subkey: "Software\Classes\AetherEngine.Package\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\pipeline\assets\AetherStudio.ico,0"; Tasks: fileassoc
Root: HKCU; Subkey: "Software\Classes\AetherEngine.Package\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\aether-player.exe"" --pak ""%1"""; Tasks: fileassoc

[Run]
Filename: "{app}\aether-studio.exe"; Parameters: "--dx12"; Description: "Launch Aether Studio"; Flags: nowait postinstall skipifsilent
"@
[System.IO.File]::WriteAllText($IssPath, $InnoScript, [System.Text.UTF8Encoding]::new($false))

$Iscc = @(
    (Get-Command ISCC.exe -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source),
    "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
    "C:\Program Files\Inno Setup 6\ISCC.exe",
    "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

$SetupExe = Join-Path $OutRoot "AetherStudio-Setup-$Version-x64.exe"
if ($Iscc) {
    & $Iscc $IssPath | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "ISCC.exe failed with exit code $LASTEXITCODE" }
} else {
    Write-Warning "ISCC.exe not found; skipped Inno Setup .exe compilation"
}

# 5. Generate SHA256SUMS.txt & SUITE_MANIFEST.json
$Artifacts = @()
$HashLines = @()
foreach ($f in @($ZipPath, $SetupExe, $MsixPath)) {
    if (Test-Path $f) {
        $h = (Get-FileHash -Path $f -Algorithm SHA256).Hash.ToLowerInvariant()
        $item = Get-Item $f
        $HashLines += "$h  $($item.Name)"
        $Artifacts += @{ name = $item.Name; bytes = $item.Length; sha256 = $h }
    }
}
[System.IO.File]::WriteAllLines((Join-Path $OutRoot "SHA256SUMS.txt"), $HashLines)

$Manifest = @{
    version = $Version
    built_utc = (Get-Date).ToUniversalTime().ToString("o")
    portable_dir = $PortableDir
    artifacts = $Artifacts
    binaries_included = $Exes
} | ConvertTo-Json -Depth 4
[System.IO.File]::WriteAllText((Join-Path $OutRoot "SUITE_MANIFEST.json"), $Manifest)

Write-Output "WINDOWS_SUITE_BUILT=1 ($OutRoot)"
