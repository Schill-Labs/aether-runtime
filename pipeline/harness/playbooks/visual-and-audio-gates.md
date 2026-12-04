# Visual & Audio Quality Gates Playbook

## 1. Visual Quality Gates (`aether-harness screenshot` & `filmstrip`)
- Every milestone requires a real DX12/Vulkan GPU capture (`aether-harness screenshot`) and a multi-frame `contact_sheet.png` (`aether-harness filmstrip`).
- `quality.gates_pass` must be `true` (rejects all-black frames, clipped exposure, flat/broken shaders, or NaN pixels).
- Run `aether-harness playtest-critic --vlm` (uses local Ollama `qwen2.5vl:7b` with automatic 16 GB VRAM handoff) to catch HUD overlap, floating props, and unreadable silhouettes before handing a build to a human.
- Validate every exported `.glb` with `gltf_validator.exe` (0 errors) and pack textures into Aether ORM (`R=AO, G=Roughness, B=Metallic`).

## 2. Audio Comfort & `-20 LUFS` Gates (`aether-harness audio-proof`)
- Every playable build must pass `aether-harness audio-proof`: valid 48 kHz stereo 16-bit PCM RIFF/WAV, non-silent RMS, and true peak `< 0.0 dBFS` (zero digital clipping).
- Cook all shipping `.wav`/`.flac`/`.ogg`/`.opus` clips through `aether-cook.exe` (normalizes to `-20 LUFS` integrated loudness inside `.apak`).
- Never leave unverified silence on primary player verbs (footsteps, jump, interact, reward).
