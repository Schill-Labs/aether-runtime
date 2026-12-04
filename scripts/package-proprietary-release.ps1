<#
.SYNOPSIS
    Build, Authenticode-sign, audit, and package a stripped proprietary Aether release with zero source exposure.

.DESCRIPTION
    1. Builds stripped thin-LTO release binaries (`aether-host.exe`, `aether-studio.exe`, `aether-player.exe`)
       using `[profile.release]` in `Cargo.toml` when `-SkipBuild` is not specified.
    2. Supports dual compatibility modes:
       - Default full build (`-not $SkipBuild`) or `-BundleSuite`: stages the full 9-file suite
         (`aether-studio.exe`, `aether-host.exe`, `aether-player.exe`, `Launch_AetherStudio.bat`,
         `aether-updater.ps1`, `update-manifest.json`, `COMMERCIAL_EULA.txt`, `README_INSTALL.txt`,
         and `RELEASE_MANIFEST.json` with `files.Count == 8`, UTF-8 without BOM).
       - Legacy `-SkipBuild` without `-BundleSuite`: stages the 5-file host allowlist
         (`aether-host.exe`, `Launch_AetherStudio.bat`, `COMMERCIAL_EULA.txt`, `README_INSTALL.txt`,
         and `RELEASE_MANIFEST.json` with `files.Count == 4`, UTF-8 without BOM) while executing all
         mandatory security audits.
    3. Signs release binaries via Windows `signtool.exe` (when `-Sign`, `-UseDevSelfSignedCert`,
       `-CertThumbprint`, `-CertPfxPath`, or `-not $SkipBuild` is active) and verifies
       `(Get-AuthenticodeSignature).Status -eq 'Valid'` before computing SHA-256 hashes.
    4. Emits an Ed25519-signed `update-manifest.json` in Suite mode (signed via `saas/entitlements.mjs`;
       zero private keys or seeds are ever staged in `$OutputDir`).
    5. Enforces mandatory security audits on EVERY run (non-zero exit on any failure):
       - Binary private-key / dev-secret scan (UTF-8 and UTF-16LE)
       - Precompiled shaders (`SHDR`) & encrypted `.apak` v2 readiness + player isolation check
       - Dependency SPDX license audit (`cargo metadata --locked --offline`) & `saas/` zero-npm check
       - Strict flat-directory Source-Leak Audit & UTF-8 no-BOM manifest verification

.EXAMPLE
    .\scripts\package-proprietary-release.ps1 -BundleSuite -Sign -Version "0.1.0"
    .\scripts\package-proprietary-release.ps1 -SkipBuild -OutputDir "C:\temp\legacy"
#>
[CmdletBinding()]
param(
    [string]$Version = "0.1.0",
    [string]$OutputDir = "",
    [switch]$SkipBuild,
    [switch]$BundleSuite,
    [switch]$EnforceLicense = $true,
    [switch]$Sign,
    [switch]$UseDevSelfSignedCert,
    [string]$CertThumbprint = "",
    [string]$CertPfxPath = "",
    [string]$CertPassword = "",
    [string]$TimestampUrl = "",
    [string]$Channel = "stable",
    [string]$Platform = "windows-x64",
    [string]$UpdateBaseUrl = "",
    [string]$PublicKeyHex = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$EngineRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$RepoParent = Split-Path -Parent $EngineRoot
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $EngineRoot "dist-release\AetherStudio"
}
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)

$StageSuite = (-not $SkipBuild.IsPresent) -or $BundleSuite.IsPresent
$DoSign = $Sign.IsPresent -or $UseDevSelfSignedCert.IsPresent -or (-not [string]::IsNullOrWhiteSpace($CertThumbprint)) -or (-not [string]::IsNullOrWhiteSpace($CertPfxPath)) -or (-not $SkipBuild.IsPresent)

$TargetRoot = if (-not [string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
    $env:CARGO_TARGET_DIR
} elseif (Test-Path -LiteralPath (Join-Path $RepoParent "target")) {
    Join-Path $RepoParent "target"
} else {
    Join-Path $EngineRoot "target"
}
$ReleaseTargetDir = Join-Path $TargetRoot "release"

$Utf8NoBom = [System.Text.UTF8Encoding]::new($false)
$AsciiEnc = [System.Text.Encoding]::ASCII

function Write-TextNoBom {
    param(
        [string]$Path,
        [string]$Content,
        [System.Text.Encoding]$Encoding
    )
    [System.IO.File]::WriteAllText($Path, $Content, $Encoding)
}

function Assert-NoUtf8Bom {
    param([string]$Path)
    $bytes = [System.IO.File]::ReadAllBytes($Path)
    if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
        throw "UTF-8 BOM detected in $Path (must be UTF-8 without BOM)."
    }
}

function Ensure-BinaryScannerType {
    if ("AetherReleaseAudit.BinaryScanner" -as [type]) {
        return
    }
    $cs = @"
using System;
using System.Collections.Generic;
using System.IO;
using System.Text;

namespace AetherReleaseAudit {
    public static class BinaryScanner {
        public static bool ContainsAsciiBytes(string path, string needle) {
            byte[] pat = Encoding.UTF8.GetBytes(needle);
            return ContainsPattern(path, pat);
        }

        public static string[] ScanPatterns(string path, string[] needles) {
            byte[] data = File.ReadAllBytes(path);
            List<string> hits = new List<string>();
            foreach (string needle in needles) {
                byte[] utf8 = Encoding.UTF8.GetBytes(needle);
                if (IndexOfBytes(data, utf8) >= 0) {
                    hits.Add(needle + " (utf8)");
                }
                byte[] utf16 = Encoding.Unicode.GetBytes(needle);
                if (IndexOfBytes(data, utf16) >= 0) {
                    hits.Add(needle + " (utf16le)");
                }
            }
            return hits.ToArray();
        }

        private static bool ContainsPattern(string path, byte[] pattern) {
            byte[] data = File.ReadAllBytes(path);
            return IndexOfBytes(data, pattern) >= 0;
        }

        private static int IndexOfBytes(byte[] haystack, byte[] needle) {
            if (needle.Length == 0 || haystack.Length < needle.Length) return -1;
            int limit = haystack.Length - needle.Length;
            byte first = needle[0];
            for (int i = 0; i <= limit; i++) {
                if (haystack[i] != first) continue;
                bool match = true;
                for (int j = 1; j < needle.Length; j++) {
                    if (haystack[i + j] != needle[j]) {
                        match = false;
                        break;
                    }
                }
                if (match) return i;
            }
            return -1;
        }
    }
}
"@
    Add-Type -TypeDefinition $cs -ErrorAction Stop
}

