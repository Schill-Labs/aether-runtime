# HoudiniConnect — agent Houdini→glTF (not Houdini DCC panels)

Sibling of BlenderConnect / MayaConnect. One-shot `houdini_export` / `houdini_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: stub/pack/file `.hip`/`.bgeo` → fixture glTF (proves seal without Houdini install).

```js
await aether.call('houdini_export', { source: 'stub://fx', latch: true, verify: true })
// → { ok, mesh_hash, world_hash, gltf_url, technique: 'houdini_connect', not: 'houdini_dcc_sync_panels', steps: 1 }

await aether.call('houdini_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_houdini_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not Houdini DCC sync panels. Not full Houdini parity.

```bash
cargo test -p aether-agent --lib houdini
```
