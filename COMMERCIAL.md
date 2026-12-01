# Aether Commercial License & EULA (stub)

> **Lawyer review required.** This is a packaging stub, not legal advice and not an executable contract. Do not charge customers until counsel replaces this with final ToS / Privacy / EULA (and DPA for Team+).

## Dual regime (do not confuse)

| Layer | Terms | Status |
|-------|--------|--------|
| **Historical OSS snapshots** | Dual **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`) | **Irrevocable** for copies already published under those grants |
| **New company product work** | This commercial license / SaaS ToS (once finalized) | Applies to **new** commits, private mirrors, hosted runtime, and paid entitlements |

**Past grants cannot be revoked.** Anyone who lawfully obtained a published commit/tag under MIT or Apache-2.0 may continue to use that snapshot under those licenses. Deleting a GitHub repo or marking it private does **not** unlicense prior public copies.

This file does **not** amend, replace, or narrow `LICENSE-MIT` or `LICENSE-APACHE`. Those files stay for historical clarity.

## Scope of the commercial product (intended)

Subject to a paid subscription (or written Studio contract), Aether Company grants the customer a **non-exclusive, non-transferable, revocable** right to:

1. Access the **hosted** Aether runtime and `aether.agent.v1` tool surface for the subscribed seats/workspaces.
2. Use issued API / workspace keys solely for the customer’s internal projects (or end-user games the customer ships, as allowed by the final ToS).
3. Optionally, if entitled (**Path 2 / Studio SDK add-on**), download a licensed SDK binary or source drop under a separate schedule — not under MIT/Apache.

No license is granted to: full git history, bench/scorecard harnesses, eval recordings, competitor methodology internals, unreleased R&D, or redistribution of the commercial product as a competing hosted engine.

## What is *not* relicensed

- Third-party dependencies (e.g. `wgpu`, `glam`, `three`) keep their own MIT/Apache (or other) licenses; Aether does not relicense them.
- Protocol docs and public marketing summaries may be published separately; that does not open the private source tree.
- Contributor copyright inventory / CLA path is a **Phase 0** company action (see `COMPANY.md`) before claiming sole ownership of new work.

## SaaS terms sketch (to be replaced by counsel)

Until final ToS ships, treat these as intended product rules only:

- **Entitlement:** Stripe (or successor) subscription status gates runtime boot and `aether.call`.
- **Keys:** hashed at rest; customer must not share keys outside subscribed seats.
- **Grace:** `past_due` may allow limited read-only observe for a short window, then hard deny.
- **Cancel:** access ends after the grace window; no perpetual source grant for commercial builds.
- **Acceptable use:** no abuse of multi-tenant hosts, no scraping competitor harness IP, no resale of raw API access.
- **No warranty** on stub text; production ToS will state warranty/SLA by plan.

## Path 2 SDK (optional add-on)

If a Studio entitlement includes SDK download: use is limited to seats in the contract; reverse engineering for competing engines is prohibited to the extent allowed by law; audits may apply. Offline lease keys expire; honor-system risk is acknowledged in packaging docs — prefer Path 1 (hosted) for IP control.

## Change control

- Effective for **new** work after the company freezes public OSS publication (archive last OSS tag; private default branch / private mirror).
- SPDX / crate `license` fields on historical tags remain `MIT OR Apache-2.0`.
- Future crate/npm metadata for private packages should cite this commercial license once counsel approves final text.

## Contact

Copyright / licensing questions: company counsel (TBD). Product packaging intent: [`COMPANY.md`](./COMPANY.md).
