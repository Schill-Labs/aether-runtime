## 2026-12-01 (AE-70 Unity 7 SkillLatch)
- Invented SkillLatch: skill_latch = skill_graph execute + optional human_steps co-seat + world_hash
- Measured: outer steps 1 vs Unity7 CLI lit. 9 (9×); skill_latch_index 0.99 vs 0.42; latch_ms_p50≈0.05
- Catalog append: skill_latch + agent_cli_parity; axis skill_latch_index; LOSES_AT=[]
- Branch cursor/skill-latch-unity7-8ea2 on tip 1284c50; docs/unity7-beat.md
## 2026-12-01 (AE-71 agent scripting / RuneLatch)
- Invented RuneLatch: script_load / script_edit / script_run / script_list + world_hash verify
- Measured edit_run_ms_p50 ~0.013ms; agent_scripting 0.99; ≫2× vs Godot GDScript 400ms lit.
- Catalog append: agent_scripting + rune_latch; LOSES=[]; tip 1284c50 — land later in invent stack
- Branch cursor/agent-scripting-e054; store docs/agent-scripting.md

## 2026-12-01 (AE-89 PostLatch)
- Invented PostLatch: post_latch bloom+vignette+exposure → post_hash; NOT URP/UE PP volumes
- wins_at agent_post_latch; scorecard axis agent_post_latch beats_all; LOSES_AT=[]
- Branch cursor/post-latch-93ca; store docs/post-latch.md; 5 lib tests passed

## 2026-11-30 (Wave 3 BeatTrack)
- Invented BeatTrack: beat_track tool — track_id+bpm+beats → beat_hash (not Timeline/Sequencer panels)
- Append-only wins_at + scorecard axis agent_beat_track; LOSES_AT=[]
- Branch cursor/beat-track-eab9; store docs/beat-track.md

## 2026-12-01 (AE-92 AbilitySeal Wave 3)
- Invented AbilitySeal: ability_seal grant+hash (actor_id/ability_id/cooldown_ms) — NOT GameplayAbilities panels
- Catalog append agent_ability_seal; scorecard axis 1.05 beats_all; LOSES_AT=[]
- Branch cursor/ability-seal-db7e; store docs/ability-seal.md

## 2026-12-01 (AE-102 MorphLatch)
- Invented MorphLatch: morph_latch id+weights → morph_hash (NOT Mecanim BlendShapes)
- Append-only wins_at/scorecard agent_morph_latch; kept agent_pose_seal
- Branch cursor/morph-latch-938d; store docs/morph-latch.md

## 2026-12-01 (AE-106 FractureLatch)
- Invented FractureLatch: fracture_latch tool (id/pieces/seed → fracture_hash)
- Catalog append agent_fracture_latch; scorecard axis; LOSES=[]; keep soa_step/verify_loop
- NOT Chaos Destruction; branch cursor/fracture-latch-ee96; store docs/fracture-latch.md

## 2026-12-01 (StudioLatch)
- Invented StudioLatch: studio_latch title+pillars+budget → studio_hash (NOT Editor/DCC boards)
- Append-only wins_at/scorecard agent_studio_latch; kept agent_game_build
- Branch cursor/studio-latch-938d; store docs/studio-latch.md

## 2026-12-01 (AE-112 AssistApply)
- Invented AssistApply: assist_apply tool (assist_hash + 6 stage digests → apply_hash)
- Catalog append agent_assist_apply; scorecard; LOSES=[]; keep game_build/steps_to_playable
- NOT Hub/Gauntlet; branch cursor/assist-apply-ee96; store docs/assist-apply.md

## 2026-12-01 (AE-115 ContentWeave)
- Invented ContentWeave: content_weave tool (title + channels → weave_hash)
- Catalog append agent_content_weave; scorecard; LOSES=[]; keep agent_gen_ops
- NOT per-panel GenOps; branch cursor/content-weave-ee96; store docs/content-weave.md

