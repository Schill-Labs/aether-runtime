/**
 * defineEval-style cases for agent full-game build.
 * Runnable via: npm run eval:game-build
 * (Agent SDK defineEval can wrap these fixtures later — no GPL deps.)
 */
import { readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const fixturesDir = join(root, 'evals/fixtures')

export function loadFixture(name) {
  return JSON.parse(readFileSync(join(fixturesDir, name), 'utf8'))
}

export const cases = [
  {
    id: 'orb-rush-full-game',
    fixture: 'orb-rush-full-game.json',
    tags: ['hard-gate', 'full-game', 'playable'],
  },
  {
    id: 'nav-physics-playable',
    fixture: 'nav-physics-playable.json',
    tags: ['enrichment', 'nav', 'physics', 'game-build'],
  },
  {
    id: 'neon-arena-playable',
    fixture: 'neon-arena-playable.json',
    tags: ['smoke', 'game-build', 'playable'],
  },
  {
    id: 'compose-yard-playable',
    fixture: 'compose-yard-playable.json',
    tags: ['game-build', 'compose'],
  },
  {
    id: 'aaa-slice-ship',
    fixture: 'aaa-slice-ship.json',
    tags: ['aaa-slice', 'ship', 'playable', 'publish'],
  },
]

export function defineEvalShape() {
  return {
    name: 'agent-game-build',
    protocol: 'aether.agent.v1',
    toolsUrl: '/agent/tools.json',
    loop: 'goal → plan/run_plan → check_goal hard-gate (+ nav/physics enrichment + aaa-slice ship_playable) → recordings',
    cases: cases.map((c) => ({
      ...c,
      ...loadFixture(c.fixture),
    })),
  }
}
