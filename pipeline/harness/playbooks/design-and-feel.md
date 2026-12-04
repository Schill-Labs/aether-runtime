# Design, Opening Clarity & Game Feel Playbook

Adapted for Aether Engine from the Schill Labs evidence-driven game studio methodology.

## 1. Scope Card Rules (Fill `docs/GAME.md` Before Building)
- **One Core Loop:** Name the single 15-second verb loop the player repeats 100+ times. Cut secondary loops until the core loop feels great.
- **First 60 Seconds:** The player must see the objective, perform the core verb, and experience `first_reward` within 60–120 seconds (tracked in `scenarios/opening_smoke.json`).
- **Anti-Hollow Story & Craft:** Never paste generic genre tropes into `docs/GAME.md`. Name a specific emotional promise (`promise_shown`), earn care through playable systems (`care_earned`), let the world respond (`world_answered`), and pay it off (`callback`) — verified via `aether-harness story-proof`.

## 2. Movement & Input Feel (`aether-harness feel`)
- Input-to-motion latency must be **<= 2 frames** at 60 Hz (`dt = 1/60`).
- Every jump, interaction, and impact needs visual + audio confirmation within 1–2 frames.
- Support both keyboard/mouse and gamepad via `config/input_profile.json` (`native_input_profile`).

## 3. Never Claim "It's Fun" Without Human Playtests
- Automated `verify --full` proves stability, determinism, visual quality gates, audio comfort, save/resume, and navmesh reachability.
- Only real human playtests logged via `aether-harness playtest record` and compared via `aether-harness playtest compare` prove fun and opening clarity.
