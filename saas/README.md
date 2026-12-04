# Aether SaaS Control Plane (`saas/`)

Zero-dependency Node.js (`node:*` only) SaaS control plane: Stripe multi-tier Checkout -> webhook entitlement -> Bearer-gated runtime proxy & asymmetric Ed25519 `aeth_lic_v2` offline licensing.

Aligns with [`PROJECT.md`](../PROJECT.md) and `crates/aether-host/src/license.rs`.

## Quick start (mock)

```bash
AETHER_SAAS_DEV_MODE=1 node saas/server.mjs   # http://0.0.0.0:8787 — LOCAL DEV ONLY: mock Stripe, dev signing seed
node saas/self-check.mjs  # Ed25519 licensing, revocation, updater manifest & webhook self-check
```

Open `/` -> choose tier & **Subscribe** (Checkout) -> `/success` key -> `/onboarding` (name workspace + boot snippet) -> **First playable** (`/app/?first=1`) or **Workspace** (enabled when entitled).  
**Manage billing** opens Stripe Customer Portal (mock redirect when Stripe env unset).

Public product pages (no auth): `/docs`, `/docs/tools`, `/docs/api-keys`, `/pricing`. Landing links Docs + Pricing.

Returning users: `/workspace` with Bearer / cookie key.

## Secrets & Environment

| Name | Role |
|------|------|
| `AETHER_SAAS_DEV_MODE` | Set to `1` for local development ONLY. The single switch that enables insecure shortcuts (see below). Unset in production. |
| `AETHER_LICENSE_PRIVATE_KEY` | **Required** (unless dev mode). Ed25519 PKCS8 PEM, hex (32B seed / 64B keypair / 48B DER), or base64 private key for signing `aeth_lic_v2` leases & `/api/updater/manifest`. Client binaries embed ONLY the 32-byte public verifying key. |
| `AETHER_ADMIN_SECRET` | Optional admin secret (`x-aether-admin-key` / Bearer) for cross-customer revocation |
| `STRIPE_SECRET_KEY` | **Required** (unless dev mode). Checkout + session retrieve + portal |
| `STRIPE_WEBHOOK_SECRET` | **Required** (unless dev mode). Verify `POST /api/webhook` |
| `STRIPE_PRICE_ID_INDIE_PRO` | Stripe Price ID for Indie Pro ($29/mo, falls back to `STRIPE_PRICE_ID`) |
| `STRIPE_PRICE_ID_STUDIO` | Stripe Price ID for Studio ($99/mo/seat) |
| `STRIPE_PRICE_ID_ENTERPRISE` | Stripe Price ID for Enterprise (Custom) |
| `STRIPE_PORTAL_RETURN_URL` | Customer Portal return URL (falls back to request origin `/`) |

### Dev mode (`AETHER_SAAS_DEV_MODE=1`)

Production-safe by default: without `AETHER_SAAS_DEV_MODE=1` the server **refuses to start** if `AETHER_LICENSE_PRIVATE_KEY`, `STRIPE_SECRET_KEY`, a Stripe price id or `STRIPE_WEBHOOK_SECRET` is missing, and there is no silent fallback anywhere:

- licence / updater signing without `AETHER_LICENSE_PRIVATE_KEY` throws (HTTP 503 `license_key_missing`) instead of using the public dev seed;
- `POST /api/webhook` without `STRIPE_WEBHOOK_SECRET` is refused (503 `webhook_not_configured`); unsigned JSON is never accepted;
- Stripe mock mode, `cs_mock_` / `cus_mock_` ids and the free mock key provisioning do not exist;
- `GET /api/updater/manifest` returns 503 `updater_not_configured` unless `AETHER_UPDATER_SHA256` (64 hex), `AETHER_UPDATER_BYTES` and `AETHER_RELEASE_PUBLISHED_AT` are set.

With `AETHER_SAAS_DEV_MODE=1` (prints a loud warning at startup) the server may sign with the public dev seed, run Stripe in **mock mode** when the Stripe secret/price are unset (Checkout redirects to `/success` with a minted `aeth_…` key; portal returns `/?portal=mock`), accept unsigned webhooks when no webhook secret is set, and serve placeholder updater hashes. `node saas/self-check.mjs` sets this itself. Never enable it on a reachable host.

Optional: `PORT`, `AETHER_RUNTIME_ORIGIN` (default `http://127.0.0.1:3847`), `AETHER_ENTITLEMENTS_PATH`.

## Ed25519 Licensing & Updater Endpoints

- `GET /api/license/tiers` — returns 0%-royalty tier definitions (`starter`, `indie_pro`, `studio`, `enterprise`).
- `GET /api/license/public-key` — returns the Ed25519 public verifying key (`public_key_hex`, `public_key_b64url`, `public_key_pem`).
- `POST /api/license/lease` — Bearer-authenticated; mints `aeth_lic_v2.<b64url(payload)>.<b64url(ed25519_sig_64b)>`.
- `POST /api/license/verify` — verifies Ed25519 signature, revocation status, expiry/offline grace, and optional `machine_id`.
- `POST /api/license/refresh` — refreshes an active subscription or valid non-revoked lease into a fresh `aeth_lic_v2` token.
- `POST /api/license/revoke` — revokes a `license_id` or `token` in the persistent entitlement store.
- `GET /api/license/revocations` — returns the revocation list (`revoked_ids`, `revocations`).
- `GET /api/updater/manifest` — returns an Ed25519-signed release `UpdateManifest` (`signature_alg: "ed25519"`).

## Stripe Dashboard

1. Create recurring Prices for Indie Pro, Studio, and Enterprise -> set `STRIPE_PRICE_ID_INDIE_PRO`, `STRIPE_PRICE_ID_STUDIO`, `STRIPE_PRICE_ID_ENTERPRISE`.
2. Enable Customer Portal (Settings -> Billing -> Customer portal).
3. Webhook endpoint: `https://<host>/api/webhook`  
   Events: `checkout.session.completed`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid`, `invoice.payment_failed`.
