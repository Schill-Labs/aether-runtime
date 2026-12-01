# FBX connector

`fbx_connect` seals connector metadata and verifies fixture digests. `fbx_export` or `fbx_connect` with `op: 'invoke'` accepts the synthetic `stub://` and `pack://` fixtures.

```js
await aether.call('fbx_connect', { op: 'seal', id: 'marker', source: 'fbx', mode: 'import' })
await aether.call('fbx_export', { source: 'stub://marker', latch: true, verify: true })
```

Convert a real FBX asset to glTF or GLB with an external converter. Serve the converted asset from a site-relative or HTTP(S) URL and load it through the browser tool.

```js
await aether.call('load_gltf', { url: '/models/marker.glb' })
```

The native GltfLatch verifies its URL digest and can spawn a placeholder. Browser `load_gltf` decodes converted asset geometry.
