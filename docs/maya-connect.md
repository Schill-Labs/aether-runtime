# MayaConnect — agent Maya→glTF (not Maya DCC panels)

Sibling of BlenderConnect. One-shot `maya_export` / `maya_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: stub/pack/file `.ma`/`.mb` → fixture glTF (proves seal without Maya install).

```js
await aether.call('maya_export', { source: 'stub://hero', latch: true, verify: true })
// → { ok, mesh_hash, world_hash, gltf_url, technique: 'maya_connect', not: 'maya_dcc_sync_panels', steps: 1 }

await aether.call('maya_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_maya_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not Maya DCC sync panels. Not full Maya parity.

```bash
cargo test -p aether-agent --lib maya
```
