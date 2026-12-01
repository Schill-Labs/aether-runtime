# Handoff: Aether invent stack

Snapshot: 2026-12-01 (America/New_York). Source of truth for order: Project store `docs/invent-stack.md`.

## Goal

Aether beats Unity / Unreal / Bevy / Godot on every published scorecard axis (`scorecard`, `npm run bench:scorecard`, `bench:ease`, `bench:weave`), and agents build playable games better in Aether than anywhere else. Every invent must be a **new agent-native system**, not a copy of a competitor feature (no Lumen/Nanite/DLSS claims). Scorecard zero-lose is necessary, not sufficient: the bar also needs feature parity and agent game-build evidence.

## Current state

- All invent PRs below are **open; none are merged**.
- Merges are **gated on the owner (Mike) saying "merge"**. Do not merge, squash, rebase-and-land, or close any PR without that.
- Most PRs are CI green; #309 Attic, #310 Courtyard, #311 Alley are mid-flight.
- #67 VerseLatch is closed (duplicate of #59).

## Rule: merges wait for the owner

Only merge after Mike explicitly says **merge**. Then squash in the order below, rebasing append-only between each (resolve conflicts by keeping both sides' additions; never drop another invent's registrations).

## Merge order

| # | PR | Invent | Branch | Notes |
|---|----|--------|--------|-------|
| 1 | [#59](https://github.com/daschill/aether-runtime/pull/59) | VerseLatch | `cursor/verse-latch-paste` | UE6 Verse/MCP beat (CI green) |
| 2 | [#60](https://github.com/daschill/aether-runtime/pull/60) | SparkPath | `cursor/spark-path-paste` | Unity Spark beat (on #59 tip) |
| 3 | [#62](https://github.com/daschill/aether-runtime/pull/62) | JointLatch | `cursor/joint-latch-physics-anim-9567` | physics joints (on #59 tip; CI green) |
| 4 | [#56](https://github.com/daschill/aether-runtime/pull/56) | SoundLatch + HudCompose | `cursor/audio-ui-depth-9bbe` | audio/UI (CI green) |
| 5 | [#57](https://github.com/daschill/aether-runtime/pull/57) | SkillLatch | `cursor/skill-latch-unity7-8ea2` | Unity 7 CLI beat (CI green) |
| 6 | [#58](https://github.com/daschill/aether-runtime/pull/58) | RuneLatch | `cursor/agent-scripting-e054` | agent scripting (CI green) |
| 7 | [#61](https://github.com/daschill/aether-runtime/pull/61) | GltfLatch | `cursor/gltf-latch-8738` | Wave 2 mesh bind (CI green) |
| 8 | [#64](https://github.com/daschill/aether-runtime/pull/64) | HeightIntent | `cursor/height-intent-8b8f` | terrain stamp (CI green) |
| 9 | [#65](https://github.com/daschill/aether-runtime/pull/65) | RootSeal | `cursor/root-seal-45b5` | locomotion hash (CI green) |
| 10 | [#66](https://github.com/daschill/aether-runtime/pull/66) | BounceField++ | `cursor/bounce-field-gi-seal-ed0c` | GI seal (CI green; not Lumen) |
| 11 | [#68](https://github.com/daschill/aether-runtime/pull/68) | ClusterLatch | `cursor/cluster-latch-d308` | dense mesh (CI green; not Nanite) |
| 12 | [#69](https://github.com/daschill/aether-runtime/pull/69) | WireLatch | `cursor/wire-latch-2070` | transport + CAL (CI green) |
| 13 | [#70](https://github.com/daschill/aether-runtime/pull/70) | ShadeSeal | `cursor/shade-seal-ao-contact-5b67` | contact AO (CI green) |
| 14 | [#71](https://github.com/daschill/aether-runtime/pull/71) | HostSeal | `cursor/host-seal-34d3` | headless host (CI green) |
| 15 | [#72](https://github.com/daschill/aether-runtime/pull/72) | VolumeIntent | `cursor/volume-intent-fog-129a` | fog/volume field |
| 16 | [#73](https://github.com/daschill/aether-runtime/pull/73) | CueSeal | `cursor/cue-seal-ccd6` | audio cue recipes (CI green) |
| 17 | [#74](https://github.com/daschill/aether-runtime/pull/74) | PrefabSeal | `cursor/prefab-seal-bcaa` | instance bind+hash (CI green) |
| 18 | [#75](https://github.com/daschill/aether-runtime/pull/75) | PostLatch | `cursor/post-latch-93ca` | post recipe+hash (CI green) |
| 19 | [#76](https://github.com/daschill/aether-runtime/pull/76) | PlaytestCritic | `cursor/playtest-critic-ship-7063` | fail→repair (CI green) |
| 20 | [#77](https://github.com/daschill/aether-runtime/pull/77) | BeatTrack | `cursor/beat-track-eab9` | timeline seal (CI green) |
| 21 | [#78](https://github.com/daschill/aether-runtime/pull/78) | AbilitySeal | `cursor/ability-seal-db7e` | GAS-class grants (CI green) |
| 22 | [#79](https://github.com/daschill/aether-runtime/pull/79) | SkillPack | `cursor/skill-pack-agent-9bc7` | official agent skills (CI green) |
| 23 | [#80](https://github.com/daschill/aether-runtime/pull/80) | IkIntent | `cursor/ik-intent-0c11` | IK goals+seal (CI green) |
| 24 | [#81](https://github.com/daschill/aether-runtime/pull/81) | ShaderIntent | `cursor/shader-intent-c74f` | sandboxed WGSL (CI green) |
| 25 | [#82](https://github.com/daschill/aether-runtime/pull/82) | TraceDigest | `cursor/trace-digest-00cf` | profile digest (CI green) |
| 26 | [#83](https://github.com/daschill/aether-runtime/pull/83) | BusLatch | `cursor/bus-latch-1153` | audio bus mix (CI green) |
| 27 | [#84](https://github.com/daschill/aether-runtime/pull/84) | WheelLatch | `cursor/wheel-latch-9467` | vehicle wheels (CI green) |
| 28 | [#85](https://github.com/daschill/aether-runtime/pull/85) | DriveLatch | `cursor/drive-latch-0ac2` | character drive (CI green) |
| 29 | [#86](https://github.com/daschill/aether-runtime/pull/86) | SoftIntent | `cursor/soft-intent-cloth-be8f` | soft-body/cloth (CI green) |
| 30 | [#87](https://github.com/daschill/aether-runtime/pull/87) | VfxLatch | `cursor/vfx-latch-5623` | particle VFX (CI green) |
| 31 | [#88](https://github.com/daschill/aether-runtime/pull/88) | ShipLatch | `cursor/ship-latch-6134` | publish digest (CI green) |
| 32 | [#89](https://github.com/daschill/aether-runtime/pull/89) | CookSeal | `cursor/cook-seal-d61e` | asset cook digest (CI green) |
| 33 | [#90](https://github.com/daschill/aether-runtime/pull/90) | MorphLatch | `cursor/morph-latch-938d` | blendshape weights (CI green) |
| 34 | [#91](https://github.com/daschill/aether-runtime/pull/91) | FoliageLatch | `cursor/foliage-latch-fb3d` | foliage scatter (CI green) |
| 35 | [#92](https://github.com/daschill/aether-runtime/pull/92) | MusicLatch | `cursor/music-latch-b1f4` | adaptive music stems |
| 36 | [#93](https://github.com/daschill/aether-runtime/pull/93) | QueryLatch | `cursor/query-latch-c1a5` | spatial query seal (CI green) |
| 37 | [#94](https://github.com/daschill/aether-runtime/pull/94) | PoseLatch++ | `cursor/pose-latch-plus-03f1` | extended joints (CI green) |
| 38 | [#95](https://github.com/daschill/aether-runtime/pull/95) | LocaleLatch | `cursor/locale-latch-1d16` | string tables (CI green) |
| 39 | [#96](https://github.com/daschill/aether-runtime/pull/96) | ListenerLatch | `cursor/listener-latch-d61e` | spatial listener (CI green) |
| 40 | [#97](https://github.com/daschill/aether-runtime/pull/97) | HostPack | `cursor/host-pack-6134` | desktop host packaging (CI green) |
| 41 | [#98](https://github.com/daschill/aether-runtime/pull/98) | FractureLatch | `cursor/fracture-latch-ee96` | destruction seal (CI green) |
| 42 | [#99](https://github.com/daschill/aether-runtime/pull/99) | AssistLatch | `cursor/assist-latch-aaa-d0d8` | AAA vertical-slice one-shot (CI green) |
| 43 | [#100](https://github.com/daschill/aether-runtime/pull/100) | GenrePack | `cursor/genre-pack-fb3d` | genre recipe kits (CI green) |
| 44 | [#101](https://github.com/daschill/aether-runtime/pull/101) | StudioLatch | `cursor/studio-latch-938d` | AAA content director (CI green) |
| 45 | [#102](https://github.com/daschill/aether-runtime/pull/102) | SliceGate | `cursor/slice-gate-b1f4` | slice acceptance (CI green) |
| 46 | [#103](https://github.com/daschill/aether-runtime/pull/103) | AssistApply | `cursor/assist-apply-ee96` | assist stage apply (CI green) |
| 47 | [#104](https://github.com/daschill/aether-runtime/pull/104) | ContentWeave | `cursor/content-weave-ee96` | content batch weave (CI green) |
| 48 | [#105](https://github.com/daschill/aether-runtime/pull/105) | ShipArtifact | `cursor/ship-artifact-6134` | publish artifact digest (CI green) |
| 49 | [#106](https://github.com/daschill/aether-runtime/pull/106) | MobileHost | `cursor/mobile-host-ee96` | mobile package seal (CI green) |
| 50 | [#107](https://github.com/daschill/aether-runtime/pull/107) | XrLatch | `cursor/xr-latch-6134` | XR session seal (CI green) |
| 51 | [#108](https://github.com/daschill/aether-runtime/pull/108) | JobLatch | `cursor/job-latch-ee96` | deferred job schedule (CI green) |
| 52 | [#109](https://github.com/daschill/aether-runtime/pull/109) | LineLatch | `cursor/line-latch-6134` | dialogue/VO bind |
| 53 | [#110](https://github.com/daschill/aether-runtime/pull/110) | MatLatch | `cursor/mat-latch-ee96` | PBR material recipes (CI green) |
| 54 | [#111](https://github.com/daschill/aether-runtime/pull/111) | HudBind | `cursor/hud-bind-6134` | HUD data bindings |
| 55 | [#112](https://github.com/daschill/aether-runtime/pull/112) | EcsPack | `cursor/ecs-pack-ee96` | ECS composition packs (CI green) |
| 56 | [#113](https://github.com/daschill/aether-runtime/pull/113) | MarketLatch | `cursor/market-latch-6134` | marketplace pack import |
| 57 | [#114](https://github.com/daschill/aether-runtime/pull/114) | AAA slice eval | `cursor/aaa-eval-harness-ee96` | skip-until-tip harness (not invent; evidence) |
| 58 | [#115](https://github.com/daschill/aether-runtime/pull/115) | QuestLatch | `cursor/quest-latch-fb3d` | objective/quest seal |
| 59 | [#116](https://github.com/daschill/aether-runtime/pull/116) | SaveLatch | `cursor/save-latch-b1f4` | save/load slot seal |
| 60 | [#117](https://github.com/daschill/aether-runtime/pull/117) | InputLatch | `cursor/input-latch-938d` | action map seal |
| 61 | [#118](https://github.com/daschill/aether-runtime/pull/118) | CamLatch | `cursor/cam-latch-ee96` | cinematic camera seal |
| 62 | [#119](https://github.com/daschill/aether-runtime/pull/119) | InvLatch | `cursor/inv-latch-b1f4` | inventory/loadout seal |
| 63 | [#120](https://github.com/daschill/aether-runtime/pull/120) | CutLatch | `cursor/cut-latch-6134` | cutscene seal |
| 64 | [#121](https://github.com/daschill/aether-runtime/pull/121) | ZoneLatch | `cursor/zone-latch-fb3d` | streaming zone seal |
| 65 | [#122](https://github.com/daschill/aether-runtime/pull/122) | LootLatch | `cursor/loot-latch-938d` | drop table seal |
| 66 | [#123](https://github.com/daschill/aether-runtime/pull/123) | AiLatch | `cursor/ai-latch-ee96` | NPC habit seal |
| 67 | [#124](https://github.com/daschill/aether-runtime/pull/124) | CraftLatch | `cursor/craft-latch-b1f4` | craft recipe seal |
| 68 | [#125](https://github.com/daschill/aether-runtime/pull/125) | TradeLatch | `cursor/trade-latch-6134` | trade/economy seal |
| 69 | [#126](https://github.com/daschill/aether-runtime/pull/126) | WeatherLatch | `cursor/weather-latch-fb3d` | weather/atmosphere seal |
| 70 | [#127](https://github.com/daschill/aether-runtime/pull/127) | CoverLatch | `cursor/cover-latch-938d` | cover stance seal |
| 71 | [#128](https://github.com/daschill/aether-runtime/pull/128) | ReplayLatch | `cursor/replay-latch-b1f4` | demo/replay seal |
| 72 | [#129](https://github.com/daschill/aether-runtime/pull/129) | PerkLatch | `cursor/perk-latch-6134` | progression/perk seal |
| 73 | [#130](https://github.com/daschill/aether-runtime/pull/130) | MatchLatch | `cursor/match-latch-ee96` | match session seal |
| 74 | [#131](https://github.com/daschill/aether-runtime/pull/131) | CrowdLatch | `cursor/crowd-latch-fb3d` | crowd density seal |
| 75 | [#132](https://github.com/daschill/aether-runtime/pull/132) | DialogLatch | `cursor/dialog-latch-938d` | dialogue graph seal |
| 76 | [#133](https://github.com/daschill/aether-runtime/pull/133) | BuildLatch | `cursor/build-latch-b1f4` | modular place seal |
| 77 | [#134](https://github.com/daschill/aether-runtime/pull/134) | EmoteLatch | `cursor/emote-latch-6134` | gesture/emote seal |
| 78 | [#135](https://github.com/daschill/aether-runtime/pull/135) | MapLatch | `cursor/map-latch-fb3d` | minimap/marker seal |
| 79 | [#136](https://github.com/daschill/aether-runtime/pull/136) | PartyLatch | `cursor/party-latch-ee96` | party/squad seal |
| 80 | [#137](https://github.com/daschill/aether-runtime/pull/137) | PingLatch | `cursor/ping-latch-938d` | world ping seal |
| 81 | [#138](https://github.com/daschill/aether-runtime/pull/138) | PhotoLatch | `cursor/photo-latch-b1f4` | photo-mode seal |
| 82 | [#139](https://github.com/daschill/aether-runtime/pull/139) | HintLatch | `cursor/hint-latch-fb3d` | tutorial/hint seal |
| 83 | [#140](https://github.com/daschill/aether-runtime/pull/140) | TrailLatch | `cursor/trail-latch-6134` | trail/breadcrumb seal |
| 84 | [#141](https://github.com/daschill/aether-runtime/pull/141) | RadarLatch | `cursor/radar-latch-ee96` | proximity radar seal |
| 85 | [#142](https://github.com/daschill/aether-runtime/pull/142) | ComboLatch | `cursor/combo-latch-938d` | combat combo seal |
| 86 | [#143](https://github.com/daschill/aether-runtime/pull/143) | StashLatch | `cursor/stash-latch-b1f4` | stash/bank seal |
| 87 | [#144](https://github.com/daschill/aether-runtime/pull/144) | BoostLatch | `cursor/boost-latch-fb3d` | buff/boost seal |
| 88 | [#145](https://github.com/daschill/aether-runtime/pull/145) | WaveLatch | `cursor/wave-latch-6134` | encounter wave seal |
| 89 | [#146](https://github.com/daschill/aether-runtime/pull/146) | GateLatch | `cursor/gate-latch-ee96` | progress gate seal |
| 90 | [#147](https://github.com/daschill/aether-runtime/pull/147) | FarmLatch | `cursor/farm-latch-b1f4` | gather node seal |
| 91 | [#148](https://github.com/daschill/aether-runtime/pull/148) | LoadLatch | `cursor/load-latch-938d` | loading screen seal |
| 92 | [#149](https://github.com/daschill/aether-runtime/pull/149) | DockLatch | `cursor/dock-latch-fb3d` | vehicle dock seal |
| 93 | [#150](https://github.com/daschill/aether-runtime/pull/150) | RankLatch | `cursor/rank-latch-6134` | XP/rank seal |
| 94 | [#151](https://github.com/daschill/aether-runtime/pull/151) | ToastLatch | `cursor/toast-latch-ee96` | toast/notification seal |
| 95 | [#152](https://github.com/daschill/aether-runtime/pull/152) | SlotLatch | `cursor/slot-latch-b1f4` | equipment slot seal |
| 96 | [#153](https://github.com/daschill/aether-runtime/pull/153) | CampLatch | `cursor/camp-latch-938d` | rest site seal |
| 97 | [#154](https://github.com/daschill/aether-runtime/pull/154) | MountLatch | `cursor/mount-latch-fb3d` | ride/mount seal |
| 98 | [#155](https://github.com/daschill/aether-runtime/pull/155) | ShopLatch | `cursor/shop-latch-6134` | vendor shop seal |
| 99 | [#156](https://github.com/daschill/aether-runtime/pull/156) | TravelLatch | `cursor/travel-latch-b1f4` | fast-travel seal |
| 100 | [#157](https://github.com/daschill/aether-runtime/pull/157) | StealthLatch | `cursor/stealth-latch-ee96` | stealth seal |
| 101 | [#158](https://github.com/daschill/aether-runtime/pull/158) | BountyLatch | `cursor/bounty-latch-938d` | bounty seal |
| 102 | [#159](https://github.com/daschill/aether-runtime/pull/159) | PetLatch | `cursor/pet-latch-fb3d` | companion/pet seal |
| 103 | [#160](https://github.com/daschill/aether-runtime/pull/160) | CodexLatch | `cursor/codex-latch-6134` | lore/codex seal |
| 104 | [#161](https://github.com/daschill/aether-runtime/pull/161) | SwimLatch | `cursor/swim-latch-b1f4` | swim/dive seal |
| 105 | [#162](https://github.com/daschill/aether-runtime/pull/162) | ClimbLatch | `cursor/climb-latch-ee96` | climb/mantle seal |
| 106 | [#163](https://github.com/daschill/aether-runtime/pull/163) | ParryLatch | `cursor/parry-latch-fb3d` | parry/block seal |
| 107 | [#164](https://github.com/daschill/aether-runtime/pull/164) | SpectateLatch | `cursor/spectate-latch-6134` | spectate seal |
| 108 | [#165](https://github.com/daschill/aether-runtime/pull/165) | TrophyLatch | `cursor/trophy-latch-938d` | achievement seal |
| 109 | [#166](https://github.com/daschill/aether-runtime/pull/166) | GlideLatch | `cursor/glide-latch-b1f4` | glide/soar seal |
| 110 | [#167](https://github.com/daschill/aether-runtime/pull/167) | DashLatch | `cursor/dash-latch-ee96` | dash/dodge seal |
| 111 | [#168](https://github.com/daschill/aether-runtime/pull/168) | AimLatch | `cursor/aim-latch-fb3d` | aim/ADS seal |
| 112 | [#169](https://github.com/daschill/aether-runtime/pull/169) | LockLatch | `cursor/lock-latch-6134` | target-lock seal |
| 113 | [#170](https://github.com/daschill/aether-runtime/pull/170) | ReloadLatch | `cursor/reload-latch-b1f4` | reload/ammo seal |
| 114 | [#171](https://github.com/daschill/aether-runtime/pull/171) | HealLatch | `cursor/heal-latch-938d` | heal/revive seal |
| 115 | [#172](https://github.com/daschill/aether-runtime/pull/172) | MarkLatch | `cursor/mark-latch-ee96` | mark/tag seal |
| 116 | [#173](https://github.com/daschill/aether-runtime/pull/173) | SprintLatch | `cursor/sprint-latch-fb3d` | sprint/stamina seal |
| 117 | [#174](https://github.com/daschill/aether-runtime/pull/174) | VaultLatch | `cursor/vault-latch-6134` | vault/obstacle seal |
| 118 | [#175](https://github.com/daschill/aether-runtime/pull/175) | MeleeLatch | `cursor/melee-latch-b1f4` | melee strike seal |
| 119 | [#176](https://github.com/daschill/aether-runtime/pull/176) | ThrowLatch | `cursor/throw-latch-938d` | throw/lob seal |
| 120 | [#177](https://github.com/daschill/aether-runtime/pull/177) | InteractLatch | `cursor/interact-latch-ee96` | world interact seal |
| 121 | [#178](https://github.com/daschill/aether-runtime/pull/178) | GrappleLatch | `cursor/grapple-latch-b1f4` | grapple/hook seal |
| 122 | [#179](https://github.com/daschill/aether-runtime/pull/179) | CrouchLatch | `cursor/crouch-latch-6134` | crouch/stance seal |
| 123 | [#180](https://github.com/daschill/aether-runtime/pull/180) | PierceLatch | `cursor/pierce-latch-ee96` | pierce ammo seal |
| 124 | [#181](https://github.com/daschill/aether-runtime/pull/181) | ScanLatch | `cursor/scan-latch-938d` | scan/reveal seal |
| 125 | [#182](https://github.com/daschill/aether-runtime/pull/182) | SlideLatch | `cursor/slide-latch-b1f4` | combat slide seal |
| 126 | [#183](https://github.com/daschill/aether-runtime/pull/183) | LeanLatch | `cursor/lean-latch-6134` | cover lean seal |
| 127 | [#184](https://github.com/daschill/aether-runtime/pull/184) | HackLatch | `cursor/hack-latch-fb3d` | terminal/console seal |
| 128 | [#185](https://github.com/daschill/aether-runtime/pull/185) | BraceLatch | `cursor/brace-latch-ee96` | weapon brace seal |
| 129 | [#186](https://github.com/daschill/aether-runtime/pull/186) | RollLatch | `cursor/roll-latch-b1f4` | combat roll seal |
| 130 | [#187](https://github.com/daschill/aether-runtime/pull/187) | ZipLatch | `cursor/zip-latch-938d` | zipline seal |
| 131 | [#188](https://github.com/daschill/aether-runtime/pull/188) | WallrunLatch | `cursor/wallrun-latch-6134` | wall-run seal |
| 132 | [#189](https://github.com/daschill/aether-runtime/pull/189) | CarryLatch | `cursor/carry-latch-fb3d` | carry/pickup seal |
| 133 | [#190](https://github.com/daschill/aether-runtime/pull/190) | FlashLatch | `cursor/flash-latch-ee96` | flashlight seal |
| 134 | [#191](https://github.com/daschill/aether-runtime/pull/191) | PushLatch | `cursor/push-latch-b1f4` | push/pull seal |
| 135 | [#192](https://github.com/daschill/aether-runtime/pull/192) | DualLatch | `cursor/dual-latch-938d` | dual-wield seal |
| 136 | [#193](https://github.com/daschill/aether-runtime/pull/193) | MantleLatch | `cursor/mantle-latch-6134` | mantle/ledge seal |
| 137 | [#194](https://github.com/daschill/aether-runtime/pull/194) | BreathLatch | `cursor/breath-latch-fb3d` | breath-hold seal |
| 138 | [#195](https://github.com/daschill/aether-runtime/pull/195) | KickLatch | `cursor/kick-latch-b1f4` | kick seal |
| 139 | [#196](https://github.com/daschill/aether-runtime/pull/196) | ScopeLatch | `cursor/scope-latch-ee96` | optic/scope seal |
| 140 | [#197](https://github.com/daschill/aether-runtime/pull/197) | CounterLatch | `cursor/counter-latch-938d` | counter/riposte seal |
| 141 | [#198](https://github.com/daschill/aether-runtime/pull/198) | WhistleLatch | `cursor/whistle-latch-6134` | whistle/call seal |
| 142 | [#199](https://github.com/daschill/aether-runtime/pull/199) | DistractLatch | `cursor/distract-latch-b1f4` | distraction seal |
| 143 | [#200](https://github.com/daschill/aether-runtime/pull/200) | FootLatch | `cursor/foot-latch-fb3d` | footstep/surface seal |
| 144 | [#201](https://github.com/daschill/aether-runtime/pull/201) | PinLatch | `cursor/pin-latch-6134` | pin/hold seal |
| 145 | [#202](https://github.com/daschill/aether-runtime/pull/202) | ChargeLatch | `cursor/charge-latch-ee96` | charge/rush seal |
| 146 | [#203](https://github.com/daschill/aether-runtime/pull/203) | FinisherLatch | `cursor/finisher-latch-938d` | finisher seal |
| 147 | [#204](https://github.com/daschill/aether-runtime/pull/204) | BlindLatch | `cursor/blind-latch-fb3d` | blindfire seal |
| 148 | [#205](https://github.com/daschill/aether-runtime/pull/205) | RopeLatch | `cursor/rope-latch-b1f4` | rope swing seal |
| 149 | [#206](https://github.com/daschill/aether-runtime/pull/206) | RagdollLatch | `cursor/ragdoll-latch-938d` | ragdoll seal |
| 150 | [#207](https://github.com/daschill/aether-runtime/pull/207) | HolsterLatch | `cursor/holster-latch-ee96` | holster/draw seal |
| 151 | [#208](https://github.com/daschill/aether-runtime/pull/208) | ProneLatch | `cursor/prone-latch-6134` | prone/crawl seal |
| 152 | [#209](https://github.com/daschill/aether-runtime/pull/209) | BaitLatch | `cursor/bait-latch-b1f4` | lure seal |
| 153 | [#210](https://github.com/daschill/aether-runtime/pull/210) | PeekLatch | `cursor/peek-latch-fb3d` | corner-peek seal |
| 154 | [#211](https://github.com/daschill/aether-runtime/pull/211) | StanceLatch | `cursor/stance-latch-938d` | combat stance seal |
| 155 | [#212](https://github.com/daschill/aether-runtime/pull/212) | VaultUpLatch | `cursor/vault-up-latch-6134` | vault-up seal |
| 156 | [#213](https://github.com/daschill/aether-runtime/pull/213) | StrafeLatch | `cursor/strafe-latch-ee96` | strafe seal |
| 157 | [#214](https://github.com/daschill/aether-runtime/pull/214) | FlinchLatch | `cursor/flinch-latch-b1f4` | flinch/hitreact seal |
| 158 | [#215](https://github.com/daschill/aether-runtime/pull/215) | SteadyLatch | `cursor/steady-latch-fb3d` | steady-aim seal |
| 159 | [#216](https://github.com/daschill/aether-runtime/pull/216) | CoverFireLatch | `cursor/cover-fire-latch-6134` | suppressing fire seal |
| 160 | [#217](https://github.com/daschill/aether-runtime/pull/217) | QuickswapLatch | `cursor/quickswap-latch-b1f4` | quick-swap seal |
| 161 | [#218](https://github.com/daschill/aether-runtime/pull/218) | RecoverLatch | `cursor/recover-latch-fb3d` | get-up/recover seal |
| 162 | [#219](https://github.com/daschill/aether-runtime/pull/219) | JamLatch | `cursor/jam-latch-ee96` | weapon jam seal |
| 163 | [#220](https://github.com/daschill/aether-runtime/pull/220) | DiveLatch | `cursor/dive-latch-938d` | combat dive seal |
| 164 | [#221](https://github.com/daschill/aether-runtime/pull/221) | BurstLatch | `cursor/burst-latch-6134` | burst-fire seal |
| 165 | [#222](https://github.com/daschill/aether-runtime/pull/222) | SpotLatch | `cursor/spot-latch-fb3d` | spot/callout seal |
| 166 | [#223](https://github.com/daschill/aether-runtime/pull/223) | PlantLatch | `cursor/plant-latch-b1f4` | plant/deploy seal |
| 167 | [#224](https://github.com/daschill/aether-runtime/pull/224) | ShieldLatch | `cursor/shield-latch-ee96` | ballistic shield seal |
| 168 | [#225](https://github.com/daschill/aether-runtime/pull/225) | SnipeLatch | `cursor/snipe-latch-938d` | long-range aim seal |
| 169 | [#226](https://github.com/daschill/aether-runtime/pull/226) | BreachLatch | `cursor/breach-latch-fb3d` | door-breach seal |
| 170 | [#227](https://github.com/daschill/aether-runtime/pull/227) | CookLatch | `cursor/cook-latch-b1f4` | grenade-cook seal |
| 171 | [#228](https://github.com/daschill/aether-runtime/pull/228) | TakedownLatch | `cursor/takedown-latch-ee96` | stealth takedown seal |
| 172 | [#229](https://github.com/daschill/aether-runtime/pull/229) | FlankLatch | `cursor/flank-latch-6134` | flank-route seal |
| 173 | [#230](https://github.com/daschill/aether-runtime/pull/230) | OverwatchLatch | `cursor/overwatch-latch-938d` | overwatch hold seal |
| 174 | [#231](https://github.com/daschill/aether-runtime/pull/231) | ClearLatch | `cursor/clear-latch-fb3d` | room-clear seal |
| 175 | [#232](https://github.com/daschill/aether-runtime/pull/232) | ExtractLatch | `cursor/extract-latch-b1f4` | exfil seal |
| 176 | [#233](https://github.com/daschill/aether-runtime/pull/233) | RallyLatch | `cursor/rally-latch-6134` | squad rally seal |
| 177 | [#234](https://github.com/daschill/aether-runtime/pull/234) | ResupplyLatch | `cursor/resupply-latch-ee96` | kit resupply seal |
| 178 | [#235](https://github.com/daschill/aether-runtime/pull/235) | AmbushLatch | `cursor/ambush-latch-938d` | ambush setup seal |
| 179 | [#236](https://github.com/daschill/aether-runtime/pull/236) | TrapLatch | `cursor/trap-latch-6134` | trap place seal |
| 180 | [#237](https://github.com/daschill/aether-runtime/pull/237) | HoldoutLatch | `cursor/holdout-latch-b1f4` | defend-wave seal |
| 181 | [#238](https://github.com/daschill/aether-runtime/pull/238) | FortifyLatch | `cursor/fortify-latch-ee96` | barricade seal |
| 182 | [#239](https://github.com/daschill/aether-runtime/pull/239) | EscortLatch | `cursor/escort-latch-fb3d` | escort/protect seal |
| 183 | [#240](https://github.com/daschill/aether-runtime/pull/240) | InterrogateLatch | `cursor/interrogate-latch-938d` | interrogate seal |
| 184 | [#241](https://github.com/daschill/aether-runtime/pull/241) | ReconLatch | `cursor/recon-latch-6134` | recon sweep seal |
| 185 | [#242](https://github.com/daschill/aether-runtime/pull/242) | LockdownLatch | `cursor/lockdown-latch-ee96` | area lockdown seal |
| 186 | [#243](https://github.com/daschill/aether-runtime/pull/243) | SignalLatch | `cursor/signal-latch-b1f4` | flare/signal seal |
| 187 | [#244](https://github.com/daschill/aether-runtime/pull/244) | HostConnect | `cursor/host-connect-6527` | Claude / Codex / Cursor bridge |
| 188 | [#245](https://github.com/daschill/aether-runtime/pull/245) | DroneLatch | `cursor/drone-latch-6134` | recon drone seal |
| 189 | [#246](https://github.com/daschill/aether-runtime/pull/246) | EvacLatch | `cursor/evac-latch-fb3d` | civilian-evac seal |
| 190 | [#247](https://github.com/daschill/aether-runtime/pull/247) | HackdoorLatch | `cursor/hackdoor-latch-938d` | door-hack seal |
| 191 | [#248](https://github.com/daschill/aether-runtime/pull/248) | BlenderConnect | `cursor/blender-connect-d758` | headless blend→glTF→GltfLatch one-shot |
| 192 | [#250](https://github.com/daschill/aether-runtime/pull/250) | InterceptLatch | `cursor/intercept-latch-fb3d` | intercept/cut-off seal |
| 193 | [#251](https://github.com/daschill/aether-runtime/pull/251) | BreachchargeLatch | `cursor/breachcharge-latch-b1f4` | breaching charge seal |
| 194 | [#252](https://github.com/daschill/aether-runtime/pull/252) | DecoyLatch | `cursor/decoy-latch-938d` | decoy/dummy seal |
| 195 | [#253](https://github.com/daschill/aether-runtime/pull/253) | SuppressLatch | `cursor/suppress-latch-ee96` | area-suppress seal |
| 196 | [#254](https://github.com/daschill/aether-runtime/pull/254) | MedevacLatch | `cursor/medevac-latch-6134` | casualty extract seal |
| 197 | [#255](https://github.com/daschill/aether-runtime/pull/255) | ExfilLatch | `cursor/exfil-latch-fb3d` | extraction-route seal |
| 198 | [#256](https://github.com/daschill/aether-runtime/pull/256) | MayaConnect | `cursor/maya-connect-d758` | one-shot Maya→glTF→GltfLatch (CI green) |
| 199 | [#257](https://github.com/daschill/aether-runtime/pull/257) | FlashbangLatch | `cursor/flashbang-latch-b1f4` | flashbang seal |
| 200 | [#258](https://github.com/daschill/aether-runtime/pull/258) | RappelLatch | `cursor/rappel-latch-ee96` | rappel/descent seal |
| 201 | [#259](https://github.com/daschill/aether-runtime/pull/259) | SmokeLatch | `cursor/smoke-latch-938d` | smoke-screen seal |
| 202 | [#260](https://github.com/daschill/aether-runtime/pull/260) | JamLatch | `cursor/jam-latch-6134` | radio/sensor jam seal |
| 203 | [#261](https://github.com/daschill/aether-runtime/pull/261) | MarkLatch | `cursor/mark-latch-fb3d` | target-mark seal |
| 204 | [#262](https://github.com/daschill/aether-runtime/pull/262) | CloakLatch | `cursor/cloak-latch-b1f4` | stealth-cloak seal |
| 205 | [#263](https://github.com/daschill/aether-runtime/pull/263) | ZbrushConnect | `cursor/zbrush-connect-d758` | one-shot ZBrush→glTF→GltfLatch |
| 206 | [#264](https://github.com/daschill/aether-runtime/pull/264) | BreachsealLatch | `cursor/breachseal-latch-ee96` | post-breach seal-off |
| 207 | [#265](https://github.com/daschill/aether-runtime/pull/265) | CoverfireLatch | `cursor/coverfire-latch-938d` | covering-fire seal |
| 208 | [#266](https://github.com/daschill/aether-runtime/pull/266) | HoudiniConnect | `cursor/houdini-connect-6527` | one-shot Houdini→glTF→GltfLatch |
| 209 | [#267](https://github.com/daschill/aether-runtime/pull/267) | DistractLatch | `cursor/distract-latch-6134` | distraction seal |
| 210 | [#268](https://github.com/daschill/aether-runtime/pull/268) | StunLatch | `cursor/stun-latch-b1f4` | stun/disable seal |
| 211 | [#269](https://github.com/daschill/aether-runtime/pull/269) | ScanLatch | `cursor/scan-latch-fb3d` | area-scan seal |
| 212 | [#270](https://github.com/daschill/aether-runtime/pull/270) | SubstanceConnect | `cursor/substance-connect-d758` | one-shot Substance→glTF→GltfLatch |
| 213 | [#271](https://github.com/daschill/aether-runtime/pull/271) | BreachholdLatch | `cursor/breachhold-latch-ee96` | breach-and-hold seal |
| 214 | [#272](https://github.com/daschill/aether-runtime/pull/272) | OverwatchfireLatch | `cursor/overwatchfire-latch-938d` | overwatch-fire seal |
| 215 | [#273](https://github.com/daschill/aether-runtime/pull/273) | EmpLatch | `cursor/emp-latch-b1f4` | EMP pulse seal |
| 216 | [#274](https://github.com/daschill/aether-runtime/pull/274) | BaitLatch | `cursor/bait-latch-6134` | bait/lure seal |
| 217 | [#275](https://github.com/daschill/aether-runtime/pull/275) | PingLatch | `cursor/ping-latch-fb3d` | ping/sonar seal |
| 218 | [#276](https://github.com/daschill/aether-runtime/pull/276) | FlareLatch | `cursor/flare-latch-b1f4` | illumination flare seal |
| 219 | [#277](https://github.com/daschill/aether-runtime/pull/277) | StackupLatch | `cursor/stackup-latch-ee96` | door-stack seal |
| 220 | [#278](https://github.com/daschill/aether-runtime/pull/278) | SliceLatch | `cursor/slice-latch-938d` | slice/peek-corner seal |
| 221 | [#280](https://github.com/daschill/aether-runtime/pull/280) | DoorwedgeLatch | `cursor/doorwedge-latch-6134` | door-wedge seal |
| 222 | [#281](https://github.com/daschill/aether-runtime/pull/281) | HallclearLatch | `cursor/hallclear-latch-fb3d` | hallway-clear seal |
| 223 | [#282](https://github.com/daschill/aether-runtime/pull/282) | CrisscrossLatch | `cursor/crisscross-latch-fb3d` | crisscross entry seal |
| 224 | [#283](https://github.com/daschill/aether-runtime/pull/283) | ButtonhookLatch | `cursor/buttonhook-latch-6134` | buttonhook entry seal |
| 225 | [#284](https://github.com/daschill/aether-runtime/pull/284) | LimitedpenLatch | `cursor/limitedpen-latch-938d` | limited-penetration seal |
| 226 | [#285](https://github.com/daschill/aether-runtime/pull/285) | FbxConnect | `cursor/fbx-connect-6527` | one-shot FBX→glTF→GltfLatch |
| 227 | [#286](https://github.com/daschill/aether-runtime/pull/286) | MirrorLatch | `cursor/mirror-latch-f99b` | mirror-corner seal |
| 228 | [#287](https://github.com/daschill/aether-runtime/pull/287) | ThresholdLatch | `cursor/threshold-latch-d970` | door-threshold seal |
| 229 | [#288](https://github.com/daschill/aether-runtime/pull/288) | RoomdominateLatch | `cursor/roomdominate-latch-fb3d` | room-dominate seal |
| 230 | [#289](https://github.com/daschill/aether-runtime/pull/289) | DeliberateLatch | `cursor/deliberate-latch-ee96` | deliberate-clear seal |
| 231 | [#290](https://github.com/daschill/aether-runtime/pull/290) | StrongwallLatch | `cursor/strongwall-latch-6134` | strong-wall seal |
| 232 | [#291](https://github.com/daschill/aether-runtime/pull/291) | FatalfunnelLatch | `cursor/fatalfunnel-latch-0b86` | fatal-funnel seal |
| 233 | [#292](https://github.com/daschill/aether-runtime/pull/292) | PieLatch | `cursor/pie-latch-0b86` | pieing seal |
| 234 | [#293](https://github.com/daschill/aether-runtime/pull/293) | DynamicLatch | `cursor/dynamic-latch-f99b` | dynamic-entry seal |
| 235 | [#294](https://github.com/daschill/aether-runtime/pull/294) | CenterfedLatch | `cursor/centerfed-latch-ee96` | center-fed room seal |
| 236 | [#295](https://github.com/daschill/aether-runtime/pull/295) | SqueezeLatch | `cursor/squeeze-latch-d970` | squeeze-point seal |
| 237 | [#296](https://github.com/daschill/aether-runtime/pull/296) | UsdConnect | `cursor/usd-connect-6527` | one-shot USD→glTF→GltfLatch |
| 238 | [#297](https://github.com/daschill/aether-runtime/pull/297) | BoundingLatch | `cursor/bounding-latch-6134` | bounding-overwatch seal |
| 239 | [#298](https://github.com/daschill/aether-runtime/pull/298) | SerpentineLatch | `cursor/serpentine-latch-f99b` | serpentine path seal |
| 240 | [#299](https://github.com/daschill/aether-runtime/pull/299) | CornerclearLatch | `cursor/cornerclear-latch-0b86` | corner-clear seal |
| 241 | [#300](https://github.com/daschill/aether-runtime/pull/300) | HighlowLatch | `cursor/highlow-latch-0b86` | high-low entry seal |
| 242 | [#301](https://github.com/daschill/aether-runtime/pull/301) | ObjConnect | `cursor/obj-connect-6527` | one-shot OBJ→glTF→GltfLatch |
| 243 | [#302](https://github.com/daschill/aether-runtime/pull/302) | CrossdeckLatch | `cursor/crossdeck-latch-f99b` | cross-deck seal |
| 244 | [#303](https://github.com/daschill/aether-runtime/pull/303) | QuickpeekLatch | `cursor/quickpeek-latch-938d` | quick-peek seal |
| 245 | [#304](https://github.com/daschill/aether-runtime/pull/304) | NarrowhallLatch | `cursor/narrowhall-latch-fb3d` | narrow-hall seal |
| 246 | [#305](https://github.com/daschill/aether-runtime/pull/305) | StairwellLatch | `cursor/stairwell-latch-ee96` | stairwell seal |
| 247 | [#306](https://github.com/daschill/aether-runtime/pull/306) | VehicleclearLatch | `cursor/vehicleclear-latch-6134` | vehicle-clear seal |
| 248 | [#307](https://github.com/daschill/aether-runtime/pull/307) | RooftopLatch | `cursor/rooftop-latch-0b86` | rooftop seal |
| 249 | [#308](https://github.com/daschill/aether-runtime/pull/308) | BasementLatch | `cursor/basement-latch-938d` | basement seal |
| 250 | [#309](https://github.com/daschill/aether-runtime/pull/309) | AtticLatch | `cursor/attic-latch-6527` | mid-flight; CI pending |
| 251 | [#310](https://github.com/daschill/aether-runtime/pull/310) | CourtyardLatch | `cursor/courtyard-latch-f99b` | mid-flight; CI pending |
| 252 | [#311](https://github.com/daschill/aether-runtime/pull/311) | AlleyLatch | `cursor/alley-latch-938d` | mid-flight; CI pending |

## How to verify

Per invent (on its branch, or on the tip after each merge):

```bash
cargo test -p aether-agent --lib <name>   # e.g. basement_latch, obj_connect
```

After the merge wave, on main tip:

```bash
npm run bench:scorecard   # every axis must report beats_all (zero lose)
npm run bench:ease
npm run bench:weave
npm run eval:game-build   # agent builds a playable game end to end
npm run eval:aaa-slice    # added by #114; skips until the invent tip is merged
```

## Next steps

1. Wait for Mike's "merge", then run the merge wave in the order above.
2. Re-verify the tip: scorecard `beats_all`, `eval:game-build`, `eval:aaa-slice`.
3. Land CI for [#308 Basement](https://github.com/daschill/aether-runtime/pull/308), then [#309 Attic](https://github.com/daschill/aether-runtime/pull/309), [#310 Courtyard](https://github.com/daschill/aether-runtime/pull/310), [#311 Alley](https://github.com/daschill/aether-runtime/pull/311).
4. DCC work: [#301 ObjConnect](https://github.com/daschill/aether-runtime/pull/301) and [#296 UsdConnect](https://github.com/daschill/aether-runtime/pull/296) (one-shot OBJ/USD → glTF → GltfLatch).
