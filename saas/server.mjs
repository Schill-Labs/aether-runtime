#!/usr/bin/env node
/**
 * Aether SaaS gate — Stripe Checkout → entitlement → Bearer-gated runtime proxy & Ed25519 licensing.
 * Env: STRIPE_SECRET_KEY, STRIPE_WEBHOOK_SECRET,
 *      STRIPE_PRICE_ID_INDIE_PRO (fallback STRIPE_PRICE_ID),
 *      STRIPE_PRICE_ID_STUDIO, STRIPE_PRICE_ID_ENTERPRISE,
 *      STRIPE_PORTAL_RETURN_URL, AETHER_LICENSE_PRIVATE_KEY (required),
 *      AETHER_SAAS_DEV_MODE=1 (local development ONLY: mock Stripe, dev signing seed, unsigned webhooks)
 * Optional: PORT (8787), AETHER_RUNTIME_ORIGIN (http://127.0.0.1:3847), AETHER_ENTITLEMENTS_PATH
 */
import { createHash } from 'node:crypto'
import { createServer } from 'node:http'
import { readFile } from 'node:fs/promises'
import { join, dirname, extname } from 'node:path'
import { fileURLToPath } from 'node:url'
import {
  LICENSE_PREFIX,
  loadEntitlements,
  upsertEntitlement,
  lookupByApiKey,
  isEntitled,
  ensureWorkspace,
  PROPRIETARY_TIERS,
  normalizeTier,
  getTierSpec,
  getLicenseKeyPair,
  mintLicenseLease,
  verifyLicenseLease,
  verifyLicenseSignature,
  recordIssuedLease,
  getIssuedLeaseMeta,
  revokeLicense,
  listRevocations,
  signUpdateManifest,
} from './entitlements.mjs'
import {
  stripeConfig,
  stripeConfigProblems,
  tierForPriceId,
  createCheckoutSession,
  createPortalSession,
  retrieveCheckoutSession,
  constructEvent,
  mapSubStatus,
} from './stripe.mjs'
import { isDevMode, DEV_MODE_WARNING } from './devmode.mjs'
import { bootSnippet, firstPlayablePath, FIRST_PLAYABLE_GOAL } from './onboarding.mjs'

const ROOT = dirname(fileURLToPath(import.meta.url))
const PUBLIC = join(ROOT, 'public')
const PORT = Number(process.env.PORT || 8787)
const RUNTIME = (process.env.AETHER_RUNTIME_ORIGIN || 'http://127.0.0.1:3847').replace(/\/$/, '')
const TIER_ORDER = ['starter', 'indie_pro', 'studio', 'enterprise']

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.json': 'application/json',
}

function json(res, status, body) {
  const payload = JSON.stringify(body)
  res.writeHead(status, {
    'Content-Type': 'application/json',
    'Cache-Control': 'no-store',
  })
  res.end(payload)
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = []
    req.on('data', (c) => chunks.push(c))
    req.on('end', () => resolve(Buffer.concat(chunks)))
    req.on('error', reject)
  })
}

function bearer(req) {
  const h = req.headers.authorization || ''
  const m = /^Bearer\s+(.+)$/i.exec(h)
  if (m) return m[1].trim()
  const cookie = req.headers.cookie || ''
  const cm = /(?:^|;\s*)aether_key=([^;]+)/.exec(cookie)
  return cm ? decodeURIComponent(cm[1]) : null
}

async function requireEntitlement(req, res) {
  const key = bearer(req)
  const ent = await lookupByApiKey(key)
  if (!isEntitled(ent)) {
    json(res, 401, {
      error: 'subscription_required',
      message: 'Active Aether subscription required. Subscribe at / or pass Authorization: Bearer <api_key>.',
    })
    return null
  }
  return ent
}

async function serveStatic(res, name) {
  const path = join(PUBLIC, name)
  try {
    const buf = await readFile(path)
    res.writeHead(200, { 'Content-Type': MIME[extname(path)] || 'application/octet-stream' })
    res.end(buf)
  } catch {
    json(res, 404, { error: 'not_found' })
  }
}

