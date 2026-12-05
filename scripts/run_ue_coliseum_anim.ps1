param(
    [string]$UERoot = 'C:\Program Files\Epic Games\UE_5.8',
    [string]$AssetsDir = '',
    [string]$EvidenceDir = '',
    [double]$BaseYawDeg = 0.0,
    [double]$YawSign = -1.0
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$scriptDir = $PSScriptRoot
$engineRoot = [IO.Path]::GetFullPath((Join-Path $scriptDir '..'))
if (-not $AssetsDir) {
    $AssetsDir = Join-Path $engineRoot 'assets\synthetic_coliseum_rig'
}
if (-not $EvidenceDir) {
    $EvidenceDir = Join-Path $engineRoot 'evidence\characters\2026-12-04\ue_capture'
}

$editor = Join-Path $UERoot 'Engine\Binaries\Win64\UnrealEditor-Cmd.exe'
if (!(Test-Path -LiteralPath $editor)) {
    throw "UnrealEditor-Cmd.exe not found at $editor"
}

$projectDir = Join-Path $EvidenceDir 'ue_project'
$framesDir  = Join-Path $EvidenceDir 'ue_frames'
$metricsPath = Join-Path $EvidenceDir 'ue_metrics.json'

New-Item -ItemType Directory -Force -Path "$projectDir\Config", "$projectDir\Logs", $framesDir | Out-Null

# 1. Stage isolated UE 5.8 project (AetherColiseum.uproject + DefaultEngine.ini).
$uprojectPath = Join-Path $projectDir 'AetherColiseum.uproject'
@'
{
  "FileVersion": 3,
  "EngineAssociation": "5.8",
  "Description": "Isolated UE 5.8 Synthetic Coliseum Test Rig 480-frame animation comparator",
  "Plugins": [
    { "Name": "PythonScriptPlugin", "Enabled": true },
    { "Name": "EditorScriptingUtilities", "Enabled": true },
    { "Name": "MovieRenderPipeline", "Enabled": true }
  ]
}
'@ | Set-Content -LiteralPath $uprojectPath -Encoding Ascii

$defaultEngineIni = Join-Path $projectDir 'Config\DefaultEngine.ini'
@'
[/Script/WindowsTargetPlatform.WindowsTargetSettings]
DefaultGraphicsRHI=DefaultGraphicsRHI_DX12
+D3D12TargetedShaderFormats=PCD3D_SM6

[/Script/Engine.RendererSettings]
r.RayTracing=False
r.DynamicGlobalIlluminationMethod=1
r.ReflectionMethod=1
r.Lumen.HardwareRayTracing=False
r.DefaultFeature.AutoExposure=False
r.DefaultFeature.Bloom=False
r.DefaultFeature.MotionBlur=False
r.SkinCache.CompileShaders=True

[SystemSettings]
Interchange.FeatureFlags.Import.FBX=False
r.EyeAdaptationQuality=0
r.BloomQuality=0
r.MotionBlurQuality=0
r.ScreenPercentage=100
r.TemporalAA.Upsampling=0
r.TextureStreaming=0
r.DepthOfFieldQuality=0

[/Script/Engine.Engine]
bSmoothFrameRate=False
bUseFixedFrameRate=False

[/Script/Engine.GameUserSettings]
bUseVSync=False
bUseDynamicResolution=False
'@ | Set-Content -LiteralPath $defaultEngineIni -Encoding Ascii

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

$commonFlags = @('-Unattended', '-NoSplash', '-NoSound', '-NoSourceControl', '-NoP4', '-NoCrashDialog', '-DDC=StudioDDC')

$env:COLISEUM_ASSETS_DIR = $AssetsDir
$env:COLISEUM_FRAMES_DIR = $framesDir
$env:COLISEUM_BASE_YAW_DEG = "$BaseYawDeg"
$env:COLISEUM_YAW_SIGN = "$YawSign"

# 2. Import FBX assets, assemble ColiseumAnimMap, ColiseumAnimSeq (480f @ 30fps), and MRQ_ColiseumAnim (-NullRHI).
Write-Output "=== [1/2] Importing Synthetic Coliseum Test Rig FBX & assembling LevelSequence/MRQ ==="
$setupScript = (Join-Path $scriptDir 'ue_coliseum_anim_capture.py').Replace('\', '/')
$uprojFwd = $uprojectPath.Replace('\', '/')
$setupLog = (Join-Path $projectDir 'Logs\setup.log').Replace('\', '/')

$swSetup = [Diagnostics.Stopwatch]::StartNew()
Invoke-UE (@($uprojFwd, '-run=pythonscript', "-script=$setupScript", '-NullRHI', "-abslog=$setupLog") + $commonFlags) 600
$swSetup.Stop()
Write-Output "Setup completed in $([math]::Round($swSetup.Elapsed.TotalSeconds, 1))s"

# 3. Clean stale PNGs and render all 480 frames via Movie Render Queue (960x540 PNG).
Get-ChildItem -LiteralPath $framesDir -Filter '*.png' -ErrorAction SilentlyContinue | Remove-Item -Force

Write-Output "=== [2/2] Rendering 480 frames via UE 5.8 MRQ (960x540 PNG) ==="
$mrqLog = (Join-Path $projectDir 'Logs\mrq.log').Replace('\', '/')
$mrqArgs = @(
    $uprojFwd,
    '/Game/Coliseum/ColiseumAnimMap',
    '-game', '-D3D12', '-sm6', '-RenderOffscreen', '-windowed', '-ForceRes', '-notexturestreaming',
    '-ResX=960', '-ResY=540',
    '-LevelSequence=/Game/Coliseum/ColiseumAnimSeq.ColiseumAnimSeq',
    '-MoviePipelineConfig=/Game/Coliseum/MRQ_ColiseumAnim.MRQ_ColiseumAnim',
    "-abslog=$mrqLog"
) + $commonFlags

$swMrq = [Diagnostics.Stopwatch]::StartNew()
Invoke-UE $mrqArgs 900
$swMrq.Stop()
$mrqSeconds = [math]::Round($swMrq.Elapsed.TotalSeconds, 3)
Write-Output "MRQ render completed in ${mrqSeconds}s"

# 4. Verify 480 non-empty PNGs and emit ue_metrics.json.
$pngs = @(Get-ChildItem -LiteralPath $framesDir -Filter '*.png' | Where-Object { $_.Length -gt 0 } | Sort-Object Name)
Write-Output "Rendered non-empty PNG frames: $($pngs.Count)"
if ($pngs.Count -ne 480) {
    throw "Expected 480 non-empty PNG frames in $framesDir, found $($pngs.Count)."
}

$receiptPath = Join-Path $projectDir 'Logs\setup_receipt.json'
$receipt = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json

$metrics = [ordered]@{
    engine_version    = $receipt.engine_version
    setup_seconds     = [math]::Round($swSetup.Elapsed.TotalSeconds, 3)
    mrq_render_seconds = $mrqSeconds
    fps_mrq_effective = [math]::Round(480.0 / [math]::Max(0.001, $mrqSeconds), 2)
    frame_count       = $pngs.Count
    resolution        = @(960, 540)
    fps               = 30
    base_yaw_deg      = $BaseYawDeg
    yaw_sign          = $YawSign
    hero_mesh         = $receipt.hero_mesh
    hero_skeleton     = $receipt.hero_skeleton
    hero_bounds_origin_cm = $receipt.hero_bounds_origin_cm
    hero_bounds_extent_cm = $receipt.hero_bounds_extent_cm
    rifle_mesh        = $receipt.rifle_mesh
    animations        = $receipt.animations
    frames_dir        = $framesDir
    first_frame       = $pngs[0].Name
    last_frame        = $pngs[-1].Name
}
$metrics | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $metricsPath -Encoding UTF8
Write-Output "=== UE 5.8 Coliseum Matched Capture COMPLETE ==="
Get-Content -LiteralPath $metricsPath
