import { createHash, createPrivateKey, createPublicKey, randomBytes, sign, verify } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { isDevMode } from './devmode.mjs'

const ROOT = dirname(fileURLToPath(import.meta.url))
const STORE_PATH = process.env.AETHER_ENTITLEMENTS_PATH || join(ROOT, '.data', 'entitlements.json')

export const LICENSE_PREFIX = 'aeth_lic_v2'
const SECONDS_PER_DAY = 86_400

// ASN.1 DER wrappers for 32-byte Ed25519 seed (PKCS8) and 32-byte public key (SPKI).
const ED25519_PKCS8_PREFIX = Buffer.from('302e020100300506032b657004220420', 'hex')
const ED25519_SPKI_PREFIX = Buffer.from('302a300506032b6570032100', 'hex')
// Server-only deterministic dev seed label; its 32-byte public key matches
// `DEFAULT_DEV_PUBLIC_KEY_HEX` in `crates/aether-host/src/license.rs`.
const DEV_ED25519_SEED_LABEL = 'aether-saas-dev-ed25519-seed-v2'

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

function parseEd25519PrivateKey(rawInput) {
  const raw = String(rawInput || '').trim()
  if (!raw) throw new Error('empty Ed25519 private key')

  let privKey
  if (raw.includes('-----BEGIN')) {
    const pem = raw.replace(/\\n/g, '\n')
    privKey = createPrivateKey({ key: pem, format: 'pem' })
  } else {
    const compact = raw.replace(/\s+/g, '')
    if (/^[0-9a-fA-F]{64}$/.test(compact)) {
      const der = Buffer.concat([ED25519_PKCS8_PREFIX, Buffer.from(compact, 'hex')])
      privKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' })
    } else if (/^[0-9a-fA-F]{128}$/.test(compact)) {
      const seed = Buffer.from(compact.slice(0, 64), 'hex')
      const der = Buffer.concat([ED25519_PKCS8_PREFIX, seed])
      privKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' })
    } else if (/^[0-9a-fA-F]{96}$/.test(compact)) {
      const der = Buffer.from(compact, 'hex')
      privKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' })
    } else {
      const encoding = /[-_]/.test(compact) ? 'base64url' : 'base64'
      const buf = Buffer.from(compact, encoding)
      if (buf.length === 32) {
        const der = Buffer.concat([ED25519_PKCS8_PREFIX, buf])
        privKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' })
      } else if (buf.length === 64) {
        const der = Buffer.concat([ED25519_PKCS8_PREFIX, buf.subarray(0, 32)])
        privKey = createPrivateKey({ key: der, format: 'der', type: 'pkcs8' })
      } else {
        privKey = createPrivateKey({ key: buf, format: 'der', type: 'pkcs8' })
      }
    }
  }

  if (privKey.asymmetricKeyType !== 'ed25519') {
    throw new Error(`expected ed25519 private key, got '${privKey.asymmetricKeyType}'`)
  }
  return privKey
}

/**
 * Derive or load the server-only Ed25519 signing keypair and public verifying key metadata.
 * Reads `AETHER_LICENSE_PRIVATE_KEY` (PEM PKCS8, hex seed/keypair/DER, or base64/base64url),
 * The deterministic dev seed is used ONLY when `AETHER_SAAS_DEV_MODE=1`; otherwise a missing key throws.
 */
export function getLicenseKeyPair() {
  const envRaw = (process.env.AETHER_LICENSE_PRIVATE_KEY || '').trim()
  let privateKey
  if (envRaw) {
    privateKey = parseEd25519PrivateKey(envRaw)
  } else {
    if (!isDevMode()) {
      const err = new Error(
        'AETHER_LICENSE_PRIVATE_KEY is not set: refusing to sign. Set it to the Ed25519 private key, or set AETHER_SAAS_DEV_MODE=1 for local development only.',
      )
      err.code = 'license_key_missing'
      throw err
    }
    const devSeed = createHash('sha256').update(DEV_ED25519_SEED_LABEL).digest()
    const pkcs8 = Buffer.concat([ED25519_PKCS8_PREFIX, devSeed])
    privateKey = createPrivateKey({ key: pkcs8, format: 'der', type: 'pkcs8' })
  }

  const publicKey = createPublicKey(privateKey)
  const spki = publicKey.export({ format: 'der', type: 'spki' })
  if (spki.length !== 44 || !spki.subarray(0, 12).equals(ED25519_SPKI_PREFIX)) {
    throw new Error('unexpected Ed25519 SPKI DER layout')
  }
  const publicKeyBytes = spki.subarray(12)
  const publicKeyHex = publicKeyBytes.toString('hex')
  const publicKeyB64Url = publicKeyBytes.toString('base64url')
  const publicKeyPem = publicKey.export({ format: 'pem', type: 'spki' })

  return {
    privateKey,
    publicKey,
    publicKeyBytes,
    publicKeyHex,
    publicKeyB64Url,
    publicKeyPem,
  }
}

