<#
.SYNOPSIS
    Offline-capable Ed25519-verified auto-updater and launcher for Aether Studio.

.DESCRIPTION
    1. Loads `update-manifest.json` from -ManifestPath, -ManifestUrl, $env:AETHER_UPDATE_URL,
       or <InstallDir>\update-manifest.json.
    2. Verifies the Ed25519 signature over the canonical `aether_update_v1` payload using ONLY
       the 32-byte Ed25519 public verifying key (zero private keys or `saas/` imports).
    3. On -Apply, downloads/stages artifacts into a temporary directory, verifies exact byte count,
       SHA-256 digest, and Windows Authenticode signature (`Status -eq 'Valid'`) on `.exe` files
       (unless -SkipAuthenticode is specified), and performs an atomic swap with `.bak` rollback.
    4. On -Launch, starts `aether-studio.exe` from $InstallDir.

.EXAMPLE
    .\aether-updater.ps1 -CheckOnly
    .\aether-updater.ps1 -ManifestUrl "http://127.0.0.1:8787/api/updater/manifest" -Apply -Launch
#>
[CmdletBinding()]
param(
    [string]$InstallDir = "",
    [string]$ManifestPath = "",
    [string]$ManifestUrl = "",
    [string]$PublicKeyHex = "",
    [string]$Channel = "stable",
    [string]$Platform = "windows-x64",
    [switch]$CheckOnly,
    [switch]$Apply,
    [switch]$SkipAuthenticode,
    [switch]$Launch,
    [switch]$Wait,
    [string[]]$LaunchArgs = @()
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# 32-byte Ed25519 public verifying key ONLY (matches crates/aether-host/src/license.rs DEFAULT_DEV_PUBLIC_KEY_HEX).
# No private signing key or seed is ever embedded in client updater scripts.
$DefaultPublicKeyHex = "e496da7379df07063406e9ec6edd29941670ad86c1bf60909f27ce1e5999f297"

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    $InstallDir = $PSScriptRoot
}
$InstallDir = [System.IO.Path]::GetFullPath($InstallDir)

function Resolve-PublicKeyHex {
    param([string]$Requested)
    $candidate = $Requested
    if ([string]::IsNullOrWhiteSpace($candidate)) {
        $candidate = $env:AETHER_LICENSE_PUBLIC_KEY_HEX
    }
    if ([string]::IsNullOrWhiteSpace($candidate)) {
        $candidate = $DefaultPublicKeyHex
    }
    $clean = $candidate.Trim().ToLowerInvariant()
    if ($clean -notmatch '^[0-9a-f]{64}$') {
        throw "Invalid Ed25519 public key hex (expected 64 hex chars / 32 bytes)."
    }
    return $clean
}

function Decode-Base64UrlNoPad {
    param([string]$InputText)
    if ([string]::IsNullOrWhiteSpace($InputText)) {
        throw "Empty base64url signature."
    }
    $trimmed = $InputText.Trim()
    if ($trimmed.Contains("=")) {
        throw "Malformed Ed25519 signature: unpadded base64url required."
    }
    if ($trimmed -notmatch '^[A-Za-z0-9_-]+$') {
        throw "Malformed Ed25519 signature: invalid base64url characters."
    }
    $padded = $trimmed.Replace('-', '+').Replace('_', '/')
    switch ($padded.Length % 4) {
        0 { }
        2 { $padded += "==" }
        3 { $padded += "=" }
        default { throw "Malformed Ed25519 signature length." }
    }
    return [System.Convert]::FromBase64String($padded)
}

function Convert-BytesToHex {
    param([byte[]]$Bytes)
    $sb = New-Object System.Text.StringBuilder ($Bytes.Length * 2)
    foreach ($b in $Bytes) {
        [void]$sb.Append($b.ToString("x2"))
    }
    return $sb.ToString()
}

