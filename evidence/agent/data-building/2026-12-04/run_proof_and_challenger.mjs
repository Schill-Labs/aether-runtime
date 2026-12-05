#!/usr/bin/env node
/**
 * Reproducible end-to-end proof and challenger driver for the data-driven definition,
 * transactional inventory, and lattice building systems.
 *
 * Uses ONLY the engine's built-in neutral sample pack (and temporary neutral JSON packs
 * in os.tmpdir() for hot-reload and pack-mismatch tests). Safe for public engine repos.
 *
 * Usage:
 *   node evidence/agent/data-building/2026-12-04/run_proof_and_challenger.mjs
 */

import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync, rmSync, existsSync } from 'node:fs';
import { isAbsolute, join, resolve } from 'node:path';
import { tmpdir } from 'node:os';
import { createInterface } from 'node:readline';

const REPO_ROOT = resolve(process.cwd());
const PACK_ID = 'sample_neutral_pack';
const HOST_BIN = join(
  REPO_ROOT,
  'target',
  'debug',
  process.platform === 'win32' ? 'aether-host.exe' : 'aether-host',
);
const EVIDENCE_DIR = join(REPO_ROOT, 'evidence', 'agent', 'data-building', '2026-12-04');
mkdirSync(EVIDENCE_DIR, { recursive: true });

if (!existsSync(HOST_BIN)) {
  throw new Error(`Host binary not found at ${HOST_BIN}; build with cargo build --locked -p aether-host --bin aether-host`);
}

class HostClient {
  constructor(name, logEntries) {
    this.name = name;
    this.logEntries = logEntries;
    this.nextId = 1;
    this.pending = new Map();
    this.proc = spawn(HOST_BIN, ['--agent-stdio', '--width', '1280', '--height', '720'], {
      cwd: REPO_ROOT,
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.stderr = '';
    this.proc.stderr.on('data', (d) => {
      this.stderr += d.toString();
    });
    this.rl = createInterface({ input: this.proc.stdout });
    this.rl.on('line', (line) => {
      const trimmed = line.trim();
      if (!trimmed) return;
      let msg;
      try {
        msg = JSON.parse(trimmed);
      } catch {
        return;
      }
      const entry = this.pending.get(msg.id);
      if (entry) {
        this.pending.delete(msg.id);
        entry.resolve(msg);
      }
    });
  }

  async call(tool, args = {}) {
    const id = this.nextId++;
    const payload = JSON.stringify({ id, tool, args }) + '\n';
    const msg = await new Promise((resolvePromise, rejectPromise) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        rejectPromise(new Error(`[${this.name}] timeout waiting for ${tool} (stderr: ${this.stderr.slice(-400)})`));
      }, 30000);
      this.pending.set(id, {
        resolve: (m) => {
          clearTimeout(timer);
          resolvePromise(m);
        },
      });
      this.proc.stdin.write(payload);
    });

    if (this.logEntries) {
      const sanitizedArgs = sanitizeValue(args);
      const summary = sanitizeValue(summarizeResult(tool, msg));
      this.logEntries.push({
        process: this.name,
        tool,
        args: sanitizedArgs,
        ok: Boolean(msg.ok),
        summary,
      });
    }
    return msg;
  }

  async callOk(tool, args = {}) {
    const msg = await this.call(tool, args);
    if (!msg.ok) {
      throw new Error(`[${this.name}] ${tool} failed: ${JSON.stringify(msg)}`);
    }
    return msg.result;
  }

  async close() {
    this.rl.close();
    this.proc.stdin.end();
    await new Promise((res) => {
      const t = setTimeout(() => {
        this.proc.kill();
        res();
      }, 3000);
      this.proc.once('exit', () => {
        clearTimeout(t);
        res();
      });
    });
  }
}

function sanitizeValue(v) {
  if (typeof v === 'string') {
    if (isAbsolute(v)) {
      return '<temp_path>';
    }
    return v;
  }
  if (Array.isArray(v)) return v.map(sanitizeValue);
  if (v && typeof v === 'object') {
    const out = {};
    for (const [k, val] of Object.entries(v)) {
      if (k === 'save_dir' || k === 'path') {
        out[k] = typeof val === 'string' && val.startsWith('evidence/') ? val : '<temp_path>';
      } else {
        out[k] = sanitizeValue(val);
      }
    }
    return out;
  }
  return v;
}

