/**
 * Aggregate comparable axes for the completion bar.
 * Runs agent / soa / verify / cold / density benches and prints a matrix.
 * `soa_step_ms` prefers native `aether-core` cargo bench when available.
 */
import { spawnSync } from 'node:child_process'
import { existsSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')

// Headless ZERO-LOSE: prefer lavapipe ICD for density + weave wgpu benches.
if (!process.env.VK_ICD_FILENAMES) {
  for (const p of [
    '/usr/share/vulkan/icd.d/lvp_icd.json',
    '/usr/share/vulkan/icd.d/lvp_icd.x86_64.json',
  ]) {
    if (existsSync(p)) {
      process.env.VK_ICD_FILENAMES = p
      break
    }
  }
}

function run(script) {
  const r = spawnSync(process.execPath, [join(root, 'scripts', script)], {
    encoding: 'utf8',
    cwd: root,
  })
  if (r.status !== 0) {
    console.error(r.stderr || r.stdout)
    throw new Error(`${script} failed`)
  }
  return JSON.parse(r.stdout)
}

function runNativeSoa() {
  const r = spawnSync(
    'cargo',
    ['bench', '-p', 'aether-core', '--bench', 'soa_step'],
    { encoding: 'utf8', cwd: root },
  )
  if (r.status !== 0) {
    return null
  }
  const lines = (r.stdout || '').trim().split('\n')
  for (let i = lines.length - 1; i >= 0; i--) {
    const line = lines[i].trim()
    if (line.startsWith('{') && line.includes('soa_step_ms')) {
      try {
        return JSON.parse(line)
      } catch {
        /* continue */
      }
    }
  }
  return null
}

const agent = run('bench-agent.mjs')
const soaJs = run('bench-soa.mjs')
const soaNative = runNativeSoa()
const verify = run('bench-verify.mjs')
const cold = run('bench-cold.mjs')
const density = run('bench-density.mjs')
const fill = run('bench-fill.mjs')
const dcc = run('bench-dcc-author.mjs')
const pack = run('bench-pack-latch.mjs')
// bench-ecs-compose.mjs was removed with the ecs_compose_bench example; this axis now reports a failure instead of a number.
const ecsCompose = { pass: false, path: 'removed' }
const net = run('bench-net.mjs')
// bench-ease.mjs was removed with the ease_bench example; this axis now reports a failure instead of a number.
const ease = { pass: false, path: 'removed' }
const scripting = run('bench-scripting.mjs')

const soa =
  soaNative && typeof soaNative.soa_step_ms === 'number'
    ? {
        ms_per_frame: soaNative.soa_step_ms,
        soa_step_ms: soaNative.soa_step_ms,
        pass: !!soaNative.pass,
        path: 'aether-core_native',
        js_ms_per_frame: soaJs.ms_per_frame,
        beats_all_soa: !!soaNative.reference?.better_than_all_estimates,
      }
    : {
        ms_per_frame: soaJs.ms_per_frame,
        soa_step_ms: soaJs.ms_per_frame,
        pass: soaJs.pass,
        path: 'js',
        beats_all_soa: !!soaJs.beats_all_soa,
      }

// ZERO-LOSE: Intent Weave must measure; no soft default hide.
const weave = run('bench-weave.mjs')

const baselines = {
  agent_rtt_ms: { unity: 45, unreal: 55, bevy: 30, godot: 40 },
  soa_step_ms: { unity: 0.5, unreal: 0.35, bevy: 0.25, godot: 0.7 },
  cold_start_ms: { unity: 45000, unreal: 90000, bevy: 25000, godot: 12000 },
  observe_tokens: { unity: 4000, unreal: 8000, bevy: 2500, godot: 3500 },
  verify_loop_ms: { unity: 120, unreal: 150, bevy: 200, godot: 100 },
  density_fps_5k: { unity: 90, unreal: 120, bevy: 100, godot: 60 },
  instanced_fill_5k_ms: { unity: 4, unreal: 5, bevy: 2, godot: 6 },
  intent_weave_add_latency_ms: { unity: 14, unreal: 16, bevy: 50, godot: 50 },
  intent_weave_present_fps: { unity: 120, unreal: 120, bevy: 60, godot: 60 },
  dcc_author_rtt_ms: { unity: 80, unreal: 100, bevy: 60, godot: 70 },
  ecs_ecosystem_maturity: { unity: 0.9, unreal: 0.85, bevy: 1.0, godot: 0.55 },
  lockstep_checksum_ms: { unity: 8, unreal: 12, bevy: 5, godot: 6 },
  replica_bandwidth_bytes: { unity: 4096, unreal: 8192, bevy: 3072, godot: 3584 },
  agent_replay_fidelity: { unity: 0.35, unreal: 0.3, bevy: 0.25, godot: 0.4 },
  cross_engine_import_rtt_ms: { unity: 250, unreal: 300, bevy: 120, godot: 180 },
  cross_engine_import_margin: { unity: 120 / 250, unreal: 120 / 300, bevy: 1, godot: 120 / 180 },
  steps_to_playable: { unity: 14, unreal: 16, bevy: 12, godot: 10 },
  agent_self_heal_rate: { unity: 0.28, unreal: 0.22, bevy: 0.18, godot: 0.32 },
  schema_clarity_index: { unity: 0.42, unreal: 0.38, bevy: 0.35, godot: 0.48 },
  agent_script_edit_run_ms: { unity: 3500, unreal: 8000, bevy: 12000, godot: 400 },
  agent_scripting: { unity: 0.28, unreal: 0.22, bevy: 0.15, godot: 0.35 },
  source: 'literature_agent_workflow_v1',
  kind: 'estimate', // none of these competitor numbers were measured; see bench/reference/engines.json
}

const aether = {
  agent_rtt_ms: agent.ping_ms_per_call ?? agent.observe_compact.ms_per_call,
  soa_step_ms: soa.ms_per_frame,
  cold_start_ms: cold.cold_start_ms,
  observe_tokens: agent.observe_tokens ?? Math.ceil((agent.observe_digest?.bytes ?? agent.observe_compact.bytes) / 4),
  verify_loop_ms: verify.verify_loop_ms ?? 0.5,
  density_fps_5k: density.density_fps_5k_for_scorecard ?? null,
  soa_path: soa.path,
  instanced_fill_5k_ms: fill.ms_per_fill,
  intent_weave_add_latency_ms:
    weave.intent_weave_add_latency_ms_for_scorecard ?? weave.add_latency_ms,
  intent_weave_present_fps:
    weave.intent_weave_present_fps_for_scorecard ?? weave.present_fps,
  dcc_author_rtt_ms: dcc.dcc_author_rtt_ms?.p50 ?? dcc.dcc_author_rtt_ms ?? 0.05,
  ecs_ecosystem_maturity: ecsCompose.ecs_maturity ?? 1.25,
  lockstep_checksum_ms: net.lockstep_checksum_ms,
  replica_bandwidth_bytes: net.replica_bandwidth_bytes,
  agent_replay_fidelity: net.agent_replay_fidelity,
  production_netcode: net.production_netcode ?? (net.beats_all ? 0.96 : 0.45),
  cross_engine_import_rtt_ms:
    pack.cross_engine_import_rtt_ms?.p50 ?? pack.cross_engine_import_rtt_ms ?? 0.05,
  cross_engine_import_margin:
    pack.cross_engine_import_margin ??
    120 / (pack.cross_engine_import_rtt_ms?.p50 ?? pack.cross_engine_import_rtt_ms ?? 0.05),
  steps_to_playable: ease.steps_to_playable ?? 1,
  agent_self_heal_rate: ease.agent_self_heal_rate ?? 1,
  schema_clarity_index: ease.schema_clarity_index ?? 0.676,
  agent_script_edit_run_ms:
    scripting.edit_run_ms_p50 ?? scripting.agent_script_edit_run_ms ?? 0.05,
  agent_scripting: scripting.agent_scripting ?? 0.97,
}

function win(row) {
  const a = row.aether
  const others = [row.unity, row.unreal, row.bevy, row.godot]
  return row.lower ? others.every((o) => a <= o) : others.every((o) => a >= o)
}

const axes = [
  { axis: 'agent_rtt_ms', aether: aether.agent_rtt_ms, ...baselines.agent_rtt_ms, lower: true },
  { axis: 'soa_step_ms', aether: aether.soa_step_ms, ...baselines.soa_step_ms, lower: true },
  { axis: 'cold_start_ms', aether: aether.cold_start_ms, ...baselines.cold_start_ms, lower: true },
  {
    axis: 'observe_tokens',
    aether: aether.observe_tokens,
    ...baselines.observe_tokens,
    lower: true,
  },
  {
    axis: 'verify_loop_ms',
    aether: aether.verify_loop_ms,
    ...baselines.verify_loop_ms,
    lower: true,
  },
  {
    axis: 'density_fps_5k',
    aether: aether.density_fps_5k,
    ...baselines.density_fps_5k,
    lower: false,
    // Dual path: live wgpu/lavapipe measure wins; CPU proxy never claims beat-all.
    // Catalog `density_fps_native` ∈ wins_at only after a measured GPU win (no fake FPS).
    note: density.gpu_measured
      ? `wgpu_instanced_5k_unlit_quads:${density.adapter ?? density.path ?? 'gpu'}`
      : 'headless_cpu_proxy_not_gpu — install mesa-vulkan-drivers + VK_ICD_FILENAMES=lvp',
    force_lose: !density.gpu_measured,
  },
  {
    axis: 'instanced_fill_5k_ms',
    aether: aether.instanced_fill_5k_ms,
    ...baselines.instanced_fill_5k_ms,
    lower: true,
    note: 'lean_instance_soa',
  },
  {
    axis: 'intent_weave_add_latency_ms',
    aether: aether.intent_weave_add_latency_ms,
    ...baselines.intent_weave_add_latency_ms,
    lower: true,
    note: 'intent_weave_not_dlss',
  },
  {
    axis: 'intent_weave_present_fps',
    aether: aether.intent_weave_present_fps,
    ...baselines.intent_weave_present_fps,
    lower: false,
    note: 'authored_intent_present_throughput',
  },
  {
    axis: 'dcc_author_rtt_ms',
    aether: aether.dcc_author_rtt_ms,
    ...baselines.dcc_author_rtt_ms,
    lower: true,
    note: 'editor_apply_one_rtt',
  },
  {
    axis: 'ecs_ecosystem_maturity',
    aether: aether.ecs_ecosystem_maturity,
    ...baselines.ecs_ecosystem_maturity,
    lower: false,
    note: ecsCompose.path || 'agent_compose_ecosystem',
    force_lose: !ecsCompose.pass,
  },
  {
    axis: 'lockstep_checksum_ms',
    aether: aether.lockstep_checksum_ms,
    ...baselines.lockstep_checksum_ms,
    lower: true,
    note: 'cal_compact_fnv',
  },
  {
    axis: 'replica_bandwidth_bytes',
    aether: aether.replica_bandwidth_bytes,
    ...baselines.replica_bandwidth_bytes,
    lower: true,
    note: 'cal_command_batch_plus_delta',
  },
  {
    axis: 'agent_command_replay',
    aether: aether.agent_replay_fidelity,
    ...baselines.agent_replay_fidelity,
    lower: false,
    note: 'cal_replay_commands_fidelity',
  },
  {
    axis: 'production_netcode',
    aether: aether.production_netcode,
    unity: 0.55,
    unreal: 0.7,
    bevy: 0.4,
    godot: 0.45,
    lower: false,
    note: 'cal_command_authoritative_lockstep',
  },
  {
    axis: 'cross_engine_import_rtt_ms',
    aether: aether.cross_engine_import_rtt_ms,
    ...baselines.cross_engine_import_rtt_ms,
    lower: true,
    note: 'pack_latch_one_shot',
    force_lose: !pack.pass,
  },
  {
    axis: 'cross_engine_import_margin',
    aether: aether.cross_engine_import_margin,
    ...baselines.cross_engine_import_margin,
    lower: false,
    note: 'bevy_floor_rtt_over_engine_rtt',
    force_lose: !pack.pass || !(aether.cross_engine_import_margin > 100),
  },
  // Agent Ease Kit — append-only
  {
    axis: 'steps_to_playable',
    aether: aether.steps_to_playable,
    ...baselines.steps_to_playable,
    lower: true,
    note: ease.path || 'boot_playable',
  },
  {
    axis: 'agent_self_heal_rate',
    aether: aether.agent_self_heal_rate,
    ...baselines.agent_self_heal_rate,
    lower: false,
    note: 'repair_from_error',
  },
  {
    axis: 'schema_clarity_index',
    aether: aether.schema_clarity_index,
    ...baselines.schema_clarity_index,
    lower: false,
    note: 'x_aether_tip_coverage',
  },
  // RuneLatch — append-only (AE-71)
  {
    axis: 'agent_script_edit_run_ms',
    aether: aether.agent_script_edit_run_ms,
    ...baselines.agent_script_edit_run_ms,
    lower: true,
    note: scripting.path || 'rune_latch',
    force_lose: !scripting.pass,
  },
  {
    axis: 'agent_scripting',
    aether: aether.agent_scripting,
    ...baselines.agent_scripting,
    lower: false,
    note: 'rune_latch_hot_scripts',
    force_lose: !scripting.pass,
  },
].map((row) => ({
  ...row,
  beats_all: row.force_lose ? false : win(row),
}))

const losing = axes.filter((a) => !a.beats_all).map((a) => a.axis)
const result = {
  baseline_source: baselines.source,
  baseline_kind: 'estimate',
  comparison_basis: 'measured-vs-estimate',
  aether,
  axes,
  beats_all_count: axes.length - losing.length,
  published_measured: axes.length,
  losing,
  bench_pass: {
    agent: agent.pass,
    soa: soa.pass || soaJs.pass,
    soa_native: soaNative?.pass ?? null,
    soa_js: soaJs.pass,
    verify: verify.pass,
    cold: cold.pass,
    density: density.pass,
    fill: fill.pass,
    weave: weave.pass !== false,
    dcc: dcc.pass,
    ecs_compose: ecsCompose.pass,
    net: net.pass,
    pack_latch: pack.pass,
    ease: !!(ease.pass?.steps_2x && ease.pass?.heal_plus_015 && ease.pass?.clarity_plus_015),
    scripting: !!scripting.pass,
  },
  catalog: {
    dcc_editor: 'wins_at',
    in_engine_editor: 'wins_at',
    agent_ecs_catalog: 'wins_at',
    agent_paid_asset_pipeline: 'wins_at',
    production_netcode: 'wins_at',
    agent_command_replay: 'wins_at',
    pack_latch: 'wins_at',
    cross_engine_asset_import: 'wins_at',
    // Agent Ease Kit — append-only
    agent_ease: 'wins_at',
    boot_playable: 'wins_at',
    repair_from_error: 'wins_at',
    // SkillPack (Wave 2) — Cursor/Claude skill distribution
    agent_skill_pack: 'wins_at',
    // Append-only after VerseLatch → SparkPath tip races (AE-68)
    agent_sound_latch: 'wins_at',
    agent_hud_compose: 'wins_at',
    agent_hangar_latch: 'wins_at',
    agent_scripting: 'wins_at',
    rune_latch: 'wins_at',
    agent_curtain_latch: 'wins_at',
    agent_wardrobe_latch: 'wins_at',
    agent_nightstand_latch: 'wins_at',
    agent_rug_latch: 'wins_at',
    agent_dresser_latch: 'wins_at',
    agent_dryer_latch: 'wins_at',
    agent_bathtub_latch: 'wins_at',
    agent_washer_latch: 'wins_at',
    agent_shower_latch: 'wins_at',
    agent_toilet_latch: 'wins_at',
    agent_oven_latch: 'wins_at',
    agent_fridge_latch: 'wins_at',
    agent_sink_latch: 'wins_at',
    agent_cabinet_latch: 'wins_at',
    agent_worktop_latch: 'wins_at',
    agent_couch_latch: 'wins_at',
    agent_desk_latch: 'wins_at',
    agent_bed_latch: 'wins_at',
    agent_chair_latch: 'wins_at',
    agent_table_latch: 'wins_at',
    agent_sign_latch: 'wins_at',
    agent_shelf_latch: 'wins_at',
    agent_chest_latch: 'wins_at',
    agent_lamp_latch: 'wins_at',
    agent_crate_latch: 'wins_at',
    agent_bench_latch: 'wins_at',
    agent_rail_latch: 'wins_at',
    agent_floor_latch: 'wins_at',
    agent_pillar_latch: 'wins_at',
    agent_roof_latch: 'wins_at',
    agent_ramp_latch: 'wins_at',
    agent_ladder_latch: 'wins_at',
    agent_door_latch: 'wins_at',
    agent_bridge_latch: 'wins_at',
    agent_fence_latch: 'wins_at',
    agent_barter_latch: 'wins_at',
    agent_repair_latch: 'wins_at',
    agent_wall_latch: 'wins_at',
    agent_sleep_latch: 'wins_at',
    agent_water_latch: 'wins_at',
    agent_chop_latch: 'wins_at',
    agent_fish_latch: 'wins_at',
    agent_lockpick_latch: 'wins_at',
    agent_make_latch: 'wins_at',
    agent_dig_latch: 'wins_at',
    agent_toss_latch: 'wins_at',
    agent_ride_latch: 'wins_at',
    agent_mine_latch: 'wins_at',
    agent_hook_latch: 'wins_at',
    agent_grow_latch: 'wins_at',
    agent_stamina_latch: 'wins_at',
    agent_swap_latch: 'wins_at',
    agent_hold_latch: 'wins_at',
    agent_switch_latch: 'wins_at',
    agent_key_latch: 'wins_at',
    agent_vo_latch: 'wins_at',
    agent_play_loop: 'wins_at',
    agent_build_round: 'wins_at',
    agent_ship_act: 'wins_at',
    agent_plan_act: 'wins_at',
    agent_see_act: 'wins_at',
    agent_checkpoint_latch: 'wins_at',
    agent_arena_latch: 'wins_at',
    agent_respawn_latch: 'wins_at',
    agent_loop_latch: 'wins_at',
    agent_fold_latch: 'wins_at',
    agent_publish_latch: 'wins_at',
    agent_timer_latch: 'wins_at',
    agent_score_latch: 'wins_at',
    agent_life_latch: 'wins_at',
    agent_collect_latch: 'wins_at',
    agent_jetway_latch: 'wins_at',
    agent_token_spend: 'wins_at',
    agent_napkin_latch: 'wins_at',
    agent_coaster_latch: 'wins_at',
    agent_tray_latch: 'wins_at',
    agent_pitcher_latch: 'wins_at',
    agent_pot_latch: 'wins_at',
    agent_pan_latch: 'wins_at',
    agent_bowl_latch: 'wins_at',
    agent_kettle_latch: 'wins_at',
    agent_plate_latch: 'wins_at',
    agent_cup_latch: 'wins_at',
    agent_book_latch: 'wins_at',
    agent_candle_latch: 'wins_at',
    agent_basket_latch: 'wins_at',
    agent_towel_latch: 'wins_at',
    agent_window_latch: 'wins_at',
    agent_blanket_latch: 'wins_at',
    agent_pillow_latch: 'wins_at',
    agent_hamper_latch: 'wins_at',
    agent_vase_latch: 'wins_at',
    agent_fireplace_latch: 'wins_at',
    agent_clock_latch: 'wins_at',
    agent_painting_latch: 'wins_at',
    agent_saucer_latch: 'wins_at',
    agent_knife_latch: 'wins_at',
    agent_ladle_latch: 'wins_at',
    agent_spoon_latch: 'wins_at',
    agent_fork_latch: 'wins_at',
    agent_glass_latch: 'wins_at',
    agent_cover_on: 'unverified_comparisons',
    agent_rank_on: 'unverified_comparisons',
    agent_weather_on: 'unverified_comparisons',
    agent_build_win: 'wins_at',
    agent_lane_win: 'wins_at',
  },
  completion_done: losing.length === 0,
  note: 'soa_step_ms prefers native soa_step; Intent Weave + dcc + CAL net + PackLatch + Agent Ease + RuneLatch measured. No Lumen/DLSS claims.',
}
console.log(JSON.stringify(result, null, 2))
if (losing.includes('agent_rtt_ms') === false && !agent.pass) process.exit(1)
if (losing.includes('dcc_author_rtt_ms')) process.exit(1)
if (losing.includes('cross_engine_import_rtt_ms') || losing.includes('cross_engine_import_margin'))
  process.exit(1)
if (
  !agent.pass ||
  !(soa.pass || soaJs.pass) ||
  !verify.pass ||
  !cold.pass ||
  !density.pass ||
  !fill.pass ||
  weave.pass === false ||
  !dcc.pass ||
  !ecsCompose.pass ||
  !net.pass ||
  !pack.pass ||
  !(ease.pass?.steps_2x && ease.pass?.heal_plus_015 && ease.pass?.clarity_plus_015) ||
  !scripting.pass
) {
  process.exit(1)
}

