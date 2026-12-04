# Aether Engine Commercial License & EULA

> **Lawyer review required.** This document outlines the commercial product licensing, IP protection, and packaging terms for Aether Engine. It is not legal advice and does not constitute a final executed contract until reviewed and approved by company legal counsel prior to commercial GA.

## 1. Dual License Regime (Historical OSS vs. Commercial Product)

| Layer | Terms | Status |
|-------|--------|--------|
| **Historical OSS snapshots** | Dual **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`) | **Irrevocable** for copies already published under those grants |
| **Commercial Engine & SaaS** | Closed-source Commercial License / SaaS Terms (once finalized) | Applies to proprietary binaries (`aether-studio.exe`, `aether-host.exe`, `aether-player.exe`), private repositories, and paid SaaS entitlements |

**Past grants cannot be revoked.** Anyone who lawfully obtained a published commit or tag under `MIT` or `Apache-2.0` may continue to use that historical snapshot under those terms. This file does **not** amend, replace, or narrow `LICENSE-MIT` or `LICENSE-APACHE`.

---

## 2. Commercial Subscription Tiers & 0% Royalty Matrix

All commercial tiers charge **0% revenue royalty** on shipped games and interactive experiences (`royalty_percent: 0`). Subscriptions govern editor/tooling capabilities and seat counts:

| Tier | Monthly Price | Revenue Royalty | Offline Grace Window | Default Seats | Key Capabilities |
|------|---------------|-----------------|----------------------|---------------|------------------|
| **Starter** | **$0 / mo** | **0%** | 0 days (online/dev) | 1 | Full native desktop `aether-studio.exe`, DX12/Vulkan RT rendering, BYOK AI agents & 3D generators, single-scene Unity/Unreal `.aetherport` import, splash watermark on export |
| **Indie Pro** | **$29 / mo** | **0%** | 14 days | 1 | Everything in Starter plus watermark-free commercial export, 4K Path Tracer & Ultra Cinema export, whole-project Unity/Unreal batch `.aetherport` migration, Ed25519-signed `aeth_lic_v2` offline leases |
| **Studio** | **$99 / mo / seat** | **0%** | 30 days | 5 | Everything in Indie Pro plus Console C-ABI targets (PS5 / Xbox / Switch 2 / OpenXR VR), ChaCha20-Poly1305 encrypted `.apak` v2 packaging, multi-seat team workspace |
| **Enterprise** | **Custom** | **0%** | 90 days | 25+ | Everything in Studio plus SSO, dedicated SLA, custom stripped binary builds, and private deployment terms |

---

## 3. Royalty-Free Shippable Runtime (`aether-player.exe`), Encrypted `.apak` v2 & `SHDR`

- **0% Royalty Game Distribution**: Licensed creators may distribute games built with Aether Engine commercially with zero per-copy fees and zero revenue share.
- **Isolated Player Runtime (`aether-player.exe`)**: Links only `aether-core` and `aether-render` — stripping all editor UI (`STUDIO_UI_HTML`), AI agent authoring (`aether-agent` / `aether-host`), blueprint graphs, and engine source code.
- **ChaCha20-Poly1305 Encrypted `.apak` v2**: Cooked asset archives use `.apak` v2 authenticated encryption with per-title 256-bit keys and 96-bit CSPRNG nonces (`crates/aether-render/src/asset_cook.rs`), keeping proprietary game assets encrypted at rest.
- **Precompiled Shader Bytecode (`SHDR`)**: Production packages bundle precompiled `SHDR` (`WGSL` / `SPIR-V` / `DXIL`) shader bytecode at `shaders/precompiled.bundle` and ship zero raw `.wgsl`, `.hlsl`, or `.glsl` source files.

---

## 4. Asymmetric Ed25519 Offline Licensing (`aeth_lic_v2`) & Revocation

- **Token Format**: `aeth_lic_v2.<base64url(payload_json)>.<base64url(ed25519_sig_64bytes)>`
- **Asymmetric Key Separation**: Client binaries (`aether-studio.exe`, `aether-host.exe`) embed **only** the 32-byte Ed25519 public verifying key and verify signatures via a pure-Rust RFC 8032 Ed25519 verifier in `crates/aether-host/src/license.rs` (backed by `sha2::Sha512`). Private signing keys (`AETHER_LICENSE_PRIVATE_KEY`) remain strictly isolated on the SaaS control plane (`saas/`).
- **Offline Grace Windows**: Signed leases carry `issued_at_unix`, `expires_at_unix`, optional `machine_id` binding, and tier-specific `offline_grace_days` (`0` / `14` / `30` / `90` days) so creators can work reliably offline.
- **Revocation Enforcement**: Compromised or canceled leases are published via `/api/license/revocations` and enforced locally when refreshed.

---

## 5. Binary IP Protection, Authenticode Signing & Auto-Updater Integrity

Every proprietary release produced by `scripts/package-proprietary-release.ps1` enforces:
1. **Stripped Thin-LTO Native Binaries**: Compiled via `[profile.release]` (`opt-level = 3`, `lto = "thin"`, `strip = "symbols"`, `codegen-units = 1`, zero `.pdb` debug files shipped).
2. **Windows Authenticode Signing**: Signed with `signtool.exe` (SHA-256 digest; optional RFC 3161 timestamping) and verified `Status == Valid` on `aether-studio.exe`, `aether-host.exe`, and `aether-player.exe` prior to manifest hashing.
3. **Signed Auto-Updater (`scripts/aether-updater.ps1` + `update-manifest.json`)**: `update-manifest.json` is signed over the canonical `aether_update_v1` payload by the SaaS Ed25519 key; `aether-updater.ps1` verifies the Ed25519 signature offline using only the 32-byte public verifying key, checks exact byte counts, SHA-256 digests, and Authenticode validity before atomic replacement.
4. **100% Permissive Dependency Audit**: `cargo metadata --locked --offline` verifies all shipped Rust crates carry permissive licenses (`MIT`, `Apache-2.0`, `BSD-*`, `ISC`, `Zlib`, `0BSD`, `Unlicense`, etc.), and `saas/` carries zero third-party `npm` dependencies (`node_modules` absent).
5. **Source-Leak & Secret Scan**: Verifies zero private keys or dev seeds inside compiled binaries, zero source files (`.rs`, `.wgsl`, `.hlsl`, `.mjs`, `.py`, `.cs`, `.toml`, `.lock`, `.pdb`), and strict UTF-8 no-BOM manifest checksums.

---

## 6. BYOK Privacy & Acceptable Use Restrictions

- **Local-First BYOK Keys**: User API keys for external AI coding agents and 3D/audio generators (OpenAI/Codex, Anthropic/Claude, Google/Gemini, Local Ollama, Meshy AI, Tripo3D, Hyper3D Rodin, ElevenLabs, Skybox, Local Forge3D) are stored locally on the user's machine (`%LOCALAPPDATA%\AetherEngine`) and are never transmitted to Aether servers.
- **Restrictions**: Customers receive compiled binaries only and may not reverse engineer, decompile, disassemble, redistribute raw engine binaries as a competing hosted engine/runtime, or extract/redistribute internal benchmark, evaluation, or scorecard harnesses.
- **Third-Party Software**: Open-source dependencies retain their respective licenses; Aether Engine does not relicense third-party works.

---

## 7. Change Control & Contact

- Company governance, contributor IP inventory, and historical OSS freeze procedures are documented in [`COMPANY.md`](./COMPANY.md).
- Copyright / licensing questions: company counsel (TBD).