function summarizeResult(tool, msg) {
  if (!msg.ok) {
    return { error: String(msg.error || 'error').replace(/(?:[A-Z]:[\\/]|\/)[^\r\n]*?(?=: |$)/gi, '<temp_path>').slice(0, 180) };
  }
  const r = msg.result || {};
  if (tool === 'world_hash') return { hash: r.hash, data_building_hash: r.data_building_hash };
  if (tool === 'capture_frame') return { path: r.path, width: r.width, height: r.height, png_bytes: r.png_bytes };
  if (tool === 'defs_validate') return { valid: r.valid, pack_id: r.pack_id, total_records: r.total_records, counts: r.counts };
  if (tool === 'defs_set_field') return { source: r.explain?.source, before: r.explain?.original_value, after: r.explain?.current_value };
  if (tool === 'build_preview') return { valid: r.preview?.valid, reasons: r.preview?.reasons };
  if (tool === 'build_place') return { id: r.piece?.id, def: r.piece?.piece_def_id, supported: r.piece?.stability?.supported, total_pieces: r.total_pieces };
  if (tool === 'build_place_station') return { id: r.station?.id, def: r.station?.station_def_id };
  if (tool === 'build_damage') {
    if (r.mode === 'hazard') {
      return {
        mode: 'hazard',
        damaged_count: r.report?.damaged_pieces?.length || 0,
        destroyed_ids: r.report?.destroyed_ids || [],
        newly_creaking_ids: r.report?.newly_creaking_ids || [],
      };
    }
    return { mode: 'direct', remaining_hp: r.outcome?.remaining_hp, destroyed: r.outcome?.destroyed };
  }
  if (tool === 'build_repair') return { piece_id: r.piece_id, hp: r.hp, repair_cost: r.repair_cost };
  if (tool === 'build_inspect_stability') return { piece_count: r.piece_count, shelter: r.shelter };
  if (tool === 'native_survival_step') return { shelter_factor: r.vitals?.shelter_factor, collapsed_ids: r.collapsed_ids };
  if (tool === 'native_survival_build') return { collapsed_ids: r.collapsed_ids, total_pieces: r.total_pieces };
  if (tool === 'native_save_slot') return { ok: r.ok, loaded: r.loaded, warnings: r.data_building_warnings };
  if (tool === 'native_save_aether') return { ok: r.ok, data_building_saved: r.data_building_saved };
  if (tool === 'native_load_aether') return { ok: r.ok, data_building_loaded: r.data_building_loaded, warnings: r.data_building_warnings };
  return { ok: r.ok ?? true };
}

function assert(cond, msg) {
  if (!cond) throw new Error(`ASSERTION FAILED: ${msg}`);
}