function Convert-HexToBytes {
    param([string]$Hex)
    $clean = $Hex.Trim()
    if (($clean.Length % 2) -ne 0 -or $clean -notmatch '^[0-9a-fA-F]+$') {
        throw "Invalid hex string."
    }
    $len = $clean.Length / 2
    $out = New-Object byte[] $len
    for ($i = 0; $i -lt $len; $i++) {
        $out[$i] = [System.Convert]::ToByte($clean.Substring($i * 2, 2), 16)
    }
    return $out
}

function Ensure-Rfc8032Ed25519VerifierType {
    if ("AetherUpdater.Ed25519Verifier" -as [type]) {
        return
    }
    $csharp = @"
using System;
using System.Numerics;
using System.Security.Cryptography;

namespace AetherUpdater {
    public static class Ed25519Verifier {
        private static readonly BigInteger P = (BigInteger.One << 255) - 19;
        private static readonly BigInteger L = (BigInteger.One << 252) + BigInteger.Parse("27742317777372353535851937790883648493");
        private static readonly BigInteger D = ModP(-121665 * ModInvP(121666));
        private static readonly BigInteger I = ModPow(2, (P - 1) / 4, P);
        private static readonly BigInteger Bx;
        private static readonly BigInteger By;

        static Ed25519Verifier() {
            By = ModP(4 * ModInvP(5));
            Bx = RecoverX(By, 0);
        }

        private static BigInteger ModP(BigInteger x) {
            BigInteger r = x % P;
            return r.Sign < 0 ? r + P : r;
        }

        private static BigInteger ModL(BigInteger x) {
            BigInteger r = x % L;
            return r.Sign < 0 ? r + L : r;
        }

        private static BigInteger ModPow(BigInteger b, BigInteger e, BigInteger m) {
            return BigInteger.ModPow(b, e, m);
        }

        private static BigInteger ModInvP(BigInteger x) {
            return ModPow(ModP(x), P - 2, P);
        }

        private static BigInteger FromLittleEndian(byte[] bytes, int offset, int count) {
            byte[] buf = new byte[count + 1];
            Array.Copy(bytes, offset, buf, 0, count);
            buf[count] = 0;
            return new BigInteger(buf);
        }

        private static BigInteger RecoverX(BigInteger y, int sign) {
            if (y >= P) throw new ArgumentException("y >= p");
            BigInteger y2 = ModP(y * y);
            BigInteger x2 = ModP((y2 - 1) * ModInvP(ModP(D * y2 + 1)));
            if (x2.IsZero) {
                if (sign != 0) throw new ArgumentException("invalid x=0 sign");
                return BigInteger.Zero;
            }
            BigInteger x = ModPow(x2, (P + 3) / 8, P);
            if (ModP(x * x - x2) != 0) {
                x = ModP(x * I);
            }
            if (ModP(x * x - x2) != 0) {
                throw new ArgumentException("point not on curve");
            }
            if (((x.IsEven ? 0 : 1) != sign)) {
                x = P - x;
            }
            return x;
        }

        private struct Point {
            public BigInteger X, Y, Z, T;
            public Point(BigInteger x, BigInteger y, BigInteger z, BigInteger t) {
                X = x; Y = y; Z = z; T = t;
            }
        }

        private static readonly Point Neutral = new Point(0, 1, 1, 0);

        private static Point DecodePoint(byte[] enc) {
            if (enc.Length != 32) throw new ArgumentException("bad point length");
            byte[] copy = (byte[])enc.Clone();
            int sign = (copy[31] >> 7) & 1;
            copy[31] &= 0x7F;
            BigInteger y = FromLittleEndian(copy, 0, 32);
            BigInteger x = RecoverX(y, sign);
            return new Point(x, y, BigInteger.One, ModP(x * y));
        }

        private static Point PointAdd(Point p, Point q) {
            BigInteger A = ModP((p.Y - p.X) * (q.Y - q.X));
            BigInteger B = ModP((p.Y + p.X) * (q.Y + q.X));
            BigInteger C = ModP(2 * D * p.T * q.T);
            BigInteger Dd = ModP(2 * p.Z * q.Z);
            BigInteger E = ModP(B - A);
            BigInteger F = ModP(Dd - C);
            BigInteger G = ModP(Dd + C);
            BigInteger H = ModP(B + A);
            return new Point(ModP(E * F), ModP(G * H), ModP(F * G), ModP(E * H));
        }

        private static Point ScalarMul(Point p, BigInteger s) {
            Point res = Neutral;
            Point cur = p;
            BigInteger k = s;
            while (k > 0) {
                if (!k.IsEven) {
                    res = PointAdd(res, cur);
                }
                cur = PointAdd(cur, cur);
                k >>= 1;
            }
            return res;
        }

        private static bool PointEqual(Point p, Point q) {
            if (ModP(p.X * q.Z - q.X * p.Z) != 0) return false;
            if (ModP(p.Y * q.Z - q.Y * p.Z) != 0) return false;
            return true;
        }

        public static bool Verify(byte[] publicKey, byte[] message, byte[] signature) {
            if (publicKey == null || publicKey.Length != 32) return false;
            if (signature == null || signature.Length != 64) return false;
            if (message == null) return false;
            try {
                Point A = DecodePoint(publicKey);
                byte[] rBytes = new byte[32];
                Array.Copy(signature, 0, rBytes, 0, 32);
                Point R = DecodePoint(rBytes);
                BigInteger S = FromLittleEndian(signature, 32, 32);
                if (S >= L) return false;

                byte[] h;
                using (SHA512 sha = new SHA512Managed()) {
                    byte[] input = new byte[32 + 32 + message.Length];
                    Array.Copy(rBytes, 0, input, 0, 32);
                    Array.Copy(publicKey, 0, input, 32, 32);
                    Array.Copy(message, 0, input, 64, message.Length);
                    h = sha.ComputeHash(input);
                }
                BigInteger k = ModL(FromLittleEndian(h, 0, 64));

                Point B = new Point(Bx, By, BigInteger.One, ModP(Bx * By));
                Point lhs = ScalarMul(B, S);
                Point rhs = PointAdd(R, ScalarMul(A, k));
                return PointEqual(lhs, rhs);
            } catch {
                return false;
            }
        }
    }
}
"@
    Add-Type -TypeDefinition $csharp -ReferencedAssemblies "System.Numerics" -ErrorAction Stop
}

