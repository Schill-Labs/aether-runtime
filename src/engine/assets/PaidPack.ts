/** Paid store legal-export → catalog (no DRM crack). Mirrors crates/aether-agent paid_pack. */

const DRM = ['.uasset', '.umap', '.unitypackage', '.assetbundle', '.bundle', '.pak', '.ucas', '.utoc']
const EXPORT = ['.gltf', '.glb', '.fbx', '.obj', '.png', '.jpg', '.jpeg', '.webp', '.ktx2', '.basis', '.tga']

export type PaidPrefab = {
  id: string
  source: string
  mesh: string
  textures: string[]
  clips: string[]
}

export function isDrmPath(path: string): boolean {
  const p = path.trim().toLowerCase()
  return DRM.some((s) => p.endsWith(s))
}

export function isExportPath(path: string): boolean {
  const p = path.trim().toLowerCase()
  if (p.startsWith('stub://')) return true
  const i = p.lastIndexOf('.')
  if (i < 0) return false
  return EXPORT.includes(p.slice(i))
}

function sanitizeId(raw: string): string {
  let s = raw
    .toLowerCase()
    .replace(/[^a-z0-9_-]/g, '_')
    .slice(0, 64)
  return s || 'paid_pack'
}

function unityRecipe() {
  return {
    official_export: [
      'Open the purchased Asset Store package in Unity Editor (Package Manager / Assets).',
      'Select meshes → Export as FBX, or use a licensed glTF exporter (e.g. UnityGLTF).',
      'Export textures as PNG/JPG/KTX2 (not .meta-only references).',
      'Call convert_unity_pack / import_paid_pack with those exported paths — never .unitypackage or AssetBundles.',
    ],
    refused: 'DRM/editor formats (.unitypackage, AssetBundle) — Aether does not crack or unpack them.',
    not: ['crack', 'decrypt', 'read_encrypted_assetbundle'],
  }
}

function unrealRecipe() {
  return {
    official_export: [
      'Open the Marketplace pack in Unreal Editor (Epic Launcher → Library → Add to project).',
      'Export Static/Skeletal Mesh as FBX, or use Datasmith / glTF exporter plugins.',
      'Export textures (PNG/TGA/HDR) via Asset Actions → Export.',
      'Call convert_unreal_export / import_paid_pack with those files — never raw .uasset/.umap/.pak.',
    ],
    refused: 'Encrypted Unreal packages (.uasset/.umap/.pak/.ucas) — Aether does not read them without official export.',
    not: ['crack', 'decrypt', 'parse_uasset'],
  }
}

function collectPaths(args: Record<string, unknown>): string[] {
  const out: string[] = []
  for (const key of ['mesh', 'url', 'fbx', 'gltf']) {
    const s = args[key]
    if (typeof s === 'string' && s) out.push(s)
  }
  for (const key of ['textures', 'assets']) {
    const arr = args[key]
    if (!Array.isArray(arr)) continue
    for (const t of arr) {
      if (typeof t === 'string') out.push(t)
      else if (t && typeof t === 'object') {
        const o = t as Record<string, unknown>
        const p = o.path ?? o.url
        if (typeof p === 'string') out.push(p)
      }
    }
  }
  return out
}

function meshFrom(args: Record<string, unknown>): string | undefined {
  for (const key of ['mesh', 'url', 'fbx', 'gltf']) {
    const s = args[key]
    if (typeof s === 'string' && s) return s
  }
  const assets = args.assets
  if (Array.isArray(assets)) {
    for (const t of assets) {
      const p =
        typeof t === 'string'
          ? t
          : t && typeof t === 'object'
            ? String((t as Record<string, unknown>).path ?? (t as Record<string, unknown>).url ?? '')
            : ''
      const pl = p.toLowerCase()
      if (
        pl.endsWith('.gltf') ||
        pl.endsWith('.glb') ||
        pl.endsWith('.fbx') ||
        pl.endsWith('.obj') ||
        pl.startsWith('stub://')
      )
        return p
    }
  }
  return undefined
}

