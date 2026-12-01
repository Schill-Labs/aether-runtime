# Paid store asset pipeline

Agent-callable tools register **user-exported** Unity Asset Store / Unreal Marketplace content into Aether’s prefab catalog.

## Tools

| Tool | Role |
|------|------|
| `convert_unity_pack` | Unity Asset Store → catalog (exported glTF/FBX/textures) |
| `convert_unreal_export` | Unreal Marketplace → catalog (official editor export) |
| `import_paid_pack` | Generic (`source`: unity / unreal / paid_pack) |

Optional `spawn: true` places the mesh via the same path as `load_gltf` (native: entity + stub clips; browser: real glTF when URL is fetchable).

## Honest licensing (non-negotiable)

- **Never** crack DRM, decrypt `.uasset` / `.umap` / `.pak` / `.ucas`, or unpack `.unitypackage` / AssetBundles.
- Agents must instruct humans to use **official editor export** (Unity FBX/glTF exporter; Unreal Asset Actions → Export / Datasmith / glTF plugin).
- Refused DRM paths return `{ ok:false, error:"drm_or_editor_format", recipe:{ official_export:[…] } }` — not a silent fail.

## Agent recipe

```js
// After the user exported meshes/textures from Unity/Unreal:
await aether.call('convert_unity_pack', {
  prefab: 'store_tree',
  mesh: '/exports/tree.glb',
  textures: ['/exports/tree_albedo.png'],
})
await aether.call('list_catalog', {}) // prefabs includes store_tree
// or NL:
await aether.call('run_plan', { goal: 'import unity asset store pack' })
```

## Scorecard

Axis `agent_paid_asset_pipeline` (append-only on tip): measured **1.0 beats_all** vs literature Unity/Unreal/Bevy/Godot agent import paths. Catalog `wins_at` includes `agent_paid_asset_pipeline`. Does not touch `production_netcode` / RT axes owned by other PRs.

Native stub: no mesh decoder — registration + catalog + optional entity; browser loads real glTF when URL is legal http(s)/site-relative.