function Verify-Ed25519Signature {
    param(
        [string]$PubKeyHex,
        [byte[]]$MessageBytes,
        [byte[]]$SignatureBytes
    )
    if ($SignatureBytes.Length -ne 64) {
        return $false
    }

    $nodeCmd = Get-Command node -ErrorAction SilentlyContinue
    if ($null -ne $nodeCmd -and $env:AETHER_UPDATER_FORCE_CSHARP -ne "1") {
        $prevPub = $env:AETHER_UPDATER_PUB_HEX
        $prevMsg = $env:AETHER_UPDATER_MSG_B64
        $prevSig = $env:AETHER_UPDATER_SIG_B64
        try {
            $env:AETHER_UPDATER_PUB_HEX = $PubKeyHex
            $env:AETHER_UPDATER_MSG_B64 = [System.Convert]::ToBase64String($MessageBytes)
            $env:AETHER_UPDATER_SIG_B64 = [System.Convert]::ToBase64String($SignatureBytes)
            $nodeScript = @'
import { createPublicKey, verify } from 'node:crypto'
const pubHex = process.env.AETHER_UPDATER_PUB_HEX || ''
const msg = Buffer.from(process.env.AETHER_UPDATER_MSG_B64 || '', 'base64')
const sig = Buffer.from(process.env.AETHER_UPDATER_SIG_B64 || '', 'base64')
const spkiPrefix = Buffer.from('302a300506032b6570032100', 'hex')
const spki = Buffer.concat([spkiPrefix, Buffer.from(pubHex, 'hex')])
const key = createPublicKey({ key: spki, format: 'der', type: 'spki' })
const ok = verify(null, msg, key, sig)
process.stdout.write(ok ? 'VALID' : 'INVALID')
process.exit(ok ? 0 : 2)
'@
            $out = & $nodeCmd.Source --input-type=module -e $nodeScript 2>&1
            if ($LASTEXITCODE -eq 0 -and (($out | Out-String).Trim() -eq "VALID")) {
                return $true
            }
            return $false
        }
        finally {
            $env:AETHER_UPDATER_PUB_HEX = $prevPub
            $env:AETHER_UPDATER_MSG_B64 = $prevMsg
            $env:AETHER_UPDATER_SIG_B64 = $prevSig
        }
    }

    Ensure-Rfc8032Ed25519VerifierType
    $pubBytes = Convert-HexToBytes -Hex $PubKeyHex
    return [AetherUpdater.Ed25519Verifier]::Verify($pubBytes, $MessageBytes, $SignatureBytes)
}