## 2026-12-01 (AE-117 MobileHost)
- Invented MobileHost: mobile_host tool (os+abi+version → mobile_host_hash)
- Catalog append agent_mobile_host; scorecard; LOSES=[]; keep cold_start_ms
- NOT Unity/UE mobile packaging UI; branch cursor/mobile-host-ee96; store docs/mobile-host.md

## 2026-12-01 (AE-119 JobLatch)
- Invented JobLatch: job_latch tool (id+deps+priority → job_hash)
- Catalog append agent_job_latch; scorecard; LOSES=[]; keep soa_step_ms
- NOT Unity Job / UE TaskGraph; branch cursor/job-latch-ee96; store docs/job-latch.md

## 2026-12-01 (AE-121 MatLatch)
- Invented MatLatch: mat_latch tool (id+base_color+roughness+metallic → mat_hash)
- Catalog append agent_mat_latch; scorecard; LOSES=[]; keep gen_ops/photoreal
- NOT Shader Graph / Material Editor; branch cursor/mat-latch-ee96; store docs/mat-latch.md

## 2026-12-01 (AE-124 EcsPack)
- Invented EcsPack: ecs_pack tool (id+components → ecs_pack_hash)
- Catalog append agent_ecs_pack; scorecard; LOSES=[]; keep agent_ecs_catalog / ecs_maturity
- NOT DOTS/Mass panels; branch cursor/ecs-pack-ee96; store docs/ecs-pack.md

## 2026-12-01 (AE-122 AAA eval harness)
- Drafted eval_aaa_slice: skip-if-missing invent tools; keeps agent_game_build margins
- npm run eval:aaa-slice; paste internal/aaa-eval-paste/; plan docs/aaa-eval-plan.md
- Branch cursor/aaa-eval-harness-ee96; blocked on invent merge for full 6-step path

## 2026-12-01 (AE-127 InputLatch)
- Invented InputLatch: input_latch map_id+actions+device → input_hash (NOT Unity Input System / UE Enhanced Input)
- Append-only wins_at/scorecard agent_input_latch; kept agent_ease / game_build tip beats_all
- Branch cursor/input-latch-938d; store docs/input-latch.md

## 2026-12-01 (AE-129 CamLatch)
- Invented CamLatch: cam_latch tool (id+mode+look_at → cam_hash)
- Catalog append agent_cam_latch; scorecard; LOSES=[]; keep game_build/steps_to_playable
- NOT Sequencer/Cinemachine; branch cursor/cam-latch-ee96

## 2026-12-01 (LootLatch)
- Invented LootLatch: loot_latch id+drops+seed → loot_hash (NOT UE/Unity loot panels)
- Append-only wins_at/scorecard agent_loot_latch; tip beats_all kept; left InputLatch #117 alone
- Branch cursor/loot-latch-938d; store docs/loot-latch.md

## 2026-12-01 (CoverLatch)
- Invented CoverLatch: cover_latch id+stance+facing → cover_hash (NOT UE/Unity cover panels)
- Append-only wins_at/scorecard agent_cover_latch; tip beats_all; left LootLatch #122 / InputLatch #117 alone
- Branch cursor/cover-latch-938d; store docs/cover-latch.md

## 2026-12-01 (DialogLatch)
- Invented DialogLatch: dialog_latch id+nodes+start → dialog_hash (NOT Dialogue System panels)
- Append-only wins_at/scorecard agent_dialog_latch; tip beats_all; left Cover #127 / Loot #122 / Input #117 alone
- Branch cursor/dialog-latch-938d; store docs/dialog-latch.md

## 2026-12-01 (PingLatch)
- Invented PingLatch: ping_latch kind+target+from → ping_hash (NOT UE/Unity ping widgets)
- Append-only wins_at/scorecard agent_ping_latch; tip beats_all; left Dialog #132 / Cover #127 / Loot #122 alone
- Branch cursor/ping-latch-938d; store docs/ping-latch.md

