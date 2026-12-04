import { createHmac, timingSafeEqual } from 'node:crypto'
import { isDevMode } from './devmode.mjs'

/**
 * Env: STRIPE_SECRET_KEY, STRIPE_WEBHOOK_SECRET,
 *      STRIPE_PRICE_ID_INDIE_PRO (fallback STRIPE_PRICE_ID),
 *      STRIPE_PRICE_ID_STUDIO, STRIPE_PRICE_ID_ENTERPRISE,
 *      STRIPE_PORTAL_RETURN_URL.
 * Mock mode (fake checkout, unsigned webhooks) exists ONLY when AETHER_SAAS_DEV_MODE=1.
 * Otherwise a missing secret key, price id or webhook secret is a startup error / refused request.
 */

const mockCheckoutSessions = new Map()

export function stripeConfig() {
  const secretKey = process.env.STRIPE_SECRET_KEY || ''
  const webhookSecret = process.env.STRIPE_WEBHOOK_SECRET || ''
  const priceId = process.env.STRIPE_PRICE_ID || ''
  const priceIds = {
    indie_pro: process.env.STRIPE_PRICE_ID_INDIE_PRO || priceId || '',
    studio: process.env.STRIPE_PRICE_ID_STUDIO || '',
    enterprise: process.env.STRIPE_PRICE_ID_ENTERPRISE || '',
  }
  const portalReturnUrl = process.env.STRIPE_PORTAL_RETURN_URL || ''
  const hasAnyPrice = Boolean(priceId || priceIds.indie_pro || priceIds.studio || priceIds.enterprise)
  const mock = isDevMode() && (!secretKey || !hasAnyPrice)
  return { secretKey, webhookSecret, priceId, priceIds, portalReturnUrl, mock, hasAnyPrice }
}

/** Human-readable list of missing production Stripe settings (empty when OK or in dev mock mode). */
export function stripeConfigProblems(cfg = stripeConfig()) {
  if (cfg.mock) return []
  const problems = []
  if (!cfg.secretKey) problems.push('STRIPE_SECRET_KEY')
  if (!cfg.hasAnyPrice) problems.push('STRIPE_PRICE_ID (or STRIPE_PRICE_ID_INDIE_PRO / _STUDIO / _ENTERPRISE)')
  if (!cfg.webhookSecret) problems.push('STRIPE_WEBHOOK_SECRET')
  return problems
}

function assertStripeReady(cfg) {
  if (cfg.mock) return
  if (!cfg.secretKey) {
    const err = new Error(
      'STRIPE_SECRET_KEY is not set (set AETHER_SAAS_DEV_MODE=1 for local mock mode only)',
    )
    err.code = 'stripe_not_configured'
    throw err
  }
}

export function priceIdForTier(tier, cfg = stripeConfig()) {
  const key = String(tier || 'indie_pro').trim().toLowerCase()
  if (key === 'enterprise') return cfg.priceIds.enterprise || cfg.priceId || ''
  if (key === 'studio') return cfg.priceIds.studio || cfg.priceId || ''
  if (key === 'starter') return ''
  return cfg.priceIds.indie_pro || cfg.priceId || ''
}

export function tierForPriceId(priceId, cfg = stripeConfig()) {
  const id = String(priceId || '').trim()
  if (!id) return null
  if (cfg.priceIds.enterprise && id === cfg.priceIds.enterprise) return 'enterprise'
  if (cfg.priceIds.studio && id === cfg.priceIds.studio) return 'studio'
  if (cfg.priceIds.indie_pro && id === cfg.priceIds.indie_pro) return 'indie_pro'
  if (cfg.priceId && id === cfg.priceId) return 'indie_pro'
  return null
}

