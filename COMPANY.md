# Aether company product — private distribution

Aligned with Project packaging plan (hosted SaaS first). Short map of **what customers get** vs **what stays private**.

## Product bet

Subscription-gated, **zero-install** agent runtime (`aether.agent.v1`). Default path: **hosted SaaS + Stripe entitlement**. Licensed native SDK is an optional Studio add-on later — not the lead SKU.

## Customers get

| Surface | Notes |
|---------|--------|
| Hosted runtime (browser + optional native sidecar) | After Checkout → active entitlement + API/workspace key |
| `/agent/tools.json` + protocol docs | Public sell surface for the agent loop |
| Workspace URL / keys, soft rate limits by plan | Indie / Team / Studio tiers |
| Public marketing scorecard **summary** | Wins and high-level numbers only |
| Support / SLA by tier | Trial → Indie → Team → Studio |
| Optional Path 2 SDK (Studio+) | Signed download or private invite — commercial EULA, not MIT |

## Company keeps private

| Asset | Why |
|-------|-----|
| Full git history / source (`Schill-Labs/aether-runtime`) | IP; SaaS is the product |
| `bench:*`, `eval:*`, scorecard harness, competitor est tables | Trust in claims; don’t ship methodology |
| `evals/recordings/*`, margin / lavapipe notes | Internal evidence |
| Unreleased photoreal / netcode / invention R&D | Competitive edge |
| Design-partner tenant data | Per-tenant privacy |

## License posture (summary)

- **Historical published commits/tags:** dual MIT OR Apache-2.0 — grants **cannot be revoked**. Files: `LICENSE-MIT`, `LICENSE-APACHE` (unchanged).
- **New commercial work / hosted product:** [`COMMERCIAL.md`](./COMMERCIAL.md) (stub — lawyer review required).
- Do **not** delete or rewrite historical LICENSE files to “close” past OSS.

## Go-to-market shape

1. Landing + docs (brand, CTA, protocol quickstart).
2. Stripe Checkout → webhook → Entitlement → issue key.
3. Runtime rejects unauthenticated / inactive entitlements.
4. Archive last public OSS tag for clarity; stop publishing new source.

MVP implementation: [`saas/`](./saas/) (`npm run saas` — mock when Stripe env unset).

Pricing sketches and Stripe sketch live in the Project store packaging plan — not duplicated here.
