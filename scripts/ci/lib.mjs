/**
 * Shared helpers for the CI gate scripts.
 *
 * Every gate writes `evidence/ci/<gate>.json` (schema `aether.ci.gate.v1`):
 *   { schema, gate, ok, platform, started, seconds, failing: [{item, code?, detail?, metrics?}], notes: [] }
 * `failing` is empty exactly when `ok` is true. Agents read this file instead of scrolling logs.
 */
import { spawnSync } from 'node:child_process'
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

export const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..')
export const exe = process.platform === 'win32' ? '.exe' : ''
export const SCHEMA = 'aether.ci.gate.v1'

export function parseFlags(argv, valueFlags = []) {
  const flags = {}
  const rest = []
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i]
    if (a === '--') {
      rest.push(...argv.slice(i + 1))
      break
    }
    if (a.startsWith('--')) {
      if (valueFlags.includes(a)) flags[a.slice(2)] = argv[++i]
      else flags[a.slice(2)] = true
    } else rest.push(a)
  }
  return { flags, rest }
}

/** Run a command, return { status, stdout, stderr, ms }. Never throws on non-zero exit. */
export function run(cmd, args, opts = {}) {
  const t0 = Date.now()
  const r = spawnSync(cmd, args, {
    encoding: 'utf8',
    cwd: opts.cwd ?? root,
    env: { ...process.env, ...(opts.env ?? {}) },
    maxBuffer: 256 * 1024 * 1024,
    shell: false,
  })
  return {
    status: r.status ?? (r.error ? 127 : 1),
    stdout: r.stdout ?? '',
    stderr: (r.stderr ?? '') + (r.error ? String(r.error) : ''),
    ms: Date.now() - t0,
  }
}

export function writeSummary(gate, ok, failing, notes = [], started = Date.now()) {
  const doc = {
    schema: SCHEMA,
    gate,
    ok,
    platform: process.platform,
    started: new Date(started).toISOString(),
    seconds: Math.round((Date.now() - started) / 100) / 10,
    failing,
    notes,
  }
  const dir = join(root, 'evidence', 'ci')
  mkdirSync(dir, { recursive: true })
  const path = join(dir, `${gate}.json`)
  writeFileSync(path, JSON.stringify(doc, null, 2) + '\n')
  console.log(`[${gate}] ${ok ? 'OK' : 'FAILED'}: ${failing.length} failing item(s); summary at evidence/ci/${gate}.json`)
  for (const f of failing.slice(0, 20)) console.log(`  - ${f.item}${f.code ? ` [${f.code}]` : ''}${f.detail ? `: ${f.detail}` : ''}`)
  return doc
}

export function lastJson(text) {
  const start = text.indexOf('{')
  const end = text.lastIndexOf('}')
  if (start < 0 || end < start) return null
  try {
    return JSON.parse(text.slice(start, end + 1))
  } catch {
    return null
  }
}

/** Pull failing items out of cargo output (test failures, clippy/rustc diagnostics, panics). */
export function parseCargoFailures(text) {
  const out = []
  const seen = new Set()
  const add = (f) => {
    const k = `${f.item}|${f.code ?? ''}`
    if (!seen.has(k)) {
      seen.add(k)
      out.push(f)
    }
  }
  const lines = text.split(/\r?\n/)
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i]
    let m = /^test (\S+) \.\.\. FAILED$/.exec(l)
    if (m) add({ item: m[1], code: 'test-failed' })
    m = /^(error|warning)(?:\[([A-Za-z0-9_]+)\])?: (.+)$/.exec(l)
    if (m && !/^(aborting due to|could not compile|build failed|\d+ warnings? emitted)/.test(m[3]) && !/^test failed/.test(m[3])) {
      let where = ''
      for (let j = i + 1; j < Math.min(i + 6, lines.length); j++) {
        const w = /^\s*--> (.+)$/.exec(lines[j])
        if (w) {
          where = w[1]
          break
        }
      }
      if (m[1] === 'error' || where) add({ item: where || m[3], code: m[2] ?? (m[1] === 'warning' ? 'lint-as-error' : 'error'), detail: m[3] })
    }
    m = /^error: could not compile `([^`]+)`/.exec(l)
    if (m) add({ item: m[1], code: 'compile-failed', detail: l })
    m = /^error: test failed, to rerun pass `([^`]+)`/.exec(l)
    if (m) add({ item: m[1], code: 'test-binary-failed' })
  }
  return out
}

export function tail(text, n = 40) {
  return text.split(/\r?\n/).slice(-n).join('\n')
}
