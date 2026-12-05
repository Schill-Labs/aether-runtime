# Aether Engine — Proprietary Monetization & IP Protection Architecture (Founder Playbook)

This playbook documents how Aether Engine stays **100% source-private**, operates at **~$10–$25/month fixed SaaS infrastructure cost** (zero cloud-GPU burn), and monetizes with a developer-friendly **0%-royalty** licensing model backed by offline-capable signed leases and BYOK AI.

---

## 1. Keeping 100% of Engine Source Code Private

| IP Layer | Protection Mechanism | Implementation in Repo |
| --- | --- | --- |
| **Git History & R&D** | Private repository only; never publish benches, scorecards, eval harnesses, or competitor methodology internals. | Private git mirror; `COMMERCIAL.md` separates historical OSS tags (irrevocable MIT/Apache-2.0) from all new proprietary commercial commits. |
| **Native Engine Binary** | Distribute **stripped, thin-LTO release binaries only** (`aether-host.exe` / macOS / Linux). No `.pdb`, no DWARF debug info, no `.rs` source files. | `scripts/package-proprietary-release.ps1` sets `CARGO_PROFILE_RELEASE_STRIP=symbols`, `CARGO_PROFILE_RELEASE_LTO=thin`, `CARGO_PROFILE_RELEASE_DEBUG=0`, `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`. |
| **Shaders & Studio UI** | WGSL shaders and the Studio UI HTML/JS are compiled directly into the native binary (`include_str!` / bundled assets) with zero `.map` source maps shipped. | Embedded inside `aether-render` and `aether-host`; never dropped as loose `.wgsl` or `.ts` files in `dist-release/`. |
| **Automated Leak Gate** | Every release build runs a **strict Source-Leak Audit** that fails CI / local packaging if ANY `.rs`, `.wgsl`, `.ts`, `.mjs`, `.map`, `.pdb`, `.git`, `bench*`, `eval*`, or non-allowlisted file enters `dist-release/AetherStudio/`. | `scripts/package-proprietary-release.ps1` (Step 4). |
| **Customer Game Assets** | Studio+ customers ship games inside encrypted `.apak` bundles cooked with BC7 textures so customer game art stays protected too. | Feature-gated by `LicenseTier::Studio` (`encrypted_apak: true`) in `crates/aether-host/src/license.rs`. |

### Offline-Capable Signed License Leases (`aeth_lic_v2`, Ed25519)
Customers hate always-online DRM that locks them out on a flight or studio firewall. Aether uses a compact, cryptographically signed offline lease token shared identically between Node (`saas/entitlements.mjs`) and Rust (`crates/aether-host/src/license.rs`):

```text
aeth_lic_v2.<base64url_no_pad(payload_json)>.<base64url_no_pad(ed25519_sig_64bytes)>
```

- **Asymmetric Ed25519 verification**: the signature covers the UTF-8 bytes of `aeth_lic_v2.<payload_b64>`. Client binaries embed only the 32-byte public verifying key (pure-Rust verifier in `crates/aether-host/src/license.rs`); the private key (`AETHER_LICENSE_PRIVATE_KEY`) stays on the SaaS control plane (`saas/entitlements.mjs`). `aeth_lic_v1` HMAC tokens are rejected.
- **Privacy-safe hardware binding** (optional `machine_id`: first 16 hex chars of `SHA-256(hostname|os|arch)`).
- **Offline grace window**: 14 days (Indie Pro), 30 days (Studio), 90 days (Enterprise) past `expires_at_unix`.
- **Clean Dev vs. Release Switch**: Local development defaults to `AETHER_LICENSE_ENFORCE=0` (`dev_mode: true`). Commercial releases packaged by `package-proprietary-release.ps1` launch with `AETHER_LICENSE_ENFORCE=1`.

---

## 2. Zero-GPU-Cloud-Overhead Unit Economics

Most AI game-engine startups burn $5,000–$50,000/month subsidizing cloud GPUs and LLM/3D-gen API bills. Aether flips the cost structure so **gross margin stays >92%** from customer #1:

1. **Rendering runs 100% on the user's own GPU**:
   - DirectX 12, Vulkan, and Metal hardware ray tracing, 4K Path Tracer, TAA/AetherSR, and Compute Multi-FrameGen execute locally inside `aether-host`. Your GPU hosting cost per user is **$0.00/mo**.
2. **AI Agents & 3D Asset Gen run on the user's own accounts (BYOK)**:
   - `crates/aether-host/src/ai_hub.rs` provides a unified **AI Studio Provider Hub** covering 11 providers:
     - **Coding / Engine Agents**: OpenAI/Codex (`gpt-5.2-codex`), Anthropic/Claude (`claude-sonnet-4-5`), Google/Gemini (`gemini-2.5-pro`), Antigravity Native MCP (`--mcp`), and Local Ollama (`qwen2.5-coder:14b`, $0).
     - **3D / Audio / Skybox Assets**: Meshy AI, Tripo3D, Hyper3D Rodin, ElevenLabs Audio/SFX, Blockade Labs Skybox HDRI, and Local Forge3D / TRELLIS.2 ($0).
   - API keys are stored locally in `%LOCALAPPDATA%\AetherEngine\ai_accounts.json` (never sent to Aether servers, always masked as `msy_••••1234` in UI/JSON).
   - Even with **zero cloud keys or offline**, Aether's built-in deterministic MCP planner and local procedural PBR generators work out of the box.
3. **Tiny SaaS Control Plane (~$10–$25/mo total)**:
   - `saas/server.mjs` only handles Stripe Checkout webhooks, Customer Portal redirects, and Ed25519 license lease minting (`POST /api/license/lease`, `POST /api/license/verify`).
   - A single 256 MB Node instance on Fly.io, Railway, or a $5–$10 VPS behind Cloudflare handles tens of thousands of lease mints per month.