function Load-ManifestText {
    param(
        [string]$PathArg,
        [string]$UrlArg,
        [string]$DefaultPath
    )
    if (-not [string]::IsNullOrWhiteSpace($PathArg)) {
        if (-not (Test-Path -LiteralPath $PathArg)) {
            throw "Update manifest file not found: $PathArg"
        }
        return @{
            Text = [System.IO.File]::ReadAllText((Resolve-Path -LiteralPath $PathArg).Path, [System.Text.Encoding]::UTF8)
            SourceDir = (Split-Path -Parent (Resolve-Path -LiteralPath $PathArg).Path)
            SourceLabel = $PathArg
        }
    }

    $effectiveUrl = $UrlArg
    if ([string]::IsNullOrWhiteSpace($effectiveUrl)) {
        $effectiveUrl = $env:AETHER_UPDATE_URL
    }
    if (-not [string]::IsNullOrWhiteSpace($effectiveUrl)) {
        $effectiveUrl = $effectiveUrl.Trim()
        if (Test-Path -LiteralPath $effectiveUrl) {
            $resolved = (Resolve-Path -LiteralPath $effectiveUrl).Path
            return @{
                Text = [System.IO.File]::ReadAllText($resolved, [System.Text.Encoding]::UTF8)
                SourceDir = (Split-Path -Parent $resolved)
                SourceLabel = $effectiveUrl
            }
        }
        $uri = $null
        if ([System.Uri]::TryCreate($effectiveUrl, [System.UriKind]::Absolute, [ref]$uri)) {
            if ($uri.IsFile) {
                $localPath = $uri.LocalPath
                if (-not (Test-Path -LiteralPath $localPath)) {
                    throw "Update manifest file URI not found: $localPath"
                }
                return @{
                    Text = [System.IO.File]::ReadAllText($localPath, [System.Text.Encoding]::UTF8)
                    SourceDir = (Split-Path -Parent $localPath)
                    SourceLabel = $effectiveUrl
                }
            }
            $resp = Invoke-WebRequest -UseBasicParsing -Uri $effectiveUrl -TimeoutSec 30
            if ($resp.StatusCode -lt 200 -or $resp.StatusCode -ge 300) {
                throw "Failed to fetch update manifest from $effectiveUrl (HTTP $($resp.StatusCode))"
            }
            return @{
                Text = [string]$resp.Content
                SourceDir = $InstallDir
                SourceLabel = $effectiveUrl
            }
        }
        throw "Invalid -ManifestUrl / AETHER_UPDATE_URL: $effectiveUrl"
    }

    if (-not (Test-Path -LiteralPath $DefaultPath)) {
        throw "No -ManifestPath/-ManifestUrl specified and default manifest not found: $DefaultPath"
    }
    return @{
        Text = [System.IO.File]::ReadAllText($DefaultPath, [System.Text.Encoding]::UTF8)
        SourceDir = (Split-Path -Parent $DefaultPath)
        SourceLabel = $DefaultPath
    }
}

