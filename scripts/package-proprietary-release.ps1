<#
.SYNOPSIS
    Build and package a stripped proprietary Aether Studio binary release with zero source exposure.

.DESCRIPTION
    1. Builds `aether-host.exe` in release mode with symbol stripping (`CARGO_PROFILE_RELEASE_STRIP=symbols`),
       thin LTO (`CARGO_PROFILE_RELEASE_LTO=thin`), and single codegen unit.
    2. Packages ONLY the compiled binary + launcher + commercial EULA + install README into
       `dist-release/AetherStudio/`.
    3. Runs a strict Source-Leak Audit that FAILS (non-zero exit code) if ANY source file
       (`.rs`, `.wgsl`, `.ts`, `.tsx`, `.mjs`, `.map`, `.pdb`, `.git`, `bench*`, `eval*`, etc.)
       or unexpected artifact appears inside the release directory.

.EXAMPLE
    .\scripts\package-proprietary-release.ps1
    .\scripts\package-proprietary-release.ps1 -Version "0.2.0" -EnforceLicense
#>
[CmdletBinding()]
param(
    [string]$Version = "0.1.0",
    [string]$OutputDir = "",
    [switch]$SkipBuild,
    [switch]$EnforceLicense = $true
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$EngineRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $EngineRoot "dist-release\AetherStudio"
}

Write-Host "=== Aether Studio Proprietary Binary Packager (v$Version) ===" -ForegroundColor Cyan
Write-Host "Engine root : $EngineRoot"
Write-Host "Release dir : $OutputDir"

# 1. Build stripped native release binary (no debug symbols / no PDBs shipped)
$TargetRoot = if (-not [string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
    $env:CARGO_TARGET_DIR
} else {
    Join-Path $EngineRoot "target"
}
$BinaryPath = Join-Path $TargetRoot "release\aether-host.exe"
if (-not $SkipBuild) {
    Write-Host "`n[1/4] Building stripped release binary (LTO=thin, strip=symbols)..." -ForegroundColor Yellow
    $prevStrip = $env:CARGO_PROFILE_RELEASE_STRIP
    $prevLto = $env:CARGO_PROFILE_RELEASE_LTO
    $prevCgu = $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS
    $prevDebug = $env:CARGO_PROFILE_RELEASE_DEBUG

    try {
        $env:CARGO_PROFILE_RELEASE_STRIP = "symbols"
        $env:CARGO_PROFILE_RELEASE_LTO = "thin"
        $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "1"
        $env:CARGO_PROFILE_RELEASE_DEBUG = "0"

        Push-Location $EngineRoot
        & cargo build --locked --release -p aether-host --bin aether-host
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build --release failed with exit code $LASTEXITCODE"
        }
    }
    finally {
        Pop-Location
        $env:CARGO_PROFILE_RELEASE_STRIP = $prevStrip
        $env:CARGO_PROFILE_RELEASE_LTO = $prevLto
        $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = $prevCgu
        $env:CARGO_PROFILE_RELEASE_DEBUG = $prevDebug
    }
}
else {
    Write-Host "`n[1/4] Skipping cargo build (-SkipBuild specified)." -ForegroundColor DarkYellow
}

if (-not (Test-Path -LiteralPath $BinaryPath)) {
    throw "Expected release binary not found at: $BinaryPath"
}

# 2. Clean and stage ONLY approved distribution files
Write-Host "`n[2/4] Staging distribution files into $OutputDir..." -ForegroundColor Yellow
if (Test-Path -LiteralPath $OutputDir) {
    Remove-Item -LiteralPath $OutputDir -Recurse -Force
}
New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

$DestExe = Join-Path $OutputDir "aether-host.exe"
Copy-Item -LiteralPath $BinaryPath -Destination $DestExe -Force

# Launcher batch file (enables proprietary license enforcement by default in commercial builds)
$EnforceVal = if ($EnforceLicense) { "1" } else { "0" }
$LauncherContent = @"
@echo off
setlocal
title Aether Studio (v$Version)

REM Enable proprietary license gating in commercial release builds (set to 0 only for internal dev).
if not defined AETHER_LICENSE_ENFORCE set AETHER_LICENSE_ENFORCE=$EnforceVal