/** @param {Record<string, string>} fields */
async function stripeForm(secretKey, path, fields) {
  const res = await fetch(`https://api.stripe.com/v1/${path}`, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${secretKey}`,
      'Content-Type': 'application/x-www-form-urlencoded',
    },
    body: new URLSearchParams(fields),
  })
  const json = await res.json()
  if (!res.ok) {
    const msg = json?.error?.message || res.statusText
    throw new Error(`Stripe ${path}: ${msg}`)
  }
  return json
}

/**
 * @param {{ origin: string, customerEmail?: string, tier?: string }} opts
 * @returns {Promise<{ url: string, id: string, tier: string, mock?: boolean }>}
 */
export async function createCheckoutSession(opts) {
  const cfg = stripeConfig()
  const tier = String(opts.tier || 'indie_pro').trim().toLowerCase() || 'indie_pro'
  assertStripeReady(cfg)
  if (cfg.mock) {
    const id = `cs_mock_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`
    if (mockCheckoutSessions.size > 512) {
      const oldestKey = mockCheckoutSessions.keys().next().value
      mockCheckoutSessions.delete(oldestKey)
    }
    mockCheckoutSessions.set(id, {
      tier,
      email: opts.customerEmail || 'mock@aether.local',
    })
    const url = `${opts.origin}/success?session_id=${id}&mock=1&tier=${encodeURIComponent(tier)}`
    return { url, id, tier, mock: true }
  }
  const chosenPrice = priceIdForTier(tier, cfg)
  if (!chosenPrice) {
    throw new Error(`missing Stripe price ID for tier '${tier}'`)
  }
  const fields = {
    mode: 'subscription',
    success_url: `${opts.origin}/success?session_id={CHECKOUT_SESSION_ID}`,
    cancel_url: `${opts.origin}/?canceled=1`,
    'line_items[0][price]': chosenPrice,
    'line_items[0][quantity]': '1',
    'metadata[tier]': tier,
    'subscription_data[metadata][tier]': tier,
    allow_promotion_codes: 'true',
  }
  if (opts.customerEmail) fields.customer_email = opts.customerEmail
  const session = await stripeForm(cfg.secretKey, 'checkout/sessions', fields)
  return { url: session.url, id: session.id, tier }
}

/**
 * Stripe Customer Portal for cancel / payment method / plan changes.
 * @param {{ customerId: string, returnUrl: string }} opts
 */
export async function createPortalSession(opts) {
  const cfg = stripeConfig()
  if (!opts.customerId) throw new Error('customerId required')
  assertStripeReady(cfg)
  if (cfg.mock) {
    const url = new URL(opts.returnUrl)
    url.searchParams.set('portal', 'mock')
    url.searchParams.set('customer_id', opts.customerId)
    return { url: url.toString(), mock: true }
  }
  const returnUrl = cfg.portalReturnUrl || opts.returnUrl
  if (!returnUrl) throw new Error('STRIPE_PORTAL_RETURN_URL or request origin required')
  const session = await stripeForm(cfg.secretKey, 'billing_portal/sessions', {
    customer: opts.customerId,
    return_url: returnUrl,
  })
  return { url: session.url, mock: false }
}

export async function retrieveCheckoutSession(sessionId) {
  const cfg = stripeConfig()
  assertStripeReady(cfg)
  // `cs_mock_` ids are honoured only in dev-mode mock mode; in production they go to Stripe and fail.
  if (cfg.mock) {
    const saved = mockCheckoutSessions.get(sessionId)
    return {
      id: sessionId,
      customer: `cus_mock_${String(sessionId).slice(-8)}`,
      subscription: `sub_mock_${String(sessionId).slice(-8)}`,
      customer_details: { email: saved?.email || 'mock@aether.local' },
      metadata: { tier: saved?.tier || 'indie_pro' },
      line_items: { data: [] },
      status: 'complete',
      mode: 'subscription',
    }
  }
  const res = await fetch(
    `https://api.stripe.com/v1/checkout/sessions/${encodeURIComponent(sessionId)}?expand[]=line_items`,
    {
      headers: { Authorization: `Bearer ${cfg.secretKey}` },
    },
  )
  const json = await res.json()
  if (!res.ok) throw new Error(json?.error?.message || 'session retrieve failed')
  return json
}

/**
 * Verify Stripe-Signature header. Unsigned JSON is accepted ONLY when AETHER_SAAS_DEV_MODE=1 and no
 * STRIPE_WEBHOOK_SECRET is set; otherwise a missing secret refuses every webhook.
 * @param {Buffer} rawBody
 * @param {string | undefined} signatureHeader
 */
export function constructEvent(rawBody, signatureHeader) {
  const cfg = stripeConfig()
  if (!cfg.webhookSecret) {
    if (!isDevMode()) {
      const err = new Error('STRIPE_WEBHOOK_SECRET is not configured: refusing unsigned webhook')
      err.code = 'webhook_not_configured'
      throw err
    }
    const parsed = JSON.parse(rawBody.toString('utf8'))
    if (!parsed?.type || !parsed?.data) throw new Error('invalid mock event')
    return parsed
  }
  if (!signatureHeader) throw new Error('missing Stripe-Signature')
  const parts = Object.fromEntries(
    signatureHeader.split(',').map((p) => {
      const [k, ...rest] = p.split('=')
      return [k.trim(), rest.join('=')]
    }),
  )
  const timestamp = parts.t
  const v1 = parts.v1
  if (!timestamp || !v1) throw new Error('malformed Stripe-Signature')
  const signed = `${timestamp}.${rawBody.toString('utf8')}`
  const expected = createHmac('sha256', cfg.webhookSecret).update(signed).digest('hex')
  const a = Buffer.from(expected, 'utf8')
  const b = Buffer.from(v1, 'utf8')
  if (a.length !== b.length || !timingSafeEqual(a, b)) throw new Error('invalid signature')
  const age = Math.abs(Date.now() / 1000 - Number(timestamp))
  if (age > 300) throw new Error('timestamp too old')
  return JSON.parse(rawBody.toString('utf8'))
}

/** Map Stripe subscription status → entitlement status */
export function mapSubStatus(status) {
  if (status === 'active' || status === 'trialing') return status
  if (status === 'past_due') return 'past_due'
  return 'canceled'
}