/** Proxy entitled traffic to Vite preview / runtime */
async function proxyRuntime(req, res, pathWithQuery) {
  const ent = await requireEntitlement(req, res)
  if (!ent) return
  const target = `${RUNTIME}${pathWithQuery}`
  try {
    const headers = { ...req.headers, host: new URL(RUNTIME).host }
    delete headers['authorization']
    const upstream = await fetch(target, {
      method: req.method,
      headers,
      redirect: 'manual',
      duplex: req.method !== 'GET' && req.method !== 'HEAD' ? 'half' : undefined,
      body: req.method === 'GET' || req.method === 'HEAD' ? undefined : await readBody(req),
    })
    const outHeaders = {}
    upstream.headers.forEach((v, k) => {
      if (k === 'transfer-encoding' || k === 'connection') return
      outHeaders[k] = v
    })
    outHeaders['x-aether-tenant'] = ent.customerId
    res.writeHead(upstream.status, outHeaders)
    const buf = Buffer.from(await upstream.arrayBuffer())
    res.end(buf)
  } catch (err) {
    json(res, 502, {
      error: 'runtime_unreachable',
      message: `Could not reach runtime at ${RUNTIME}. Start Vite (npm run dev) or set AETHER_RUNTIME_ORIGIN.`,
      detail: String(err?.message || err),
    })
  }
}

function resolveSessionTier(session, fallback = 'indie_pro') {
  const metaTier = session?.metadata?.tier || session?.metadata?.plan
  if (metaTier) return normalizeTier(metaTier)
  const priceId = session?.line_items?.data?.[0]?.price?.id
  const mapped = tierForPriceId(priceId)
  if (mapped) return mapped
  return fallback
}

async function handleWebhook(req, res) {
  const raw = await readBody(req)
  let event
  try {
    event = constructEvent(raw, req.headers['stripe-signature'])
  } catch (err) {
    if (err?.code === 'webhook_not_configured') {
      return json(res, 503, { error: 'webhook_not_configured', message: String(err.message) })
    }
    return json(res, 400, { error: 'webhook_invalid', message: String(err.message || err) })
  }

  try {
    if (event.type === 'checkout.session.completed') {
      const session = event.data.object
      const customerId = String(session.customer || `cus_anon_${session.id}`)
      const tier = resolveSessionTier(session, 'indie_pro')
      await upsertEntitlement({
        customerId,
        subscriptionId: session.subscription ? String(session.subscription) : undefined,
        status: 'active',
        email: session.customer_details?.email || session.customer_email,
        plan: tier,
      })
    } else if (
      event.type === 'customer.subscription.updated' ||
      event.type === 'customer.subscription.deleted'
    ) {
      const sub = event.data.object
      const metaTier = sub.metadata?.tier || sub.metadata?.plan
      const priceId = sub.items?.data?.[0]?.price?.id
      const mappedTier = metaTier
        ? normalizeTier(metaTier)
        : tierForPriceId(priceId) || undefined
      await upsertEntitlement({
        customerId: String(sub.customer),
        subscriptionId: String(sub.id),
        status: mapSubStatus(sub.status),
        plan: mappedTier,
      })
    } else if (event.type === 'invoice.paid') {
      const inv = event.data.object
      if (inv.customer) {
        await upsertEntitlement({
          customerId: String(inv.customer),
          subscriptionId: inv.subscription ? String(inv.subscription) : undefined,
          status: 'active',
        })
      }
    } else if (event.type === 'invoice.payment_failed') {
      const inv = event.data.object
      if (inv.customer) {
        await upsertEntitlement({
          customerId: String(inv.customer),
          subscriptionId: inv.subscription ? String(inv.subscription) : undefined,
          status: 'past_due',
        })
      }
    }
  } catch (err) {
    return json(res, 500, { error: 'webhook_handler', message: String(err.message || err) })
  }
  json(res, 200, { received: true })
}