async function runProof(toolLog) {
  const workDir = join(tmpdir(), `aether_proof_${Date.now()}`);
  const saveSlotDir = join(workDir, 'slots');
  const aetherSavePath = join(workDir, 'cabin_t1.aether');
  mkdirSync(saveSlotDir, { recursive: true });

  const p1 = new HostClient('proof_process_1', toolLog);
  try {
    // 1. Validate built-in neutral sample pack
    const valRes = await p1.callOk('defs_validate', {});
    assert(valRes.valid === true && valRes.pack_id === PACK_ID, 'built-in neutral sample pack must validate');
    const actorContainers = { actor_containers: ['player_1'] };

    // 2. Create player inventory & grant neutral materials
    await p1.callOk('inventory_create', {
      container_id: 'player_1',
      owner_kind: 'player',
      position: [2.5, 0.0, 1.25],
      slot_capacity: 32,
      max_weight_kg: 60.0,
      enforce_weight_cap: false,
    });
    await p1.callOk('inventory_grant', {
      container_id: 'player_1',
      items: [
        { item_id: 'plank', count: 120 },
        { item_id: 'stone_block', count: 10 },
        { item_id: 'iron_bar', count: 10 },
        { item_id: 'fastener', count: 9 },
        { item_id: 'glass_sheet', count: 6 },
        { item_id: 'sealant', count: 4 },
      ],
    });

    // 3. Craft the hearth kit by hand.
    await p1.callOk('craft_execute', {
      recipe_id: 'craft_hearth_kit',
      station_def_id: 'hand',
      actor_container: 'player_1',
    });

    // 4. Preview & place 2x1 Tier 1 neutral cabin (2.5m grid) with open doorway, framed window, and glowing hearth
    const fndPrev = await p1.callOk('build_preview', {
      ...actorContainers,
      piece_def_id: 'foundation_t1',
      cell: [0, 0, 0],
    });
    assert(fndPrev.preview.valid === true, 'foundation preview must be valid');

    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'foundation_t1', cell: [0, 0, 0] });
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'foundation_t1', cell: [1, 0, 0] });

    // Back (North), West, and East walls
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'full_wall_t1', cell: [0, 1, 0], edge_side: 'north' });
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'full_wall_t1', cell: [1, 1, 0], edge_side: 'north' });
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'full_wall_t1', cell: [0, 1, 0], edge_side: 'west' });
    const eastWall = await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'full_wall_t1', cell: [1, 1, 0], edge_side: 'east' });

    // Front (South) facade: open doorway + swung-open door on left cell, framed window + glass pane on right cell
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'doorway_t1', cell: [0, 1, 0], edge_side: 'south' });
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'door_t1', cell: [0, 1, 0], edge_side: 'south', is_open: true });
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'window_frame_t1', cell: [1, 1, 0], edge_side: 'south' });
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'glass_pane', cell: [1, 1, 0], edge_side: 'south' });

    // Sloped roofs over both cells
    const roof0 = await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'sloped_roof_t1', cell: [0, 1, 0], rotation_90: 0 });
    await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'sloped_roof_t1', cell: [1, 1, 0], rotation_90: 0 });

    // Exterior cantilevered awning off the East wall:
    // awning1 at [2,1,0] rests on eastWall (cantilever 0, 100% stability);
    // awning2 at [3,1,0] cantilevers 1 cell off awning1 (cantilever 1, 50% stability).
    const awning1 = await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'floor_t1', cell: [2, 1, 0], rotation_90: 0 });
    const awning2 = await p1.callOk('build_place', { ...actorContainers, piece_def_id: 'floor_t1', cell: [3, 1, 0], rotation_90: 0 });
    assert(awning1.piece.stability.cantilever_cells === 0, 'awning1 rests on east wall');
    assert(awning2.piece.stability.supported === true && awning2.piece.stability.cantilever_cells === 1, 'awning2 must be cantilevered 1 cell');

    // Place glowing hearth inside the cabin directly visible through the open doorway
    const hearth = await p1.callOk('build_place_station', {
      station_def_id: 'hearth',
      position: [1.35, 0.35, 1.05],
      yaw_deg: 0.0,
      consume_item: true,
    });
    assert(hearth.station.station_def_id === 'hearth', 'hearth placed inside sheltered cabin');

    // Verify shelter closure (>= 75% neutral threshold even with open doorway: 9/10 = 90%)
    const inspBefore = await p1.callOk('build_inspect_stability', {
      shelter_pos: [1.35, 1.0, 1.05],
    });
    assert(inspBefore.shelter.is_sheltered === true, 'cabin must be sheltered');
    const survival = await p1.callOk('native_survival_step', { dt_s: 0, player_pos: [1.35, 1.0, 1.05] });
    assert(survival.vitals.shelter_factor === inspBefore.shelter.closure_ratio, 'survival and building must read the same shelter');

    // 5. Capture rendered frame facing the South facade showing doorway, window, and glowing hearth inside
    const capRes = await p1.callOk('capture_frame', {
      path: 'evidence/agent/data-building/2026-12-04/cabin_t1.png',
      width: 1280,
      height: 720,
      camera: {
        eye: [2.3, 2.1, 7.2],
        target: [2.3, 1.4, 1.25],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 48.0,
      },
    });
    assert(capRes.ok === true && capRes.png_bytes > 5000, 'capture_frame must produce a real PNG');

    // 6. Apply storm hazard (corrosive sky hazard + high wind) that damages roof AND breaks a weakened awning support
    // Weaken eastWall first to 20 HP so the 10s high-wind storm destroys it:
    // awning1 drops from 100% (cantilever 0) to 50% (cantilever 1), and awning2 enters Creaking!
    await p1.callOk('build_damage', { piece_id: eastWall.piece.id, damage: 100.0 });
    const storm = await p1.callOk('build_damage', {
      active_sky_hazards: ['corrosive'],
      hazard_intensities: { wind: 75.0 },
      dt_s: 10.0,
    });
    assert(storm.report.destroyed_ids.includes(eastWall.piece.id), 'storm must destroy weakened east wall');
    const awning1After = await p1.callOk('build_inspect_stability', { piece_id: awning1.piece.id });
    assert(
      awning1After.piece.stability.cantilever_cells === 1 && awning1After.piece.stability.stability_pct < 100.0,
      `awning1 stability must drop during storm (got ${JSON.stringify(awning1After.piece.stability)})`,
    );
    const awning2Insp = await p1.callOk('build_inspect_stability', { piece_id: awning2.piece.id });
    assert(
      awning2Insp.piece.state.kind === 'creaking',
      `awning2 must enter creaking after storm destroys its support (got ${JSON.stringify(awning2Insp.piece.state)})`,
    );

    // Legacy damage to a different piece must leave the awning's creak timer untouched.
    await p1.callOk('native_survival_build', { action: 'damage', cell: [0, 0, 0], damage: 1 });
    const awningAfterLegacyDamage = await p1.callOk('build_inspect_stability', { piece_id: awning2.piece.id });
    const sameCreakState = JSON.stringify(awningAfterLegacyDamage.piece.state) === JSON.stringify(awning2Insp.piece.state);
    assert(sameCreakState, 'legacy damage must not step another piece?s creak timer');
    const defaultInventory = await p1.call('inventory_inspect', { container_id: 'player_default' });
    assert(!defaultInventory.ok, 'legacy damage must not create a starter inventory');

    // Step 4.0s (> 3.5s neutral creak_warning_s) -> awning2 collapses into debris + pile!
    const collapseStep = await p1.callOk('build_step', { dt_s: 4.0 });
    assert(collapseStep.tick.collapsed_ids.includes(awning2.piece.id), 'creaking awning2 must collapse after creak timer');

    // Inspect roof HP after storm and repair roof0 back to full 120 HP
    const roofAfterStorm = await p1.callOk('build_inspect_stability', { piece_id: roof0.piece.id });
    const roofHpAfterStorm = roofAfterStorm.piece.hp;
    assert(roofHpAfterStorm < 120.0, 'sky-exposed roof must take storm damage');

    const repaired = await p1.callOk('build_repair', { ...actorContainers, piece_id: roof0.piece.id });
    assert(Math.abs(repaired.hp - 120.0) < 1e-4, 'roof must repair back to 120 HP');

    // 7. Live-edit a tunable and verify provenance
    const liveEdit = await p1.callOk('defs_set_field', {
      kind: 'tunable',
      id: 'building.creak_warning_s',
      field: 'value',
      value: 6.25,
    });
    assert(liveEdit.explain.source === 'live_override', 'live edit must record live_override');

    // 8. Save via BOTH native_save_slot AND native_save_aether, recording world_hash
    const hashP1 = await p1.callOk('world_hash', {});
    await p1.callOk('native_save_slot', {
      action: 'save',
      save_dir: saveSlotDir,
      slot_id: 'neutral_cabin',
    });
    await p1.callOk('native_save_aether', {
      path: aetherSavePath,
    });

    const invAfterP1 = await p1.callOk('inventory_inspect', { container_id: 'player_1' });

    await p1.close();

    // 9. Fresh OS Process 2: reload native_save_slot and verify identical world_hash
    const p2 = new HostClient('proof_process_2_slot', toolLog);
    let hashP2Slot;
    try {
      const slotLoad = await p2.callOk('native_save_slot', {
        action: 'load',
        save_dir: saveSlotDir,
        slot_id: 'neutral_cabin',
      });
      assert(!Object.hasOwn(slotLoad.custom_data, 'aether_data_building_v1'), 'slot reply must omit the building payload');
      hashP2Slot = await p2.callOk('world_hash', {});
      assert(hashP2Slot.hash === hashP1.hash, `slot world_hash mismatch: ${hashP2Slot.hash} != ${hashP1.hash}`);
    } finally {
      await p2.close();
    }

    // 10. Fresh OS Process 3: reload native_save_aether and verify identical world_hash
    const p3 = new HostClient('proof_process_3_aether', toolLog);
    let hashP3Aether;
    try {
      await p3.callOk('native_load_aether', { path: aetherSavePath });
      hashP3Aether = await p3.callOk('world_hash', {});
      assert(hashP3Aether.hash === hashP1.hash, `aether world_hash mismatch: ${hashP3Aether.hash} != ${hashP1.hash}`);
    } finally {
      await p3.close();
    }

    return {
      neutral_pack_counts: valRes.counts,
      neutral_pack_total_records: valRes.total_records,
      capture_frame: {
        path: capRes.path,
        width: capRes.width,
        height: capRes.height,
        png_bytes: capRes.png_bytes,
        sha256: capRes.sha256,
        gpu: capRes.gpu,
        camera_used: capRes.camera_used,
      },
      shelter_closure_ratio: inspBefore.shelter.closure_ratio,
      survival_shelter_factor: survival.vitals.shelter_factor,
      storm_dynamics: {
        roof_hp_after_storm: roofHpAfterStorm,
        repaired_roof_hp: repaired.hp,
        destroyed_support_id: eastWall.piece.id,
        awning1_stability_pct_before: awning1.piece.stability.stability_pct,
        awning1_stability_pct_after: awning1After.piece.stability.stability_pct,
        awning2_entered_creaking: true,
        legacy_damage_preserved_creak_state: sameCreakState,
        awning2_collapsed_after_step: true,
      },
      live_tunable_change: {
        id: 'building.creak_warning_s',
        before: liveEdit.explain.original_value,
        after: liveEdit.explain.current_value,
        source: liveEdit.explain.source,
      },
      inventory_after_process_1: invAfterP1.totals,
      world_hash_process_1: hashP1.hash,
      world_hash_process_2_slot: hashP2Slot.hash,
      world_hash_process_3_aether: hashP3Aether.hash,
      fresh_process_slot_hash_match: hashP1.hash === hashP2Slot.hash,
      fresh_process_aether_hash_match: hashP1.hash === hashP3Aether.hash,
    };
  } finally {
    await p1.close().catch(() => {});
    rmSync(workDir, { recursive: true, force: true });
  }
}

