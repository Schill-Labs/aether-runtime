#!/usr/bin/env node
/**
 * Assert-based self-check for SaaS gate + Ed25519 aeth_lic_v2 licensing (no Stripe env → mock).
 * Run: node saas/self-check.mjs
 */
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { createPublicKey, verify } from 'node:crypto'
import { readFile, rm } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'
import { fileURLToPath } from 'node:url'
import { canonicalUpdateManifestMessage, mintLicenseLease } from './entitlements.mjs'

// The self-check exercises mock Stripe + the dev signing seed, so it opts in to dev mode for itself
// (and for the server it spawns). CI does not need to set AETHER_SAAS_DEV_MODE.
process.env.AETHER_SAAS_DEV_MODE = '1'

const ROOT = dirname(fileURLToPath(import.meta.url))
const PORT = 18787
const STORE = join(ROOT, '.data', 'self-check-entitlements.json')
const BASE = `http://127.0.0.1:${PORT}`

await rm(STORE, { force: true })

const child = spawn(process.execPath, [join(ROOT, 'server.mjs')], {
  env: {
    ...process.env,
    PORT: String(PORT),
    AETHER_SAAS_DEV_MODE: '1',
    AETHER_LICENSE_PRIVATE_KEY: '',
    AETHER_ENTITLEMENTS_PATH: STORE,
    // Force mock: strip Stripe secrets if present
    STRIPE_SECRET_KEY: '',
    STRIPE_WEBHOOK_SECRET: '',
    STRIPE_PRICE_ID: '',
    STRIPE_PRICE_ID_INDIE_PRO: '',
    STRIPE_PRICE_ID_STUDIO: '',
    STRIPE_PRICE_ID_ENTERPRISE: '',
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

// Spawn a second server with dev mode OFF (given extra env) and return { code, output } or the live child.
function spawnSecure(port, extraEnv) {
  const env = {
    ...process.env,
    PORT: String(port),
    AETHER_ENTITLEMENTS_PATH: join(ROOT, '.data', `self-check-secure-${port}.json`),
    AETHER_SAAS_DEV_MODE: '',
    AETHER_LICENSE_PRIVATE_KEY: '',
    STRIPE_SECRET_KEY: '',
    STRIPE_WEBHOOK_SECRET: '',
    STRIPE_PRICE_ID: '',
    STRIPE_PRICE_ID_INDIE_PRO: '',
    STRIPE_PRICE_ID_STUDIO: '',
    STRIPE_PRICE_ID_ENTERPRISE: '',
    ...extraEnv,
  }
  const c = spawn(process.execPath, [join(ROOT, 'server.mjs')], { env, stdio: ['ignore', 'pipe', 'pipe'] })
  let out = ''
  c.stdout.on('data', (d) => (out += d.toString()))
  c.stderr.on('data', (d) => (out += d.toString()))
  return { c, out: () => out }
}

async function expectStartupRefusal(port, extraEnv, mustMention) {
  const { c, out } = spawnSecure(port, extraEnv)
  const code = await new Promise((resolve) => {
    const t = setTimeout(() => {
      c.kill('SIGTERM')
      resolve('timeout')
    }, 8000)
    c.on('exit', (cd) => {
      clearTimeout(t)
      resolve(cd)
    })
  })
  assert.equal(code, 1, `server must exit 1 without dev mode (got ${code}): ${out()}`)
  assert.ok(out().includes(mustMention), `startup error must mention ${mustMention}: ${out()}`)
}

try {
  // --- Dev mode OFF: missing secrets are startup errors, never silent fallbacks ---
  await expectStartupRefusal(18788, {}, 'AETHER_LICENSE_PRIVATE_KEY')
  await expectStartupRefusal(
    18789,
    { AETHER_LICENSE_PRIVATE_KEY: '11'.repeat(32) },
    'STRIPE_WEBHOOK_SECRET',
  )
  {
    // Fully configured secure server: webhooks without a valid signature are refused, mock ids are dead.
    const { c, out } = spawnSecure(18790, {
      AETHER_LICENSE_PRIVATE_KEY: '11'.repeat(32),
      STRIPE_SECRET_KEY: 'sk_test_selfcheck_not_real',
      STRIPE_PRICE_ID: 'price_selfcheck',
      STRIPE_WEBHOOK_SECRET: 'whsec_selfcheck',
    })
    try {
      let up = false
      for (let i = 0; i < 60 && !up; i++) {
        try {
          up = (await fetch('http://127.0.0.1:18790/health')).ok
        } catch {
          await sleep(50)
        }
      }
      assert.ok(up, `secure server did not boot: ${out()}`)
      assert.equal(out().includes('WARNING'), false, 'no dev-mode warning when dev mode is off')
      const unsigned = await fetch('http://127.0.0.1:18790/api/webhook', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ type: 'checkout.session.completed', data: { object: { id: 'cs_x', customer: 'cus_x' } } }),
      })
      assert.equal(unsigned.status, 400, 'unsigned webhook must be refused when a secret is set')
      const mockClaim = await fetch('http://127.0.0.1:18790/api/session/claim', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ session_id: 'cs_mock_attack' }),
      })
      assert.notEqual(mockClaim.status, 200, 'cs_mock_ session ids must not provision outside dev mode')
      const upd = await fetch('http://127.0.0.1:18790/api/updater/manifest')
      assert.equal(upd.status, 503, 'updater manifest needs real hashes outside dev mode')
    } finally {
      c.kill('SIGTERM')
    }
  }
  {
    // Library-level: signing and unsigned webhooks refuse with dev mode off.
    process.env.AETHER_SAAS_DEV_MODE = ''
    const prevKey = process.env.AETHER_LICENSE_PRIVATE_KEY
    const prevWh = process.env.STRIPE_WEBHOOK_SECRET
    delete process.env.AETHER_LICENSE_PRIVATE_KEY
    delete process.env.STRIPE_WEBHOOK_SECRET
    const { getLicenseKeyPair } = await import('./entitlements.mjs')
    const { constructEvent } = await import('./stripe.mjs')
    assert.throws(() => getLicenseKeyPair(), /AETHER_LICENSE_PRIVATE_KEY/)
    assert.throws(
      () => mintLicenseLease({ customerId: 'cus_x', licenseId: 'lic_x', tier: 'indie_pro' }),
      /AETHER_LICENSE_PRIVATE_KEY/,
    )
    assert.throws(
      () => constructEvent(Buffer.from('{"type":"x","data":{}}'), undefined),
      /unsigned webhook/,
    )
    process.env.AETHER_SAAS_DEV_MODE = '1'
    assert.ok(getLicenseKeyPair().publicKeyHex.length === 64, 'dev mode may use the dev seed')
    if (prevKey !== undefined) process.env.AETHER_LICENSE_PRIVATE_KEY = prevKey
    if (prevWh !== undefined) process.env.STRIPE_WEBHOOK_SECRET = prevWh
  }

  const health = await waitHealth()
  assert.equal(boot.includes('WARNING: AETHER_SAAS_DEV_MODE=1'), true, 'loud dev-mode warning at startup')
  assert.equal(health.ok, true)
  assert.equal(health.mock, true)

  // Unentitled agent path denied
  const denied = await fetch(`${BASE}/agent/tools.json`)
  assert.equal(denied.status, 401)
  const deniedBody = await denied.json()
  assert.equal(deniedBody.error, 'subscription_required')

  // Public key endpoint
  const pubRes = await fetch(`${BASE}/api/license/public-key`)
  assert.equal(pubRes.status, 200)
  const pubBody = await pubRes.json()
  assert.equal(pubBody.ok, true)
  assert.equal(pubBody.algorithm, 'ed25519')
  assert.equal(pubBody.prefix, 'aeth_lic_v2')
  assert.equal(pubBody.public_key_hex.length, 64)
  const pubKeyObj = createPublicKey(pubBody.public_key_pem)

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

  // Webhook cancels → 401 again (and preserves plan when items/metadata omitted)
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

  // Webhook checkout.session.completed multi-tier propagation (studio)
  const whStudio = await fetch(`${BASE}/api/webhook`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      type: 'checkout.session.completed',
      data: {
        object: {
          id: 'cs_test_studio_01',
          customer: 'cus_selfcheck_studio_01',
          subscription: 'sub_selfcheck_studio_01',
          customer_details: { email: 'studio-wh@aether.local' },
          metadata: { tier: 'studio' },
        },
      },
    }),
  })
  assert.equal(whStudio.status, 200)
  const storeAfterWh = JSON.parse(await readFile(STORE, 'utf8'))
  assert.equal(storeAfterWh.byCustomer.cus_selfcheck_studio_01.plan, 'studio')

  // Session claim propagates tier (mock studio checkout -> claim returns tier: 'studio')
  const claimSourceCo = await fetch(`${BASE}/api/checkout`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ tier: 'studio', email: 'claim@aether.local' }),
  })
  assert.equal(claimSourceCo.status, 200)
  const claimSourceBody = await claimSourceCo.json()
  assert.equal(claimSourceBody.tier, 'studio')
  const claimRes = await fetch(`${BASE}/api/session/claim`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ session_id: claimSourceBody.id }),
  })
  assert.equal(claimRes.status, 200)
  const claimBody = await claimRes.json()
  assert.equal(claimBody.status, 'active')
  assert.equal(claimBody.tier, 'studio')
  assert.ok(claimBody.apiKey?.startsWith('aeth_'))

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
  assert.ok(pricingHtml.includes('aeth_lic_v2'))

  // --- Proprietary Ed25519 License Lease mint / verify / refresh / revoke / tamper / expiry ---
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
  assert.ok(leaseBody.token.startsWith('aeth_lic_v2.'))
  assert.equal(leaseBody.lease.version, 2)
  assert.ok(leaseBody.lease.license_id.startsWith('lic_'))
  assert.ok(Array.isArray(leaseBody.lease.features))
  assert.ok(leaseBody.lease.features.includes('watermark_free_shipping'))
  const tokenParts = leaseBody.token.split('.')
  assert.equal(tokenParts.length, 3)
  assert.ok(!tokenParts[2].includes('='))
  const sigBytes = Buffer.from(tokenParts[2], 'base64url')
  assert.equal(sigBytes.length, 64)

  // Independent Ed25519 signature verification using /api/license/public-key
  assert.equal(
    verify(null, Buffer.from(`${tokenParts[0]}.${tokenParts[1]}`, 'utf8'), pubKeyObj, sigBytes),
    true,
  )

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

  // Reject aeth_lic_v1 prefix
  const verifyV1 = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      token: `aeth_lic_v1.${tokenParts[1]}.${'0'.repeat(64)}`,
    }),
  })
  assert.equal(verifyV1.status, 400)
  const verifyV1Body = await verifyV1.json()
  assert.equal(verifyV1Body.valid, false)
  assert.ok(verifyV1Body.error.includes('aeth_lic_v1'))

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

  // Reject tampered Ed25519 signature (flip a byte while keeping 64-byte base64url decode)
  const flippedBytes = Buffer.from(sigBytes)
  flippedBytes[0] ^= 0xff
  const tamperedSigToken = `${tokenParts[0]}.${tokenParts[1]}.${flippedBytes.toString('base64url')}`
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

  // Refresh lease endpoint
  const refreshDenied = await fetch(`${BASE}/api/license/refresh`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: '{}',
  })
  assert.equal(refreshDenied.status, 401)

  const refreshOk = await fetch(`${BASE}/api/license/refresh`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${key2}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ machine_id: 'a1b2c3d4e5f60708' }),
  })
  assert.equal(refreshOk.status, 200)
  const refreshBody = await refreshOk.json()
  assert.equal(refreshBody.ok, true)
  assert.ok(refreshBody.token.startsWith('aeth_lic_v2.'))
  assert.notEqual(refreshBody.lease.license_id, leaseBody.lease.license_id)

  // Revoke lease endpoint + revocations list + rejected verify/refresh after revoke
  const revokeDenied = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ license_id: leaseBody.lease.license_id }),
  })
  assert.equal(revokeDenied.status, 401)

  const revokeOk = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${key2}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ license_id: leaseBody.lease.license_id, reason: 'device lost' }),
  })
  assert.equal(revokeOk.status, 200)
  const revokeBody = await revokeOk.json()
  assert.equal(revokeBody.ok, true)
  assert.equal(revokeBody.license_id, leaseBody.lease.license_id)

  const revListRes = await fetch(`${BASE}/api/license/revocations`)
  assert.equal(revListRes.status, 200)
  const revListBody = await revListRes.json()
  assert.ok(revListBody.revoked_ids.includes(leaseBody.lease.license_id))

  const verifyRevoked = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: leaseBody.token, machine_id: 'a1b2c3d4e5f60708' }),
  })
  assert.equal(verifyRevoked.status, 400)
  const verifyRevokedBody = await verifyRevoked.json()
  assert.equal(verifyRevokedBody.valid, false)
  assert.ok(verifyRevokedBody.error.includes('revoked'))

  const refreshRevokedToken = await fetch(`${BASE}/api/license/refresh`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: leaseBody.token, machine_id: 'a1b2c3d4e5f60708' }),
  })
  assert.equal(refreshRevokedToken.status, 401)

  // Signed updater manifest endpoint
  const manifestRes = await fetch(`${BASE}/api/updater/manifest?channel=stable&platform=windows-x64`)
  assert.equal(manifestRes.status, 200)
  const manifestBody = await manifestRes.json()
  assert.equal(manifestBody.signature_alg, 'ed25519')
  assert.equal(manifestBody.public_key_hex, pubBody.public_key_hex)
  assert.equal(manifestBody.channel, 'stable')
  assert.equal(manifestBody.platform, 'windows-x64')
  assert.equal(
    verify(
      null,
      Buffer.from(canonicalUpdateManifestMessage(manifestBody), 'utf8'),
      pubKeyObj,
      Buffer.from(manifestBody.signature, 'base64url'),
    ),
    true,
  )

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

  // Cross-customer revocation security regressions (Customer A cannot revoke Customer B or arbitrary/forged tokens)
  const coAttacker = await (
    await fetch(`${BASE}/api/checkout`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ tier: 'indie_pro', email: 'attacker-a@aether.local' }),
    })
  ).json()
  const keyCustomerA = new URL(coAttacker.url).searchParams.get('key')
  const entCustomerA = await (
    await fetch(`${BASE}/api/entitlement`, {
      headers: { Authorization: `Bearer ${keyCustomerA}` },
    })
  ).json()

  const coVictim = await (
    await fetch(`${BASE}/api/checkout`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ tier: 'studio', email: 'victim-b@aether.local' }),
    })
  ).json()
  const keyCustomerB = new URL(coVictim.url).searchParams.get('key')
  const entCustomerB = await (
    await fetch(`${BASE}/api/entitlement`, {
      headers: { Authorization: `Bearer ${keyCustomerB}` },
    })
  ).json()
  assert.notEqual(entCustomerA.customerId, entCustomerB.customerId)

  const victimLeaseRes = await fetch(`${BASE}/api/license/lease`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerB}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ seats: 5 }),
  })
  assert.equal(victimLeaseRes.status, 200)
  const victimLeaseBody = await victimLeaseRes.json()
  const victimLicenseId = victimLeaseBody.lease.license_id

  // (a) Customer A attempts revoke by Customer B's license_id -> 403
  const crossRevById = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerA}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ license_id: victimLicenseId }),
  })
  assert.equal(crossRevById.status, 403)
  assert.equal((await crossRevById.json()).error, 'forbidden')

  // (b) Customer A attempts revoke with forged unsigned token claiming Customer A owns Customer B's license_id -> 400
  const forgedPayloadB64 = Buffer.from(
    JSON.stringify({
      version: 2,
      license_id: victimLicenseId,
      customer_id: entCustomerA.customerId,
      tier: 'studio',
      issued_at_unix: victimLeaseBody.lease.issued_at_unix,
      expires_at_unix: victimLeaseBody.lease.expires_at_unix,
    }),
    'utf8',
  ).toString('base64url')
  const forgedShortSigToken = `aeth_lic_v2.${forgedPayloadB64}.AAAA`
  const crossRevForgedShort = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerA}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ token: forgedShortSigToken, reason: 'cross-customer attack' }),
  })
  assert.equal(crossRevForgedShort.status, 400)
  const forgedShortBody = await crossRevForgedShort.json()
  assert.equal(forgedShortBody.ok, false)
  assert.equal(forgedShortBody.error, 'invalid_license_token')

  const forgedZeroSigToken = `aeth_lic_v2.${forgedPayloadB64}.${Buffer.alloc(64).toString('base64url')}`
  const crossRevForgedZero = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerA}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ token: forgedZeroSigToken }),
  })
  assert.equal(crossRevForgedZero.status, 400)
  assert.equal((await crossRevForgedZero.json()).error, 'invalid_license_token')

  // Customer B's genuine token must still verify as valid
  const victimStillValid = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: victimLeaseBody.token }),
  })
  assert.equal(victimStillValid.status, 200)
  assert.equal((await victimStillValid.json()).valid, true)

  // (c) Non-admin Customer A attempts revoke on nonexistent license_id -> 403
  const revNonexistent = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerA}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ license_id: 'lic_nonexistent_12345' }),
  })
  assert.equal(revNonexistent.status, 403)
  const revNonexistentBody = await revNonexistent.json()
  assert.equal(revNonexistentBody.ok, false)
  assert.equal(revNonexistentBody.error, 'forbidden')

  // (d) Customer A attempts revoke using Customer B's genuine signed token -> 403
  const crossRevGenuineTok = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerA}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ token: victimLeaseBody.token }),
  })
  assert.equal(crossRevGenuineTok.status, 403)
  assert.equal((await crossRevGenuineTok.json()).error, 'forbidden')

  // (e) Mismatched body.license_id and body.token.license_id -> 400
  const revMismatch = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerB}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ license_id: 'lic_other_999', token: victimLeaseBody.token }),
  })
  assert.equal(revMismatch.status, 400)
  assert.equal((await revMismatch.json()).error, 'license_id_mismatch')

  // (f) Owner Customer B can revoke their own authentic expired token via token
  const expiredOwned = mintLicenseLease({
    customerId: entCustomerB.customerId,
    email: 'victim-b@aether.local',
    tier: 'studio',
    ttlDays: 1,
    offlineGraceDays: 0,
    nowUnix: 1_700_000_000,
  })
  const revExpiredOwner = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerB}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ token: expiredOwned.token, reason: 'expired cleanup' }),
  })
  assert.equal(revExpiredOwner.status, 200)
  assert.equal((await revExpiredOwner.json()).ok, true)

  // (g) Owner Customer B can revoke their active lease via genuine token
  const revOwnerTok = await fetch(`${BASE}/api/license/revoke`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${keyCustomerB}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({ token: victimLeaseBody.token, reason: 'owner rotated key' }),
  })
  assert.equal(revOwnerTok.status, 200)
  assert.equal((await revOwnerTok.json()).license_id, victimLicenseId)
  const victimAfterOwnerRev = await fetch(`${BASE}/api/license/verify`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ token: victimLeaseBody.token }),
  })
  assert.equal(victimAfterOwnerRev.status, 400)
  assert.equal((await victimAfterOwnerRev.json()).valid, false)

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
