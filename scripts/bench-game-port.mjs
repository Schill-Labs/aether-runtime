#!/usr/bin/env node
/** Thin wrapper: native GamePort bench JSON. */
import { spawnSync } from 'node:child_process'

const r = spawnSync('cargo', ['bench-game-port'], {
  encoding: 'utf8',
  shell: false,
})
if (r.stdout) process.stdout.write(r.stdout)
if (r.stderr) process.stderr.write(r.stderr)
process.exit(r.status ?? 1)
