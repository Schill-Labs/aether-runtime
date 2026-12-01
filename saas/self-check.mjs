#!/usr/bin/env node
/**
 * Assert-based self-check for SaaS gate (no Stripe env → mock).
 * Run: node saas/self-check.mjs
 */
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { setTimeout as sleep } from 'node:timers/promises'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { rm } from 'node:fs/promises'

const ROOT = dirname(fileURLToPath(import.meta.url))
const PORT = 18787
const STORE = join(ROOT, '.data', 'self-check-entitlements.json')
const BASE = `http://127.0.0.1:${PORT}`

await rm(STORE, { force: true })

const child = spawn(process.execPath, [join(ROOT, 'server.mjs')], {
  env: {
    ...process.env,
    PORT: String(PORT),
    AETHER_ENTITLEMENTS_PATH: STORE,
    // Force mock: strip Stripe secrets if present
    STRIPE_SECRET_KEY: '',
    STRIPE_WEBHOOK_SECRET: '',
    STRIPE_PRICE_ID: '',
  },
  stdio: ['ignore', 'pipe', 'pipe'],
})

let boot = ''
child.stdout.on('data', (d) => {
  boot += d.toString()
})
child.stderr.on('data', (d) => {
  boot += d.toString()
})

async function waitHealth() {
  for (let i = 0; i < 40; i++) {
    try {
      const res = await fetch(`${BASE}/health`)
      if (res.ok) return res.json()
    } catch {
      /* retry */
    }
    await sleep(50)
  }
  throw new Error(`server did not boot: ${boot}`)
}

function kill() {
  child.kill('SIGTERM')
}

try {
  const health = await waitHealth()
  assert.equal(health.ok, true)
  assert.equal(health.mock, true)

  // Unentitled agent path denied
  const denied = await fetch(`${BASE}/agent/tools.json`)
  assert.equal(denied.status, 401)
  const deniedBody = await denied.json()
  assert.equal(deniedBody.error, 'subscription_required')

  // Checkout mock → key
  const checkout = await fetch(`${BASE}/api/checkout`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{}',
  })
  assert.equal(checkout.status, 200)
  const co = await checkout.json()
  assert.ok(co.mock)
  assert.ok(co.url.includes('/success'))
  const key = new URL(co.url).searchParams.get('key')
  assert.ok(key?.startsWith('aeth_'))

  // Entitlement ok
  const ent = await fetch(`${BASE}/api/entitlement`, {
    headers: { Authorization: `Bearer ${key}` },
  })
  assert.equal(ent.status, 200)
  const entBody = await ent.json()
  assert.equal(entBody.entitled, true)
  assert.equal(entBody.status, 'active')

  // Webhook cancels → 401 again
  const wh = await fetch(`${BASE}/api/webhook`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      type: 'customer.subscription.deleted',
      data: {
        object: {
          id: entBody.customerId.replace('cus_', 'sub_'),
          customer: entBody.customerId,
          status: 'canceled',
        },
      },
    }),
  })
  assert.equal(wh.status, 200)

  const denied2 = await fetch(`${BASE}/api/entitlement`, {
    headers: { Authorization: `Bearer ${key}` },
  })
  assert.equal(denied2.status, 401)

  // Landing serves
  const land = await fetch(`${BASE}/`)
  assert.equal(land.status, 200)
  const html = await land.text()
  assert.ok(html.includes('Aether'))
  assert.ok(html.includes('Start subscription'))

  console.log('saas self-check: ok')
  kill()
  process.exit(0)
} catch (err) {
  console.error('saas self-check: FAIL', err)
  kill()
  process.exit(1)
}
