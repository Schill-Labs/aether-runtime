import { createHash, createHmac, randomBytes, timingSafeEqual } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = dirname(fileURLToPath(import.meta.url))
const STORE_PATH = process.env.AETHER_ENTITLEMENTS_PATH || join(ROOT, '.data', 'entitlements.json')

export const LICENSE_PREFIX = 'aeth_lic_v1'
export const DEFAULT_DEV_LICENSE_SECRET = 'aether-dev-signing-secret-change-in-prod'
const SECONDS_PER_DAY = 86_400

/**
 * Proprietary 0%-royalty tier definitions — kept in lockstep with
 * `crates/aether-host/src/license.rs` (`LicenseTier`).
 */
export const PROPRIETARY_TIERS = Object.freeze({
  starter: Object.freeze({
    id: 'starter',
    name: 'Starter',
    monthlyPriceUsd: 0,
    priceLabel: '$0/mo',
    royaltyPercent: 0,
    offlineGraceDays: 0,
    defaultSeats: 1,
    summary:
      'Full Studio, DX12/Vulkan RT, BYOK AI agents & Meshy/Tripo, single-scene Unity/Unreal port, splash watermark on export.',
    features: Object.freeze({
      full_studio: true,
      dx12_vulkan_rt: true,
      byok_ai_agents: true,
      byok_3d_assets: true,
      single_scene_port: true,
      splash_watermark_on_export: true,
      watermark_free_shipping: false,
      path_tracer_4k_ultra: false,
      batch_project_migration: false,
      offline_signed_lease: false,
      offline_grace_days: 0,
      console_c_abi_targets: false,
      encrypted_apak: false,
      multi_seat_workspace: false,
      sso: false,
      dedicated_sla: false,
      custom_binary_builds: false,
      royalty_percent: 0,
    }),
  }),
  indie_pro: Object.freeze({
    id: 'indie_pro',
    name: 'Indie Pro',
    monthlyPriceUsd: 29,
    priceLabel: '$29/mo',
    royaltyPercent: 0,
    offlineGraceDays: 14,
    defaultSeats: 1,
    summary:
      '0% royalty, watermark-free shipping, 4K Path Tracer & Ultra Cinema export, full Unity/Unreal whole-project batch migration, 14-day offline signed lease.',
    features: Object.freeze({
      full_studio: true,
      dx12_vulkan_rt: true,
      byok_ai_agents: true,
      byok_3d_assets: true,
      single_scene_port: true,
      splash_watermark_on_export: false,
      watermark_free_shipping: true,
      path_tracer_4k_ultra: true,
      batch_project_migration: true,
      offline_signed_lease: true,
      offline_grace_days: 14,
      console_c_abi_targets: false,
      encrypted_apak: false,
      multi_seat_workspace: false,
      sso: false,
      dedicated_sla: false,
      custom_binary_builds: false,
      royalty_percent: 0,
    }),
  }),
  studio: Object.freeze({
    id: 'studio',
    name: 'Studio',
    monthlyPriceUsd: 99,
    priceLabel: '$99/mo/seat',
    royaltyPercent: 0,
    offlineGraceDays: 30,
    defaultSeats: 5,
    summary:
      '0% royalty, all Indie Pro + Console C-ABI targets (PS5/Xbox/Switch 2/OpenXR VR), encrypted .apak packaging, multi-seat team workspace.',
    features: Object.freeze({
      full_studio: true,
      dx12_vulkan_rt: true,
      byok_ai_agents: true,
      byok_3d_assets: true,
      single_scene_port: true,
      splash_watermark_on_export: false,
      watermark_free_shipping: true,
      path_tracer_4k_ultra: true,
      batch_project_migration: true,
      offline_signed_lease: true,
      offline_grace_days: 30,
      console_c_abi_targets: true,
      encrypted_apak: true,
      multi_seat_workspace: true,
      sso: false,
      dedicated_sla: false,
      custom_binary_builds: false,
      royalty_percent: 0,
    }),
  }),
  enterprise: Object.freeze({
    id: 'enterprise',
    name: 'Enterprise',
    monthlyPriceUsd: null,
    priceLabel: 'Custom',
    royaltyPercent: 0,
    offlineGraceDays: 90,
    defaultSeats: 25,
    summary:
      '0% royalty, all Studio + SSO, dedicated SLA, and custom stripped binary builds.',
    features: Object.freeze({
      full_studio: true,
      dx12_vulkan_rt: true,
      byok_ai_agents: true,
      byok_3d_assets: true,
      single_scene_port: true,
      splash_watermark_on_export: false,
      watermark_free_shipping: true,
      path_tracer_4k_ultra: true,
      batch_project_migration: true,
      offline_signed_lease: true,
      offline_grace_days: 90,
      console_c_abi_targets: true,
      encrypted_apak: true,
      multi_seat_workspace: true,
      sso: true,
      dedicated_sla: true,
      custom_binary_builds: true,
      royalty_percent: 0,
    }),
  }),
})

