<#
.SYNOPSIS
    Reproducible live DX12 two-window multiplayer proof for ETAS v12 (aether-player).
.DESCRIPTION
    Runs two live windowed DX12 proofs with shipped server authority ON by default
    (allow_client_world_rpcs = false) and pinned server static X25519 identity keys:
      1. Dedicated ETAS v12 server + 2 DX12 player windows (p1, p2) -> 320 frames each.
      2. Listen-server DX12 window (host) + 1 remote DX12 guest (p2) -> 280 / 260 frames.
    Generates a fresh ephemeral 32-byte random AETHER_SESSION_KEY per run (never logged),
    writes the four JSON telemetry reports and a sanitized dx12_proof.log in this folder.
#>
[CmdletBinding()]
param(
    [string]$PlayerExe = ""
)

$ErrorActionPreference = "Stop"

$EvidenceDir = $PSScriptRoot
$RepoRoot = (Resolve-Path (Join-Path $EvidenceDir "..\..\..")).Path
if ([string]::IsNullOrWhiteSpace($PlayerExe)) {
    $PlayerExe = Join-Path $RepoRoot "target\debug\aether-player.exe"
}
if (-not (Test-Path $PlayerExe)) {
    throw "aether-player.exe not found at $PlayerExe. Run: cargo build --locked -p aether-player"
}

# Generate a fresh cryptographically random 32-byte session key for this run.
# Passed via AETHER_SESSION_KEY env var only; never written to logs or stdout.
$keyBytes = New-Object byte[] 32
$rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
$rng.GetBytes($keyBytes)
$rng.Dispose()
$ephemeralKey = ([System.BitConverter]::ToString($keyBytes) -replace '-', '').ToLowerInvariant()
$env:AETHER_SESSION_KEY = $ephemeralKey

$LogPath = Join-Path $EvidenceDir "dx12_proof.log"
$logLines = New-Object System.Collections.Generic.List[string]
function Add-Log([string]$msg) {
    $safe = $msg -replace [regex]::Escape($ephemeralKey), "<REDACTED_SESSION_KEY>"
    $safe = $safe -replace [regex]::Escape($RepoRoot), "<REPO_ROOT>"
    $logLines.Add($safe)
    Write-Host $safe
}

function Wait-ForServerPub([string]$stdoutFile, [int]$timeoutMs = 15000) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        if (Test-Path $stdoutFile) {
            $text = Get-Content $stdoutFile -Raw -ErrorAction SilentlyContinue
            if ($text -match "--server-pub-hex ([0-9a-fA-F]{64})") {
                return $Matches[1].ToLowerInvariant()
            }
        }
        Start-Sleep -Milliseconds 100
    }
    throw "Timed out waiting for --server-pub-hex in $stdoutFile"
}

$tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("aether_dx12_proof_" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $tmpDir -Force | Out-Null

try {
    Add-Log "=== ETAS v12 Live DX12 Two-Window Proof (Server Authority ON, Pinned Server Identity) ==="
    Add-Log "Mode: shipped defaults (allow_client_world_rpcs=false), ephemeral CSPRNG AETHER_SESSION_KEY"

    # -------------------------------------------------------------------------
    # Proof A: Dedicated Server + 2 DX12 Windows (p1, p2)
    # -------------------------------------------------------------------------
    $dedPort = 17777
    $dedOut = Join-Path $tmpDir "ded_stdout.txt"
    $dedErr = Join-Path $tmpDir "ded_stderr.txt"
    $p1Json = Join-Path $EvidenceDir "dx12_dedicated_p1.json"
    $p2Json = Join-Path $EvidenceDir "dx12_dedicated_p2.json"
    Remove-Item $p1Json, $p2Json -ErrorAction SilentlyContinue

    Add-Log ""
    Add-Log "[Proof A] Launching dedicated server on 127.0.0.1:$dedPort (authority=ON, freeze-at-tick=500)..."
    $dedProc = Start-Process -FilePath $PlayerExe `
        -ArgumentList @("--dedicated-server", "127.0.0.1:$dedPort", "--freeze-at-tick", "500") `
        -RedirectStandardOutput $dedOut -RedirectStandardError $dedErr `
        -PassThru -NoNewWindow

    try {
        $dedPub = Wait-ForServerPub $dedOut 15000
        Add-Log "[Proof A] Dedicated server static X25519 pub: $dedPub"

        $p1Args = @(
            "--connect", "127.0.0.1:$dedPort",
            "--server-pub-hex", $dedPub,
            "--player-name", "DX12_P1",
            "--dx12",
            "--auto-script", "p1",
            "--freeze-at-tick", "500",
            "--auto-exit-frames", "1500",
            "--report-json", $p1Json
        )
        $p2Args = @(
            "--connect", "127.0.0.1:$dedPort",
            "--server-pub-hex", $dedPub,
            "--player-name", "DX12_P2",
            "--dx12",
            "--auto-script", "p2",
            "--freeze-at-tick", "500",
            "--auto-exit-frames", "1500",
            "--report-json", $p2Json
        )
        $p1Out = Join-Path $tmpDir "p1_out.txt"
        $p2Out = Join-Path $tmpDir "p2_out.txt"
        $p1Proc = Start-Process -FilePath $PlayerExe -ArgumentList $p1Args -RedirectStandardOutput $p1Out -PassThru
        $p2Proc = Start-Process -FilePath $PlayerExe -ArgumentList $p2Args -RedirectStandardOutput $p2Out -PassThru
        $null = $p1Proc.Handle
        $null = $p2Proc.Handle

        if (-not $p1Proc.WaitForExit(60000)) { $p1Proc.Kill(); throw "Proof A P1 timed out" }
        if (-not $p2Proc.WaitForExit(60000)) { $p2Proc.Kill(); throw "Proof A P2 timed out" }
        Add-Log "[Proof A] P1 exit=$($p1Proc.ExitCode), P2 exit=$($p2Proc.ExitCode)"
        if ($p1Proc.ExitCode -ne 0 -or $p2Proc.ExitCode -ne 0) {
            throw "Proof A client exited non-zero (p1=$($p1Proc.ExitCode), p2=$($p2Proc.ExitCode))"
        }
    } finally {
        if ($dedProc -and -not $dedProc.HasExited) {
            Stop-Process -Id $dedProc.Id -Force -ErrorAction SilentlyContinue
        }
    }

    $p1Rep = Get-Content $p1Json -Raw | ConvertFrom-Json
    $p2Rep = Get-Content $p2Json -Raw | ConvertFrom-Json
    Add-Log "[Proof A] P1: frames=$($p1Rep.frames_presented) objects=$($p1Rep.object_count) actors=$($p1Rep.actor_count) late_join_ms=$($p1Rep.late_join_ms) tx_bps=$([math]::Round($p1Rep.tx_bps, 1)) rx_bps=$([math]::Round($p1Rep.rx_bps, 1)) hash=$($p1Rep.world_hash_hex)"
    Add-Log "[Proof A] P2: frames=$($p2Rep.frames_presented) objects=$($p2Rep.object_count) actors=$($p2Rep.actor_count) late_join_ms=$($p2Rep.late_join_ms) tx_bps=$([math]::Round($p2Rep.tx_bps, 1)) rx_bps=$([math]::Round($p2Rep.rx_bps, 1)) hash=$($p2Rep.world_hash_hex)"
    if ($p1Rep.actor_count -ne 2 -or $p2Rep.actor_count -ne 2) {
        $logLines | Set-Content -Path $LogPath -Encoding UTF8
        throw "Proof A actor count mismatch: p1=$($p1Rep.actor_count), p2=$($p2Rep.actor_count) (expected 2 each)"
    }
    if ($p1Rep.object_count -ne $p2Rep.object_count -or $p1Rep.object_count -lt 18) {
        $logLines | Set-Content -Path $LogPath -Encoding UTF8
        throw "Proof A object count mismatch: p1=$($p1Rep.object_count), p2=$($p2Rep.object_count) (expected >=18 equal)"
    }
    if ($p1Rep.world_hash_hex -ne $p2Rep.world_hash_hex) {
        $logLines | Set-Content -Path $LogPath -Encoding UTF8
        throw "Proof A world hash mismatch: p1=$($p1Rep.world_hash_hex) vs p2=$($p2Rep.world_hash_hex)"
    }
    Add-Log "[Proof A] VERIFIED: bit-exact world_hash match & actors=2 on both DX12 windows."

    # -------------------------------------------------------------------------
    # Proof B: Listen Server DX12 Window (host) + 1 Remote DX12 Guest (p2)
    # -------------------------------------------------------------------------
    $lisPort = 17778
    $hostOut = Join-Path $tmpDir "host_stdout.txt"
    $hostErr = Join-Path $tmpDir "host_stderr.txt"
    $hostJson = Join-Path $EvidenceDir "dx12_listen_host.json"
    $guestJson = Join-Path $EvidenceDir "dx12_listen_guest.json"
    Remove-Item $hostJson, $guestJson -ErrorAction SilentlyContinue

    Add-Log ""
    Add-Log "[Proof B] Launching DX12 listen server on 127.0.0.1:$lisPort (authority=ON, freeze-at-tick=450)..."
    $hostArgs = @(
        "--host", "127.0.0.1:$lisPort",
        "--player-name", "DX12_Host",
        "--dx12",
        "--auto-script", "host",
        "--freeze-at-tick", "450",
        "--auto-exit-frames", "1500",
        "--report-json", $hostJson
    )
    $hostProc = Start-Process -FilePath $PlayerExe `
        -ArgumentList $hostArgs `
        -RedirectStandardOutput $hostOut -RedirectStandardError $hostErr `
        -PassThru
    $null = $hostProc.Handle

    $lisPub = Wait-ForServerPub $hostOut 15000
    Add-Log "[Proof B] Listen server static X25519 pub: $lisPub"

    $guestArgs = @(
        "--connect", "127.0.0.1:$lisPort",
        "--server-pub-hex", $lisPub,
        "--player-name", "DX12_Guest",
        "--dx12",
        "--auto-script", "p2",
        "--freeze-at-tick", "450",
        "--auto-exit-frames", "1500",
        "--report-json", $guestJson
    )
    $guestOut = Join-Path $tmpDir "guest_out.txt"
    $guestProc = Start-Process -FilePath $PlayerExe -ArgumentList $guestArgs -RedirectStandardOutput $guestOut -PassThru
    $null = $guestProc.Handle

    if (-not $guestProc.WaitForExit(60000)) { $guestProc.Kill(); throw "Proof B guest timed out" }
    if (-not $hostProc.WaitForExit(60000)) { $hostProc.Kill(); throw "Proof B host timed out" }
    Add-Log "[Proof B] Host exit=$($hostProc.ExitCode), Guest exit=$($guestProc.ExitCode)"
    if ($hostProc.ExitCode -ne 0 -or $guestProc.ExitCode -ne 0) {
        throw "Proof B exited non-zero (host=$($hostProc.ExitCode), guest=$($guestProc.ExitCode))"
    }

    $hostRep = Get-Content $hostJson -Raw | ConvertFrom-Json
    $guestRep = Get-Content $guestJson -Raw | ConvertFrom-Json
    Add-Log "[Proof B] Host:  frames=$($hostRep.frames_presented) objects=$($hostRep.object_count) actors=$($hostRep.actor_count) tx_bps=$([math]::Round($hostRep.tx_bps, 1)) rx_bps=$([math]::Round($hostRep.rx_bps, 1)) hash=$($hostRep.world_hash_hex)"
    Add-Log "[Proof B] Guest: frames=$($guestRep.frames_presented) objects=$($guestRep.object_count) actors=$($guestRep.actor_count) late_join_ms=$($guestRep.late_join_ms) tx_bps=$([math]::Round($guestRep.tx_bps, 1)) rx_bps=$([math]::Round($guestRep.rx_bps, 1)) hash=$($guestRep.world_hash_hex)"
    if ($hostRep.actor_count -ne 2 -or $guestRep.actor_count -ne 2) {
        $logLines | Set-Content -Path $LogPath -Encoding UTF8
        throw "Proof B actor count mismatch: host=$($hostRep.actor_count), guest=$($guestRep.actor_count) (expected 2 each)"
    }
    if ($hostRep.object_count -ne $guestRep.object_count -or $hostRep.object_count -lt 9) {
        $logLines | Set-Content -Path $LogPath -Encoding UTF8
        throw "Proof B object count mismatch: host=$($hostRep.object_count), guest=$($guestRep.object_count) (expected >=9 equal)"
    }
    if ($hostRep.world_hash_hex -ne $guestRep.world_hash_hex) {
        $logLines | Set-Content -Path $LogPath -Encoding UTF8
        throw "Proof B world hash mismatch: host=$($hostRep.world_hash_hex) vs guest=$($guestRep.world_hash_hex)"
    }
    Add-Log "[Proof B] VERIFIED: bit-exact world_hash match & actors=2 on both DX12 windows."

    Add-Log ""
    Add-Log "=== DX12 Two-Window Proof Complete (PASS) ==="
    $logLines | Set-Content -Path $LogPath -Encoding UTF8
} finally {
    Remove-Item Env:\AETHER_SESSION_KEY -ErrorAction SilentlyContinue
    Remove-Item $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
}
