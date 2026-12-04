# Shipping on Windows Playbook (L6 Gate)

## 1. Cook & Provenance Gate (`aether-harness cook-verify`)
- Run `aether-cook.exe --input assets --output build/game.apak --provenance` (or encrypted `.apak` v2 with a 64-hex `AETHER_PAK_KEY`).
- Confirm `provenance_manifest.json` lists every cooked asset's 128-bit `.aether.meta` UUID and Steam/USCO AI disclosure metadata.
- Confirm `aether-harness save-proof` passes atomic SHA-256 save/load/verify + tamper detection.

## 2. Standalone Windows Distribution
- Ship `game.apak` alongside `aether-player.exe` + `run_game.bat` + `provenance_manifest.json`.
- For full desktop installer distribution, run `pipeline/build_windows_suite.ps1` to produce:
  - `AetherStudio-Setup-<ver>-x64.exe` (Inno Setup 6)
  - `AetherStudio-<ver>-x64.msix` (Windows 11 SDK `makeappx.exe`)
  - `SHA256SUMS.txt` + `SUITE_MANIFEST.json`
- Record human-only release tasks (Authenticode code signing, Steamworks depot upload, store page capsules, age rating, tax/payout forms) in `docs/HUMAN_TODO.md` — never fake or skip them.