const server = createServer(async (req, res) => {
  const url = new URL(req.url || '/', `http://${req.headers.host || 'localhost'}`)
  const { pathname } = url

  try {
    if (req.method === 'GET' && (pathname === '/' || pathname === '/index.html')) {
      return serveStatic(res, 'landing.html')
    }
    if (req.method === 'GET' && pathname === '/success') {
      return serveStatic(res, 'success.html')
    }
    if (req.method === 'GET' && pathname === '/workspace') {
      return serveStatic(res, 'workspace.html')
    }
    if (req.method === 'GET' && pathname === '/onboarding') {
      return serveStatic(res, 'onboarding.html')
    }
    if (req.method === 'GET' && (pathname === '/docs' || pathname === '/docs/getting-started')) {
      return serveStatic(res, 'docs.html')
    }
    if (req.method === 'GET' && pathname === '/docs/tools') {
      return serveStatic(res, 'docs-tools.html')
    }
    if (req.method === 'GET' && pathname === '/docs/api-keys') {
      return serveStatic(res, 'docs-keys.html')
    }
    if (req.method === 'GET' && pathname === '/pricing') {
      return serveStatic(res, 'pricing.html')
    }
    if (req.method === 'GET' && pathname === '/health') {
      const cfg = stripeConfig()
      return json(res, 200, {
        ok: true,
        mock: cfg.mock,
        runtime: RUNTIME,
        protocol: 'aether.agent.v1',
      })
    }

    if (req.method === 'POST' && pathname === '/api/checkout') {
      const raw = await readBody(req)
      let body = {}
      try {
        body = raw.length ? JSON.parse(raw.toString('utf8')) : {}
      } catch {
        return json(res, 400, { error: 'invalid_json' })
      }
      const tier = normalizeTier(body.tier || body.plan || 'indie_pro')
      const origin = `${url.protocol}//${url.host}`
      const session = await createCheckoutSession({
        origin,
        customerEmail: body.email,
        tier,
      })
      // Mock path: provision immediately so success page can mint/show key without webhook delivery
      if (session.mock) {
        const customerId = `cus_mock_${session.id.slice(-10)}`
        const { apiKey } = await upsertEntitlement({
          customerId,
          subscriptionId: `sub_mock_${session.id.slice(-10)}`,
          status: 'active',
          email: body.email || 'mock@aether.local',
          plan: tier,
        })
        return json(res, 200, {
          url: `${session.url}&key=${encodeURIComponent(apiKey)}`,
          id: session.id,
          tier,
          mock: true,
        })
      }
      return json(res, 200, { url: session.url, id: session.id, tier })
    }

    if (req.method === 'POST' && pathname === '/api/webhook') {
      return handleWebhook(req, res)
    }

    if (req.method === 'POST' && pathname === '/api/portal') {
      const key = bearer(req)
      const ent = await lookupByApiKey(key)
      if (!ent?.customerId) {
        return json(res, 401, {
          error: 'subscription_required',
          message: 'Active key required to open Customer Portal. Subscribe first or paste your aeth_ key.',
        })
      }
      const origin = `${url.protocol}//${url.host}`
      const session = await createPortalSession({
        customerId: ent.customerId,
        returnUrl: `${origin}/`,
      })
      return json(res, 200, { url: session.url, mock: Boolean(session.mock) })
    }

    if (req.method === 'POST' && pathname === '/api/session/claim') {
      // Exchange Checkout session_id for API key (idempotent: returns existing entitlement, not raw key again)
      const raw = await readBody(req)
      let body = {}
      try {
        body = JSON.parse(raw.toString('utf8'))
      } catch {
        return json(res, 400, { error: 'invalid_json' })
      }
      if (!body.session_id) return json(res, 400, { error: 'session_id_required' })
      const session = await retrieveCheckoutSession(body.session_id)
      const tier = resolveSessionTier(session, 'indie_pro')
      const customerId = String(session.customer)
      const result = await upsertEntitlement({
        customerId,
        subscriptionId: session.subscription ? String(session.subscription) : undefined,
        status: 'active',
        email: session.customer_details?.email,
        plan: tier,
      })
      const resolvedTier = normalizeTier(result.entitlement.plan || tier)
      // Only return raw key when freshly minted; otherwise tell client to use existing key
      return json(res, 200, {
        customerId,
        status: result.entitlement.status,
        tier: resolvedTier,
        apiKey: result.apiKey,
        apiKeyPrefix: result.entitlement.apiKeyPrefix,
        mock: stripeConfig().mock,
      })
    }

    if (req.method === 'GET' && pathname === '/api/entitlement') {
      const ent = await requireEntitlement(req, res)
      if (!ent) return
      const tier = normalizeTier(ent.plan || 'indie_pro')
      const tierSpec = getTierSpec(tier)
      return json(res, 200, {
        customerId: ent.customerId,
        status: ent.status,
        plan: ent.plan,
        tier,
        royaltyPercent: tierSpec.royaltyPercent,
        features: tierSpec.features,
        apiKeyPrefix: ent.apiKeyPrefix,
        workspaceId: ent.workspaceId ?? null,
        workspaceName: ent.workspaceName ?? null,
        entitled: true,
      })
    }

    if (req.method === 'GET' && pathname === '/api/license/tiers') {
      return json(res, 200, {
        royalty_percent: 0,
        tiers: Object.values(PROPRIETARY_TIERS),
      })
    }

    if (req.method === 'GET' && pathname === '/api/license/public-key') {
      const kp = getLicenseKeyPair()
      return json(res, 200, {
        ok: true,
        algorithm: 'ed25519',
        prefix: LICENSE_PREFIX,
        public_key_hex: kp.publicKeyHex,
        public_key_b64url: kp.publicKeyB64Url,
        public_key_pem: kp.publicKeyPem,
      })
    }

    // Mint an offline-capable Ed25519 signed proprietary license lease (`aeth_lic_v2.<b64url>.<ed25519_b64url>`)
    if (req.method === 'POST' && pathname === '/api/license/lease') {
      const ent = await requireEntitlement(req, res)
      if (!ent) return
      const raw = await readBody(req)
      let body = {}
      try {
        body = raw.length ? JSON.parse(raw.toString('utf8')) : {}
      } catch {
        return json(res, 400, { error: 'invalid_json' })
      }
      const entitledTier = normalizeTier(ent.plan || 'indie_pro')
      const requestedTier = body.tier ? normalizeTier(body.tier) : entitledTier
      if (TIER_ORDER.indexOf(requestedTier) > TIER_ORDER.indexOf(entitledTier)) {
        return json(res, 403, {
          error: 'tier_not_entitled',
          message: `Account is entitled to '${entitledTier}', cannot mint '${requestedTier}' lease.`,
        })
      }
      const minted = mintLicenseLease({
        customerId: ent.customerId,
        email: ent.email || '',
        tier: requestedTier,
        machineId: body.machine_id ?? body.machineId ?? null,
        seats: body.seats,
        ttlDays: body.ttl_days ?? body.ttlDays ?? 30,
        offlineGraceDays: body.offline_grace_days ?? body.offlineGraceDays,
      })
      await recordIssuedLease(minted.lease)
      return json(res, 200, {
        ok: true,
        token: minted.token,
        lease: minted.lease,
        tier: minted.tierSpec.id,
        royalty_percent: minted.tierSpec.royaltyPercent,
        features: minted.tierSpec.features,
      })
    }

    // Refresh an existing lease using Bearer API key or a valid non-revoked lease token
    if (req.method === 'POST' && pathname === '/api/license/refresh') {
      const raw = await readBody(req)
      let body = {}
      try {
        body = raw.length ? JSON.parse(raw.toString('utf8')) : {}
      } catch {
        return json(res, 400, { error: 'invalid_json' })
      }
      await loadEntitlements()
      const db = await loadEntitlements()
      const key = bearer(req)
      const keyEnt = await lookupByApiKey(key)

      let activeEnt = isEntitled(keyEnt) ? keyEnt : null
      let priorLease = null

      if (!activeEnt && typeof body.token === 'string' && body.token.trim()) {
        const verified = verifyLicenseLease(body.token, {
          machineId: body.machine_id ?? body.machineId ?? null,
          nowUnix: body.now_unix ?? body.nowUnix ?? Math.floor(Date.now() / 1000),
        })
        if (!verified.valid) {
          return json(res, 401, {
            error: 'invalid_token',
            message: verified.error,
          })
        }
        priorLease = verified.lease
        const existingCustomer = db.byCustomer[priorLease.customer_id]
        if (existingCustomer) {
          if (!isEntitled(existingCustomer)) {
            return json(res, 401, {
              error: 'subscription_required',
              message: 'Subscription is no longer active.',
            })
          }
          activeEnt = existingCustomer
        } else {
          activeEnt = {
            customerId: priorLease.customer_id,
            email: priorLease.email || '',
            plan: priorLease.tier,
            status: 'active',
          }
        }
      }

      if (!activeEnt) {
        return json(res, 401, {
          error: 'subscription_required',
          message: 'Active Aether subscription or valid lease token required.',
        })
      }

      const entitledTier = normalizeTier(activeEnt.plan || 'indie_pro')
      const requestedTier = body.tier ? normalizeTier(body.tier) : entitledTier
      if (TIER_ORDER.indexOf(requestedTier) > TIER_ORDER.indexOf(entitledTier)) {
        return json(res, 403, {
          error: 'tier_not_entitled',
          message: `Account is entitled to '${entitledTier}', cannot refresh '${requestedTier}' lease.`,
        })
      }

      const minted = mintLicenseLease({
        customerId: activeEnt.customerId,
        email: activeEnt.email || '',
        tier: requestedTier,
        machineId: body.machine_id ?? body.machineId ?? priorLease?.machine_id ?? null,
        seats: body.seats ?? priorLease?.seats,
        ttlDays: body.ttl_days ?? body.ttlDays ?? 30,
        offlineGraceDays: body.offline_grace_days ?? body.offlineGraceDays,
      })
      await recordIssuedLease(minted.lease)
      return json(res, 200, {
        ok: true,
        token: minted.token,
        lease: minted.lease,
        tier: minted.tierSpec.id,
        royalty_percent: minted.tierSpec.royaltyPercent,
        features: minted.tierSpec.features,
      })
    }

    // Revoke a license lease by `license_id` or `token`
    if (req.method === 'POST' && pathname === '/api/license/revoke') {
      const adminSecret = (process.env.AETHER_ADMIN_SECRET || '').trim()
      const providedAdmin = String(req.headers['x-aether-admin-key'] || bearer(req) || '').trim()
      const isAdmin = Boolean(adminSecret && providedAdmin === adminSecret)

      let ent = null
      if (!isAdmin) {
        ent = await requireEntitlement(req, res)
        if (!ent) return
      }

      const raw = await readBody(req)
      let body = {}
      try {
        body = raw.length ? JSON.parse(raw.toString('utf8')) : {}
      } catch {
        return json(res, 400, { error: 'invalid_json' })
      }

      const rawLicenseId = String(body.license_id ?? body.licenseId ?? '').trim()
      const hasToken = body.token !== undefined && body.token !== null && body.token !== ''
      let licenseId = rawLicenseId
      let verifiedTokenCustomerId = null

      if (hasToken) {
        if (typeof body.token !== 'string' || !body.token.trim()) {
          return json(res, 400, {
            ok: false,
            error: 'invalid_license_token',
            message: 'license token must be a non-empty string',
          })
        }
        const sigCheck = verifyLicenseSignature(body.token.trim())
        if (!sigCheck.valid) {
          return json(res, 400, {
            ok: false,
            error: 'invalid_license_token',
            message: sigCheck.error,
          })
        }
        const verifiedTokenLicenseId = String(sigCheck.lease.license_id).trim()
        verifiedTokenCustomerId = String(sigCheck.lease.customer_id).trim()
        if (rawLicenseId && rawLicenseId !== verifiedTokenLicenseId) {
          return json(res, 400, {
            ok: false,
            error: 'license_id_mismatch',
            message: 'Provided license_id does not match the verified token license_id.',
          })
        }
        licenseId = rawLicenseId || verifiedTokenLicenseId
      }

      if (!licenseId) {
        return json(res, 400, {
          ok: false,
          error: 'license_id_required',
          message: 'Provide license_id or token to revoke.',
        })
      }

      await loadEntitlements()
      const meta = getIssuedLeaseMeta(licenseId)
      const ownerId = meta?.customer_id || verifiedTokenCustomerId || null
      if (!isAdmin && (!ownerId || ownerId !== ent.customerId)) {
        return json(res, 403, {
          ok: false,
          error: 'forbidden',
          message: 'Cannot revoke a license belonging to another customer or without verified ownership.',
        })
      }

      const entry = await revokeLicense(licenseId, {
        customerId: ownerId || ent?.customerId || null,
        reason: body.reason || '',
      })
      return json(res, 200, {
        ok: true,
        license_id: licenseId,
        revoked: entry,
      })
    }

    if (req.method === 'GET' && pathname === '/api/license/revocations') {
      await loadEntitlements()
      const { revoked_ids, revocations } = listRevocations()
      return json(res, 200, {
        ok: true,
        updated_at_unix: Math.floor(Date.now() / 1000),
        revoked_ids,
        revocations,
      })
    }

    // Verify a signed `aeth_lic_v2` license lease token
    if (req.method === 'POST' && pathname === '/api/license/verify') {
      await loadEntitlements()
      const raw = await readBody(req)
      let body = {}
      try {
        body = raw.length ? JSON.parse(raw.toString('utf8')) : {}
      } catch {
        return json(res, 400, { valid: false, error: 'invalid_json' })
      }
      const result = verifyLicenseLease(body.token, {
        machineId: body.machine_id ?? body.machineId ?? null,
        nowUnix: body.now_unix ?? body.nowUnix ?? Math.floor(Date.now() / 1000),
      })
      if (!result.valid) {
        return json(res, 400, { valid: false, error: result.error })
      }
      return json(res, 200, {
        valid: true,
        lease: result.lease,
        tier: result.tierSpec.id,
        royalty_percent: result.tierSpec.royaltyPercent,
        features: result.features,
        in_offline_grace: result.inOfflineGrace,
        days_remaining: result.daysRemaining,
      })
    }

    // Signed Ed25519 release updater manifest
    if (req.method === 'GET' && pathname === '/api/updater/manifest') {
      const origin = `${url.protocol}//${url.host}`
      const channel = (url.searchParams.get('channel') || 'stable').trim() || 'stable'
      const platform = (url.searchParams.get('platform') || 'windows-x64').trim() || 'windows-x64'
      const version =
        (url.searchParams.get('version') || process.env.AETHER_RELEASE_VERSION || '0.1.0').trim() ||
        '0.1.0'
      const envSha = (process.env.AETHER_UPDATER_SHA256 || '').trim()
      const envBytes = (process.env.AETHER_UPDATER_BYTES || '').trim()
      const envPublished = (process.env.AETHER_RELEASE_PUBLISHED_AT || '').trim()
      if (!isDevMode() && (!/^[0-9a-fA-F]{64}$/.test(envSha) || !envBytes || !envPublished)) {
        return json(res, 503, {
          error: 'updater_not_configured',
          message:
            'Set AETHER_UPDATER_SHA256 (64 hex), AETHER_UPDATER_BYTES and AETHER_RELEASE_PUBLISHED_AT to serve a signed updater manifest (placeholder values are served only with AETHER_SAAS_DEV_MODE=1).',
        })
      }
      const mainSha =
        envSha ||
        createHash('sha256').update(`aether-studio-${version}-${channel}-${platform}`).digest('hex')
      const bytes = Number(envBytes || 48_234_496)
      const manifest = signUpdateManifest({
        product: 'Aether Studio',
        version,
        channel,
        platform,
        published_at_utc: envPublished || '2026-12-03T00:00:00Z',
        download_url: `${origin}/downloads/aether-studio-${version}-${platform}.zip`,
        sha256: mainSha,
        bytes,
        release_notes: `Aether Studio ${version} (${channel})`,
        artifacts: [
          {
            name: `aether-studio-${platform}.exe`,
            sha256: mainSha,
            bytes,
            url: `${origin}/downloads/aether-studio-${version}-${platform}.exe`,
          },
        ],
      })
      return json(res, 200, manifest)
    }

    // First-session onboarding: create/name workspace + return boot snippet (entitlement-gated)
    if (
      (req.method === 'POST' || req.method === 'GET') &&
      pathname === '/api/onboarding'
    ) {
      const ent = await requireEntitlement(req, res)
      if (!ent) return
      let body = {}
      if (req.method === 'POST') {
        const raw = await readBody(req)
        try {
          body = raw.length ? JSON.parse(raw.toString('utf8')) : {}
        } catch {
          return json(res, 400, { error: 'invalid_json' })
        }
      }
      const name =
        typeof body.name === 'string'
          ? body.name
          : url.searchParams.get('name') || undefined
      let workspace
      try {
        workspace = await ensureWorkspace(ent.customerId, { name })
      } catch (err) {
        const code = err?.code || 'workspace_failed'
        return json(res, code === 'not_entitled' ? 401 : 400, {
          error: code,
          message: String(err.message || err),
        })
      }
      const goal =
        typeof body.goal === 'string' && body.goal.trim()
          ? body.goal.trim().slice(0, 240)
          : FIRST_PLAYABLE_GOAL
      return json(res, 200, {
        customerId: workspace.customerId,
        workspaceId: workspace.workspaceId,
        workspaceName: workspace.workspaceName,
        plan: workspace.plan,
        status: workspace.status,
        apiKeyPrefix: workspace.apiKeyPrefix,
        toolsUrl: '/agent/tools.json',
        bootSnippet: bootSnippet({ goal }),
        firstPlayableUrl: firstPlayablePath(goal),
        firstPlayableGoal: goal,
        protocol: 'aether.agent.v1',
      })
    }

    // Gate: agent schemas + runtime proxy require active sub
    if (pathname === '/agent' || pathname.startsWith('/agent/')) {
      return proxyRuntime(req, res, pathname + url.search)
    }
    if (pathname === '/app' || pathname.startsWith('/app/')) {
      const rest = pathname === '/app' ? '/' : pathname.slice('/app'.length)
      return proxyRuntime(req, res, rest + url.search)
    }

    if (pathname.startsWith('/assets/') || pathname === '/landing.css') {
      return serveStatic(res, pathname.replace(/^\//, ''))
    }

    json(res, 404, { error: 'not_found' })
  } catch (err) {
    if (err?.code === 'license_key_missing' || err?.code === 'stripe_not_configured') {
      return json(res, 503, { error: err.code, message: String(err.message) })
    }
    json(res, 500, { error: 'server_error', message: String(err?.message || err) })
  }
})

function startupProblems() {
  const problems = []
  if (!isDevMode()) {
    try {
      getLicenseKeyPair()
    } catch (err) {
      problems.push(String(err?.message || err))
    }
    const missing = stripeConfigProblems()
    if (missing.length) {
      problems.push(`missing Stripe configuration: ${missing.join(', ')}`)
    }
  }
  return problems
}

const problems = startupProblems()
if (problems.length) {
  for (const p of problems) console.error(`[aether-saas] FATAL: ${p}`)
  console.error(
    '[aether-saas] Refusing to start. Provide the settings above, or set AETHER_SAAS_DEV_MODE=1 for local development only.',
  )
  process.exit(1)
}
if (isDevMode()) console.warn(DEV_MODE_WARNING)

await loadEntitlements()
server.listen(PORT, '0.0.0.0', () => {
  const cfg = stripeConfig()
  console.log(
    `[aether-saas] http://0.0.0.0:${PORT} mock=${cfg.mock} runtime=${RUNTIME}`,
  )
})