function Find-SignToolPath {
    $cmd = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($null -ne $cmd -and (Test-Path -LiteralPath $cmd.Source)) {
        return $cmd.Source
    }
    $kitRoot = "C:\Program Files (x86)\Windows Kits\10\bin"
    if (Test-Path -LiteralPath $kitRoot) {
        $candidates = Get-ChildItem -Path $kitRoot -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending
        foreach ($dir in $candidates) {
            $exe = Join-Path $dir.FullName "x64\signtool.exe"
            if (Test-Path -LiteralPath $exe) {
                return $exe
            }
        }
    }
    throw "signtool.exe not found on PATH or under C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe"
}

function Ensure-DevCodeSigningCert {
    $subjectName = "CN=Aether Engine Dev Code Signing"
    $now = Get-Date
    $existing = Get-ChildItem -Path "Cert:\CurrentUser\My" -CodeSigningCert -ErrorAction SilentlyContinue |
        Where-Object { $_.Subject -eq $subjectName -and $_.HasPrivateKey -and $_.NotAfter -gt $now.AddDays(7) } |
        Sort-Object NotAfter -Descending |
        Select-Object -First 1

    if ($null -eq $existing) {
        Write-Host "Creating self-signed dev code signing certificate ($subjectName)..." -ForegroundColor Yellow
        $existing = New-SelfSignedCertificate `
            -Subject $subjectName `
            -Type CodeSigningCert `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -HashAlgorithm SHA256 `
            -KeyExportPolicy Exportable `
            -NotAfter $now.AddYears(3)
    }

    $tp = $existing.Thumbprint
    if (-not (Test-Path -LiteralPath "Cert:\CurrentUser\TrustedPublisher\$tp")) {
        $tpStore = New-Object System.Security.Cryptography.X509Certificates.X509Store("TrustedPublisher", "CurrentUser")
        $tpStore.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
        try {
            $tpStore.Add($existing)
        }
        finally {
            $tpStore.Close()
        }
    }

    $isRootTrusted = (Test-Path -LiteralPath "Cert:\CurrentUser\Root\$tp") -or (Test-Path -LiteralPath "Cert:\LocalMachine\Root\$tp")
    if (-not $isRootTrusted) {
        # If running elevated (Administrator), LocalMachine\Root installs silently without CryptUI modal.
        $isElevated = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
        if ($isElevated) {
            $lmRoot = New-Object System.Security.Cryptography.X509Certificates.X509Store("Root", "LocalMachine")
            $lmRoot.Open([System.Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
            try {
                $lmRoot.Add($existing)
            }
            finally {
                $lmRoot.Close()
            }
            $isRootTrusted = Test-Path -LiteralPath "Cert:\LocalMachine\Root\$tp"
        }
    }
    if (-not $isRootTrusted) {
        Write-Host "Installing dev certificate ($tp) into Cert:\CurrentUser\Root (accept Windows Security prompt if displayed)..." -ForegroundColor Yellow
        $psCmd = "`$c = Get-ChildItem -LiteralPath 'Cert:\CurrentUser\My\$tp'; `$s = New-Object System.Security.Cryptography.X509Certificates.X509Store('Root','CurrentUser'); `$s.Open('ReadWrite'); `$s.Add(`$c); `$s.Close(); exit 0"
        $proc = Start-Process -FilePath "powershell.exe" -ArgumentList "-NoProfile", "-Command", $psCmd -PassThru
        if (-not $proc.WaitForExit(30000)) {
            try { $proc.Kill() } catch {}
            throw "Timed out waiting to install dev code-signing root certificate ($tp) into Cert:\CurrentUser\Root. Windows CryptUI confirmation is required once per dev certificate (or install into Cert:\LocalMachine\Root via elevated certutil -addstore Root)."
        }
        if ($proc.ExitCode -ne 0) {
            throw "Failed to install dev certificate ($tp) into Cert:\CurrentUser\Root (exit code $($proc.ExitCode))."
        }
    }

    return $tp
}

function Invoke-SignBinary {
    param(
        [string]$SignToolExe,
        [string]$FilePath,
        [string]$Thumbprint,
        [string]$PfxPath,
        [string]$PfxPassword,
        [string]$Timestamp
    )
    $argsList = New-Object System.Collections.Generic.List[string]
    $argsList.Add("sign")
    $argsList.Add("/fd")
    $argsList.Add("SHA256")

    if (-not [string]::IsNullOrWhiteSpace($PfxPath)) {
        $argsList.Add("/f")
        $argsList.Add($PfxPath)
        if (-not [string]::IsNullOrWhiteSpace($PfxPassword)) {
            $argsList.Add("/p")
            $argsList.Add($PfxPassword)
        }
    }
    else {
        $argsList.Add("/sha1")
        $argsList.Add($Thumbprint)
        $argsList.Add("/s")
        $argsList.Add("My")
    }

    if (-not [string]::IsNullOrWhiteSpace($Timestamp)) {
        $argsList.Add("/tr")
        $argsList.Add($Timestamp)
        $argsList.Add("/td")
        $argsList.Add("sha256")
    }

    $argsList.Add($FilePath)

    $sigOut = & $SignToolExe @argsList 2>&1
    if ($LASTEXITCODE -ne 0) {
        $joined = ($sigOut | Out-String).Trim()
        throw "signtool.exe failed for $FilePath (exit $LASTEXITCODE): $joined"
    }
}

function Assert-AuthenticodeValid {
    param([string]$FilePath)
    $sig = Get-AuthenticodeSignature -LiteralPath $FilePath
    if ($sig.Status -ne [System.Management.Automation.SignatureStatus]::Valid) {
        throw "Authenticode signature verification failed for '$FilePath': Status=$($sig.Status) ($($sig.StatusMessage))"
    }
}

function Split-SpdxTopLevel {
    param(
        [string]$Expr,
        [string]$SeparatorPattern
    )
    $parts = New-Object System.Collections.Generic.List[string]
    $depth = 0
    $lastIdx = 0
    $len = $Expr.Length
    $i = 0
    while ($i -lt $len) {
        $ch = $Expr[$i]
        if ($ch -eq '(') {
            $depth++
            $i++
            continue
        }
        if ($ch -eq ')') {
            if ($depth -gt 0) { $depth-- }
            $i++
            continue
        }
        if ($depth -eq 0) {
            $sub = $Expr.Substring($i)
            $m = [regex]::Match($sub, "^($SeparatorPattern)")
            if ($m.Success) {
                $parts.Add($Expr.Substring($lastIdx, $i - $lastIdx).Trim())
                $i += $m.Length
                $lastIdx = $i
                continue
            }
        }
        $i++
    }
    $parts.Add($Expr.Substring($lastIdx).Trim())
    return ,$parts.ToArray()
}

function Test-SpdxPermissive {
    param(
        [string]$Expr,
        [string[]]$AllowedTokens
    )
    $s = $Expr.Trim()
    if ([string]::IsNullOrWhiteSpace($s)) {
        return $false
    }
    while ($s.StartsWith("(") -and $s.EndsWith(")")) {
        $depth = 0
        $wrapsWhole = $true
        for ($i = 0; $i -lt $s.Length; $i++) {
            if ($s[$i] -eq '(') { $depth++ }
            elseif ($s[$i] -eq ')') { $depth-- }
            if ($depth -eq 0 -and $i -lt ($s.Length - 1)) {
                $wrapsWhole = $false
                break
            }
        }
        if ($wrapsWhole) {
            $s = $s.Substring(1, $s.Length - 2).Trim()
        } else {
            break
        }
    }

    $orParts = Split-SpdxTopLevel -Expr $s -SeparatorPattern '\s+OR\s+|/'
    if ($orParts.Count -gt 1) {
        foreach ($part in $orParts) {
            if (Test-SpdxPermissive -Expr $part -AllowedTokens $AllowedTokens) {
                return $true
            }
        }
        return $false
    }

    $andParts = Split-SpdxTopLevel -Expr $s -SeparatorPattern '\s+AND\s+'
    if ($andParts.Count -gt 1) {
        foreach ($part in $andParts) {
            if (-not (Test-SpdxPermissive -Expr $part -AllowedTokens $AllowedTokens)) {
                return $false
            }
        }
        return $true
    }

    if ($s -match '^(.+?)\s+WITH\s+(.+)$') {
        $baseLic = $Matches[1].Trim()
        $excLic = $Matches[2].Trim()
        return (($AllowedTokens -contains $baseLic) -and ($AllowedTokens -contains $excLic))
    }

    return ($AllowedTokens -contains $s)
}

Write-Host "=== Aether Studio Proprietary Binary Packager (v$Version) ===" -ForegroundColor Cyan
Write-Host "Engine root : $EngineRoot"
Write-Host "Target dir  : $TargetRoot"
Write-Host "Release dir : $OutputDir"
Write-Host "Mode        : $(if ($StageSuite) { 'Suite (3 binaries + updater + signed update-manifest)' } else { 'Legacy (-SkipBuild 5-file host allowlist)' })"

Push-Location $EngineRoot
try {
    # 1. Build stripped thin-LTO native release binaries (unless -SkipBuild)
    if (-not $SkipBuild) {
        Write-Host "`n[1/7] Building stripped LTO release binaries (aether-host, aether-studio, aether-player)..." -ForegroundColor Yellow
        $prevTargetDir = $env:CARGO_TARGET_DIR
        $prevStrip = $env:CARGO_PROFILE_RELEASE_STRIP
        $prevLto = $env:CARGO_PROFILE_RELEASE_LTO
        $prevCgu = $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS
        $prevDebug = $env:CARGO_PROFILE_RELEASE_DEBUG

        try {
            $env:CARGO_TARGET_DIR = $TargetRoot
            $env:CARGO_PROFILE_RELEASE_STRIP = "symbols"
            $env:CARGO_PROFILE_RELEASE_LTO = "thin"
            $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = "1"
            $env:CARGO_PROFILE_RELEASE_DEBUG = "0"

            & cargo build --locked --offline --release `
                -p aether-host --bin aether-host `
                -p aether-studio --bin aether-studio `
                -p aether-player --bin aether-player
            if ($LASTEXITCODE -ne 0) {
                throw "cargo build --release failed with exit code $LASTEXITCODE"
            }
        }
        finally {
            $env:CARGO_TARGET_DIR = $prevTargetDir
            $env:CARGO_PROFILE_RELEASE_STRIP = $prevStrip
            $env:CARGO_PROFILE_RELEASE_LTO = $prevLto
            $env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = $prevCgu
            $env:CARGO_PROFILE_RELEASE_DEBUG = $prevDebug
        }
    }
    else {
        Write-Host "`n[1/7] Skipping cargo build (-SkipBuild specified)." -ForegroundColor DarkYellow
    }

    $ActiveBinaries = if ($StageSuite) {
        @("aether-studio.exe", "aether-host.exe", "aether-player.exe")
    } else {
        @("aether-host.exe")
    }

    foreach ($binName in $ActiveBinaries) {
        $binPath = Join-Path $ReleaseTargetDir $binName
        if (-not (Test-Path -LiteralPath $binPath)) {
            throw "Expected release binary not found at: $binPath"
        }
    }

    # 2. Windows Authenticode Signing (target\release\ first if signing active)
    $SignToolExe = $null
    $ResolvedThumbprint = $CertThumbprint.Trim()
    if ($DoSign) {
        Write-Host "`n[2/7] Authenticode-signing release binaries..." -ForegroundColor Yellow
        $SignToolExe = Find-SignToolPath
        if (-not [string]::IsNullOrWhiteSpace($CertPfxPath)) {
            if (-not (Test-Path -LiteralPath $CertPfxPath)) {
                throw "Specified -CertPfxPath not found: $CertPfxPath"
            }
        }
        elseif ([string]::IsNullOrWhiteSpace($ResolvedThumbprint)) {
            $ResolvedThumbprint = Ensure-DevCodeSigningCert
        }

        foreach ($binName in $ActiveBinaries) {
            $targetExe = Join-Path $ReleaseTargetDir $binName
            Invoke-SignBinary -SignToolExe $SignToolExe -FilePath $targetExe -Thumbprint $ResolvedThumbprint -PfxPath $CertPfxPath -PfxPassword $CertPassword -Timestamp $TimestampUrl
            Assert-AuthenticodeValid -FilePath $targetExe
            Write-Host "  Signed & Verified (target\release): $binName" -ForegroundColor Green
        }
    }
    else {
        Write-Host "`n[2/7] Authenticode signing skipped (legacy -SkipBuild mode without -Sign)." -ForegroundColor DarkYellow
    }

    # 3. Clean and stage ONLY approved distribution files
    Write-Host "`n[3/7] Staging distribution files into $OutputDir..." -ForegroundColor Yellow
    if (Test-Path -LiteralPath $OutputDir) {
        Remove-Item -LiteralPath $OutputDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $OutputDir -Force | Out-Null

    foreach ($binName in $ActiveBinaries) {
        $srcExe = Join-Path $ReleaseTargetDir $binName
        $dstExe = Join-Path $OutputDir $binName
        Copy-Item -LiteralPath $srcExe -Destination $dstExe -Force
        if ($DoSign) {
            Invoke-SignBinary -SignToolExe $SignToolExe -FilePath $dstExe -Thumbprint $ResolvedThumbprint -PfxPath $CertPfxPath -PfxPassword $CertPassword -Timestamp $TimestampUrl
            Assert-AuthenticodeValid -FilePath $dstExe
        }
    }

    $EnforceVal = if ($EnforceLicense) { "1" } else { "0" }
    $LaunchTarget = if ($StageSuite) { '"%~dp0aether-studio.exe" %*' } else { '"%~dp0aether-host.exe" --studio %*' }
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

$LaunchTarget
endlocal
"@
    Write-TextNoBom -Path (Join-Path $OutputDir "Launch_AetherStudio.bat") -Content $LauncherContent -Encoding $AsciiEnc

    $CommercialSrc = Join-Path $EngineRoot "COMMERCIAL.md"
    $EulaDest = Join-Path $OutputDir "COMMERCIAL_EULA.txt"
    if (Test-Path -LiteralPath $CommercialSrc) {
        $eulaBody = [System.IO.File]::ReadAllText($CommercialSrc, $Utf8NoBom)
        Write-TextNoBom -Path $EulaDest -Content $eulaBody -Encoding $Utf8NoBom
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
        Write-TextNoBom -Path $EulaDest -Content $fallbackEula -Encoding $Utf8NoBom
    }

    if ($StageSuite) {
        $UpdaterSrc = Join-Path $EngineRoot "scripts\aether-updater.ps1"
        if (-not (Test-Path -LiteralPath $UpdaterSrc)) {
            throw "Required updater script missing: $UpdaterSrc"
        }
        Copy-Item -LiteralPath $UpdaterSrc -Destination (Join-Path $OutputDir "aether-updater.ps1") -Force

        $ReadmeContent = @'
Aether Studio v__VERSION__ - Quick Start
============================================================

1. LAUNCH AETHER STUDIO
   Double-click Launch_AetherStudio.bat (or run aether-studio.exe directly).
   Aether runs natively on your own DirectX 12 / Vulkan GPU - no cloud GPU subscription needed.
   Standalone shipping runtime: aether-player.exe boots encrypted .apak v2 packages with
   precompiled SHDR shader bytecode and zero editor UI or engine source.

2. ACTIVATE YOUR LICENSE LEASE (STARTER / INDIE PRO / STUDIO / ENTERPRISE)
   - Starter ($0/mo, 0% royalty) works immediately out of the box.
   - To unlock watermark-free shipping, 4K Path Tracer / Ultra Cinema export,
     whole-project Unity/Unreal batch migration, Console C-ABI targets, and ChaCha20-Poly1305
     encrypted .apak v2 packaging, paste your Ed25519-signed `aeth_lic_v2...` offline lease
     in Settings -> License (or pass `--license-token aeth_lic_v2...`).
   - Leases support 14-90 day offline grace windows so you can work without internet access.

3. AUTO-UPDATER & INTEGRITY
   Run `powershell -ExecutionPolicy Bypass -File aether-updater.ps1 -CheckOnly` to verify
   `update-manifest.json` offline using the compiled Ed25519 public verifying key.
   Verify all distribution checksums against `RELEASE_MANIFEST.json`.

4. CONNECT YOUR OWN AI AGENTS & 3D ASSET PROVIDERS (BYOK)
   Open AI Studio inside Aether Studio and sign in with your own keys/credits:
   - Coding / Engine Agents: OpenAI/Codex, Anthropic/Claude, Google/Gemini, Local Ollama,
     or Antigravity Native MCP (`aether-host.exe --mcp`).
   - 3D / Audio / Skybox Assets: Meshy AI, Tripo3D, Hyper3D Rodin, ElevenLabs,
     Blockade Labs Skybox, or Local Forge3D.
   Keys are stored locally in `%LOCALAPPDATA%\AetherEngine` and never sent to Aether servers.
   Runtime enforcement flag: `AETHER_LICENSE_ENFORCE=__ENFORCE__`.
'@
        $ReadmeContent = $ReadmeContent.Replace('__VERSION__', $Version).Replace('__ENFORCE__', $EnforceVal)
        Write-TextNoBom -Path (Join-Path $OutputDir "README_INSTALL.txt") -Content $ReadmeContent -Encoding $Utf8NoBom
    }
    else {
        $ReadmeContent = @'
Aether Studio v__VERSION__ - Quick Start
============================================================

1. LAUNCH AETHER STUDIO
   Double-click Launch_AetherStudio.bat (or run aether-host.exe --studio in terminal).
   Aether runs natively on your own DirectX 12 / Vulkan GPU - no cloud GPU subscription needed.

2. ACTIVATE YOUR LICENSE LEASE (INDIE PRO / STUDIO / ENTERPRISE)
   - Starter ($0/mo, 0% royalty) works immediately out of the box.
   - To unlock watermark-free shipping, 4K Path Tracer / Ultra Cinema export,
     whole-project Unity/Unreal batch migration, Console C-ABI targets, and encrypted `.apak`
     v2 packaging, paste your Ed25519-signed `aeth_lic_v2...` offline lease in Settings -> License.
   - Leases support 14-90 day offline grace windows so you can work without internet access.

3. CONNECT YOUR OWN AI AGENTS & 3D ASSET PROVIDERS (BYOK)
   Open AI Studio inside Aether Studio and sign in with your own keys/credits:
   - Coding / Engine Agents: OpenAI/Codex, Anthropic/Claude, Google/Gemini, Local Ollama,
     or Antigravity Native MCP (`aether-host.exe --mcp`).
   - 3D / Audio / Skybox Assets: Meshy AI, Tripo3D, Hyper3D Rodin, ElevenLabs,
     Blockade Labs Skybox, or Local Forge3D (0 cloud credits).
   Keys are stored locally in `%LOCALAPPDATA%\AetherEngine\ai_accounts.json` and never sent
   to Aether servers.

4. SECURITY & INTEGRITY
   Verify file checksums against `RELEASE_MANIFEST.json`.
   Runtime enforcement flag: `AETHER_LICENSE_ENFORCE=__ENFORCE__`.
'@
        $ReadmeContent = $ReadmeContent.Replace('__VERSION__', $Version).Replace('__ENFORCE__', $EnforceVal)
        Write-TextNoBom -Path (Join-Path $OutputDir "README_INSTALL.txt") -Content $ReadmeContent -Encoding $Utf8NoBom
    }

    # 4. Generate Ed25519-signed update-manifest.json (in Suite mode) and SHA-256 RELEASE_MANIFEST.json
    Write-Host "`n[4/7] Generating manifests (UTF-8 without BOM)..." -ForegroundColor Yellow

    if ($StageSuite) {
        $nodeCmd = Get-Command node -ErrorAction SilentlyContinue
        if ($null -eq $nodeCmd) {
            throw "node.exe is required to sign update-manifest.json via saas/entitlements.mjs"
        }
        $entitlementsPath = Join-Path $EngineRoot "saas\entitlements.mjs"
        if (-not (Test-Path -LiteralPath $entitlementsPath)) {
            throw "saas/entitlements.mjs not found at: $entitlementsPath"
        }
        $entitlementsUrl = ([System.Uri]$entitlementsPath).AbsoluteUri

        $effectiveBaseUrl = if ([string]::IsNullOrWhiteSpace($UpdateBaseUrl)) {
            "https://aetherengine.dev/downloads/$Version/$Platform"
        } else {
            $UpdateBaseUrl.TrimEnd('/')
        }

        $artifactSpecs = @()
        foreach ($artName in @("aether-studio.exe", "aether-host.exe", "aether-player.exe")) {
            $artFull = Join-Path $OutputDir $artName
            $artHash = (Get-FileHash -LiteralPath $artFull -Algorithm SHA256).Hash.ToLowerInvariant()
            $artSize = (Get-Item -LiteralPath $artFull).Length
            $artifactSpecs += [ordered]@{
                name   = $artName
                sha256 = $artHash
                bytes  = $artSize
                url    = "$effectiveBaseUrl/$artName"
            }
        }
        $primaryStudio = $artifactSpecs[0]
        $unsignedUpdateManifest = [ordered]@{
            product          = "Aether Studio"
            version          = $Version
            channel          = $Channel
            platform         = $Platform
            published_at_utc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
            download_url     = $primaryStudio.url
            sha256           = $primaryStudio.sha256
            bytes            = $primaryStudio.bytes
            release_notes    = "Aether Studio v$Version ($Channel, $Platform) proprietary release"
            artifacts        = $artifactSpecs
        }

        $prevUnsignedB64 = $env:AETHER_PKG_UPDATE_MANIFEST_B64
        $prevEntUrl = $env:AETHER_PKG_ENTITLEMENTS_URL
        try {
            $unsignedJson = $unsignedUpdateManifest | ConvertTo-Json -Depth 6
            $env:AETHER_PKG_UPDATE_MANIFEST_B64 = [System.Convert]::ToBase64String($Utf8NoBom.GetBytes($unsignedJson))
            $env:AETHER_PKG_ENTITLEMENTS_URL = $entitlementsUrl
            $signScript = @'
import { signUpdateManifest } from './saas/entitlements.mjs'
const raw = Buffer.from(process.env.AETHER_PKG_UPDATE_MANIFEST_B64 || '', 'base64').toString('utf8')
const manifest = JSON.parse(raw)
const signed = signUpdateManifest(manifest)
process.stdout.write(JSON.stringify(signed, null, 2))
'@
            $signedJson = (& $nodeCmd.Source --input-type=module -e $signScript) | Out-String
            if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($signedJson)) {
                throw "Failed to sign update-manifest.json via saas/entitlements.mjs (exit $LASTEXITCODE)"
            }
            $signedJson = $signedJson.Trim()
            if (-not [string]::IsNullOrWhiteSpace($PublicKeyHex)) {
                $parsedSigned = $signedJson | ConvertFrom-Json
                if ([string]$parsedSigned.public_key_hex -ine $PublicKeyHex.Trim()) {
                    throw "Signed update-manifest.json public_key_hex '$($parsedSigned.public_key_hex)' does not match requested -PublicKeyHex '$PublicKeyHex'"
                }
            }
            Write-TextNoBom -Path (Join-Path $OutputDir "update-manifest.json") -Content $signedJson -Encoding $Utf8NoBom
        }
        finally {
            $env:AETHER_PKG_UPDATE_MANIFEST_B64 = $prevUnsignedB64
            $env:AETHER_PKG_ENTITLEMENTS_URL = $prevEntUrl
        }
    }

    $PayloadFiles = if ($StageSuite) {
        @(
            "aether-studio.exe",
            "aether-host.exe",
            "aether-player.exe",
            "Launch_AetherStudio.bat",
            "aether-updater.ps1",
            "update-manifest.json",
            "COMMERCIAL_EULA.txt",
            "README_INSTALL.txt"
        )
    } else {
        @(
            "aether-host.exe",
            "Launch_AetherStudio.bat",
            "COMMERCIAL_EULA.txt",
            "README_INSTALL.txt"
        )
    }

    $ManifestFiles = @()
    foreach ($fileName in $PayloadFiles) {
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
    Write-TextNoBom -Path $ManifestPath -Content ($ManifestObj | ConvertTo-Json -Depth 5) -Encoding $Utf8NoBom

    # 5. Mandatory Audit 1 & 2: Binary Private-Key Scan + SHDR / Encrypted .apak v2 Readiness
    Write-Host "`n[5/7] Running Binary Private-Key Scan & SHDR / .apak v2 Readiness Audit..." -ForegroundColor Yellow
    Ensure-BinaryScannerType

    $SecretNeedles = @(
        "AETHER_LICENSE_PRIVATE_KEY",
        "aether-dev-signing-secret",
        "aether-saas-dev-ed25519-seed",
        "BEGIN PRIVATE KEY",
        "BEGIN EC PRIVATE KEY",
        "BEGIN OPENSSH PRIVATE KEY"
    )

    $ScanTargets = New-Object System.Collections.Generic.List[string]
    foreach ($binName in $ActiveBinaries) {
        $ScanTargets.Add((Join-Path $OutputDir $binName))
    }
    foreach ($builtName in @("aether-host.exe", "aether-studio.exe", "aether-player.exe")) {
        $builtPath = Join-Path $ReleaseTargetDir $builtName
        if ((Test-Path -LiteralPath $builtPath) -and (-not ($ScanTargets -contains $builtPath))) {
            $ScanTargets.Add($builtPath)
        }
    }

    foreach ($scanPath in $ScanTargets) {
        $hits = [AetherReleaseAudit.BinaryScanner]::ScanPatterns($scanPath, $SecretNeedles)
        if ($hits.Length -gt 0) {
            throw "BINARY SECRET SCAN FAILED in '$scanPath': $($hits -join ', ')"
        }
    }

    $AssetCookRs = Join-Path $EngineRoot "crates\aether-render\src\asset_cook.rs"
    if (-not (Test-Path -LiteralPath $AssetCookRs)) {
        throw "asset_cook.rs missing at $AssetCookRs"
    }
    $assetCookText = [System.IO.File]::ReadAllText($AssetCookRs, $Utf8NoBom)
    if ($assetCookText -notmatch 'pub\s+const\s+SHDR_MAGIC\b' -or $assetCookText -notmatch 'pub\s+const\s+APAK_ENCRYPTED_VERSION\s*:\s*u32\s*=\s*2\b') {
        throw "SHDR / APAK_ENCRYPTED_VERSION = 2 readiness check failed in $AssetCookRs"
    }

    foreach ($shaderBin in @("aether-player.exe", "aether-studio.exe")) {
        $candidates = @((Join-Path $OutputDir $shaderBin), (Join-Path $ReleaseTargetDir $shaderBin))
        foreach ($cand in $candidates) {
            if (Test-Path -LiteralPath $cand) {
                if (-not [AetherReleaseAudit.BinaryScanner]::ContainsAsciiBytes($cand, "shaders/precompiled.bundle")) {
                    throw "Precompiled shader bundle marker ('shaders/precompiled.bundle') missing in $cand"
                }
            }
        }
    }

    foreach ($playerCand in @((Join-Path $OutputDir "aether-player.exe"), (Join-Path $ReleaseTargetDir "aether-player.exe"))) {
        if (Test-Path -LiteralPath $playerCand) {
            $editorMarkers = @("native_ai_agent_chat", "native_blueprint_graph", "STUDIO_UI_HTML")
            $markerHits = [AetherReleaseAudit.BinaryScanner]::ScanPatterns($playerCand, $editorMarkers)
            if ($markerHits.Length -gt 0) {
                throw "PLAYER ISOLATION AUDIT FAILED in '$playerCand': found editor/agent markers: $($markerHits -join ', ')"
            }
        }
    }

    Write-Host "  Binary secret scan & SHDR / .apak v2 readiness PASSED ($($ScanTargets.Count) binaries scanned)." -ForegroundColor Green

    # 6. Mandatory Audit 3: Dependency License & SaaS Audit
    Write-Host "`n[6/7] Running Dependency License & SaaS Audit..." -ForegroundColor Yellow
    $AllowedSpdx = @(
        "MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib",
        "0BSD", "Unlicense", "Unicode-3.0", "Unicode-DFS-2016", "BSL-1.0",
        "CC0-1.0", "WTFPL", "NCSA", "LLVM-exception"
    )
    $metaRaw = (& cargo metadata --format-version 1 --locked --offline) | Out-String
    if ($LASTEXITCODE -ne 0) {
        throw "cargo metadata --format-version 1 --locked --offline failed with exit $LASTEXITCODE"
    }
    $metaJson = $metaRaw | ConvertFrom-Json
    $LicenseViolations = New-Object System.Collections.Generic.List[string]
    foreach ($pkg in $metaJson.packages) {
        $licExpr = [string]$pkg.license
        if ([string]::IsNullOrWhiteSpace($licExpr)) {
            $LicenseViolations.Add("$($pkg.name)@$($pkg.version): MISSING_LICENSE")
            continue
        }
        if (-not (Test-SpdxPermissive -Expr $licExpr -AllowedTokens $AllowedSpdx)) {
            $LicenseViolations.Add("$($pkg.name)@$($pkg.version): NON_PERMISSIVE_LICENSE ($licExpr)")
        }
    }
    if ($LicenseViolations.Count -gt 0) {
        throw "DEPENDENCY LICENSE AUDIT FAILED:`n  - $($LicenseViolations -join "`n  - ")"
    }

    $SaasDir = Join-Path $EngineRoot "saas"
    if (Test-Path -LiteralPath (Join-Path $SaasDir "node_modules")) {
        throw "SAAS AUDIT FAILED: saas/node_modules must not exist"
    }
    $SaasPkgJson = Join-Path $SaasDir "package.json"
    if (Test-Path -LiteralPath $SaasPkgJson) {
        $pkgObj = ([System.IO.File]::ReadAllText($SaasPkgJson, $Utf8NoBom)) | ConvertFrom-Json
        if ($null -ne $pkgObj.PSObject.Properties["dependencies"] -and $null -ne $pkgObj.dependencies) {
            $depProps = @($pkgObj.dependencies.PSObject.Properties)
            if ($depProps.Count -gt 0) {
                throw "SAAS AUDIT FAILED: saas/package.json must have zero runtime dependencies"
            }
        }
    }
    $jsCommentStripRe = [regex]'("(?:\\.|[^"\\])*"|''(?:\\.|[^''\\])*''|`(?:\\.|[^`\\])*`)|/\*[\s\S]*?\*/|//[^\r\n]*'
    $SaasMjsFiles = Get-ChildItem -LiteralPath $SaasDir -Filter "*.mjs" -File
    foreach ($mjs in $SaasMjsFiles) {
        $mjsText = [System.IO.File]::ReadAllText($mjs.FullName, $Utf8NoBom)
        $mjsNoComments = $jsCommentStripRe.Replace($mjsText, {
            param($m)
            if ($m.Groups[1].Success) { return $m.Groups[1].Value }
            return ' '
        })
        $importMatches = [regex]::Matches($mjsNoComments, '(?m)^\s*import\b[^;''"]*[''"]([^''"]+)[''"]')
        foreach ($m in $importMatches) {
            $spec = $m.Groups[1].Value
            if (-not ($spec.StartsWith("node:") -or $spec.StartsWith("./") -or $spec.StartsWith("../"))) {
                throw "SAAS IMPORT AUDIT FAILED in $($mjs.Name): disallowed external import '$spec'"
            }
        }
        $dynImportMatches = [regex]::Matches($mjsNoComments, '(?<![\.\w$])import\s*\(([^)]+)\)')
        foreach ($dm in $dynImportMatches) {
            $arg = $dm.Groups[1].Value.Trim()
            if ($arg -match '^[''"]([^''"]+)[''"]$') {
                $spec = $Matches[1]
                if (-not ($spec.StartsWith("node:") -or $spec.StartsWith("./") -or $spec.StartsWith("../"))) {
                    throw "SAAS IMPORT AUDIT FAILED in $($mjs.Name): disallowed external dynamic import '$spec'"
                }
            }
            else {
                throw "SAAS IMPORT AUDIT FAILED in $($mjs.Name): disallowed non-literal dynamic import($arg)"
            }
        }
        if ([regex]::IsMatch($mjsNoComments, '\bcreateRequire\s*\(')) {
            throw "SAAS IMPORT AUDIT FAILED in $($mjs.Name): createRequire() is disallowed in zero-dependency SaaS modules"
        }
    }
    Write-Host "  Dependency & SaaS audit PASSED ($($metaJson.packages.Count) crates, $($SaasMjsFiles.Count) SaaS modules)." -ForegroundColor Green

    # 7. Mandatory Audit 4: Strict Source-Leak & Manifest Integrity Audit
    Write-Host "`n[7/7] Running strict Source-Leak & Manifest Integrity Audit on $OutputDir..." -ForegroundColor Yellow

    $AllowedFiles = @($PayloadFiles) + @("RELEASE_MANIFEST.json")
    $ForbiddenExtensions = @(
        ".rs", ".wgsl", ".hlsl", ".glsl", ".ts", ".tsx", ".mts", ".cts", ".js", ".mjs", ".cjs",
        ".map", ".pdb", ".d", ".rlib", ".toml", ".lock", ".md", ".sh", ".py", ".cs",
        ".pfx", ".p12", ".pem", ".key", ".ps1"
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
        "^saas$",
        "^tests$",
        "^tools$"
    )

    $Violations = New-Object System.Collections.Generic.List[string]
    $AllItems = @(Get-ChildItem -LiteralPath $OutputDir -Recurse -Force)

    foreach ($item in $AllItems) {
        $rel = $item.FullName.Substring($OutputDir.Length).TrimStart('\', '/')
        $name = $item.Name
        $ext = $item.Extension.ToLowerInvariant()

        if ($item.PSIsContainer) {
            $Violations.Add("FORBIDDEN_DIRECTORY: $rel (release output must be flat with approved files only)")
        }

        if ($ForbiddenExtensions -contains $ext) {
            if (-not ($StageSuite -and $rel -eq "aether-updater.ps1")) {
                $Violations.Add("FORBIDDEN_EXTENSION ($ext): $rel")
            }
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

    foreach ($req in $AllowedFiles) {
        if (-not (Test-Path -LiteralPath (Join-Path $OutputDir $req))) {
            $Violations.Add("MISSING_REQUIRED_FILE: $req")
        }
    }

    # Verify UTF-8 no-BOM & SHA-256 / byte counts in RELEASE_MANIFEST.json
    Assert-NoUtf8Bom -Path $ManifestPath
    $parsedReleaseManifest = ([System.IO.File]::ReadAllText($ManifestPath, $Utf8NoBom)) | ConvertFrom-Json
    $manifestEntries = @($parsedReleaseManifest.files)
    if ($manifestEntries.Count -ne $PayloadFiles.Count) {
        $Violations.Add("MANIFEST_FILE_COUNT_MISMATCH: expected $($PayloadFiles.Count), got $($manifestEntries.Count)")
    }
    foreach ($entry in $manifestEntries) {
        $entryPath = Join-Path $OutputDir ([string]$entry.file)
        if (-not (Test-Path -LiteralPath $entryPath)) {
            $Violations.Add("MANIFEST_MISSING_TARGET: $($entry.file)")
            continue
        }
        $actualBytes = (Get-Item -LiteralPath $entryPath).Length
        $actualSha = (Get-FileHash -LiteralPath $entryPath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualBytes -ne [int64]$entry.bytes) {
            $Violations.Add("MANIFEST_BYTES_MISMATCH for $($entry.file): manifest=$($entry.bytes), actual=$actualBytes")
        }
        if ($actualSha -ne ([string]$entry.sha256).ToLowerInvariant()) {
            $Violations.Add("MANIFEST_SHA256_MISMATCH for $($entry.file)")
        }
    }

    $readmePath = Join-Path $OutputDir "README_INSTALL.txt"
    if (Test-Path -LiteralPath $readmePath) {
        Assert-NoUtf8Bom -Path $readmePath
        $readmeBytes = [System.IO.File]::ReadAllBytes($readmePath)
        if ($readmeBytes -contains 0x07) {
            $Violations.Add("README_CONTAINS_BEL_CONTROL_CHAR: README_INSTALL.txt contains 0x07 BEL byte")
        }
        $readmeText = $Utf8NoBom.GetString($readmeBytes)
        if (-not $readmeText.Contains("aeth_lic_v2")) {
            $Violations.Add("README_MISSING_LICENSE_FORMAT_DOC: README_INSTALL.txt missing literal 'aeth_lic_v2'")
        }
    }

    if ($StageSuite) {
        $updPath = Join-Path $OutputDir "update-manifest.json"
        Assert-NoUtf8Bom -Path $updPath
        $updRaw = [System.IO.File]::ReadAllText($updPath, $Utf8NoBom)
        foreach ($forbiddenKeyTerm in @("privateKey", "private_key", "aether-saas-dev-ed25519-seed", "AETHER_LICENSE_PRIVATE_KEY")) {
            if ($updRaw.IndexOf($forbiddenKeyTerm, [System.StringComparison]::OrdinalIgnoreCase) -ge 0) {
                $Violations.Add("FORBIDDEN_KEY_MATERIAL_IN_UPDATE_MANIFEST: $forbiddenKeyTerm")
            }
        }
        $updObj = $updRaw | ConvertFrom-Json
        if ([string]$updObj.signature_alg -ine "ed25519" -or [string]::IsNullOrWhiteSpace([string]$updObj.signature)) {
            $Violations.Add("INVALID_UPDATE_MANIFEST_SIGNATURE_METADATA")
        }
        foreach ($art in @($updObj.artifacts)) {
            $artPath = Join-Path $OutputDir ([string]$art.name)
            if (-not (Test-Path -LiteralPath $artPath)) {
                $Violations.Add("UPDATE_MANIFEST_MISSING_ARTIFACT: $($art.name)")
                continue
            }
            $artActualBytes = (Get-Item -LiteralPath $artPath).Length
            $artActualSha = (Get-FileHash -LiteralPath $artPath -Algorithm SHA256).Hash.ToLowerInvariant()
            if ($artActualBytes -ne [int64]$art.bytes -or $artActualSha -ne ([string]$art.sha256).ToLowerInvariant()) {
                $Violations.Add("UPDATE_MANIFEST_ARTIFACT_HASH_MISMATCH: $($art.name)")
            }
        }
        $stagedUpdater = Join-Path $OutputDir "aether-updater.ps1"
        if (-not (Test-Path -LiteralPath $stagedUpdater)) {
            $Violations.Add("MISSING_STAGED_UPDATER: aether-updater.ps1")
        }
        else {
            $updCheckOut = (& powershell.exe -NoProfile -ExecutionPolicy Bypass -File $stagedUpdater -InstallDir $OutputDir -ManifestPath $updPath -Channel $Channel -Platform $Platform -CheckOnly 2>&1) | Out-String
            if ($LASTEXITCODE -ne 0) {
                $Violations.Add("UPDATE_MANIFEST_SELF_VERIFY_FAILED (exit $LASTEXITCODE): $($updCheckOut.Trim())")
            }
        }
    }

    if ($Violations.Count -gt 0) {
        Write-Host "`nSOURCE-LEAK AUDIT FAILED! Violations detected:" -ForegroundColor Red
        foreach ($v in $Violations) {
            Write-Host "  - $v" -ForegroundColor Red
        }
        exit 1
    }

    $PrimaryExeName = if ($StageSuite) { "aether-studio.exe" } else { "aether-host.exe" }
    $ExeInfo = $ManifestFiles | Where-Object { $_.file -eq $PrimaryExeName }
    $SizeMb = [math]::Round($ExeInfo.bytes / 1MB, 2)
    Write-Host "`nSOURCE-LEAK AUDIT PASSED (0 violations, $($AllItems.Count) approved files, $($ManifestFiles.Count) manifest entries)." -ForegroundColor Green
    Write-Host "  Primary Binary : $(Join-Path $OutputDir $PrimaryExeName) ($SizeMb MB)" -ForegroundColor Green
    Write-Host "  Primary SHA256 : $($ExeInfo.sha256)" -ForegroundColor Green
    Write-Host "  Output         : $OutputDir" -ForegroundColor Green
}
finally {
    Pop-Location
}

exit 0
