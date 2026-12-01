import { createHash, randomBytes } from 'node:crypto'
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const ROOT = dirname(fileURLToPath(import.meta.url))
const STORE_PATH = process.env.AETHER_ENTITLEMENTS_PATH || join(ROOT, '.data', 'entitlements.json')

/** @typedef {{ customerId: string, subscriptionId?: string, status: 'active'|'past_due'|'canceled'|'trialing', plan?: string, email?: string, apiKeyHash: string, apiKeyPrefix: string, createdAt: string, updatedAt: string }} Entitlement */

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

export async function resetStoreForTests() {
  db = { byCustomer: {}, byKeyHash: {} }
  loaded = true
  await persist()
}

export { STORE_PATH, hashKey }
