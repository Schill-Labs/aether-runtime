# Twenty editor tasks, scripted run (release build, offscreen 1280x720, median of 5 runs in one process)

`scripted ms` is machine time to carry the task out through editor commands, check it and draw one frame. It is not human time, which is unknown: nobody was timed.

| # | task | Studio | scripted ms | manual steps | limits |
|---|---|---|---|---|---|
| 1 | Create a new empty level | yes | 75 | Ctrl+N (twice if there are unsaved changes). |  |
| 2 | Place 50 props with grid snapping | yes | 78.7 | +Cube; Ctrl+P, duplicate, count=49; Ctrl+P, arrange_grid, columns=10 spacing=2. |  |
| 3 | Transform a multi-selection | yes | 1.4 | Drag a box or Ctrl+click rows; W, E or R and drag a handle; or type in Details. |  |
| 4 | Group and reparent objects | partial | 76.6 | Select, Ctrl+G; Ctrl+P, set_parent, parent=<id>. | no drag and drop in the outliner; attach goes through the palette |
| 5 | Box-select objects | yes | 79 | Drag from empty space in the viewport; Shift adds. |  |
| 6 | Edit a material and see it live | partial | 29.9 | Select; edit the material rows in Details. | fields and palette only; no node graph editing through commands |
| 7 | Import a textured glTF | yes | 801.7 | Content, Project..., Import..., or drop the file on the window. |  |
| 8 | Import an FBX | partial | 124.4 | As task 7. | ASCII FBX only; binary FBX needs Blender installed |
| 9 | Import PNG and HDR/EXR, assign as texture and environment | yes | 596 | Import; drag the texture onto an object; drag the sky into the viewport. |  |
| 10 | Place an imported asset where wanted | yes | 130.5 | Drag the tile into the viewport. |  |
| 11 | Lay out lights | partial | 78.4 | +Light or Ctrl+P spawn; set intensity and colour in Details. | no light gizmos or shapes in the viewport |
| 12 | Set up a camera shot | partial | 1 | Fly with the right button and WASD; Ctrl+P, camera_from_view. | no timeline, no camera preview window |
| 13 | Sculpt and paint terrain | no | not run |  | terrain belongs to the world stream; the Studio tool still draws stand-in cubes |
| 14 | Scatter foliage | partial | 81.3 | Select a prop; Ctrl+P, scatter, count=200 radius=30. | scatters copies on a flat disc; no brush, no terrain conforming |
| 15 | Undo twenty steps | yes | 1.9 | Ctrl+Z twenty times. |  |
| 16 | Save and reopen without loss | yes | 859.3 | Ctrl+S inside the project folder; Open. |  |
| 17 | Play in the editor | partial | 95.5 | Play. | the older play preview, not the shipped runtime |
| 18 | Stop and get the scene back | yes | 6.2 | Stop or Escape. |  |
| 19 | Find an asset by name | yes | 104.9 | Click Search in the content browser and type. |  |
| 20 | Duplicate a prefab and override one instance | yes | 1.5 | Make Prefab; Ctrl+P, prefab_spawn, name=<name>; edit one in Details; prefab_revert. |  |
