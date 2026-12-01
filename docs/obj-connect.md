# OBJ connector

`obj_connect` seals connector metadata and verifies fixture digests. `obj_export` or `obj_connect` with `op: 'invoke'` accepts the synthetic `stub://` and `pack://` fixtures.

```js
await aether.call('obj_connect', { op: 'seal', id: 'marker', source: 'obj', mode: 'import' })
await aether.call('obj_export', { source: 'stub://marker', latch: true, verify: true })
```

Convert a real OBJ asset to glTF or GLB with an external converter. Serve the converted asset from a site-relative or HTTP(S) URL and load it through the browser tool.

```js
await aether.call('load_gltf', { url: '/models/marker.glb' })
```

For mesh-only OBJ, Three.js provides `OBJLoader` and `GLTFExporter` for conversion. Preserve referenced materials and textures in the conversion step when the source uses them.

The native GltfLatch verifies its URL digest and can spawn a placeholder. Browser `load_gltf` decodes converted asset geometry.
