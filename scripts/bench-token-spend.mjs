/**
 * schema_tokens bench — playable one-shot vs literature multi-step loops.
 * Same payloads as src/engine/perf/tokenSpend.ts (JSON chars/4).
 */
import { measureTokenSpend } from '../src/engine/perf/tokenSpend.ts'

const row = measureTokenSpend()
const pass = row.margin >= 2 && row.aether <= Math.min(row.unity, row.unreal, row.bevy, row.godot)
const out = {
  axis: 'schema_tokens',
  wins_at: 'agent_token_spend',
  ...row,
  beats_all: pass,
  pass,
  note: 'boot_playable one-shot vs Unity/UE/Bevy/Godot multi-step loops (literature/est, same estimator)',
}
console.log(JSON.stringify(out, null, 2))
if (!pass) process.exit(1)
