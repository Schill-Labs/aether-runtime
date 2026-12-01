import { createHmac, timingSafeEqual } from 'node:crypto'

/**
 * Env: STRIPE_SECRET_KEY, STRIPE_WEBHOOK_SECRET, STRIPE_PRICE_ID, STRIPE_PORTAL_RETURN_URL
 * When unset → mock mode (local/dev without Stripe).
 */

export function stripeConfig() {
  const secretKey = process.env.STRIPE_SECRET_KEY || ''
  const webhookSecret = process.env.STRIPE_WEBHOOK_SECRET || ''
  const priceId = process.env.STRIPE_PRICE_ID || ''
  const portalReturnUrl = process.env.STRIPE_PORTAL_RETURN_URL || ''
  const mock = !secretKey || !priceId
  return { secretKey, webhookSecret, priceId, portalReturnUrl, mock }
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
 * @param {{ origin: string, customerEmail?: string }} opts
 * @returns {Promise<{ url: string, id: string, mock?: boolean }>}
 */
export async function createCheckoutSession(opts) {
  const cfg = stripeConfig()
  if (cfg.mock) {
    const id = `cs_mock_${Date.now()}`
    const url = `${opts.origin}/success?session_id=${id}&mock=1`
    return { url, id, mock: true }
  }
  const fields = {
    mode: 'subscription',
    success_url: `${opts.origin}/success?session_id={CHECKOUT_SESSION_ID}`,
    cancel_url: `${opts.origin}/?canceled=1`,
    'line_items[0][price]': cfg.priceId,
    'line_items[0][quantity]': '1',
    allow_promotion_codes: 'true',
  }
  if (opts.customerEmail) fields.customer_email = opts.customerEmail
  const session = await stripeForm(cfg.secretKey, 'checkout/sessions', fields)
  return { url: session.url, id: session.id }
}

/**
 * Stripe Customer Portal for cancel / payment method / plan changes.
 * @param {{ customerId: string, returnUrl: string }} opts
 */
export async function createPortalSession(opts) {
  const cfg = stripeConfig()
  if (!opts.customerId) throw new Error('customerId required')
  if (cfg.mock || String(opts.customerId).startsWith('cus_mock_')) {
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
  if (cfg.mock || sessionId.startsWith('cs_mock_')) {
    return {
      id: sessionId,
      customer: `cus_mock_${sessionId.slice(-8)}`,
      subscription: `sub_mock_${sessionId.slice(-8)}`,
      customer_details: { email: 'mock@aether.local' },
      status: 'complete',
      mode: 'subscription',
    }
  }
  const res = await fetch(`https://api.stripe.com/v1/checkout/sessions/${sessionId}`, {
    headers: { Authorization: `Bearer ${cfg.secretKey}` },
  })
  const json = await res.json()
  if (!res.ok) throw new Error(json?.error?.message || 'session retrieve failed')
  return json
}

/**
 * Verify Stripe-Signature header. In mock mode (no webhook secret), accept JSON as-is.
 * @param {Buffer} rawBody
 * @param {string | undefined} signatureHeader
 */
export function constructEvent(rawBody, signatureHeader) {
  const cfg = stripeConfig()
  if (!cfg.webhookSecret) {
    // shortcut: unsigned mock webhooks when STRIPE_WEBHOOK_SECRET unset, upgrade for prod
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
