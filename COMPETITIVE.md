# Why Aether sells (research-backed)

Sources: Unreal forums/UEFN wait-time threads, [cra.mr “Unreal isn’t ready for AI”](https://cra.mr/unreal-engine-isnt-ready-for-ai/), Bevy 2025 pro-dev Reddit, Bevy editor vision docs, Godot/Unity agent MCP threads, Unity-MCP benchmarks, BuildPixel DDC notes, UE 5.8 MCP crash reports.

## What buyers hate today

| Engine | Agent / DX pain |
|--------|-----------------|
| **Unreal** | 30–300 GB install/DDC; 10–38 min cold shaders; editor MCP can **crash on bad args**; ~1k APIs with weak LLM priors; no browser/headless agent loop |
| **Unity** | Domain reload 30–45 s disconnects MCP; per-action schemas ~5× tokens / +40% wall time; official Unity MCP deprecated → CLI flux |
| **Godot** | UIDs/signals/editor ops; Godot 3 vs 4 knowledge drift; headless often **exit 0 on failure**; needs MCP/Xvfb add-ons |
| **Bevy** | No first-party editor; Rust compile tax; thin asset pipeline; web/mobile gaps; community MCP only |

## Aether wedge (what we sell)

1. **Zero install** — open a URL; `window.aether.call` — no editor, no MCP sidecar, no Live Coding, no DDC.
2. **LLM-native tools** — compact schemas at `/agent/tools.json`; slim `/agent/manifest.json` (names only).
3. **Sub-ms observe** — structured JSON (`observe` / `compact`) beats screenshots and editor IPC.
4. **Deterministic control** — `sim_pause` / `sim_step` for agent self-verification.
5. **Invalid tools don’t kill the host** — structured errors (UE MCP’s failure mode inverted).
6. **Closed-loop verify** — `undo_checkpoint` / `undo`, `world_hash` (no pixels), optional `capture_frame`, `inject_key` / `inject_look` playtest.
7. **Honest scope** — we win agent loop speed; triangle→heightfield raster is Recast-*class*, not Detour-complete; no Lumen/Nanite claim.

## Claims that survive scrutiny

- Faster **agent tool-loop** than Unreal/Unity/Bevy editor bridges (`benchmark` measures full `call()`, p50/p99).
- Lower **time-to-first-mutation** than any install-heavy engine (&lt;1 min to editable world).
- Prefer `observe({ compact: true, limit: 16 })` over vision tokens.

## Claims that will get you sued by Twitter

- “Better photoreal than Unreal”
- “Production multiplayer ready”
- “Full Recast / Lumen”
- “Agents fully automate world building with no human playtest”
- “Raw ECS throughput beats Bevy”

## Product metric (must stay true)

| Metric | Target |
|--------|--------|
| Cold start to running world | &lt; 1 min, no 50 GB install |
| observe / ping p50 via `call()` | ≤ 0.5 ms / ≤ 0.2 ms |
| Crowd fill 5k instances | ≤ 8 ms |
| Bad tool args | never crash host |
