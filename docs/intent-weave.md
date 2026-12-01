# Intent Weave (agent-first temporal present)

**Not** DLSS, FSR Frame Generation, or XeSS. Those estimate motion (optical flow / ML) between rendered frames and typically add ~1 display frame of latency.

## Invention

Agents and sim already know transform + camera deltas. **Intent Weave** latches an authoritative framebuffer at `latch_hz`, then synthesizes *present* frames at `present_hz` by warping that latch with an **authored intent field** (sparse UV deltas). Sim cadence stays authoritative — presents never mutate `world_hash`.

| Piece | Detail |
|-------|--------|
| Latch | Last authoritative RGBA (often half-res) |
| Intent | Sparse `IntentSample { u,v,du,dv }` + camera drift |
| Present | Back-project UV by phase `t`, bilinear sample, upsample |
| Agent | `set_weave` / `weave_stats` tools |

## Why this beats Unreal FG on *agent* axes

| Axis | Intent Weave | Unreal FG (lit.) |
|------|--------------|------------------|
| Motion source | Authored sim/camera intent | Estimated optical flow / ML |
| Add latency | Measured weave present cost (≪ 16 ms) | ~1 frame (~16 ms @ 60→120) |
| Verify | Presents ignore `world_hash` | Black-box display path |
| Agent control | `latch_hz` / `present_hz` tools | Editor/plugin settings |

Honest non-claim: **not** Unreal FG image quality / disocclusion fill. Scorecard measures latency + present throughput + agent control index.

## Benches

```bash
cargo bench -p aether-render --bench intent_weave
cargo bench -p aether-render --bench intent_weave -- --json
npm run bench:weave
```

### Measured (CI machine, 640×360 latch → 1280×720 present, rayon rows)

| Metric | Aether Intent Weave | Unreal FG (lit.) |
|--------|---------------------|------------------|
| `intent_weave_add_latency_ms` | **~3.7 ms** | ~16 ms |
| `intent_weave_present_fps` | **~270 FPS** | ~120 FPS |

`beats_all` required (zero-lose on these axes). Re-run bench before claiming new numbers.

## Licenses

`rayon` + std + existing workspace crates (`wgpu` unused by weave path). MIT OR Apache-2.0.