async function runChallenger() {
  const results = [];
  const tempPackDir = join(tmpdir(), `aether_challenger_pack_${Date.now()}`);
  const tempOtherPackDir = join(tmpdir(), `aether_other_pack_${Date.now()}`);
  const tempSaveDir = join(tmpdir(), `aether_challenger_save_${Date.now()}`);
  mkdirSync(tempPackDir, { recursive: true });
  mkdirSync(tempOtherPackDir, { recursive: true });
  mkdirSync(tempSaveDir, { recursive: true });

  const baseNeutralFile = {
    schema_version: 1,
    items: [
      { id: 'plank', display_name: 'Plank', category: 'resource', tier: 1, weight_kg: 1.5, max_stack: 30, raw_material: true, balance_tag: 'N' },
      { id: 'iron_bar', display_name: 'Iron Bar', category: 'refined', tier: 2, weight_kg: 1.8, max_stack: 40, raw_material: false, balance_tag: 'N' },
    ],
    building_tiers: [
      {
        id: 'tier_1',
        tier_index: 1,
        display_name: 'Tier 1',
        wall_max_hp: 120.0,
        sky_hazard_hp_per_s: { corrosive: 2.5 },
        intensity_hazard_thresholds: { wind: 43.0 },
        insulation: 0.4,
        sound_attenuation_db: 10.0,
        tags: ['flammable'],
        cantilever_cells: 1,
        max_storeys: 3,
        wall_cost: [{ item_id: 'plank', count: 4 }],
        build_time_s: 2.0,
        unlock_level: 1,
        balance_tag: 'N',
      },
    ],
    building_pieces: [
      {
        id: 'foundation_t1',
        display_name: 'Foundation T1',
        piece_family: 'foundation',
        tier_id: 'tier_1',
        socket: 'foundation',
        box_extents_m: [2.5, 0.3, 2.5],
        cost_multiple: 1.2,
        is_foundation: true,
        max_slope_deg: 22.0,
        seals_shelter: true,
        balance_tag: 'N',
      },
      {
        id: 'stilt_foundation_t1',
        display_name: 'Stilt T1',
        piece_family: 'stilt_foundation',
        tier_id: 'tier_1',
        socket: 'foundation',
        box_extents_m: [2.5, 0.3, 2.5],
        cost_multiple: 1.8,
        is_foundation: true,
        stilt_reach_m: 3.5,
        max_slope_deg: 22.0,
        seals_shelter: true,
        balance_tag: 'N',
      },
      {
        id: 'full_wall_t1',
        display_name: 'Wall T1',
        piece_family: 'full_wall',
        tier_id: 'tier_1',
        socket: 'edge',
        box_extents_m: [2.5, 2.8, 0.22],
        cost_multiple: 1.0,
        is_structural_vertical: true,
        seals_shelter: true,
        balance_tag: 'N',
      },
      {
        id: 'floor_t1',
        display_name: 'Floor T1',
        piece_family: 'floor',
        tier_id: 'tier_1',
        socket: 'face',
        box_extents_m: [2.5, 0.22, 2.5],
        cost_multiple: 0.9,
        is_horizontal_span: true,
        seals_shelter: true,
        balance_tag: 'N',
      },
    ],
    tunables: [
      { id: 'building.cell_size_m', value: 2.5, min: 1.0, max: 10.0, unit: 'm', description: 'Cell size', balance_tag: 'N', live_editable: true },
      { id: 'building.storey_height_m', value: 2.8, min: 1.5, max: 6.0, unit: 'm', description: 'Storey height', balance_tag: 'N', live_editable: true },
      { id: 'building.creak_warning_s', value: 3.5, min: 0.5, max: 30.0, unit: 's', description: 'Creak timer', balance_tag: 'N', live_editable: true },
      { id: 'building.max_foundation_slope_deg', value: 22.0, min: 0.0, max: 60.0, unit: 'deg', description: 'Slope max', balance_tag: 'N', live_editable: true },
      { id: 'building.stilt_max_reach_m', value: 3.5, min: 0.5, max: 12.0, unit: 'm', description: 'Stilt max', balance_tag: 'N', live_editable: true },
    ],
  };

  writeFileSync(join(tempPackDir, 'neutral_pack.json'), JSON.stringify(baseNeutralFile, null, 2));
  writeFileSync(join(tempOtherPackDir, 'other_pack.json'), JSON.stringify(baseNeutralFile, null, 2));

  const ch = new HostClient('challenger', null);
  try {
    await ch.callOk('defs_load', { path: tempPackDir });

    // Attack 1: Duplicate container IDs underpayment exploit
    await ch.callOk('inventory_create', { container_id: 'dup_p', owner_kind: 'player', slot_capacity: 4 });
    await ch.callOk('inventory_grant', { container_id: 'dup_p', items: [{ item_id: 'plank', count: 3 }] });
    const dupRes = await ch.call('build_place', {
      piece_def_id: 'foundation_t1',
      cell: [10, 0, 10],
      actor_containers: ['dup_p', 'dup_p'],
    });
    const dupAfter = await ch.callOk('inventory_inspect', { container_id: 'dup_p' });
    assert(!dupRes.ok && dupAfter.totals.plank === 3, 'duplicate container IDs must not underpay');
    results.push({ attack: 'duplicate_container_ids_underpay', passed: true });

    // Attack 2: Transfer/craft duplication rollback
    await ch.callOk('inventory_create', { container_id: 'tiny_dst', owner_kind: 'crate', slot_capacity: 1 });
    await ch.callOk('inventory_grant', { container_id: 'tiny_dst', items: [{ item_id: 'iron_bar', count: 40 }] });
    const badXfer = await ch.call('inventory_transfer', {
      action: 'transfer',
      src_container: 'dup_p',
      dst_container: 'tiny_dst',
      item_id: 'plank',
      count: 2,
    });
    const dupCheck = await ch.callOk('inventory_inspect', { container_id: 'dup_p' });
    assert(!badXfer.ok && dupCheck.totals.plank === 3, 'failed transfer must roll back with zero duplication');
    results.push({ attack: 'transfer_rollback_conservation', passed: true });

    // Attack 3: Full-inventory demolish item loss -> spills into world pile
    await ch.callOk('inventory_create', { container_id: 'builder', owner_kind: 'player', slot_capacity: 16 });
    await ch.callOk('inventory_grant', { container_id: 'builder', items: [{ item_id: 'plank', count: 100 }] });
    const placedF = await ch.callOk('build_place', {
      piece_def_id: 'foundation_t1',
      cell: [0, 0, 0],
      actor_containers: ['builder'],
    });
    const remFull = await ch.callOk('build_remove', {
      piece_id: placedF.piece.id,
      refund_container: 'tiny_dst',
    });
    assert(typeof remFull.overflow_pile_id === 'string' && remFull.overflow_pile_id.startsWith('pile_'), 'full container demolish must spill into pile');
    results.push({ attack: 'full_inventory_demolish_spills_to_pile', passed: true });

    // Attack 4: Mid-air placement rejected
    const midair = await ch.callOk('build_preview', {
      piece_def_id: 'full_wall_t1',
      cell: [5, 1, 5],
      edge_side: 'north',
      actor_containers: ['builder'],
    });
    assert(midair.preview.valid === false, 'mid-air wall must be rejected');
    results.push({ attack: 'mid_air_placement_rejected', passed: true });

    // Attack 5: Exceed stability (storey +1, cantilever +1), slope +1, stilt +1
    await ch.callOk('build_place', { piece_def_id: 'foundation_t1', cell: [0, 0, 0], actor_containers: ['builder'] });
    for (let y = 1; y <= 3; y++) {
      await ch.callOk('build_place', { piece_def_id: 'full_wall_t1', cell: [0, y, 0], edge_side: 'north', actor_containers: ['builder'] });
    }
    const overStorey = await ch.callOk('build_preview', { piece_def_id: 'full_wall_t1', cell: [0, 4, 0], edge_side: 'north', actor_containers: ['builder'] });
    assert(overStorey.preview.valid === false, 'storey +1 must fail');

    await ch.callOk('build_place', { piece_def_id: 'floor_t1', cell: [0, 1, 0], actor_containers: ['builder'] });
    await ch.callOk('build_place', { piece_def_id: 'floor_t1', cell: [1, 1, 0], actor_containers: ['builder'] });
    const overCant = await ch.callOk('build_preview', { piece_def_id: 'floor_t1', cell: [2, 1, 0], actor_containers: ['builder'] });
    assert(overCant.preview.valid === false, 'cantilever +1 must fail');

    const overSlope = await ch.callOk('build_preview', {
      piece_def_id: 'foundation_t1',
      free_world_pos: [20, 0, 0],
      terrain: { ground_y: 0, slope_deg: 23.0, is_water: false, in_no_build_zone: false, blocked_by_obstacle: false },
      actor_containers: ['builder'],
    });
    assert(overSlope.preview.valid === false, 'slope +1 deg must fail');

    const overStilt = await ch.callOk('build_preview', {
      piece_def_id: 'stilt_foundation_t1',
      free_world_pos: [30, 4.0, 0],
      terrain: { ground_y: 0, slope_deg: 0.0, is_water: true, in_no_build_zone: false, blocked_by_obstacle: false },
      actor_containers: ['builder'],
    });
    assert(overStilt.preview.valid === false, 'stilt +1 must fail');
    results.push({ attack: 'stability_slope_stilt_limits_plus_one', passed: true });

    // Attack 6: Rename a paid piece definition, then load, remove and recover its paid cost.
    await ch.callOk('native_save_slot', { action: 'save', save_dir: tempSaveDir, slot_id: 'compat_test' });
    const modified = structuredClone(baseNeutralFile);
    modified.building_pieces = modified.building_pieces.filter((piece) => piece.id !== 'full_wall_t1');
    modified.building_pieces.push({
      id: 'extra_wall_t1',
      display_name: 'Extra Wall T1',
      piece_family: 'full_wall',
      tier_id: 'tier_1',
      socket: 'edge',
      box_extents_m: [2.5, 2.8, 0.22],
      cost_multiple: 1.0,
      is_structural_vertical: true,
      seals_shelter: true,
      balance_tag: 'N',
    });
    writeFileSync(join(tempPackDir, 'neutral_pack.json'), JSON.stringify(modified, null, 2));
    const reloaded = await ch.callOk('defs_reload', {});
    assert(reloaded.reloaded === true, 'definition rename must reload');
    const compatLoad = await ch.callOk('native_save_slot', { action: 'load', save_dir: tempSaveDir, slot_id: 'compat_test' });
    assert(compatLoad.loaded === true && (compatLoad.data_building_warnings || []).length >= 1, 'old save must load with hash-change warning');
    const pieces = await ch.callOk('build_inspect_stability', {});
    const renamed = pieces.pieces.find((piece) => piece.piece_def_id === 'full_wall_t1');
    assert(renamed, 'placed piece must survive the definition rename');
    const beforeRefund = await ch.callOk('inventory_inspect', { container_id: 'builder' });
    await ch.callOk('build_remove', { piece_id: renamed.id, refund_container: 'builder' });
    const afterRefund = await ch.callOk('inventory_inspect', { container_id: 'builder' });
    assert(afterRefund.totals.plank - beforeRefund.totals.plank === 4, 'renamed piece must refund paid cost');
    results.push({ attack: 'renamed_def_save_compat_and_refund', passed: true });

    // Attack 7: Broken JSON syntax reload rejected while preserving live values
    writeFileSync(join(tempPackDir, 'broken.json'), '{ "schema_version": 1, INVALID JSON');
    const badReload = await ch.callOk('defs_reload', {});
    assert(badReload.ok === false && badReload.kept_previous_values === true, 'broken JSON must keep live values');
    const stillValid = await ch.callOk('defs_get', { kind: 'building_piece', id: 'extra_wall_t1' });
    assert(stillValid.record.id === 'extra_wall_t1', 'previous live defs must remain intact');
    results.push({ attack: 'broken_json_reload_preserves_live_values', passed: true });

    // Attack 8: Pack ID mismatch refused on load
    await ch.callOk('defs_load', { path: tempOtherPackDir });
    const mismatchLoad = await ch.call('native_save_slot', { action: 'load', save_dir: tempSaveDir, slot_id: 'compat_test' });
    assert(!mismatchLoad.ok, 'loading save from different pack_id must be refused');
    results.push({ attack: 'pack_id_mismatch_refused', passed: true });

    const guard = new HostClient('load_and_payer_challenger', null);
    try {
      const aetherPath = join(tempSaveDir, 'corrupt_sidecar.aether');
      await guard.callOk('native_save_aether', { path: aetherPath });
      await guard.callOk('native_save_slot', {
        action: 'save', save_dir: tempSaveDir, slot_id: 'invalid_building',
        custom_data: { aether_data_building_v1: { building: { pieces: 'invalid' } } },
      });
      await guard.callOk('native_survival_build', { action: 'place', kind: 'foundation' });
      const before = await guard.callOk('world_hash', {});
      const noPayer = await guard.call('build_place', { piece_def_id: 'foundation_t1', cell: [4, 0, 0] });
      assert(!noPayer.ok && (await guard.callOk('world_hash', {})).hash === before.hash, 'placement without a payer must not debit an inventory');
      results.push({ attack: 'originless_default_payment_refused', passed: true });

      const slot = await guard.call('native_save_slot', { action: 'load', save_dir: tempSaveDir, slot_id: 'invalid_building' });
      assert(!slot.ok && (await guard.callOk('world_hash', {})).hash === before.hash, 'corrupt slot must preserve the world');
      results.push({ attack: 'corrupt_slot_preserves_live_world', passed: true });

      writeFileSync(aetherPath + '.data_building.json', JSON.stringify({ building: { pieces: 'invalid' } }));
      const aether = await guard.call('native_load_aether', { path: aetherPath });
      assert(!aether.ok && (await guard.callOk('world_hash', {})).hash === before.hash, 'corrupt sidecar must preserve the world');
      results.push({ attack: 'corrupt_sidecar_preserves_live_world', passed: true });
    } finally {
      await guard.close();
    }

    return results;
  } finally {
    await ch.close().catch(() => {});
    rmSync(tempPackDir, { recursive: true, force: true });
    rmSync(tempOtherPackDir, { recursive: true, force: true });
    rmSync(tempSaveDir, { recursive: true, force: true });
  }
}

async function main() {
  const toolLog = [];
  const proof = await runProof(toolLog);
  const challenger = await runChallenger();

  writeFileSync(
    join(EVIDENCE_DIR, 'tool_log.jsonl'),
    toolLog.map((e) => JSON.stringify(e)).join('\n') + '\n',
  );
  writeFileSync(
    join(EVIDENCE_DIR, 'challenger_log.json'),
    JSON.stringify({ date: '2026-12-04', pack: PACK_ID, passed: challenger.every((c) => c.passed), count: challenger.length, results: challenger }, null, 2) + '\n',
  );
  writeFileSync(
    join(EVIDENCE_DIR, 'result.json'),
    JSON.stringify({ date: '2026-12-04', pack: PACK_ID, proof, challenger_passed: challenger.every((c) => c.passed), challenger_count: challenger.length }, null, 2) + '\n',
  );

  console.log(JSON.stringify({ ok: true, proof_hash: proof.world_hash_process_1, challenger_count: challenger.length }));
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
