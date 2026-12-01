# Intent Weave (agent-first temporal present)

**Not** DLSS, FSR Frame Generation, or XeSS. Those estimate motion (optical flow / ML) between rendered frames and typically add ~1 display frame of latency.

## Invention

Agents and sim already know transform + camera deltas. **Intent Weave** latches an authoritative framebuffer at `latch_hz`, then synthesizes *present* frames at `present_hz` by warping that latch with an **authored intent field** (sparse UV deltas). Sim cadence stays authoritative â€” presents never mutate `world_hash`.

| Piece | Detail |
|-------|--------|
| Latch | Last authoritative RGBA (often half-res) |
| Intent | Sparse `IntentSample { u,v,du,dv }` + camera drift |
| Present | Back-project UV by phase `t`, bilinear sample, upsample |
| Agent | `set_weave` / `weave_stats` tools |

## Timing scope

The benchmark measures the CPU time to warp and upsample a latched framebuffer. The legacy field `add_latency_ms` contains mean CPU synthesis time, and `present_fps` contains its reciprocal in frames per second. Input-to-display latency requires a separate measurement. Vendor frame generation and Unreal comparisons need matched game captures and presentation measurements.

## Benches

```bash
cargo bench -p aether-render --bench intent_weave
cargo bench -p aether-render --bench intent_weave -- --json
npm run bench:weave
```

The primary workload synthesizes 1280×720 from a 640×360 latch. The JSON includes the local CPU throughput and targets. The release benchmark requires at most 14 ms per synthesized frame and at least 120 synthesized frames per second.

## Licenses

`rayon` + std + existing workspace crates (`wgpu` unused by weave path). MIT OR Apache-2.0.
