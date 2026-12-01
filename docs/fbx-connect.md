# FbxConnect — agent FBX→glTF (not Unity/UE FBX docks)

Sibling of BlenderConnect / MayaConnect. One-shot `fbx_export` / `fbx_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: stub/pack/file `.fbx` → fixture glTF (proves seal without FBX SDK).

```js
await aether.call('fbx_export', { source: 'stub://hero', latch: true, verify: true })
// → { ok, mesh_hash, world_hash, gltf_url, technique: 'fbx_connect', not: 'unity_ue_fbx_import_docks', steps: 1 }

await aether.call('fbx_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_fbx_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not Unity/UE FBX import docks. Not full FBX parity.

```bash
cargo test -p aether-agent --lib fbx
```
