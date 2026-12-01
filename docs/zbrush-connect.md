# ZbrushConnect — agent ZBrush→glTF (not ZBrush DCC panels)

Sibling of BlenderConnect / MayaConnect. One-shot `zbrush_export` / `zbrush_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: stub/pack/file `.ztl`/`.obj` → fixture glTF (proves seal without ZBrush install).

```js
await aether.call('zbrush_export', { source: 'stub://hero', latch: true, verify: true })
await aether.call('zbrush_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_zbrush_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not ZBrush DCC sync panels. Not full ZBrush parity.

```bash
cargo test -p aether-agent --lib zbrush
```
