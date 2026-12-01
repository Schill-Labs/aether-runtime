# UsdConnect — agent USD→glTF (not Unity/UE USD docks)

Sibling of BlenderConnect / FbxConnect. One-shot `usd_export` / `usd_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: stub/pack/file `.usd`/`.usda`/`.usdc` → fixture glTF (proves seal without USD libs).

```js
await aether.call('usd_export', { source: 'stub://hero', latch: true, verify: true })
// → { ok, mesh_hash, world_hash, gltf_url, technique: 'usd_connect', not: 'unity_ue_usd_import_docks', steps: 1 }

await aether.call('usd_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_usd_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not Unity/UE USD import docks. Not full USD parity.

```bash
cargo test -p aether-agent --lib usd
```