echo ============================================================
echo   Aether Studio v$Version  -  Native DX12 / Vulkan Engine
echo   0%% Royalty  ^|  Local GPU  ^|  BYOK AI Studio
echo ============================================================
echo.
echo Starting Aether Studio host on http://127.0.0.1:4173 ...
echo Close this window to stop the engine host.
echo.

"%~dp0aether-host.exe" --studio %*
endlocal
"@
Set-Content -LiteralPath (Join-Path $OutputDir "Launch_AetherStudio.bat") -Value $LauncherContent -Encoding ASCII

# Commercial EULA notice (copied from COMMERCIAL.md stub or synthesized if absent)
$CommercialSrc = Join-Path $EngineRoot "COMMERCIAL.md"
$EulaDest = Join-Path $OutputDir "COMMERCIAL_EULA.txt"
if (Test-Path -LiteralPath $CommercialSrc) {
    $eulaBody = Get-Content -LiteralPath $CommercialSrc -Raw
    Set-Content -LiteralPath $EulaDest -Value $eulaBody -Encoding UTF8
}
else {
    $fallbackEula = @"
AETHER ENGINE COMMERCIAL END-USER LICENSE AGREEMENT (EULA)
Version $Version

Copyright (c) Aether Engine. All rights reserved.

1. Proprietary Binary License:
   This distribution contains compiled proprietary executables only. No source code,
   shader source, benchmark harness, or redistribution rights are granted.

2. 0% Revenue Royalty:
   Games and interactive experiences exported by entitled Starter, Indie Pro, Studio,
   and Enterprise licensees incur 0% revenue royalty.

3. Restrictions:
   Do not reverse engineer, decompile, disassemble, or redistribute the Aether Studio
   binary as a competing engine or hosted runtime, except as expressly permitted by law.

4. Replace with counsel-approved EULA prior to commercial GA.
"@
    Set-Content -LiteralPath $EulaDest -Value $fallbackEula -Encoding UTF8
}

# Customer Install & Quickstart README
$ReadmeContent = @"
Aether Studio v$Version — Quick Start
============================================================

1. LAUNCH AETHER STUDIO
   Double-click `Launch_AetherStudio.bat` (or run `aether-host.exe --studio` in terminal).
   Aether runs natively on your own DirectX 12 / Vulkan GPU — no cloud GPU subscription needed.