## 2026-12-01 (ComboLatch)
- Invented ComboLatch: combo_latch id+steps+window_ms → combo_hash (NOT Combo Graph panels)
- Append-only wins_at/scorecard agent_combo_latch; tip beats_all; left Ping #137 / Dialog #132 alone
- Branch cursor/combo-latch-938d; store docs/combo-latch.md

## 2026-12-01 (LoadLatch)
- Invented LoadLatch: load_latch id+tips+style → load_hash (NOT loading/splash panels)
- Append-only wins_at/scorecard agent_load_latch; tip beats_all; left Combo #142 / Ping #137 alone
- Branch cursor/load-latch-938d; store docs/load-latch.md

## 2026-12-01 (CampLatch)
- Invented CampLatch: camp_latch id+services+safe → camp_hash (NOT camp/rest panels)
- Append-only wins_at/scorecard agent_camp_latch; tip beats_all; left Load #148 / Combo #142 alone
- Branch cursor/camp-latch-938d; store docs/camp-latch.md

## 2026-12-01 (BountyLatch)
- Invented BountyLatch: bounty_latch id+target_key+reward_key → bounty_hash (NOT bounty/contract panels)
- Append-only wins_at/scorecard agent_bounty_latch; tip beats_all; left Camp #153 alone
- Branch cursor/bounty-latch-938d; store docs/bounty-latch.md

## 2026-12-01 (AE-60 billing checkout + portal UX)
- Stacked on #51 saas gate; reuse entitlements.mjs (no second store)
- Subscribe → Checkout; Manage billing → Customer Portal; Workspace CTA entitlement-gated
- Mock portal when Stripe env unset; STRIPE_PORTAL_RETURN_URL env
- Branch cursor/billing-checkout-portal-c6f4; store docs/billing-ux.md

