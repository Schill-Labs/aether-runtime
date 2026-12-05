# Quest, flag and Director evidence

Headless, engine core only. No renderer, physics, navigation or AI was involved: player positions,
gameplay events and sight blockers are simulated by the test. All content is the neutral example
data in `assets/quests/` and `assets/director/`.

Reproduce:

```
AETHER_EVIDENCE_DIR=evidence/quests/2026-12-04 cargo test --locked -p aether-core --test quest_scenario
```

## Five-step quest across processes (`scenario_five_step.json`)

- Steps completed in order: arrive, gather, build, hold, defend (two players and a late joiner).
- Saved twice (during `hold` and during `defend`) and resumed each time in a new OS process.
- The final state equals an uninterrupted run of the same script, ignoring version counters.
- 192 simulated seconds, 0.5 s steps. 8 agents spawned; 7 re-created at the second load.

## Simulated night (`night_tension.csv`, `night_decisions.json`)

- 2700 simulated seconds, 3 s tick, 900 tension samples, seed 4242.
- Samples by state: build-up 219, peak 161, relax 520. Tension ranged 0.5 to 9.0 (scale 0 to 10).
- 30 events started (10 skirmish, 5 tunnel, 15 ambient); all 30 ended `cleared` (an ambient
  event without agents counts as cleared when its time is up).
- 100 agents spawned, at most 8 alive at once. 200 player/spawn pairs were re-checked with a ray
  march that shares no code with the engine: 0 visible. Distance to a player at spawn: 30.0 m to
  53.6 m (tuning minimum 30 m).
- 896 control probes in the same scene were visible, so the blockers do not hide everything.

## Limits

- Kills in the night run are scripted by the test; no combat happens.
- "Out of sight" means the sampled points of a body are blocked from each player's eye in every
  direction. View direction, smoke, darkness and moving blockers are not considered.
- Not measured: CPU cost, memory, behaviour inside the live game loop, network traffic.