export function normalizeTier(raw) {
  const s = String(raw || '').trim().toLowerCase()
  if (s === 'starter' || s === 'free' || s === 'community') return 'starter'
  if (s === 'indie_pro' || s === 'indie-pro' || s === 'indiepro' || s === 'indie' || s === 'pro') {
    return 'indie_pro'
  }
  if (s === 'studio' || s === 'team') return 'studio'
  if (s === 'enterprise' || s === 'custom') return 'enterprise'
  return 'indie_pro'
}

export function getTierSpec(raw) {
  return PROPRIETARY_TIERS[normalizeTier(raw)]
}

export function getLicenseSecret() {
  const envVal = (process.env.AETHER_LICENSE_SECRET || '').trim()
  return envVal || DEFAULT_DEV_LICENSE_SECRET
}

/**
 * Mint an offline-capable signed license lease matching `crates/aether-host/src/license.rs`:
 * `aeth_lic_v1.<base64url_no_pad(payload_json)>.<hex_hmac_sha256(secret, payload_b64)>`
 */
export function mintLicenseLease({
  customerId,
  email = '',
  tier = 'indie_pro',
  machineId = null,
  seats,
  ttlDays = 30,
  offlineGraceDays,
  nowUnix = Math.floor(Date.now() / 1000),
  secret = getLicenseSecret(),
}) {
  if (!customerId || !String(customerId).trim()) {
    throw new Error('customerId is required to mint a license lease')
  }
  const tierId = normalizeTier(tier)
  const tierSpec = PROPRIETARY_TIERS[tierId]
  const issuedAt = Math.floor(Number(nowUnix))
  const ttl = Math.max(1, Math.min(365, Math.floor(Number(ttlDays || 30))))
  const grace =
    offlineGraceDays === undefined || offlineGraceDays === null
      ? tierSpec.offlineGraceDays
      : Math.max(0, Math.floor(Number(offlineGraceDays)))
  const cleanMachine =
    typeof machineId === 'string' && machineId.trim() ? machineId.trim() : null
  const seatCount = Math.max(1, Math.floor(Number(seats || tierSpec.defaultSeats || 1)))

  const lease = {
    customer_id: String(customerId).trim(),
    email: String(email || '').trim(),
    tier: tierId,
    issued_at_unix: issuedAt,
    expires_at_unix: issuedAt + ttl * SECONDS_PER_DAY,
    offline_grace_days: grace,
    machine_id: cleanMachine,
    seats: seatCount,
  }

  const payloadB64 = Buffer.from(JSON.stringify(lease), 'utf8').toString('base64url')
  const sigHex = createHmac('sha256', secret).update(payloadB64).digest('hex')
  const token = `${LICENSE_PREFIX}.${payloadB64}.${sigHex}`

  return { token, lease, tierSpec }
}

/**
 * Verify a signed `aeth_lic_v1` lease token (constant-time HMAC check, expiry + offline grace,
 * and optional machine binding).
 */
export function verifyLicenseLease(
  token,
  { nowUnix = Math.floor(Date.now() / 1000), machineId = null, secret = getLicenseSecret() } = {},
) {
  if (typeof token !== 'string' || !token.trim()) {
    return { valid: false, error: 'license token is required' }
  }
  const parts = token.trim().split('.')
  if (parts.length !== 3) {
    return { valid: false, error: 'malformed license token: expected 3 dot-separated segments' }
  }
  const [prefix, payloadB64, sigHex] = parts
  if (prefix !== LICENSE_PREFIX) {
    return { valid: false, error: `unsupported license prefix '${prefix}'` }
  }
  if (!payloadB64 || !/^[0-9a-fA-F]{64}$/.test(sigHex)) {
    return { valid: false, error: 'malformed license token signature' }
  }

  const expectedBuf = createHmac('sha256', secret).update(payloadB64).digest()
  const providedBuf = Buffer.from(sigHex, 'hex')
  if (expectedBuf.length !== providedBuf.length || !timingSafeEqual(expectedBuf, providedBuf)) {
    return { valid: false, error: 'invalid license signature (tampered or wrong secret)' }
  }

  let lease
  try {
    lease = JSON.parse(Buffer.from(payloadB64, 'base64url').toString('utf8'))
  } catch {
    return { valid: false, error: 'invalid license payload JSON' }
  }

  if (!lease || typeof lease !== 'object' || !lease.customer_id || !PROPRIETARY_TIERS[lease.tier]) {
    return { valid: false, error: 'invalid license payload fields' }
  }
  const issuedAt = Number(lease.issued_at_unix)
  const expiresAt = Number(lease.expires_at_unix)
  const graceDays = Number(lease.offline_grace_days || 0)
  if (!Number.isFinite(issuedAt) || !Number.isFinite(expiresAt) || expiresAt < issuedAt) {
    return { valid: false, error: 'invalid license timestamps' }
  }

  const now = Math.floor(Number(nowUnix))
  const hardDeadline = expiresAt + graceDays * SECONDS_PER_DAY
  if (now > hardDeadline) {
    return {
      valid: false,
      error: `license lease expired at ${expiresAt} (offline grace ${graceDays}d ended at ${hardDeadline})`,
    }
  }

  const boundMachine =
    typeof lease.machine_id === 'string' && lease.machine_id.trim() ? lease.machine_id.trim() : null
  const requestedMachine =
    typeof machineId === 'string' && machineId.trim() ? machineId.trim() : null
  if (boundMachine && requestedMachine && boundMachine !== requestedMachine) {
    return {
      valid: false,
      error: `license machine_id mismatch: bound to '${boundMachine}', got '${requestedMachine}'`,
    }
  }

  const tierSpec = PROPRIETARY_TIERS[lease.tier]
  const remainingSecs = Math.max(0, expiresAt - now)
  const daysRemaining = remainingSecs === 0 ? 0 : Math.ceil(remainingSecs / SECONDS_PER_DAY)

  return {
    valid: true,
    lease,
    tierSpec,
    features: tierSpec.features,
    inOfflineGrace: now > expiresAt,
    daysRemaining,
  }
}