2. ACTIVATE YOUR LICENSE LEASE (INDIE PRO / STUDIO / ENTERPRISE)
   - Starter (`$0/mo, 0% royalty) works immediately out of the box.
   - To unlock watermark-free shipping, 4K Path Tracer / Ultra Cinema export,
     whole-project Unity/Unreal batch migration, Console C-ABI targets, and encrypted `.apak`
     packaging, paste your signed `aeth_lic_v1...` offline lease in Settings -> License.
   - Leases support 14-90 day offline grace windows so you can work without internet access.

3. CONNECT YOUR OWN AI AGENTS & 3D ASSET PROVIDERS (BYOK)
   Open AI Studio inside Aether Studio and sign in with your own keys/credits:
   - Coding / Engine Agents: OpenAI/Codex, Anthropic/Claude, Google/Gemini, Local Ollama,
     or Antigravity Native MCP (`aether-host.exe --mcp`).
   - 3D / Audio / Skybox Assets: Meshy AI, Tripo3D, Hyper3D Rodin, ElevenLabs,
     Blockade Labs Skybox, or Local Forge3D / TRELLIS.2 (0 cloud credits).
   Keys are stored locally in `%LOCALAPPDATA%\AetherEngine\ai_accounts.json` and never sent
   to Aether servers.

4. SECURITY & INTEGRITY
   Verify file checksums against `RELEASE_MANIFEST.json`.
   Runtime enforcement flag: `AETHER_LICENSE_ENFORCE=$EnforceVal`.
"@
Set-Content -LiteralPath (Join-Path $OutputDir "README_INSTALL.txt") -Value $ReadmeContent -Encoding UTF8

# 3. Emit SHA-256 release manifest (strictly filenames + hashes, zero build-machine paths)
Write-Host "`n[3/4] Generating SHA-256 RELEASE_MANIFEST.json..." -ForegroundColor Yellow
$ManifestFiles = @()
foreach ($fileName in @("aether-host.exe", "Launch_AetherStudio.bat", "COMMERCIAL_EULA.txt", "README_INSTALL.txt")) {
    $full = Join-Path $OutputDir $fileName
    $hash = (Get-FileHash -LiteralPath $full -Algorithm SHA256).Hash.ToLowerInvariant()
    $size = (Get-Item -LiteralPath $full).Length
    $ManifestFiles += [ordered]@{
        file   = $fileName
        bytes  = $size
        sha256 = $hash
    }
}
$ManifestObj = [ordered]@{
    product         = "Aether Studio"
    version         = $Version
    built_at_utc    = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    license_enforce = [bool]$EnforceLicense
    files           = $ManifestFiles
}
$ManifestPath = Join-Path $OutputDir "RELEASE_MANIFEST.json"
Set-Content -LiteralPath $ManifestPath -Value ($ManifestObj | ConvertTo-Json -Depth 5) -Encoding UTF8

# 4. Strict Source-Leak Audit
Write-Host "`n[4/4] Running strict Source-Leak Audit on $OutputDir..." -ForegroundColor Yellow

$AllowedFiles = @(
    "aether-host.exe",
    "Launch_AetherStudio.bat",
    "COMMERCIAL_EULA.txt",
    "README_INSTALL.txt",
    "RELEASE_MANIFEST.json"
)

$ForbiddenExtensions = @(
    ".rs", ".wgsl", ".ts", ".tsx", ".mts", ".cts", ".js", ".mjs", ".cjs",
    ".map", ".pdb", ".d", ".rlib", ".toml", ".lock", ".md", ".sh", ".ps1"
)

$ForbiddenNamePatterns = @(
    "^\.git",
    "^bench",
    "^eval",
    "^scorecard",
    "^target$",
    "^crates$",
    "^src$",
    "^node_modules$",
    "^saas$"
)

$Violations = New-Object System.Collections.Generic.List[string]
$AllItems = Get-ChildItem -LiteralPath $OutputDir -Recurse -Force

foreach ($item in $AllItems) {
    $rel = $item.FullName.Substring($OutputDir.Length).TrimStart('\', '/')
    $name = $item.Name
    $ext = $item.Extension.ToLowerInvariant()

    if ($item.PSIsContainer) {
        $Violations.Add("FORBIDDEN_DIRECTORY: $rel (release output must be flat with approved files only)")
    }

    if ($ForbiddenExtensions -contains $ext) {
        $Violations.Add("FORBIDDEN_EXTENSION ($ext): $rel")
    }

    foreach ($pat in $ForbiddenNamePatterns) {
        if ($name -imatch $pat) {
            $Violations.Add("FORBIDDEN_NAME ($pat): $rel")
        }
    }

    if (-not $item.PSIsContainer -and ($AllowedFiles -notcontains $rel)) {
        $Violations.Add("UNEXPECTED_FILE (not on release allowlist): $rel")
    }
}

# Verify no unexpected missing files
foreach ($req in $AllowedFiles) {
    if (-not (Test-Path -LiteralPath (Join-Path $OutputDir $req))) {
        $Violations.Add("MISSING_REQUIRED_FILE: $req")
    }
}

if ($Violations.Count -gt 0) {
    Write-Host "`nSOURCE-LEAK AUDIT FAILED! Violations detected:" -ForegroundColor Red
    foreach ($v in $Violations) {
        Write-Host "  - $v" -ForegroundColor Red
    }
    exit 1
}

$ExeInfo = $ManifestFiles | Where-Object { $_.file -eq "aether-host.exe" }
$SizeMb = [math]::Round($ExeInfo.bytes / 1MB, 2)
Write-Host "`nSOURCE-LEAK AUDIT PASSED (0 violations, $($AllItems.Count) approved files)." -ForegroundColor Green
Write-Host "  Binary : $DestExe ($SizeMb MB)" -ForegroundColor Green
Write-Host "  SHA256 : $($ExeInfo.sha256)" -ForegroundColor Green
Write-Host "  Output : $OutputDir" -ForegroundColor Green
exit 0