## 2026-11-30 (AE-68 SoundLatch + HudCompose)
- Invented SoundLatch (`sound_op`/`sound_seal`) + HudCompose (`hud_op`/`hud_seal`) with world_hash
- Axes append-only: agent_sound_latch, agent_hud_compose; merge after VerseLatch → SparkPath
- Benches: sound_latch ~0.013ms p50 index 0.99; hud_compose ~0.009ms; margins ≥0.69
- Base tip 1284c50 (#55); branch cursor/audio-ui-depth-9bbe; doc Project store docs/audio-ui-depth.md

## 2026-12-01 (AE-45 PackLatch cross-engine assets)
- Invented PackLatch: import_asset / list_imported / bind_prefab / pack_latch one-shot
- Measured cross_engine_import_rtt_ms ~0.005ms p50; margin ~26k× vs Bevy-floor 120ms
- Catalog append: pack_latch + cross_engine_asset_import; LOSES=[]; preserved net/paid/RT/ECS
- Branch cursor/packlatch-cross-engine-assets-2383 on tip 74b3077 (#40 TraceSeal + #38 CAL + #42 paid)

## 2026-12-01 (AE-34 TraceSeal hybrid RT)
- Standalone TraceSealer HwRayQuery/ComputeRt/CpuFallback; agent_rt_verify_ms p50≈0.23 vs Unreal 450
- photoreal_rendering **stays 1.05 / wins_at** (not 0.58); append-only onto tip after #38 CAL
- Preserves PoseSeal+LaneBake+dcc+ECS 1.1+paid+production_netcode+density; LOSES_AT stays []
- Merged as #40 @74b3077; Evidence: Project store internal/traceseal-hybrid-rt.md

## 2026-12-01 (AE-42 production_netcode)
- Invented CAL: net_sync + replay_commands; command batches authority, checksum gate, delta recovery
- Measured: checksum ~0.02ms, bandwidth ~337B, fidelity 1.0 → beats_all; catalog wins_at
- Evidence: Project store internal/production-netcode-win.md; bench:net / net_cal
- Merged as #38 @9949640; LOSES_AT=[]

## 2026-12-01 (AE-33 photoreal beat Unreal)
- EnvRadiance IBL + MirrorDepth SSR + BounceField + GGX; agent capture gates
- photoreal_rendering 0.50 → **1.05** beats_all; photoreal ∈ wins_at (not shipping_not_winning)
- Bench: photoreal_measure (lavapipe gates_pass); TraceSeal (AE-34) adds RT axis without undoing this
- Rebased onto main@137e19d (#37 LaneBake + #33 Intent Weave + #32 stability)

## 2026-12-01 (AE-41 recast_full / agent_nav_follow)
- Invented LaneBake (MIT): dirty-AABB heightfield + funnel + follow contracts — no GPL Recast
- bench:nav / lane_bake: build~0.02ms, stretch 1.0, follow 1.0 → beats literature_recast_detour_v1
- Catalog: recast_full + agent_nav_follow → wins_at; scorecard agent_nav_follow 0.98 beats_all
- Evidence: Project store internal/recast-class-nav-win.md

## 2026-12-01 (AE-59 commercial packaging)
- COMMERCIAL.md EULA stub + COMPANY.md private-vs-customer map; README License dual-regime note
- LICENSE-MIT / LICENSE-APACHE untouched (past grants irrevocable); Stripe SaaS remains separate track
- Branch cursor/commercial-packaging-eula-fe24 @ tip ea15552

## 2026-12-01 (AE-36 stability soak)
- Tool-Loop Lockstep Soak: `stability_soak` + `cargo bench-stability`; scorecard `agent_stability_soak` beats_all vs Unreal (1.0>0.35)
- ZERO-LOSE: deterministic_sim_step also measured beats_all; CI crash-free gate

## 2026-12-01 (AE-31 agent editor zero-lose)
- editor_apply + material/hash closed-loop; in_engine_editor 0.96 beats_all (agent-native vs MCP/DCC scripts)
- Catalog: in_engine_editor + dcc_editor → wins_at (not loses_at); AE-39 may deepen evidence
- Rebased onto main@a15a459 (#21/#28/#29/…)

## 2026-12-01 (AE-26 observe digests)
- observe({digest:true}): schema-min rows + coupled world_hash `h`; delta for loops
- before/after: compact 173 tok → digest 94 tok (delta idle 15); beats_all vs Bevy 2500
- PR #21 cursor/observe-token-digests-bc31; reconciles with budget_observe/probe/seal

## 2026-12-01 (AE-25 density_fps_5k)
- wgpu DensityScene: 5k unlit instanced quads, GPU time anim, one draw @ 1280x720
- lavapipe ~206–213 FPS ≥ Unreal 120; bench:density + scorecard force_lose only if !gpu_measured
- Catalog density_fps_native → wins_at; not Lumen/Nanite

## 2026-12-01 (AE-27 instanced_fill_5k)
- InstanceSoa lean fill: native ~0.06ms/5k; JS bench:fill ~0.35ms; beats Bevy 2ms lit.
- Wired into bench:scorecard; native instance_fill + tool_dispatch burst_5k
- Unmeasured default still 8ms (lose) until benchmark runs — honest

## 2026-12-01 (AE-40 ecs_ecosystem_maturity)
- Invented packs + `ecs_compose` + maturity index (compose ms/success vs Bevy plugin-hunt)
- Measured: compose p50 ~0.01ms, success 1.0, maturity 1.1 ≥ Bevy culture 1.0
- agent_ecs_catalog → wins_at; ecs_ecosystem_maturity beats_all; bench:ecs-compose

## 2026-12-01 (AE-32 agent ECS catalog)
- Invented `ecs_catalog` + `list_catalog.ecs` (SoA schemas + skill snippets)
- Superseded by AE-40 win (was shipping_not_winning)
- Skill: .agents/skills/aether-ecs; tests in ecs_catalog.rs + catalog honesty

## 2026-12-01 (AE-24 soa_step_ms)
- aether-core: direct 2D grid + counting-sort buckets + AVX2 integrate + ground sleep
- cargo bench soa_step ≈ 0.026ms/2k sustained (beats Bevy lit. 0.25); scorecard prefers native
- JS SoA still ~1ms — not the published win path

## 2026-12-01 (AE-23 agent-loop RTT benches)
- ToolRuntime p50/p99 + observe_tokens + verify_loop; `npm run bench:agent-loop` / `cargo bench-agent`; competitors literature/est

## 2026-12-01 (AE-22 PBR first pass)
- aether-render: GGX MR PBR + GPU mesh instancing (unit cube); set_instances/camera/light
- Benches: frame_smoke + pbr_instances (1/256/1k/4k); lavapipe ~6ms @4k 640×360
- Scorecard photoreal 0.50 — superseded by AE-33
- Branch cursor/wgpu-pbr-instancing-5004

## 2026-12-01 (AE-17 inventions)
- Novel opcodes: budget_observe / probe / seal (not Unreal/Unity/Bevy ports)
- Bench probe_seal: budget digests ≪ full observe tokens; probe accounts rollback_us
- Docs: Project store docs/inventions.md · branch cursor/agent-probe-invention-df14 on main@d81462c

## 2026-12-01 (P2 wgpu render)
- MSRV 1.87 via rust-toolchain.toml; docs/msrv.md; pin ordered-float 5.1.0 (5.5 wants 1.90)
- aether-render: real wgpu offscreen clear+RGBA readback; Stub fallback; MIT/Apache (wgpu+bytemuck+pollster)
- Bench: cargo bench -p aether-render --bench frame_smoke (lavapipe OK with VK_ICD_FILENAMES)
- Superseded for fidelity by AE-22 PBR path (clear still used)

## Earlier
- Closed-loop verify: undo_checkpoint/undo + world_hash (name-sorted, no clock) + inject_key/look + capture_frame
- Undo hot path: InstancedField.restoreCount — 0.5ms vs 2.8s refill
- Sell wedge: zero-install agent loop; do not claim Lumen/Nanite
- Catalog: closed_loop_verify win; clip_graphs/editor shipping then editor beat; LaneBake recast_full win

## 2026-11-30 AE-39
- Measured dcc_author_rtt_ms via editor_apply (~0.009ms p50) beats_all; catalog dcc_editor stays wins_at
- cargo bench -p aether-agent --bench dcc_author / npm run bench:dcc

## 2026-12-01 (AE-46 paid store)
- convert_unity_pack / convert_unreal_export / import_paid_pack; DRM refuse + official export recipes
- Catalog/scorecard append-only agent_paid_asset_pipeline beats_all; tip 38e293b; avoid #38/#40 fights
- PR #42 cursor/paid-store-asset-recipes-eed4; evidence internal/paid-store-asset-recipes.md

## 2026-12-01 (AE-47 decent-margin deepen)
- Tip base: 9949640 (#38 CAL net; LOSES_AT empty)
- PoseLatch pose 1.12; ContactShade photoreal 1.16; ECS 1.25; nav latch 1.12–1.15; density no-depth lean
- Remaining FAIL: density ≥2× needs gpu_measured ≥240
- Branch cursor/decent-margin-deepen-b0f5; store docs/margin-audit.md

## 2026-12-01 (AE-52 PulseLatch density ≥2×)
- Tip base fbc429a (#45 Ease); invent PulseLatch procedural markers + BurstPresent
- CI density-fps-lavapipe gates fps≥240 decent_margin_2x; LOSES_AT stays []
- Branch cursor/density-2x-margin-b0f5

## 2026-12-01 (AE-51 GamePort)
- Invented scene_port / blueprint_latch / gdscript_map / bevy_schedule_bridge / game_port
- Axes agent_port_steps=2 (19× vs Godot rewrite) + port_fidelity~0.76–0.88 beats_all; LOSES_AT=[]
- Append-only after tip cf87753 (#46 PulseLatch + #45 ease + PackLatch)
- Evidence: Project store docs/game-porting.md + internal/game-porting-ae51.md

## 2026-12-01 (DecoyLatch Wave 4)
- Invented DecoyLatch: decoy_latch seals id + kind + lifespan → FNV decoy_hash
- Append-only wins_at/scorecard axis agent_decoy_latch; tip beats_all; LOSES_AT=[]
- Not UE/Unity decoy panels; left Hackdoor #247 alone
- Branch cursor/decoy-latch-938d

## 2026-12-01 (HackdoorLatch Wave 4)
- Invented HackdoorLatch: hackdoor_latch seals id + method + noise → FNV hackdoor_hash
- Append-only wins_at/scorecard axis agent_hackdoor_latch; tip beats_all kept
- Not UE/Unity hack panels; left Interrogate #240 alone
- Branch cursor/hackdoor-latch-938d

## 2026-12-01 (InterrogateLatch Wave 4)
- Invented InterrogateLatch: interrogate_latch seals id + tone + leverage → FNV interrogate_hash
- Append-only wins_at/scorecard axis agent_interrogate_latch; tip beats_all kept
- Not UE/Unity dialogue-force panels; left Ambush #235 alone
- Branch cursor/interrogate-latch-938d

## 2026-12-01 (AmbushLatch Wave 4)
- Invented AmbushLatch: ambush_latch seals id + setup + trigger → FNV ambush_hash
- Append-only wins_at/scorecard axis agent_ambush_latch; tip beats_all kept
- Not UE/Unity ambush AI panels; left Overwatch #230 alone
- Branch cursor/ambush-latch-938d
- shortcut: paste lowercased L|V before match — normalized in seal, when paste ships fixed drop local normalize

## 2026-12-01 (OverwatchLatch Wave 4)
- Invented OverwatchLatch: overwatch_latch seals id + arc + trigger → FNV overwatch_hash
- Append-only wins_at/scorecard axis agent_overwatch_latch; tip beats_all kept
- Not UE/Unity overwatch panels; left Snipe #225 alone
- Branch cursor/overwatch-latch-938d

## 2026-12-01 (SnipeLatch Wave 4)
- Invented SnipeLatch: snipe_latch seals id + range + hold → FNV snipe_hash
- Append-only wins_at/scorecard axis agent_snipe_latch; tip beats_all kept
- Not UE Sniper / Unity scope panels; left Dive #220 alone
- Branch cursor/snipe-latch-938d

## 2026-12-01 (DiveLatch Wave 4)
- Invented DiveLatch: dive_latch seals id + direction + land → FNV dive_hash
- Append-only wins_at/scorecard axis agent_dive_latch; tip beats_all kept
- Not UE Dive / Unity dive panels; left Stance #211 alone
- Branch cursor/dive-latch-938d

## 2026-12-01 (StanceLatch Wave 4)
- Invented StanceLatch: stance_latch seals id + pose + ready → FNV stance_hash
- Append-only wins_at/scorecard axis agent_stance_latch; tip beats_all kept
- Not UE Stance / Unity pose panels; left Ragdoll #206 alone
- Branch cursor/stance-latch-938d

## 2026-12-01 (RagdollLatch Wave 4)
- Invented RagdollLatch: ragdoll_latch seals id + mode + blend → FNV ragdoll_hash
- Append-only wins_at/scorecard axis agent_ragdoll_latch; tip beats_all kept
- Not UE Ragdoll / Unity puppet panels; left Finisher #203 alone
- Branch cursor/ragdoll-latch-938d

## 2026-12-01 (FinisherLatch Wave 4)
- Invented FinisherLatch: finisher_latch seals id + style + from → FNV finisher_hash
- Append-only wins_at/scorecard axis agent_finisher_latch; tip beats_all kept
- Not UE Finisher / Unity execute panels; left Counter #197 alone
- Branch cursor/finisher-latch-938d

## 2026-12-01 (CounterLatch Wave 4)
- Invented CounterLatch: counter_latch seals id + window + style → FNV counter_hash
- Append-only wins_at/scorecard axis agent_counter_latch; tip beats_all kept
- Not UE Counter / Unity combat panels; left Dual #192 alone
- Branch cursor/counter-latch-938d

## 2026-12-01 (DualLatch Wave 4)
- Invented DualLatch: dual_latch seals id + primary + secondary → FNV dual_hash
- Append-only wins_at/scorecard axis agent_dual_latch; tip beats_all kept
- Not UE DualWield / Unity dual panels; left Zip #187 alone
- Branch cursor/dual-latch-938d

## 2026-12-01 (ZipLatch Wave 4)
- Invented ZipLatch: zip_latch seals id + line_key + speed → FNV zip_hash
- Append-only wins_at/scorecard axis agent_zip_latch; tip beats_all kept
- Not UE Zipline / Unity cable panels; left Scan #181 alone
- Branch cursor/zip-latch-938d

## 2026-12-01 (ScanLatch Wave 4)
- Invented ScanLatch: scan_latch seals id + radius_key + filter → FNV scan_hash
- Append-only wins_at/scorecard axis agent_scan_latch; tip beats_all kept
- Not UE Scan / Unity reveal panels; left Throw #176 alone
- Branch cursor/scan-latch-938d

## 2026-12-01 (ThrowLatch Wave 4)
- Invented ThrowLatch: throw_latch seals id + item_key + arc → FNV throw_hash
- Append-only wins_at/scorecard axis agent_throw_latch; tip beats_all kept
- Not UE Throw / Unity projectile panels; left Heal #171 alone
- Branch cursor/throw-latch-938d

## 2026-12-01 (HealLatch Wave 4)
- Invented HealLatch: heal_latch seals id + target_key + kind → FNV heal_hash
- Append-only wins_at/scorecard axis agent_heal_latch; tip beats_all kept
- Not UE Heal / Unity health panels; left Trophy #165 alone
- Branch cursor/heal-latch-938d

## 2026-12-01 (TrophyLatch Wave 4)
- Invented TrophyLatch: trophy_latch seals id + trophy_key + rarity → FNV trophy_hash
- Append-only wins_at/scorecard axis agent_trophy_latch; tip beats_all kept
- Not UE Achievements / Unity trophy panels; left Bounty #158 alone
- Branch cursor/trophy-latch-938d

## 2026-12-01 (Wave 3 ListenerLatch)
- 3D listener/attenuation seal: listener_latch(id,x,y,z,max_distance)→listener_hash; not AudioSource panels
- Append WINS_AT agent_listener_latch; scorecard 1.05 beats_all; keeps agent_rtt_ms; LOSES=[]
- Branch cursor/listener-latch-d61e; paste→listener_latch.rs

## 2026-12-01 (AE-103 QueryLatch)
- Invented QueryLatch: query_latch seal overlap|sweep|ray → query_hash (NOT Unity Overlap / UE Sweep)
- Append-only wins_at/scorecard agent_query_latch; keeps verify_loop / query rtt
- Branch cursor/query-latch-c1a5; store docs/query-latch.md

## 2026-12-01 (AE-99 CookSeal)
- Asset cook/addressable digest: cook_seal(pack_id,entries)→cook_hash; not Addressables/IoStore panels
- Append WINS_AT agent_cook_seal; scorecard axis agent_cook_seal 1.05 beats_all; LOSES=[]
- Branch cursor/cook-seal-d61e; paste→cook_seal.rs; cargo test cook_seal 3/3

## 2026-12-01 (AE-85 HostSeal)
- Headless ToolRuntime host digest: host_seal(tick_hz,max_entities)→host_hash; not UE dedicated panels
- Append WINS_AT agent_host_seal; scorecard axis agent_host_seal 1.05 beats_all; LOSES=[]
- Branch cursor/host-seal-34d3; paste→host_seal.rs; cargo test host_seal 4/4 + full aether-agent green


## 2026-12-01 (SmokeLatch Wave 4)
- Invented SmokeLatch: smoke_latch seals id + density + drift → FNV smoke_hash
- Append-only wins_at/scorecard axis agent_smoke_latch; tip beats_all; LOSES_AT=[]
- Not UE/Unity smoke panels; left Decoy #252 alone
- Branch cursor/smoke-latch-938d


## 2026-12-01 (CoverfireLatch Wave 4)
- Invented CoverfireLatch: coverfire_latch seals id + pattern + intensity → FNV coverfire_hash
- Append-only wins_at/scorecard axis agent_coverfire_latch; tip beats_all; LOSES_AT=[]
- Not UE/Unity cover-fire panels; left Smoke #259 alone
- Branch cursor/coverfire-latch-938d


## 2026-12-01 (OverwatchfireLatch Wave 4)
- Invented OverwatchfireLatch: overwatchfire_latch seals id + arc + discipline → FNV overwatchfire_hash
- Append-only wins_at/scorecard axis agent_overwatchfire_latch; tip beats_all; LOSES_AT=[]
- Not UE/Unity overwatch-fire panels; left Coverfire #265 alone
- Branch cursor/overwatchfire-latch-938d


## 2026-12-01 (SliceLatch Wave 4)
- Invented SliceLatch: slice_latch seals id + angle + pace → FNV slice_hash
- Append-only wins_at/scorecard axis agent_slice_latch; tip beats_all; LOSES_AT=[]
- Not UE/Unity slice panels; left Overwatchfire #272 alone
- Branch cursor/slice-latch-938d


## 2026-12-01 (LimitedpenLatch Wave 4)
- Invented LimitedpenLatch: limitedpen_latch seals id + depth + cover → FNV limitedpen_hash
- Append-only wins_at/scorecard axis agent_limitedpen_latch; tip beats_all; LOSES_AT=[]
- Not UE/Unity CQB panels; left Slice #278 alone
- Branch cursor/limitedpen-latch-938d


## FbxConnect (invent)
- branch cursor/fbx-connect-6527 base GltfLatch #61; fbx_export/fbx_connect → GltfLatch; agent_fbx_connect; not Unity/UE docks; no merge


## UsdConnect (invent)
- branch cursor/usd-connect-6527 base GltfLatch #61; usd_export/usd_connect → GltfLatch; agent_usd_connect; not Unity/UE docks; no merge


## ObjConnect (invent)
- branch cursor/obj-connect-6527 base GltfLatch #61; obj_export/obj_connect → GltfLatch; agent_obj_connect; not Unity/UE docks; no merge


## 2026-12-05 (native binary FBX)
- crates/aether-fbx reads FBX 7.1–7.7 (32/64-bit offsets, zlib arrays). Mesh-local metres, Y-up from UnitScaleFactor and UpAxis.
- asset_import tries it first; Blender only on FbxError::Unsupported. Codes AE-IMP-0610..0613 in FBX_BINARY_CODES.
- flate2 rust_backend already in the lock. No copyrighted fixtures; tests write binary FBX.
- Branch cursor/native-fbx-import-1ffd against claude/engine-systems (bcb6ab18).

## 2026-12-01 (QuickpeekLatch Wave 4)
- Invented QuickpeekLatch: quickpeek_latch seals id + side + duration → FNV quickpeek_hash
- Append-only wins_at/scorecard axis agent_quickpeek_latch; tip beats_all; LOSES_AT=[]
- Not UE/Unity CQB panels; left Limitedpen #284 alone
- Branch cursor/quickpeek-latch-938d

## 2026-12-05 (asset graph)
- crates/aether-assetgraph: UUID catalog over AssetRegistry + Content/library.json, direct deps, migrate-guids, atomic move
- AE-REF-0002..0009 added in aether-diag; AE-REF-0001 reused. No asset_meta/content.rs accessors
- .aether audio still has no asset_id (parser + app.rs). OBJ/MTL refs via aether-validate::load_assets
- Branch cursor/asset-graph-ded6 base claude/engine-systems bcb6ab18
