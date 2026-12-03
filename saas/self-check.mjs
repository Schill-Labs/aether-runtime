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

  // Landing serves + billing CTAs + product links
  const land = await fetch(`${BASE}/`)
  assert.equal(land.status, 200)
  const html = await land.text()
  assert.ok(html.includes('Aether'))
  assert.ok(html.includes('Subscribe'))
  assert.ok(html.includes('Manage billing'))
  assert.ok(html.includes('Workspace'))
  assert.ok(html.includes('aria-disabled'))
  assert.ok(html.includes('href="/docs"'))
  assert.ok(html.includes('href="/pricing"'))

  const docs = await fetch(`${BASE}/docs`)
  assert.equal(docs.status, 200)
  assert.ok((await docs.text()).includes('Getting started'))
  const toolsDoc = await fetch(`${BASE}/docs/tools`)
  assert.equal(toolsDoc.status, 200)
  assert.ok((await toolsDoc.text()).includes('tools.json'))
  const keysDoc = await fetch(`${BASE}/docs/api-keys`)
  assert.equal(keysDoc.status, 200)
  assert.ok((await keysDoc.text()).includes('Authorization: Bearer'))
  const pricing = await fetch(`${BASE}/pricing`)
  assert.equal(pricing.status, 200)
  const pricingHtml = await pricing.text()
  assert.ok(pricingHtml.includes('Starter'))
  assert.ok(pricingHtml.includes('Indie Pro'))
  assert.ok(pricingHtml.includes('Studio'))
  assert.ok(pricingHtml.includes('Enterprise'))
  assert.ok(pricingHtml.includes('0% royalty'))
  assert.ok(pricingHtml.includes('BYOK'))

  // --- Proprietary License Lease mint / verify / tamper / expiry checks ---
  const tiersRes = await fetch(`${BASE}/api/license/tiers`)
  assert.equal(tiersRes.status, 200)
  const tiersBody = await tiersRes.json()
  assert.equal(tiersBody.royalty_percent, 0)
  assert.equal(tiersBody.tiers.length, 4)

  const leaseDenied = await fetch(`${BASE}/api/license/lease`, { method: 'POST' })
  assert.equal(leaseDenied.status, 401)

  // Portal without key → 401
  const portalDenied = await fetch(`${BASE}/api/portal`, { method: 'POST' })
  assert.equal(portalDenied.status, 401)

  // Re-subscribe after cancel so portal + license lease can run (mock)
  const checkout2 = await fetch(`${BASE}/api/checkout`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ tier: 'indie_pro', email: 'indie@aether.local' }),
  })
  const co2 = await checkout2.json()
  const key2 = new URL(co2.url).searchParams.get('key')
  assert.ok(key2?.startsWith('aeth_'))

  // Mint machine-bound Indie Pro offline lease
  const leaseRes = await fetch(`${BASE}/api/license/lease`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${key2}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ machine_id: 'a1b2c3d4e5f60708', ttl_days: 30 }),
  })
  assert.equal(leaseRes.status, 200)
  const leaseBody = await leaseRes.json()
  assert.equal(leaseBody.ok, true)
  assert.equal(leaseBody.tier, 'indie_pro')
  assert.equal(leaseBody.royalty_percent, 0)
  assert.equal(leaseBody.features.watermark_free_shipping, true)
  assert.equal(leaseBody.features.encrypted_apak, false)
  assert.ok(leaseBody.token.startsWith('aeth_lic_v1.'))
  const tokenParts = leaseBody.token.split('.')
  assert.equal(tokenParts.length, 3)
  assert.equal(tokenParts[2].length, 64)

  // Verify valid lease (matching machine_id)
  const verifyOk = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: leaseBody.token, machine_id: 'a1b2c3d4e5f60708' }),
  })
  assert.equal(verifyOk.status, 200)
  const verifyOkBody = await verifyOk.json()
  assert.equal(verifyOkBody.valid, true)
  assert.equal(verifyOkBody.tier, 'indie_pro')
  assert.equal(verifyOkBody.lease.machine_id, 'a1b2c3d4e5f60708')

  // Reject mismatched machine_id
  const verifyBadMachine = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: leaseBody.token, machine_id: 'ffffffffffffffff' }),
  })
  assert.equal(verifyBadMachine.status, 400)
  const badMachineBody = await verifyBadMachine.json()
  assert.equal(badMachineBody.valid, false)

  // Reject tampered payload (escalate tier to enterprise without re-signing)
  const tamperedPayloadObj = { ...leaseBody.lease, tier: 'enterprise' }
  const tamperedPayloadB64 = Buffer.from(JSON.stringify(tamperedPayloadObj), 'utf8').toString('base64url')
  const tamperedPayloadToken = `${tokenParts[0]}.${tamperedPayloadB64}.${tokenParts[2]}`
  const verifyTamperPayload = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: tamperedPayloadToken }),
  })
  assert.equal(verifyTamperPayload.status, 400)
  assert.equal((await verifyTamperPayload.json()).valid, false)

  // Reject tampered signature
  const flippedHex = tokenParts[2].endsWith('0') ? `${tokenParts[2].slice(0, 63)}1` : `${tokenParts[2].slice(0, 63)}0`
  const tamperedSigToken = `${tokenParts[0]}.${tokenParts[1]}.${flippedHex}`
  const verifyTamperSig = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: tamperedSigToken }),
  })
  assert.equal(verifyTamperSig.status, 400)
  assert.equal((await verifyTamperSig.json()).valid, false)

  // Reject expired token past 14-day offline grace window
  const pastGraceUnix = leaseBody.lease.expires_at_unix + 14 * 86_400 + 5
  const verifyExpired = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: leaseBody.token, now_unix: pastGraceUnix }),
  })
  assert.equal(verifyExpired.status, 400)
  assert.equal((await verifyExpired.json()).valid, false)

  // Studio tier checkout → Studio lease has console C-ABI & encrypted .apak enabled
  const checkoutStudio = await fetch(`${BASE}/api/checkout`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ tier: 'studio', email: 'studio@aether.local' }),
  })
  const coStudio = await checkoutStudio.json()
  const keyStudio = new URL(coStudio.url).searchParams.get('key')
  const studioLeaseRes = await fetch(`${BASE}/api/license/lease`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyStudio}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ seats: 5 }),
  })
  assert.equal(studioLeaseRes.status, 200)
  const studioLease = await studioLeaseRes.json()
  assert.equal(studioLease.tier, 'studio')
  assert.equal(studioLease.features.encrypted_apak, true)
  assert.equal(studioLease.features.console_c_abi_targets, true)

  const portal = await fetch(`${BASE}/api/portal`, {
    method: 'POST',
    headers: { Authorization: `Bearer ${key2}` },
  })
  assert.equal(portal.status, 200)
  const portalBody = await portal.json()
  assert.ok(portalBody.mock)
  assert.ok(String(portalBody.url).includes('portal=mock'))

  // --- AE-61: first-session onboarding (same entitled key) ---
  const deniedOnboard = await fetch(`${BASE}/api/onboarding`, { method: 'POST' })
  assert.equal(deniedOnboard.status, 401)

  const onboard = await fetch(`${BASE}/api/onboarding`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${key2}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ name: 'neon-lab' }),
  })
  assert.equal(onboard.status, 200)
  const ob = await onboard.json()
  assert.equal(ob.workspaceName, 'neon-lab')
  assert.ok(ob.workspaceId?.startsWith('ws_'))
  assert.ok(ob.bootSnippet.includes('boot_playable'))
  assert.ok(ob.bootSnippet.includes('run_plan'))
  assert.equal(ob.toolsUrl, '/agent/tools.json')
  assert.ok(ob.firstPlayableUrl.includes('first=1'))

  // Idempotent: same workspace id
  const onboard2 = await fetch(`${BASE}/api/onboarding`, {
    headers: { Authorization: `Bearer ${key2}` },
  })
  assert.equal(onboard2.status, 200)
  const ob2 = await onboard2.json()
  assert.equal(ob2.workspaceId, ob.workspaceId)

  const onboardPage = await fetch(`${BASE}/onboarding`)
  assert.equal(onboardPage.status, 200)
  assert.ok((await onboardPage.text()).includes('Name your workspace'))

  console.log('saas self-check: ok')
  kill()
  process.exit(0)
} catch (err) {
  console.error('saas self-check: FAIL', err)
  kill()
  process.exit(1)
}
