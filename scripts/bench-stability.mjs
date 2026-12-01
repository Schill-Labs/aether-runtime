/**
 * CI wrapper: native Tool-Loop Lockstep Soak (crash-free + world_hash agree).
 * Runs `cargo bench-stability` and re-emits JSON. Exit 1 on fail.
 */
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

function firstJsonObject(text) {
  const start = text.indexOf('{')
  if (start < 0) return null
  let depth = 0
  for (let i = start; i < text.length; i++) {
    const c = text[i]
    if (c === '{') depth++
    else if (c === '}') {
      depth--
      if (depth === 0) return text.slice(start, i + 1)
    }
  }
  return null
}


const r = spawnSync('cargo', ['bench-stability'], {
  encoding: 'utf8',
  cwd: root,
})

const out = r.stdout || ''
const jsonText = firstJsonObject(out)
if (!jsonText) {
  console.error(r.stderr || out || 'no JSON from bench')
  process.exit(1)
}

let parsed
try {
  parsed = JSON.parse(jsonText)
} catch (e) {
  console.error('failed to parse bench JSON', e)
  console.error(out)
  console.error(r.stderr || '')
  process.exit(1)
}

console.log(JSON.stringify(parsed, null, 2))
if (!parsed.pass) process.exit(1)

const idx = parsed.ci_soak?.stability_index ?? 0
const unreal = parsed.baselines?.agent_stability_soak?.unreal ?? 0.35
if (!(idx > unreal)) {
  console.error(`ZERO-LOSE fail: stability_index ${idx} must beat Unreal ${unreal}`)
  process.exit(1)
}
