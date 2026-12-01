param(
    [Parameter(Mandatory)][string]$UERoot,
    [Parameter(Mandatory)][string]$ProjectDir
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$root = [IO.Path]::GetFullPath($ProjectDir).Replace('\','/')
$tag = 'motion'
$editor = Join-Path $UERoot 'Engine/Binaries/Win64/UnrealEditor-Cmd.exe'
if (!(Test-Path -LiteralPath "$root/Logs/viewport-scene.json")) {
    throw 'Prepare and assemble the Sponza project before running.'
}
$log = "$root/Logs/$tag-game.log"
if (Test-Path -LiteralPath $log) { throw "$tag output exists." }
$scalability = @('ViewDistance','AntiAliasing','Shadow','GlobalIllumination','Reflection',
    'PostProcess','Texture','Effects','Foliage','Shading','Landscape') |
    ForEach-Object { 'sg.' + $_ + 'Quality 2' }
$commands = $scalability + @('r.Nanite 0','r.ScreenPercentage 100','r.SecondaryScreenPercentage.GameViewport 100',
    'r.DynamicRes.OperationMode 0','r.TemporalAA.Upsampling 0','r.AntiAliasingMethod 2','r.VSync 0','t.MaxFPS 0')
$launchArgs = @("$root/AetherStudio.uproject", '/Game/Sponza/Traversal', '-game',
    '-D3D12','-sm6','-RenderOffscreen','-windowed','-ForceRes',
    '-Unattended','-NoSplash','-NoSound','-NoSourceControl','-NoP4','-NoCrashDialog',
    '-notexturestreaming','-DDC=StudioDDC','-Benchmark','-UseFixedTimeStep','-FPS=60','-seconds=3',
    "-abslog=$log")
$launchArgs += @('-ResX=640','-ResY=360','-DUMPMOVIE')
$launchArgs += ('-ExecCmds=' + ($commands -join ','))
$cmdline = ($launchArgs | ForEach-Object { if ($_ -match '\s') { '"' + $_ + '"' } else { $_ } }) -join ' '
$p = Start-Process -FilePath $editor -ArgumentList $cmdline -WindowStyle Hidden -PassThru
[void]$p.Handle
Write-Output "Unreal Sponza $tag PID=$($p.Id)"
if (!$p.WaitForExit(180000)) { Stop-Process -Id $p.Id -Force; throw "Unreal $tag timed out." }
if ($p.ExitCode) { throw "Unreal $tag exit $($p.ExitCode). See $log" }
@{mode=$tag; arguments=$launchArgs; exitCode=0} | ConvertTo-Json -Depth 3 |
    Set-Content -LiteralPath "$root/Logs/$tag-process.json" -Encoding UTF8
Write-Output "Unreal Sponza $tag exited 0."
