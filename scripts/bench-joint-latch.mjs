#!/usr/bin/env node
/** JointLatch native bench wrapper. */
import { spawnSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const r = spawnSync(
  'cargo',
  ['bench', '-p', 'aether-agent', '--bench', 'joint_latch', '--', '--nocapture'],
  { cwd: root, encoding: 'utf8', env: process.env },
)
if (r.stdout) process.stdout.write(r.stdout)
if (r.stderr) process.stderr.write(r.stderr)
process.exit(r.status ?? 1)
