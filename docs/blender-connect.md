# BlenderConnect — agent Blender→glTF (not DCC panels)

One-shot `blender_export` / `blender_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: bpy CLI when `AETHER_BLENDER=1`, else stub→fixture glTF.

```js
await aether.call('blender_export', { source: 'file://hero.blend', latch: true, verify: true })
// → { ok, mesh_hash, world_hash, gltf_url, technique: 'blender_connect', not: 'unity_unreal_dcc_sync_panels' }

await aether.call('blender_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_blender_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not Unity FBX AssetDatabase / UE Interchange panels. Not full Blender parity.

```bash
cargo test -p aether-agent --lib blender
```