export function publicKeyFromHexOrPem(raw) {
  const s = String(raw || '').trim()
  if (s.includes('-----BEGIN')) {
    return createPublicKey({ key: s.replace(/\\n/g, '\n'), format: 'pem' })
  }
  if (/^[0-9a-fA-F]{64}$/.test(s)) {
    const spki = Buffer.concat([ED25519_SPKI_PREFIX, Buffer.from(s, 'hex')])
    return createPublicKey({ key: spki, format: 'der', type: 'spki' })
  }
  throw new Error('expected 64-char hex or SPKI PEM Ed25519 public key')
}

/**
 * Mint an offline-capable Ed25519-signed license lease matching `crates/aether-host/src/license.rs`:
 * `aeth_lic_v2.<base64url_no_pad(payload_json)>.<base64url_no_pad(ed25519_sig_64bytes)>`
 * Signs the exact UTF-8 bytes of `aeth_lic_v2.<payload_b64>`.
 */
export function mintLicenseLease({
  customerId,
  email = '',
  tier = 'indie_pro',
  machineId = null,
  seats,
  ttlDays = 30,
  offlineGraceDays,
  licenseId,
  nowUnix = Math.floor(Date.now() / 1000),
  privateKey,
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
  const cleanLicenseId =
    typeof licenseId === 'string' && licenseId.trim()
      ? licenseId.trim()
      : `lic_${randomBytes(12).toString('hex')}`

  const featureList = Object.entries(tierSpec.features)
    .filter(([, v]) => v === true)
    .map(([k]) => k)

  const lease = {
    version: 2,
    license_id: cleanLicenseId,
    customer_id: String(customerId).trim(),
    email: String(email || '').trim(),
    tier: tierId,
    machine_id: cleanMachine,
    issued_at_unix: issuedAt,
    expires_at_unix: issuedAt + ttl * SECONDS_PER_DAY,
    offline_grace_days: grace,
    seats: seatCount,
    features: featureList,
  }

  const signingKey = privateKey || getLicenseKeyPair().privateKey
  const payloadB64 = Buffer.from(JSON.stringify(lease), 'utf8').toString('base64url')
  const signingInput = Buffer.from(`${LICENSE_PREFIX}.${payloadB64}`, 'utf8')
  const sigB64 = sign(null, signingInput, signingKey).toString('base64url')
  const token = `${LICENSE_PREFIX}.${payloadB64}.${sigB64}`

  return { token, lease, tierSpec }
}

/**
 * Verify the format, Ed25519 signature, and payload schema of an `aeth_lic_v2` token
 * without enforcing revocation, expiry, or machine binding.
 */
export function verifyLicenseSignature(token, { publicKey } = {}) {
  if (typeof token !== 'string' || !token.trim()) {
    return { valid: false, error: 'license token is required' }
  }
  const parts = token.trim().split('.')
  if (parts.length !== 3) {
    return { valid: false, error: 'malformed license token: expected 3 dot-separated segments' }
  }
  const [prefix, payloadB64, sigB64] = parts
  if (prefix !== LICENSE_PREFIX) {
    return {
      valid: false,
      error: `unsupported license prefix '${prefix}', expected '${LICENSE_PREFIX}'`,
    }
  }
  if (
    !payloadB64 ||
    !/^[A-Za-z0-9_-]+$/.test(payloadB64) ||
    !sigB64 ||
    /=/.test(sigB64) ||
    !/^[A-Za-z0-9_-]+$/.test(sigB64)
  ) {
    return { valid: false, error: 'malformed Ed25519 license signature' }
  }
  const sigBuf = Buffer.from(sigB64, 'base64url')
  if (sigBuf.length !== 64) {
    return {
      valid: false,
      error: `malformed Ed25519 license signature: expected 64 bytes, got ${sigBuf.length}`,
    }
  }

  const verifyKey = publicKey || getLicenseKeyPair().publicKey
  const signingInput = Buffer.from(`${LICENSE_PREFIX}.${payloadB64}`, 'utf8')
  let sigOk = false
  try {
    sigOk = verify(null, signingInput, verifyKey, sigBuf)
  } catch {
    sigOk = false
  }
  if (!sigOk) {
    return { valid: false, error: 'invalid Ed25519 license signature (tampered or wrong key)' }
  }

  let lease
  try {
    lease = JSON.parse(Buffer.from(payloadB64, 'base64url').toString('utf8'))
  } catch {
    return { valid: false, error: 'invalid license payload JSON' }
  }

  if (
    !lease ||
    typeof lease !== 'object' ||
    Number(lease.version) !== 2 ||
    typeof lease.license_id !== 'string' ||
    !lease.license_id.trim() ||
    typeof lease.customer_id !== 'string' ||
    !lease.customer_id.trim() ||
    !PROPRIETARY_TIERS[lease.tier]
  ) {
    return { valid: false, error: 'invalid license payload fields' }
  }

  return { valid: true, lease }
}

/**
 * Verify a signed `aeth_lic_v2` lease token (Ed25519 signature check, revocation check,
 * expiry + offline grace, and optional machine binding).
 */
export function verifyLicenseLease(
  token,
  { nowUnix = Math.floor(Date.now() / 1000), machineId = null, publicKey } = {},
) {
  const sigCheck = verifyLicenseSignature(token, { publicKey })
  if (!sigCheck.valid) {
    return sigCheck
  }
  const lease = sigCheck.lease

  if (isLicenseRevoked(lease.license_id)) {
    return { valid: false, error: `license '${lease.license_id}' has been revoked` }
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

/**
 * Canonical newline-delimited signing message for `UpdateManifest`,
 * matching `crates/aether-host/src/license.rs` byte-for-byte.
 */
export function canonicalUpdateManifestMessage(manifest) {
  const artifactsLine = (manifest.artifacts || [])
    .map((a) => `${a.name}|${a.sha256}|${a.bytes}|${a.url}`)
    .join(';')
  return [
    'aether_update_v1',
    String(manifest.product ?? ''),
    String(manifest.version ?? ''),
    String(manifest.channel ?? ''),
    String(manifest.platform ?? ''),
    String(manifest.published_at_utc ?? ''),
    String(manifest.download_url ?? ''),
    String(manifest.sha256 ?? ''),
    String(manifest.bytes ?? 0),
    artifactsLine,
  ].join('\n')
}

/**
 * Sign an `UpdateManifest` object using the server Ed25519 private key.
 */
export function signUpdateManifest(manifest, keyPair = getLicenseKeyPair()) {
  const msg = canonicalUpdateManifestMessage(manifest)
  const sig = sign(null, Buffer.from(msg, 'utf8'), keyPair.privateKey)
  return {
    ...manifest,
    signature_alg: 'ed25519',
    public_key_hex: keyPair.publicKeyHex,
    signature: sig.toString('base64url'),
  }
}

/** @typedef {{ customerId: string, subscriptionId?: string, status: 'active'|'past_due'|'canceled'|'trialing', plan?: string, email?: string, apiKeyHash: string, apiKeyPrefix: string, workspaceId?: string, workspaceName?: string, createdAt: string, updatedAt: string }} Entitlement */
/** @typedef {{ license_id: string, customer_id: string | null, revoked_at_unix: number, reason: string }} RevocationEntry */

/** @type {{ byCustomer: Record<string, Entitlement>, byKeyHash: Record<string, string>, revokedLicenses: Record<string, RevocationEntry>, issuedLeases: Record<string, { customer_id: string, tier: string, issued_at_unix: number }> }} */
let db = { byCustomer: {}, byKeyHash: {}, revokedLicenses: {}, issuedLeases: {} }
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
    const parsed = JSON.parse(await readFile(STORE_PATH, 'utf8'))
    db = {
      byCustomer: parsed?.byCustomer || {},
      byKeyHash: parsed?.byKeyHash || {},
      revokedLicenses: parsed?.revokedLicenses || {},
      issuedLeases: parsed?.issuedLeases || {},
    }
  } catch {
    db = { byCustomer: {}, byKeyHash: {}, revokedLicenses: {}, issuedLeases: {} }
  }
  loaded = true
  return db
}

export async function recordIssuedLease(lease) {
  if (!lease?.license_id) return
  await loadEntitlements()
  db.issuedLeases[lease.license_id] = {
    customer_id: lease.customer_id,
    tier: lease.tier,
    issued_at_unix: lease.issued_at_unix,
  }
  await persist()
}

export function getIssuedLeaseMeta(licenseId) {
  const clean = String(licenseId || '').trim()
  if (!clean) return null
  return db.issuedLeases?.[clean] || null
}

export function isLicenseRevoked(licenseId) {
  const clean = String(licenseId || '').trim()
  if (!clean) return false
  return Boolean(db.revokedLicenses && db.revokedLicenses[clean])
}

export async function revokeLicense(licenseId, { customerId = null, reason = '' } = {}) {
  const clean = String(licenseId || '').trim()
  if (!clean) {
    throw new Error('license_id is required to revoke a license')
  }
  await loadEntitlements()
  const entry = {
    license_id: clean,
    customer_id: customerId ? String(customerId).trim() : null,
    revoked_at_unix: Math.floor(Date.now() / 1000),
    reason: String(reason || '').trim(),
  }
  db.revokedLicenses[clean] = entry
  await persist()
  return entry
}

export function listRevocations() {
  const entries = Object.values(db.revokedLicenses || {})
  return {
    revoked_ids: entries.map((e) => e.license_id).sort(),
    revocations: entries.sort((a, b) => a.license_id.localeCompare(b.license_id)),
  }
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
  db = { byCustomer: {}, byKeyHash: {}, revokedLicenses: {}, issuedLeases: {} }
  loaded = true
  await persist()
}

export { STORE_PATH, hashKey }