### Illustrative Monthly Cost & Margin Snapshot
| Scale | SaaS Hosting + Domain | Stripe Fees (~2.9% + $0.30) | GPU / AI COGS | Gross Margin |
| --- | --- | --- | --- | --- |
| 10 Indie Pro ($290 MRR) | ~$12 | ~$11 | **$0** | **~92%** |
| 100 Indie Pro + 10 Studio ($3,890 MRR) | ~$20 | ~$145 | **$0** | **~96%** |
| 500 Indie Pro + 50 Studio ($19,450 MRR) | ~$25 | ~$730 | **$0** | **~96%** |

---

## 3. 4-Tier 0%-Royalty Pricing Structure & Optional Upsells

All tiers promise **0% revenue royalty forever** and include **BYOK AI** — removing the #1 objection indie and mid-sized studios have against legacy engines.

| Tier | Price | Royalty | Offline Grace | Key Capabilities & Feature Gates |
| --- | --- | --- | --- | --- |
| **Starter** | **$0 / mo** | 0% | — | Full Aether Studio, DX12/Vulkan RT, BYOK AI agents & Meshy/Tripo, single-scene Unity/Unreal/Godot port, splash watermark on exported builds. |
| **Indie Pro** | **$29 / mo** | 0% | 14 days | Everything in Starter + **watermark-free shipping**, **4K Path Tracer & Ultra Cinema export**, **whole-project Unity/Unreal batch migration**, Ed25519-signed `aeth_lic_v2` offline lease. |
| **Studio** | **$99 / mo / seat** | 0% | 30 days | Everything in Indie Pro + **Console C-ABI targets** (PS5, Xbox, Switch 2, OpenXR VR), **encrypted `.apak` asset packaging**, multi-seat team workspace. |
| **Enterprise** | **Custom** | 0% | 90 days | Everything in Studio + **SSO / SCIM**, **dedicated SLA**, **custom stripped binary builds**, design-partner onboarding & legal schedule. |

### Optional High-Margin Upsell: Aether Credit Packs (Phase 2)
Once core subscriptions are humming, offer optional **prepaid Aether Credit Packs** ($19 / $49 / $149) for teams that want one invoice instead of managing separate Meshy/Tripo/ElevenLabs/OpenAI billing accounts:
- Route credit-pack calls through a thin metered proxy using your wholesale/partner API keys at a transparent 20–30% convenience margin.
- Keep BYOK free on every tier so power users never feel locked in.

---

## 4. Step-by-Step Commercial Launch Checklist

### Phase A — Legal & IP Hygiene (Before Charging Card #1)
- [ ] **Replace `COMMERCIAL.md` stub** with counsel-reviewed **Terms of Service, Privacy Policy, Commercial EULA, and DPA** (for Studio/Enterprise).
- [ ] **Freeze public OSS history**: tag the final historical OSS snapshot clearly, keep `LICENSE-MIT` / `LICENSE-APACHE` intact for historical clarity, and move all commercial development exclusively to the private repository.
- [ ] **Verify third-party notices**: ship third-party crate license attributions (e.g., `wgpu`, `glam`, `sha2`, `serde_json`) inside `COMMERCIAL_EULA.txt` / notices without opening Aether's proprietary code.

### Phase B — Billing & License Control Plane (`saas/server.mjs`)
- [ ] Create live Stripe Products & Prices for **Indie Pro ($29/mo)** and **Studio ($99/mo/seat)** (plus optional annual 2-months-free prices).
- [ ] Configure production secrets on your host (never commit to git):
  - `STRIPE_SECRET_KEY=sk_live_...`
  - `STRIPE_WEBHOOK_SECRET=whsec_...`
  - `STRIPE_PRICE_ID=price_...`
  - `AETHER_LICENSE_PRIVATE_KEY=<Ed25519 private key>` (kept only on `saas/server.mjs`; the matching 32-byte public verifying key is compiled into the client binaries, see `COMMERCIAL.md` section 4).
- [ ] Deploy `saas/server.mjs` to **Fly.io**, **Railway**, or a dedicated VPS behind **Cloudflare Tunnel / TLS** (`https://license.aetherengine.com`).
- [ ] Point Stripe Webhook to `https://license.aetherengine.com/api/webhook` for `checkout.session.completed`, `customer.subscription.updated`, `customer.subscription.deleted`, `invoice.paid`, and `invoice.payment_failed`.
- [ ] Verify `npm run test:saas` passes in CI before every deploy.

### Phase C — Code Signing & Binary Distribution
- [ ] **Windows SmartScreen**: Purchase an **EV Code Signing Certificate** (or Azure Trusted Signing / DigiCert / Sectigo HSM) and sign `dist-release\AetherStudio\aether-host.exe` with `signtool.exe /fd SHA256 /tr http://timestamp.digicert.com /td SHA256` immediately after `package-proprietary-release.ps1` passes the Source-Leak Audit.
- [ ] **macOS Gatekeeper** (when shipping Apple Silicon builds): Enroll in **Apple Developer Program** ($99/yr), sign with `codesign --options runtime --timestamp`, and notarize with `xcrun notarytool submit --wait`.
- [ ] **Release Packaging**: Run `.\scripts\package-proprietary-release.ps1 -Version "1.0.0" -EnforceLicense`, confirm `SOURCE-LEAK AUDIT PASSED`, zip `dist-release\AetherStudio`, and publish to Cloudflare R2 / S3 with signed download URLs gated by `/api/entitlement`.
- [ ] **Smoke-Test Customer Flow**: Checkout -> receive `aeth_...` key -> mint `aeth_lic_v2...` lease -> paste into `AetherStudio` -> verify watermark-free export works offline with Wi-Fi disabled!
