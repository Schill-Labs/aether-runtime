# USD connector

`usd_connect` seals connector metadata and verifies fixture digests. `usd_export` or `usd_connect` with `op: 'invoke'` accepts the synthetic `stub://` and `pack://` fixtures.

```js
await aether.call('usd_connect', { op: 'seal', id: 'marker', source: 'usd', mode: 'import' })
await aether.call('usd_export', { source: 'stub://marker', latch: true, verify: true })
```

Convert a real USD asset to glTF or GLB with an external converter. Serve the converted asset from a site-relative or HTTP(S) URL and load it through the browser tool.

```js
await aether.call('load_gltf', { url: '/models/marker.glb' })
```

The native GltfLatch verifies its URL digest and can spawn a placeholder. Browser `load_gltf` decodes converted asset geometry.
