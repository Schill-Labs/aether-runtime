# PackLatch — cross-engine asset bridge

Invented agent-first latch for user-owned assets from Unity / Unreal / Godot / Bevy ecosystems and common interchange (glTF/GLB/FBX). **Not** Unity AssetDatabase or Unreal Content Browser.

## Adoption bar

Agents import+bind in **one tool RTT** (`pack_latch`) — sub-ms in-process — vs AssetDatabase / Content Browser + MCP loops (literature hundreds of ms).

Measured axes (`bench:pack-latch` / `cargo bench-pack-latch`):

| Axis | Meaning |
|------|---------|
| `cross_engine_import_rtt_ms` | One-shot `pack_latch` p50 (lower better) |
| `cross_engine_import_margin` | Bevy-floor RTT (120 ms) / Aether RTT (higher better; must ≫1×) |

Catalog (append-only): `pack_latch`, `cross_engine_asset_import` ∈ `wins_at`. Preserves tip `agent_paid_asset_pipeline` / ECS wins.

Complements paid-store convert tools (`convert_unity_pack` / `convert_unreal_export` / `import_paid_pack`) — PackLatch is the one-shot agent import+bind path; paid convert registers legal exports into the prefab catalog.

## Tools

```js
await aether.call('pack_latch', {
  source: 'pack://gltf/hero', // or .gltf/.glb/.fbx URL/path
  format: 'gltf',
  prefab: 'gltf',
  license_ack: true,
  spawn: true,
})

await aether.call('import_asset', { source: 'char.fbx', format: 'fbx', license_ack: true })
await aether.call('list_imported', {})
await aether.call('bind_prefab', { asset_id: 'pack_1', prefab: 'hero', spawn: true })
```

Prefer **`pack_latch`** for agent loops (one-shot). Use `import_asset` when you need recipes / sniff before bind.

## Formats

| Format | Status |
|--------|--------|
| glTF / GLB | Latch (TS can decode via existing `load_gltf`; native registers) |
| FBX | Latch path + ASCII sniff (no proprietary SDK; MIT/Apache only) |
| Unity extracted meshes/textures | Latch with `unity_extract` + `license_ack` |
| `.unitypackage` | **needs_export** recipe → export glTF/FBX in Unity first |
| Unreal `.uasset` | **needs_export** honesty — no binary parse; export FBX/glTF |
| Godot / Bevy sources | Latch glTF/FBX project assets; `.tscn` points at export recipe |

## License / DRM

Purchased marketplace assets remain **licensed to the user**. Aether only loads formats **after user export/convert**. PackLatch never strips DRM or pirates packs. Marketplace-sourced imports require `license_ack: true`.

## Benches

```bash
npm run bench:pack-latch
cargo bench-pack-latch
```
