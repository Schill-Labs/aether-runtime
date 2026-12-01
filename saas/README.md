# Aether SaaS gate (Path 1 MVP)

Hosted subscription surface: Stripe Checkout → webhook entitlement → Bearer-gated runtime proxy.

Aligns with [`COMPANY.md`](../COMPANY.md) and Project plan `docs/product-packaging.md` (Path 1).

## Quick start (mock)

```bash
npm run saas          # http://0.0.0.0:8787 — mock when Stripe env unset
npm run dev           # Vite runtime on :3847 (workspace /app proxies here)
npm run test:saas     # entitlement + webhook self-check
```

Open `/` → **Subscribe** (Checkout) → `/success` key → `/onboarding` (name workspace + boot snippet) → **First playable** (`/app/?first=1`) or **Workspace** (enabled when entitled).  
**Manage billing** opens Stripe Customer Portal (mock redirect when Stripe env unset).

Public product pages (no auth): `/docs`, `/docs/tools`, `/docs/api-keys`, `/pricing`. Landing links Docs + Pricing.

Returning users: `/workspace` with Bearer / cookie key.

## Secrets (Cursor bind / env)

| Name | Role |
|------|------|
| `STRIPE_SECRET_KEY` | Checkout + session retrieve + portal |
| `STRIPE_WEBHOOK_SECRET` | Verify `POST /api/webhook` |
| `STRIPE_PRICE_ID` | Subscription Price ID |
| `STRIPE_PORTAL_RETURN_URL` | Customer Portal return URL (falls back to request origin `/`) |

When secret/price are unset, **mock mode**: Checkout redirects to `/success` with a minted `aeth_…` key; portal returns `/?portal=mock`; webhooks accept unsigned JSON.

Optional: `PORT`, `AETHER_RUNTIME_ORIGIN` (default `http://127.0.0.1:3847`), `AETHER_ENTITLEMENTS_PATH`.

## Stripe Dashboard

1. Create Product + recurring Price → set `STRIPE_PRICE_ID`.
2. Enable Customer Portal (Settings → Billing → Customer portal).
3. Webhook endpoint: `https://<host>/api/webhook`  
   Events: `checkout.session.completed`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid`, `invoice.payment_failed`.
4. Bind secrets via Cursor app secrets (same names). Never hardcode.

## Gate

- `Authorization: Bearer <api_key>` or cookie `aether_key`
- Protected: `/api/entitlement`, `/api/portal`, `/api/onboarding`, `/agent/*`, `/app/*` (proxy to Vite)
- Landing **Workspace** CTA stays disabled until entitlement is active
- Keys hashed at rest in `saas/.data/entitlements.json` (reuse `saas/entitlements.mjs` — one store)

## First-session onboarding (AE-61)

After Checkout, `/onboarding` (entitled):

1. `POST /api/onboarding` `{ name }` → `ensureWorkspace` (extends entitlement; does not remint keys)
2. Response includes `bootSnippet` (`boot_playable` / `run_plan`), `toolsUrl` (`/agent/tools.json`), `firstPlayableUrl`
3. Runtime honors `/app/?first=1&goal=…` → one-shot `boot_playable`

Helpers: `saas/onboarding.mjs`. Entitlement primitives stay in `saas/entitlements.mjs` (gate-owned).
