param(
    [string]$UERoot = 'C:\Program Files\Epic Games\UE_5.8',
    [string]$SrcSponzaDir = '',
    [string]$OutDir = '',
    [int]$ViewportSeconds = 12
)

if (-not $SrcSponzaDir) {
    $SrcSponzaDir = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\..\evidence\unreal-sponza-traversal'))
}
if (-not $OutDir) {
    $OutDir = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..\..\..\evidence\unreal-sponza-1to1'))
}

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$scriptDir = $PSScriptRoot
$editor = Join-Path $UERoot 'Engine/Binaries/Win64/UnrealEditor-Cmd.exe'
$insights = Join-Path $UERoot 'Engine/Binaries/Win64/UnrealInsights.exe'
$out = [IO.Path]::GetFullPath($OutDir).Replace('\', '/')

function Invoke-UE([string[]]$Arguments, [int]$TimeoutSec = 900) {
    $quoted = ($Arguments | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
    $p = Start-Process -FilePath $editor -ArgumentList $quoted -WindowStyle Hidden -PassThru
    [void]$p.Handle
    if (-not $p.WaitForExit(1000 * $TimeoutSec)) {
        Stop-Process -Id $p.Id -Force
        throw "Unreal timed out after $TimeoutSec s."
    }
    if ($p.ExitCode -ne 0) {
        throw "Unreal exited with code $($p.ExitCode)."
    }
}

# 1. Stage isolated project reusing pre-imported Sponza Content + shared warm DDC.
New-Item -ItemType Directory -Force -Path "$out/Config","$out/Input","$out/Logs","$out/Images" | Out-Null
Copy-Item -LiteralPath "$SrcSponzaDir/AetherStudio.uproject" -Destination "$out/AetherStudio.uproject" -Force
Copy-Item -LiteralPath "$SrcSponzaDir/Config/DefaultEngine.ini" -Destination "$out/Config/DefaultEngine.ini" -Force
$ini = Get-Content -LiteralPath "$out/Config/DefaultEngine.ini" -Raw
if ($ini -notmatch 'r\.Lumen\.Reflections\.HardwareRayTracing') {
    $ini = $ini -replace 'r\.Lumen\.HardwareRayTracing=True', "r.Lumen.HardwareRayTracing=True`r`nr.Lumen.Reflections.HardwareRayTracing=True"
    Set-Content -LiteralPath "$out/Config/DefaultEngine.ini" -Value $ini -Encoding Ascii
}
Copy-Item -LiteralPath "$SrcSponzaDir/Logs/import.json" -Destination "$out/Logs/import.json" -Force
Copy-Item -LiteralPath "$scriptDir/contract_1to1.json" -Destination "$out/Input/contract_1to1.json" -Force
if (!(Test-Path -LiteralPath "$out/Content/Sponza")) {
    Write-Output "Copying pre-imported Sponza Content..."
    Copy-Item -LiteralPath "$SrcSponzaDir/Content" -Destination "$out/Content" -Recurse -Force
}

$commonFlags = @('-Unattended','-NoSplash','-NoSound','-NoSourceControl','-NoP4','-NoCrashDialog','-DDC=StudioDDC')

# 2. Assemble Sponza1to1 map, CineCameras, LevelSequences, and MRQ configs (-NullRHI).
Write-Output "=== Assembling Sponza1to1 map & MRQ presets ==="
Invoke-UE (@("$out/AetherStudio.uproject",'-run=pythonscript',"-script=$scriptDir/assemble_sponza_1to1.py",'-NullRHI',"-abslog=$out/Logs/assemble.log") + $commonFlags) 300

# 3. Render HW Lumen Epic & 512-spp Undenoised Path Tracer Ground Truth for Hero & Holdout cameras.
$gpuFlags = $commonFlags + @('/Game/Sponza/Sponza1to1','-game','-D3D12','-sm6','-RenderOffscreen','-windowed','-ForceRes','-notexturestreaming')
foreach ($cam in @('Hero','Holdout')) {
    foreach ($mode in @('Lumen','PathConverged')) {
        $tag = "${mode}_${cam}"
        Write-Output "=== Rendering MRQ $tag ==="
        $argsList = @(
            "$out/AetherStudio.uproject",
            "-LevelSequence=/Game/Sponza/Sponza1to1_${cam}Shot.Sponza1to1_${cam}Shot",
            "-MoviePipelineConfig=/Game/Sponza/MRQ_${mode}_${cam}.MRQ_${mode}_${cam}",
            '-ResX=1280','-ResY=720',
            "-abslog=$out/Logs/mrq_${tag}.log"
        ) + $gpuFlags
        $sw = [Diagnostics.Stopwatch]::StartNew()
        Invoke-UE $argsList 600
        $sw.Stop()
        Write-Output "Rendered $tag in $([math]::Round($sw.Elapsed.TotalSeconds, 1))s"
    }
}

# 4. Measure live standalone UE 5.8.4 DX12 GPU timing (1080p & 4K Native) + 4K Dedicated VRAM!
$vramReport = @{}
foreach ($profile in @(
    @{ tag='1080p'; w=1920; h=1080 },
    @{ tag='4k';    w=3840; h=2160 }
)) {
    $tag = $profile.tag
    $w = $profile.w
    $h = $profile.h
    Write-Output "=== Measuring UE 5.8.4 Sponza 1:1 live GPU & VRAM ($tag ${w}x${h}) ==="
    $cmds = 'r.Lumen.HardwareRayTracing 1,r.Lumen.Reflections.HardwareRayTracing 1,r.ScreenPercentage 100,r.SecondaryScreenPercentage.GameViewport 100,r.DynamicRes.OperationMode 0,r.TemporalAA.Upsampling 0,r.AntiAliasingMethod 2,r.VSync 0,t.MaxFPS 0'
    $argsList = @(
        "$out/AetherStudio.uproject",
        "-ResX=$w","-ResY=$h","-seconds=$ViewportSeconds",
        "-trace=gpu,frame,bookmark","-tracefile=$out/Logs/live_${tag}.utrace",
        "-abslog=$out/Logs/live_${tag}.log",
        "-ExecCmds=$cmds"
    ) + $gpuFlags
    $quoted = ($argsList | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
    $p = Start-Process -FilePath $editor -ArgumentList $quoted -WindowStyle Hidden -PassThru
    [void]$p.Handle
    $peakVramBytes = 0L
    $samplesVram = New-Object System.Collections.Generic.List[double]
    $peakRamBytes = 0L
    $deadline = [DateTime]::UtcNow.AddSeconds(180)
    while (-not $p.HasExited -and [DateTime]::UtcNow -lt $deadline) {
        try {
            $proc = Get-Process -Id $p.Id -ErrorAction Stop
            if ($proc.WorkingSet64 -gt $peakRamBytes) { $peakRamBytes = $proc.WorkingSet64 }
            $ctr = Get-Counter "\GPU Process Memory(pid_$($p.Id)_*)\Dedicated Usage" -ErrorAction SilentlyContinue
            if ($ctr) {
                $v = ($ctr.CounterSamples | Measure-Object -Property CookedValue -Sum).Sum
                if ($v -gt 0) {
                    $samplesVram.Add($v / 1048576.0)
                    if ([int64]$v -gt $peakVramBytes) { $peakVramBytes = [int64]$v }
                }
            }
        } catch {}
        Start-Sleep -Milliseconds 350
    }
    if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; throw "UE live $tag timed out." }
    if ($p.ExitCode -ne 0) { throw "UE live $tag exited $($p.ExitCode)." }

    # Export GPU0-Graphics0 timestamps via UnrealInsights.
    New-Item -ItemType Directory -Force -Path "$out/Logs/insights" | Out-Null
    $csv = "$out/Logs/insights/${tag}-graphics.csv"
    $rsp = "$out/Logs/insights/${tag}-export.rsp"
    "TimingInsights.ExportTimingEvents ""$csv"" -columns=ThreadId,TimerId,TimerName,StartTime,EndTime,Duration,Depth -threads=GPU0-Graphics0 -timers=*" |
        Set-Content -LiteralPath $rsp -Encoding Ascii
    $insArgs = "-OpenTraceFile=""$out/Logs/live_${tag}.utrace"" -ExecOnAnalysisCompleteCmd=""@=$rsp"" -ABSLOG=""$out/Logs/insights/${tag}-ins.log"" -AutoQuit -NoUI -Unattended"
    $ip = Start-Process -FilePath $insights -ArgumentList $insArgs -WindowStyle Hidden -PassThru
    if (-not $ip.WaitForExit(60000)) { Stop-Process -Id $ip.Id -Force; throw "UnrealInsights timed out." }

    $steadyVram = if ($samplesVram.Count -gt 4) {
        $tail = $samplesVram.GetRange([int]($samplesVram.Count / 2), $samplesVram.Count - [int]($samplesVram.Count / 2))
        ($tail | Measure-Object -Average).Average
    } elseif ($samplesVram.Count -gt 0) {
        ($samplesVram | Measure-Object -Average).Average
    } else { 0.0 }

    $vramReport[$tag] = @{
        extent = @($w, $h)
        peak_dedicated_vram_mib = [math]::Round($peakVramBytes / 1048576.0, 1)
        steady_dedicated_vram_mib = [math]::Round($steadyVram, 1)
        peak_ram_mib = [math]::Round($peakRamBytes / 1048576.0, 1)
        csv = $csv
    }
}

$vramReport | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$out/Logs/ue_sponza_1to1_vram.json" -Encoding UTF8
Write-Output "=== UE 5.8.4 Sponza 1:1 COMPLETE ==="
Get-Content -LiteralPath "$out/Logs/ue_sponza_1to1_vram.json"
