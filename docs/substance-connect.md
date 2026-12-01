# SubstanceConnect — agent Substance→glTF/texture (not Substance DCC panels)

Sibling of BlenderConnect / MayaConnect / ZbrushConnect. One-shot `substance_export` / `substance_connect` feeds **GltfLatch** with mesh/world hash verify.
Headless-first: stub/pack/file `.sbsar`/`.sbs` → fixture glTF (proves seal without Substance install).

```js
await aether.call('substance_export', { source: 'stub://mat', latch: true, verify: true })
await aether.call('substance_connect', { op: 'seal'|'export'|'invoke'|'verify', … })
```

Scorecard `agent_substance_connect` beats_all (closes-parity + beats_all). `LOSES_AT=[]`.
Not Substance DCC sync panels. Not full Substance parity.

```bash
cargo test -p aether-agent --lib substance
```