function Resolve-ArtifactToStagedFile {
    param(
        [string]$ArtifactUrl,
        [string]$ArtifactName,
        [string]$ManifestSourceDir,
        [string]$TempDir
    )
    $destPath = Join-Path $TempDir $ArtifactName
    $uri = $null
    if ([System.Uri]::TryCreate($ArtifactUrl, [System.UriKind]::Absolute, [ref]$uri)) {
        if ($uri.IsFile) {
            $localSrc = $uri.LocalPath
            if (-not (Test-Path -LiteralPath $localSrc)) {
                throw "Artifact source file not found: $localSrc"
            }
            Copy-Item -LiteralPath $localSrc -Destination $destPath -Force
            return $destPath
        }
        if ($uri.Scheme -eq "http" -or $uri.Scheme -eq "https") {
            Invoke-WebRequest -UseBasicParsing -Uri $ArtifactUrl -OutFile $destPath -TimeoutSec 60 | Out-Null
            return $destPath
        }
        throw "Unsupported artifact URL scheme '$($uri.Scheme)' for $ArtifactName"
    }

    # Relative path or plain filesystem path relative to manifest directory
    $candidate = if ([System.IO.Path]::IsPathRooted($ArtifactUrl)) {
        $ArtifactUrl
    } else {
        Join-Path $ManifestSourceDir $ArtifactUrl
    }
    if (-not (Test-Path -LiteralPath $candidate)) {
        throw "Artifact file not found at '$candidate' for '$ArtifactName'"
    }
    Copy-Item -LiteralPath $candidate -Destination $destPath -Force
    return $destPath
}

# 1. Resolve public key and load manifest
$EffectivePubKeyHex = Resolve-PublicKeyHex -Requested $PublicKeyHex
$DefaultManifestPath = Join-Path $InstallDir "update-manifest.json"
$Loaded = Load-ManifestText -PathArg $ManifestPath -UrlArg $ManifestUrl -DefaultPath $DefaultManifestPath
$RawJson = $Loaded.Text
if ($RawJson.Length -gt 0 -and $RawJson[0] -eq [char]0xFEFF) {
    $RawJson = $RawJson.Substring(1)
}

try {
    $Manifest = $RawJson | ConvertFrom-Json
}
catch {
    throw "Invalid update manifest JSON: $($_.Exception.Message)"
}

# 2. Validate required manifest structure
foreach ($reqProp in @("product", "version", "channel", "platform", "published_at_utc", "download_url", "sha256", "signature_alg", "signature")) {
    $propObj = $Manifest.PSObject.Properties[$reqProp]
    if ($null -eq $propObj -or [string]::IsNullOrWhiteSpace([string]$propObj.Value)) {
        throw "UpdateManifest missing required field '$reqProp'"
    }
}
if ($null -eq $Manifest.PSObject.Properties["bytes"]) {
    throw "UpdateManifest missing required field 'bytes'"
}
$ManifestBytes = [int64]$Manifest.bytes
if ($ManifestBytes -lt 0) {
    throw "UpdateManifest invalid negative bytes value"
}

if ([string]$Manifest.signature_alg -ine "ed25519") {
    throw "Unsupported UpdateManifest signature_alg '$($Manifest.signature_alg)', expected 'ed25519'"
}

if ($Channel -ne "*" -and ([string]$Manifest.channel -ne $Channel)) {
    throw "UpdateManifest channel mismatch: expected '$Channel', got '$($Manifest.channel)'"
}
if ($Platform -ne "*" -and ([string]$Manifest.platform -ne $Platform)) {
    throw "UpdateManifest platform mismatch: expected '$Platform', got '$($Manifest.platform)'"
}

$declaredPubProp = $Manifest.PSObject.Properties["public_key_hex"]
if ($null -ne $declaredPubProp -and -not [string]::IsNullOrWhiteSpace([string]$declaredPubProp.Value)) {
    $declaredPub = ([string]$declaredPubProp.Value).Trim().ToLowerInvariant()
    if ($declaredPub -ne $EffectivePubKeyHex) {
        throw "UpdateManifest Ed25519 public_key_hex '$declaredPub' does not match trusted verifying key '$EffectivePubKeyHex'"
    }
}

if (([string]$Manifest.sha256).Trim() -notmatch '^[0-9a-fA-F]{64}$') {
    throw "UpdateManifest invalid sha256 hex digest"
}