/** @typedef {{ customerId: string, subscriptionId?: string, status: 'active'|'past_due'|'canceled'|'trialing', plan?: string, email?: string, apiKeyHash: string, apiKeyPrefix: string, workspaceId?: string, workspaceName?: string, createdAt: string, updatedAt: string }} Entitlement */

/** @type {{ byCustomer: Record<string, Entitlement>, byKeyHash: Record<string, string> }} */
let db = { byCustomer: {}, byKeyHash: {} }
let loaded = false

function hashKey(raw) {
  return createHash('sha256').update(raw).digest('hex')
}

export function mintApiKey() {
  const raw = `aeth_${randomBytes(24).toString('base64url')}`
  return { raw, hash: hashKey(raw), prefix: raw.slice(0, 12) }
}

async function persist() {
  await mkdir(dirname(STORE_PATH), { recursive: true })
  await writeFile(STORE_PATH, JSON.stringify(db, null, 2))
}

export async function loadEntitlements() {
  if (loaded) return db
  try {
    db = JSON.parse(await readFile(STORE_PATH, 'utf8'))
  } catch {
    db = { byCustomer: {}, byKeyHash: {} }
  }
  loaded = true
  return db
}

/**
 * Upsert entitlement from Stripe-ish payload. Rotates key only on first create.
 * @param {{ customerId: string, subscriptionId?: string, status: Entitlement['status'], plan?: string, email?: string }} row
 */
export async function upsertEntitlement(row) {
  await loadEntitlements()
  const existing = db.byCustomer[row.customerId]
  const now = new Date().toISOString()
  let minted = null
  if (!existing) {
    minted = mintApiKey()
    const ent = {
      customerId: row.customerId,
      subscriptionId: row.subscriptionId,
      status: row.status,
      plan: row.plan,
      email: row.email,
      apiKeyHash: minted.hash,
      apiKeyPrefix: minted.prefix,
      createdAt: now,
      updatedAt: now,
    }
    db.byCustomer[row.customerId] = ent
    db.byKeyHash[minted.hash] = row.customerId
  } else {
    existing.status = row.status
    if (row.subscriptionId) existing.subscriptionId = row.subscriptionId
    if (row.plan) existing.plan = row.plan
    if (row.email) existing.email = row.email
    existing.updatedAt = now
  }
  await persist()
  return { entitlement: db.byCustomer[row.customerId], apiKey: minted?.raw ?? null }
}

export async function lookupByApiKey(raw) {
  await loadEntitlements()
  if (!raw || typeof raw !== 'string') return null
  const customerId = db.byKeyHash[hashKey(raw.trim())]
  if (!customerId) return null
  return db.byCustomer[customerId] ?? null
}

/** Active (or trialing) subscription grants runtime access. past_due is soft-deny at MVP. */
export function isEntitled(ent) {
  return !!ent && (ent.status === 'active' || ent.status === 'trialing')
}

/**
 * First-session: attach a named workspace to an entitled customer (idempotent).
 * @param {string} customerId
 * @param {{ name?: string }} [opts]
 */
export async function ensureWorkspace(customerId, opts = {}) {
  await loadEntitlements()
  const ent = db.byCustomer[customerId]
  if (!ent) {
    const err = new Error('no_entitlement')
    err.code = 'no_entitlement'
    throw err
  }
  if (!isEntitled(ent)) {
    const err = new Error('not_entitled')
    err.code = 'not_entitled'
    throw err
  }
  const name = typeof opts.name === 'string' ? opts.name.trim().slice(0, 64) : ''
  const now = new Date().toISOString()
  if (!ent.workspaceId) {
    ent.workspaceId = `ws_${randomBytes(8).toString('base64url')}`
    ent.workspaceName = name || 'default'
    ent.updatedAt = now
    await persist()
  } else if (name && name !== ent.workspaceName) {
    ent.workspaceName = name
    ent.updatedAt = now
    await persist()
  }
  return ent
}

export async function resetStoreForTests() {
  db = { byCustomer: {}, byKeyHash: {} }
  loaded = true
  await persist()
}

export { STORE_PATH, hashKey }
