/**
 * Single explicit switch for insecure local-development shortcuts.
 *
 * `AETHER_SAAS_DEV_MODE=1` (or `true`) is the ONLY thing that enables:
 *   - signing licences / updater manifests with the public dev seed,
 *   - Stripe mock mode (fake checkout, `cs_mock_` / `cus_mock_` ids),
 *   - accepting unsigned Stripe webhooks,
 *   - default (placeholder) updater-manifest hashes and sizes.
 * Without it every one of those paths refuses or the server fails to start.
 */
export function isDevMode() {
  const v = String(process.env.AETHER_SAAS_DEV_MODE || '').trim().toLowerCase()
  return v === '1' || v === 'true'
}

export const DEV_MODE_WARNING =
  '[aether-saas] WARNING: AETHER_SAAS_DEV_MODE=1 is ON - public dev signing seed, mock Stripe, unsigned webhooks and placeholder updater hashes are ENABLED. NEVER use in production.'
