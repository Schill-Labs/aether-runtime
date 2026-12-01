# Native Photoreal Studio floor

The native preview reads the same 80 m radius, 96-segment floor, color, roughness, and 256 × 256 baked ground visibility as the browser Studio. It verifies the visibility file against the scene manifest SHA-256. The floor uses one indexed draw and preserves the bake's world-space projection. Its dielectric diffuse term receives the visibility texture, and the rough HDR reflection retains its own response.

Run the feature check on MikeTest:

```powershell
cargo run --release --locked -p aether-host --example textured_studio -- dx12 evidence/floor/dx12 --floor
cargo run --release --locked -p aether-host --example textured_studio -- vulkan evidence/floor/vulkan --floor
```

The check verifies the authored receiver appears in the frame and shadowed pixels darken while unoccluded pixels retain their color. It saves the matched native inputs and screenshots in its output folder. The DX12 Studio window presented 120 frames with the lantern and floor as separate indexed draws. MikeTest evidence is under `evidence/aether-native-studio-floor`.

The floor bake represents fixed geometry in this scene. Dynamic indirect lighting is still required for a matched hardware Lumen comparison.
