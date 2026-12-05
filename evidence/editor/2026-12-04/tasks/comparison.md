# Aether Studio and Unreal Editor 5.8, scripted task times

Machine milliseconds, not human time; nobody was timed in either editor, so how long a person takes is **unknown** for both.
The two columns are not like for like: Unreal ran headless with no frame drawn (`-nullrhi`), Aether draws frames and checks the result, and some tasks differ in scope (last column).
This table does **not** show that Aether is faster on each task.

| # | task | Aether ms | Unreal ms | why unknown / scope |
|---|---|---|---|---|
| 1 | Create a new empty level | 73.3 | 49.3 |  |
| 2 | Place 50 props with grid snapping | 73.8 | 11.5 |  |
| 3 | Transform a multi-selection | 1.1 | 0.7 | Unreal selection reads back empty headless; actors transformed directly. |
| 4 | Group and reparent objects | 69.6 | 1.1 |  |
| 5 | Box-select objects | 69.0 | unknown | box selection needs a drawn viewport |
| 6 | Edit a material and see it live | 32.2 | 1.5 |  |
| 7 | Import a textured glTF | 745.8 | 324.4 | Unreal: import only. Aether: import, place and draw a frame. |
| 8 | Import an FBX | 105.3 | unknown | nothing imported from quad.fbx Unreal rejected the minimal ASCII test FBX; Aether read it. |
| 9 | Import PNG and HDR/EXR, assign as texture and environment | 530.0 | 29.9 | Unreal: import PNG and HDR only. Aether: import, assign texture and sky, draw two frames. |
| 10 | Place an imported asset where wanted | 121.6 | 231.4 | Both import a file then place it (Aether a grid, Unreal the lantern). |
| 11 | Lay out lights | 68.2 | 2.6 |  |
| 12 | Set up a camera shot | 0.9 | 0.5 |  |
| 13 | Sculpt and paint terrain | not possible | unknown | landscape sculpting has no scripted equivalent used here |
| 14 | Scatter foliage | 69.6 | unknown | the foliage brush is interactive |
| 15 | Undo twenty steps | 1.6 | unknown | editor undo was not driven from the commandlet |
| 16 | Save and reopen without loss | 822.2 | 162.6 | Aether also opens a second Studio to reopen in. |
| 17 | Play in the editor | 91.8 | unknown | play in editor needs the interactive editor |
| 18 | Stop and get the scene back | 6.0 | unknown | play in editor needs the interactive editor |
| 19 | Find an asset by name | 63.8 | 3.8 | Unreal: registry search only. Aether: imports two files, then searches. |
| 20 | Duplicate a prefab and override one instance | 1.4 | unknown | prefab overrides map to Blueprint editing, not attempted |
