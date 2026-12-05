# Aether Studio and Unreal Editor 5.8.4, scripted task times

Machine milliseconds, not human time; nobody was timed in either editor, so how long a person takes is **unknown** for both.
Same machine for both. Both warm and in-process: each side is timed inside an already running program with the files in the OS cache. Process start is not included.
Aether: release test binary, offscreen with frames drawn, median of 5 runs in one process. Unreal: UnrealEditor-Cmd python commandlet with -nullrhi, median of 3 runs.
The two columns are not like for like: Unreal ran headless with no frame drawn (`-nullrhi`), Aether draws frames and checks the result, and some tasks differ in scope (last column).
This table does **not** show that Aether is faster on each task.

| # | task | Aether ms | Unreal ms | why unknown / scope |
|---|---|---|---|---|
| 1 | Create a new empty level | 75.0 | 49.3 |  |
| 2 | Place 50 props with grid snapping | 78.7 | 11.5 |  |
| 3 | Transform a multi-selection | 1.4 | 0.7 | Unreal selection reads back empty headless; actors transformed directly. |
| 4 | Group and reparent objects | 76.6 | 1.1 |  |
| 5 | Box-select objects | 79.0 | unknown | box selection needs a drawn viewport |
| 6 | Edit a material and see it live | 29.9 | 1.5 |  |
| 7 | Import a textured glTF | 801.7 | 324.4 | Unreal: import only. Aether: import, place and draw a frame. |
| 8 | Import an FBX | 124.4 | unknown | nothing imported from quad.fbx Unreal rejected the minimal ASCII test FBX; Aether read it. |
| 9 | Import PNG and HDR/EXR, assign as texture and environment | 596.0 | 29.9 | Unreal: import PNG and HDR only. Aether: import, assign texture and sky, draw two frames. |
| 10 | Place an imported asset where wanted | 130.5 | 231.4 | Both import a file then place it (Aether a grid, Unreal the lantern). |
| 11 | Lay out lights | 78.4 | 2.6 |  |
| 12 | Set up a camera shot | 1.0 | 0.5 |  |
| 13 | Sculpt and paint terrain | not possible | unknown | landscape sculpting has no scripted equivalent used here |
| 14 | Scatter foliage | 81.3 | unknown | the foliage brush is interactive |
| 15 | Undo twenty steps | 1.9 | unknown | editor undo was not driven from the commandlet |
| 16 | Save and reopen without loss | 859.3 | 162.6 | Aether also opens a second Studio to reopen in. |
| 17 | Play in the editor | 95.5 | unknown | play in editor needs the interactive editor |
| 18 | Stop and get the scene back | 6.2 | unknown | play in editor needs the interactive editor |
| 19 | Find an asset by name | 104.9 | 3.8 | Unreal: registry search only. Aether: imports two files, then searches. |
| 20 | Duplicate a prefab and override one instance | 1.5 | unknown | prefab overrides map to Blueprint editing, not attempted |
