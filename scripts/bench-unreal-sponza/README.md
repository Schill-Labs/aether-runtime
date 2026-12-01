# Sponza traversal scene fixture

This fixture imports the authored Khronos Sponza scene into an isolated Unreal project. It verifies shared source inputs and creates a standalone motion validation. The retained renderers differ in lighting and effects. For comparison eligibility use the [strict render preflight](../bench-render-match/README.md).

Use Unreal 5.8.4, Python 3.12 with NumPy, and an Aether browser build with `scenes/sponza.json`, `scenes/sponza/Sponza.gltf` and its `khronos-sponza-assets.json` manifest. Supply a new output directory outside the source tree and a dedicated derived data cache.

~~~powershell
$UE = 'path to installed UE_5.8'
$Web = 'path to built Aether Sponza preview'
$Project = 'path to new isolated evidence project'
$Source = (Resolve-Path scripts/bench-unreal-sponza).Path
$Lantern = (Resolve-Path scripts/bench-unreal-lantern).Path
New-Item -ItemType Directory "$Project/Config","$Project/Logs","$Project/Images","$Project/DDC" | Out-Null
Copy-Item "$Lantern/AetherStudio.uproject" "$Project/AetherStudio.uproject"
Copy-Item "$Lantern/DefaultEngine.ini" "$Project/Config/DefaultEngine.ini"
@"

[StudioDDC]
Root=(Type=KeyLength, Length=120, Inner=AsyncPut)
AsyncPut=(Type=AsyncPut, Inner=Local)
Local=(Type=FileSystem, ReadOnly=false, Clean=false, Flush=false, Path="$Project/DDC")
"@ | Add-Content "$Project/Config/DefaultEngine.ini" -Encoding Ascii
py -3 "$Source/prepare.py" $Web $Project
if ($LASTEXITCODE) { throw 'Sponza input verification failed' }
$Editor = "$UE/Engine/Binaries/Win64/UnrealEditor-Cmd.exe"
foreach ($script in 'import_primitives','assemble') {
    $args = @("$Project/AetherStudio.uproject",'-run=pythonscript',"-script=$Source/$script.py",
              '-NullRHI','-Unattended','-NoSplash','-NoSourceControl','-DDC=StudioDDC',
              "-abslog=$Project/Logs/$script.log")
    $quoted = ($args | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $job = Start-Process $Editor -ArgumentList $quoted -PassThru -WindowStyle Hidden
    [void]$job.Handle
    $job.WaitForExit()
    if ($job.ExitCode) { throw "Unreal $script failed" }
}
& "$Source/run_unreal.ps1" -UERoot $UE -ProjectDir $Project
~~~

The classic mesh import checks 103 primitives, 262,267 LOD0 triangles, 69 texture assets, 25 materials and world bounds in matched axes. The assembly creates 150 keys per transform channel with 30 initial held ticks and 120 interpolated samples at 60 Hz. The authored projection is 65° vertical at 16:9. The 640×360 diagnostic sequence appears under `Saved/Screenshots`. The sequence validates motion with GPU rendering. Use live per-tick matrices for strict validation before measuring.

Keep generated Unreal content, images, traces and DDC outside source control.