function texturesFrom(args: Record<string, unknown>): string[] {
  const out: string[] = []
  const pushTex = (p: string) => {
    const pl = p.toLowerCase()
    if (
      pl.endsWith('.png') ||
      pl.endsWith('.jpg') ||
      pl.endsWith('.jpeg') ||
      pl.endsWith('.webp') ||
      pl.endsWith('.ktx2') ||
      pl.endsWith('.basis') ||
      pl.endsWith('.tga')
    )
      out.push(p)
  }
  if (Array.isArray(args.textures)) {
    for (const t of args.textures) if (typeof t === 'string') pushTex(t)
  }
  if (Array.isArray(args.assets)) {
    for (const t of args.assets) {
      if (typeof t === 'string') pushTex(t)
      else if (t && typeof t === 'object') {
        const p = String((t as Record<string, unknown>).path ?? (t as Record<string, unknown>).url ?? '')
        if (p) pushTex(p)
      }
    }
  }
  return out
}

function clipsFrom(args: Record<string, unknown>, mesh: string): string[] {
  if (Array.isArray(args.clips)) {
    return args.clips.filter((c): c is string => typeof c === 'string')
  }
  if (mesh.startsWith('stub://')) {
    return mesh
      .slice('stub://'.length)
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean)
  }
  return []
}

/** Register legal export; refuse DRM with official recipes. */
export function registerPaidExport(
  registry: Map<string, PaidPrefab>,
  source: string,
  args: Record<string, unknown>,
): Record<string, unknown> {
  const recipe = source.includes('unreal') ? unrealRecipe() : unityRecipe()
  for (const p of collectPaths(args)) {
    if (isDrmPath(p)) {
      return {
        ok: false,
        error: 'drm_or_editor_format',
        path: p,
        message:
          'Refuse encrypted/editor store formats. Use official editor export to glTF/FBX/textures, then retry.',
        license: 'User must own the pack; Aether only ingests legal exports — no DRM crack.',
        recipe,
        technique: 'agent_paid_asset_pipeline',
      }
    }
  }
  const mesh = meshFrom(args)
  if (!mesh) {
    return {
      ok: false,
      error: 'mesh_required',
      message: 'Pass mesh/url/fbx/gltf (exported glTF/FBX) or assets[] with a mesh path.',
      recipe,
      technique: 'agent_paid_asset_pipeline',
    }
  }
  if (isDrmPath(mesh) || !isExportPath(mesh)) {
    return {
      ok: false,
      error: isDrmPath(mesh) ? 'drm_or_editor_format' : 'unsupported_mesh',
      path: mesh,
      message: isDrmPath(mesh)
        ? 'Refuse encrypted/editor store formats. Use official editor export to glTF/FBX/textures, then retry.'
        : 'Mesh must be glTF/GLB/FBX/OBJ (or stub://clips) from official export.',
      license: 'User must own the pack; Aether only ingests legal exports — no DRM crack.',
      recipe,
      technique: 'agent_paid_asset_pipeline',
    }
  }
  const textures = texturesFrom(args)
  for (const t of textures) {
    if (isDrmPath(t) || !isExportPath(t)) {
      return {
        ok: false,
        error: isDrmPath(t) ? 'drm_or_editor_format' : 'unsupported_texture',
        path: t,
        message: 'Textures must be PNG/JPG/WEBP/KTX2/TGA exports — not editor-native formats.',
        recipe,
        technique: 'agent_paid_asset_pipeline',
      }
    }
  }
  const name = String(args.prefab ?? args.id ?? args.name ?? 'paid_pack')
  const id = sanitizeId(name)
  const clips = clipsFrom(args, mesh)
  const prefab: PaidPrefab = { id, source, mesh, textures, clips }
  registry.set(id, prefab)
  return {
    ok: true,
    prefab: id,
    source,
    mesh,
    textures,
    clips,
    catalog: 'registered',
    decoded: false,
    license: 'Assumes user-owned store purchase + official export. No DRM/uasset decrypt.',
    technique: 'agent_paid_asset_pipeline',
    not: ['crack', 'decrypt_uasset', 'unpack_unitypackage'],
  }
}