$Artifacts = @()
if ($null -ne $Manifest.PSObject.Properties["artifacts"] -and $null -ne $Manifest.artifacts) {
    $Artifacts = @($Manifest.artifacts)
}
foreach ($art in $Artifacts) {
    if ([string]::IsNullOrWhiteSpace([string]$art.name) -or [string]::IsNullOrWhiteSpace([string]$art.url)) {
        throw "UpdateManifest artifact missing name or url"
    }
    if (([string]$art.name).Contains("/") -or ([string]$art.name).Contains("\") -or ([string]$art.name).Contains("..")) {
        throw "UpdateManifest artifact name contains invalid path traversal characters: '$($art.name)'"
    }
    if (([string]$art.sha256).Trim() -notmatch '^[0-9a-fA-F]{64}$') {
        throw "UpdateManifest artifact '$($art.name)' invalid sha256 hex digest"
    }
    if ([int64]$art.bytes -lt 0) {
        throw "UpdateManifest artifact '$($art.name)' invalid bytes value"
    }
}

# 3. Verify Ed25519 signature over canonical aether_update_v1 message
$SigBytes = Decode-Base64UrlNoPad -InputText ([string]$Manifest.signature)
if ($SigBytes.Length -ne 64) {
    throw "Malformed Ed25519 signature length: expected 64 bytes, got $($SigBytes.Length)"
}

$ArtifactLines = New-Object System.Collections.Generic.List[string]
foreach ($art in $Artifacts) {
    $ArtifactLines.Add("$([string]$art.name)|$([string]$art.sha256)|$([string]$art.bytes)|$([string]$art.url)")
}
$CanonicalMessage = @(
    "aether_update_v1",
    [string]$Manifest.product,
    [string]$Manifest.version,
    [string]$Manifest.channel,
    [string]$Manifest.platform,
    [string]$Manifest.published_at_utc,
    [string]$Manifest.download_url,
    [string]$Manifest.sha256,
    [string]$Manifest.bytes,
    ($ArtifactLines -join ";")
) -join "`n"

$MsgBytes = ([System.Text.UTF8Encoding]::new($false)).GetBytes($CanonicalMessage)
$SigValid = Verify-Ed25519Signature -PubKeyHex $EffectivePubKeyHex -MessageBytes $MsgBytes -SignatureBytes $SigBytes
if (-not $SigValid) {
    throw "UpdateManifest Ed25519 signature verification FAILED!"
}

$AppliedNames = @()
if ($Apply -and -not $CheckOnly) {
    $TargetArtifacts = if ($Artifacts.Count -gt 0) {
        $Artifacts
    } else {
        $leaf = [System.IO.Path]::GetFileName(([string]$Manifest.download_url).Split('?')[0])
        if ([string]::IsNullOrWhiteSpace($leaf)) {
            $leaf = "aether-studio.exe"
        }
        @(
            [pscustomobject]@{
                name   = $leaf
                sha256 = [string]$Manifest.sha256
                bytes  = $ManifestBytes
                url    = [string]$Manifest.download_url
            }
        )
    }

    if (-not (Test-Path -LiteralPath $InstallDir)) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    }

    $TempDir = Join-Path $InstallDir (".aether-update-stage-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $TempDir -Force | Out-Null

    try {
        $VerifiedStaged = New-Object System.Collections.Generic.List[object]
        foreach ($art in $TargetArtifacts) {
            $artName = [string]$art.name
            $stagedPath = Resolve-ArtifactToStagedFile -ArtifactUrl ([string]$art.url) -ArtifactName $artName -ManifestSourceDir $Loaded.SourceDir -TempDir $TempDir
            $actualBytes = (Get-Item -LiteralPath $stagedPath).Length
            if ($actualBytes -ne [int64]$art.bytes) {
                throw "Artifact '$artName' size mismatch: expected $($art.bytes) bytes, got $actualBytes bytes"
            }
            $actualSha = (Get-FileHash -LiteralPath $stagedPath -Algorithm SHA256).Hash.ToLowerInvariant()
            $expectedSha = ([string]$art.sha256).Trim().ToLowerInvariant()
            if ($actualSha -ne $expectedSha) {
                throw "Artifact '$artName' SHA-256 mismatch: expected $expectedSha, got $actualSha"
            }
            if ($artName.ToLowerInvariant().EndsWith(".exe") -and (-not $SkipAuthenticode)) {
                $sigInfo = Get-AuthenticodeSignature -LiteralPath $stagedPath
                if ($sigInfo.Status -ne [System.Management.Automation.SignatureStatus]::Valid) {
                    throw "Artifact '$artName' Authenticode signature check failed: Status=$($sigInfo.Status) ($($sigInfo.StatusMessage))"
                }
            }
            $VerifiedStaged.Add([pscustomobject]@{
                Name = $artName
                StagedPath = $stagedPath
                DestPath = (Join-Path $InstallDir $artName)
            })
        }

        # Atomic swap with .bak rollback
        $Backups = New-Object System.Collections.Generic.List[object]
        $CopiedNew = New-Object System.Collections.Generic.List[string]
        $Stamp = [DateTime]::UtcNow.ToString("yyyyMMddHHmmssfff")
        try {
            foreach ($item in $VerifiedStaged) {
                $dest = $item.DestPath
                if (Test-Path -LiteralPath $dest) {
                    $bak = "$dest.bak.$Stamp"
                    Move-Item -LiteralPath $dest -Destination $bak -Force
                    $Backups.Add([pscustomobject]@{ Dest = $dest; Backup = $bak })
                }
                Copy-Item -LiteralPath $item.StagedPath -Destination $dest -Force
                $CopiedNew.Add($dest)
                $AppliedNames += $item.Name
            }
            foreach ($b in $Backups) {
                if (Test-Path -LiteralPath $b.Backup) {
                    Remove-Item -LiteralPath $b.Backup -Force -ErrorAction SilentlyContinue
                }
            }
        }
        catch {
            foreach ($newFile in $CopiedNew) {
                if (Test-Path -LiteralPath $newFile) {
                    Remove-Item -LiteralPath $newFile -Force -ErrorAction SilentlyContinue
                }
            }
            foreach ($b in $Backups) {
                if (Test-Path -LiteralPath $b.Backup) {
                    Move-Item -LiteralPath $b.Backup -Destination $b.Dest -Force -ErrorAction SilentlyContinue
                }
            }
            throw
        }
    }
    finally {
        if (Test-Path -LiteralPath $TempDir) {
            Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

$Result = [ordered]@{
    ok               = $true
    verified         = $true
    applied          = [bool]($Apply -and (-not $CheckOnly))
    product          = [string]$Manifest.product
    version          = [string]$Manifest.version
    channel          = [string]$Manifest.channel
    platform         = [string]$Manifest.platform
    published_at_utc = [string]$Manifest.published_at_utc
    public_key_hex   = $EffectivePubKeyHex
    artifacts_count  = $Artifacts.Count
    artifacts_applied = $AppliedNames
}

Write-Output ($Result | ConvertTo-Json -Depth 5)

if ($Launch -and (-not $CheckOnly)) {
    $StudioExe = Join-Path $InstallDir "aether-studio.exe"
    if (-not (Test-Path -LiteralPath $StudioExe)) {
        throw "Cannot launch Aether Studio: executable not found at $StudioExe"
    }
    if ($Wait) {
        $proc = if ($LaunchArgs.Count -gt 0) {
            Start-Process -FilePath $StudioExe -ArgumentList $LaunchArgs -Wait -PassThru
        } else {
            Start-Process -FilePath $StudioExe -Wait -PassThru
        }
        exit $proc.ExitCode
    }
    else {
        if ($LaunchArgs.Count -gt 0) {
            Start-Process -FilePath $StudioExe -ArgumentList $LaunchArgs | Out-Null
        } else {
            Start-Process -FilePath $StudioExe | Out-Null
        }
    }
}

exit 0
