import { readFileSync, writeFileSync, mkdirSync } from 'node:fs'

mkdirSync('public/agent', { recursive: true })
const src = readFileSync('src/engine/agent/tools.ts', 'utf8')
const body = src
  .replace(/export const AGENT_TOOLS = /, 'const AGENT_TOOLS = ')
  .replace(/ as const\s*$/m, '')
  .replace(/export type[\s\S]*/m, '')
  .replace(/: 'function' as const/g, ": 'function'")

const fn = new Function(`${body}\nreturn AGENT_TOOLS`)
const tools = fn()

// Compact JSON for agent fetch (pretty wastes ~40%).
writeFileSync('public/agent/tools.json', JSON.stringify(tools))
writeFileSync(
  'public/agent/manifest.json',
  JSON.stringify({
    name: 'aether',
    version: '0.1.0',
    protocol: 'aether.agent.v1',
    designed_for: 'coding_agents_and_llm_tool_callers',
    entry: {
      browser: 'window.aether.call(tool, args)',
      postMessage: { type: 'aether.agent.call', tool: 'observe', args: {} },
      toolsUrl: '/agent/tools.json',
      agentsMd: '/AGENTS.md',
    },
    // Slim: names only — full schemas at toolsUrl (avoid 2× schema tax).
    capabilities: tools.map((t) => t.function.name),
    tool_count: tools.length,
  }),
)
console.log(`emitted ${tools.length} tools (compact + slim manifest)`)
