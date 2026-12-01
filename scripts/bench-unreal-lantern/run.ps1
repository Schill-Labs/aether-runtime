[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Prepare','Render','Measure')][string]$Phase,
    [Parameter(Mandatory)][string]$UERoot,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [string]$DdcDirectory,
    [string]$Python = 'python',
    [string]$Node = 'node',
    [string]$ThreeRoot,
    [string]$AetherLinear,
    [ValidateRange(10,120)][int]$ViewportSeconds = 14,
    [switch]$ViewportOnly
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$source = $PSScriptRoot
$repo = Split-Path (Split-Path $source -Parent) -Parent
$out = [IO.Path]::GetFullPath($OutputDirectory).Replace('\','/')
$ref = "$out/reference"
$live = "$out/realtime"
$viewportReceipt = "$live/Logs/viewport-profiles.json"
$editor = Join-Path $UERoot 'Engine/Binaries/Win64/UnrealEditor-Cmd.exe'
$insights = Join-Path $UERoot 'Engine/Binaries/Win64/UnrealInsights.exe'

function Invoke-Tool([string]$Exe, [string[]]$Arguments, [int]$Timeout = 900, [switch]$PreQuoted) {
    $quoted = if ($PreQuoted) { $Arguments -join ' ' }
              else { ($Arguments | ForEach-Object { '"' + $_ + '"' }) -join ' ' }
    $process = Start-Process -FilePath $Exe -ArgumentList $quoted -WindowStyle Hidden -PassThru
    if (-not $process.WaitForExit(1000 * $Timeout)) {
        Stop-Process -Id $process.Id -Force
        throw "$Exe timed out after $Timeout seconds."
    }
    if ($process.ExitCode -ne 0) {
        throw "$Exe returned exit code $($process.ExitCode). See the job log in $out."
    }
}

$unrealFlags = @(
    '-Unattended','-NoSplash','-NoSound','-NoSourceControl','-NoP4','-NoCrashDialog','-DDC=StudioDDC'
)
$gpuFlags = $unrealFlags + @(
    '/Game/Studio/LanternStudio','-game','-D3D12','-sm6','-RenderOffscreen',
    '-windowed','-ForceRes','-notexturestreaming','-trace=gpu,frame,bookmark'
)
function New-Project([string]$Project) {
    New-Item -ItemType Directory -Force -Path "$Project/Config","$Project/Logs","$Project/Images" | Out-Null
    Copy-Item -LiteralPath "$source/AetherStudio.uproject" -Destination $Project
    Copy-Item -LiteralPath "$source/DefaultEngine.ini" -Destination "$Project/Config"
    @"

[StudioDDC]
Root=(Type=KeyLength, Length=120, Inner=AsyncPut)
AsyncPut=(Type=AsyncPut, Inner=Local)
Local=(Type=FileSystem, ReadOnly=false, Clean=false, Flush=false, Path="$ddc")
"@ | Add-Content -LiteralPath "$Project/Config/DefaultEngine.ini" -Encoding Ascii
}
function Edit-Project([string]$Project, [string]$Script) {
    Invoke-Tool $editor (@("$Project/AetherStudio.uproject",'-run=pythonscript',"-script=$source/$Script.py",'-NullRHI',
        "-abslog=$Project/Logs/$Script.log") + $unrealFlags)
}
function Invoke-Python([string]$Script, [string[]]$Arguments) {
    & $Python "$source/$Script.py" @Arguments
    if ($LASTEXITCODE) { throw "$Script failed." }
}

if ($Phase -eq 'Prepare') {
    if (Test-Path -LiteralPath $out) { throw "Prepare needs a new output directory. $out already exists." }
    if (!$DdcDirectory) { $DdcDirectory = "$out/DDC" }
    if (!$ThreeRoot) { $ThreeRoot = "$repo/node_modules/three" }
    $ddc = [IO.Path]::GetFullPath($DdcDirectory).Replace('\','/')
    New-Project $ref
    New-Item -ItemType Directory -Force -Path "$ref/Input",$ddc | Out-Null
    Copy-Item -LiteralPath "$source/contract.json" -Destination "$ref/Input"
    $assets = "$repo/public/scenes/photoreal-studio"
    foreach ($name in @('Lantern.glb','studio_small_08_2k.hdr')) {
        Copy-Item -LiteralPath "$assets/$name" -Destination "$ref/Input"
    }
    & $Node "$source/verify_hdri_basis.mjs" "$ref/Input/studio_small_08_2k.hdr" "$ref/Logs/hdri-direction-probe.json" $ThreeRoot
    if ($LASTEXITCODE) { throw 'HDRI basis probe failed.' }
    Edit-Project $ref 'import_assets'
    Edit-Project $ref 'assemble_scene'
    New-Project $live
    Copy-Item -LiteralPath "$ref/Content" -Destination $live -Recurse
    Edit-Project $live 'assemble_viewport'
    return
}

if ($Phase -eq 'Render') {
    if (!(Test-Path -LiteralPath "$live/Logs/viewport-scene.json") -or
        (!$ViewportOnly -and !(Test-Path -LiteralPath "$ref/Logs/hdri-direction-probe.json"))) {
        throw 'Run Prepare first.'
    }
    $imageRoots = @("$live/Images")
    if (!$ViewportOnly) { $imageRoots += "$ref/Images" }
    if (Get-ChildItem -LiteralPath $imageRoots -File -Recurse) {
        throw 'Output already contains captures. Prepare another output directory.'
    }
    if (!$ViewportOnly) {
        foreach ($preset in @('Lumen','PathReference','PathConverged')) {
            $launchArgs = @("$ref/AetherStudio.uproject","-LevelSequence=/Game/Studio/LanternShot.LanternShot",
                "-MoviePipelineConfig=/Game/Studio/$preset.$preset",'-ResX=1280','-ResY=720',
                "-tracefile=$ref/Logs/$preset-gpu.utrace","-abslog=$ref/Logs/$preset-gpu.log") + $gpuFlags
            Write-Output "Rendering $preset"
            $elapsed = Measure-Command { Invoke-Tool $editor $launchArgs }
            @{preset=$preset; wallSeconds=$elapsed.TotalSeconds; exitCode=0; arguments=$launchArgs} |
                ConvertTo-Json -Depth 4 | Set-Content -LiteralPath "$ref/Logs/$preset-receipt.json" -Encoding UTF8
        }
    }
    Copy-Item -LiteralPath "$source/viewport-profiles.json" -Destination $viewportReceipt
    $viewports = Get-Content -LiteralPath $viewportReceipt -Raw | ConvertFrom-Json
    foreach ($view in $viewports.PSObject.Properties) {
        $tag = $view.Name
        $width, $height = $view.Value
        $screenshotRoot = "$live/Saved/Screenshots"
        $before = @(Get-ChildItem -LiteralPath $screenshotRoot -Filter '*.png' -File -Recurse -ErrorAction SilentlyContinue |
            Select-Object -ExpandProperty FullName)
        $commands = 'r.ScreenPercentage 100,r.SecondaryScreenPercentage.GameViewport 100,r.DynamicRes.OperationMode 0,r.TemporalAA.Upsampling 0,r.AntiAliasingMethod 2,r.VSync 0,t.MaxFPS 0,Shot'
        $launchArgs = @("$live/AetherStudio.uproject","-ResX=$width","-ResY=$height",
            "-seconds=$ViewportSeconds","-tracefile=$live/Logs/$tag-game.utrace",
            "-abslog=$live/Logs/$tag-game.log","-ExecCmds=$commands") + $gpuFlags
        Invoke-Tool $editor $launchArgs
        $new = @(Get-ChildItem -LiteralPath $screenshotRoot -Filter '*.png' -File -Recurse |
            Where-Object { $before -notcontains $_.FullName })
        if ($new.Count -ne 1) { throw "Expected one $tag screenshot in $screenshotRoot." }
        Copy-Item -LiteralPath $new[0].FullName -Destination "$live/Images/$tag.png"
    }
    return
}

New-Item -ItemType Directory -Force -Path "$live/Logs/insights" | Out-Null
$tags = if (Test-Path -LiteralPath $viewportReceipt) {
    (Get-Content -LiteralPath $viewportReceipt -Raw | ConvertFrom-Json).PSObject.Properties.Name
} else { @('720p','4k') }
foreach ($tag in $tags) {
    $csv = "$live/Logs/insights/$tag-graphics.csv"
    $response = "$live/Logs/insights/$tag-export.rsp"
    "TimingInsights.ExportTimingEvents ""$csv"" -columns=ThreadId,TimerId,TimerName,StartTime,EndTime,Duration,Depth -threads=GPU0-Graphics0 -timers=*" |
        Set-Content -LiteralPath $response -Encoding Ascii
    $trace = "$live/Logs/$tag-game.utrace"
    $log = "$live/Logs/insights/$tag-insights.log"
    Invoke-Tool $insights @("-OpenTraceFile=""$trace""","-ExecOnAnalysisCompleteCmd=""@=$response""",
        "-ABSLOG=""$log""",'-AutoQuit','-NoUI','-Unattended') 60 -PreQuoted
}
Invoke-Python 'inspect_viewport' @($live)
if ($ViewportOnly) { return }
Invoke-Python 'inspect_render' @($ref)
Invoke-Python 'measure_convergence' @($ref)
if ($AetherLinear) {
    Invoke-Python 'render_common_display' @($ref, $AetherLinear)
    Invoke-Python 'score_studio' @($ref, $AetherLinear)
}
