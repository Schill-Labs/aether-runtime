# ObjConnect — agent OBJ→glTF (not Unity/UE OBJ docks)

Sibling of BlenderConnect / FbxConnect / UsdConnect. One-shot `obj_export` / `obj_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: stub/pack/file `.obj` → fixture glTF (proves seal without heavy converters).

```js
await aether.call('obj_export', { source: 'stub://prop', latch: true, verify: true })
// → { ok, mesh_hash, world_hash, gltf_url, technique: 'obj_connect', not: 'unity_ue_obj_import_docks', steps: 1 }

await aether.call('obj_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_obj_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not Unity/UE OBJ import docks. Not full OBJ parity.

```bash
cargo test -p aether-agent --lib obj
```
