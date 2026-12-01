/** PackLatch — agent-first cross-engine asset bridge (not AssetDatabase). */

export const PACK_LATCH_FORMATS = [
  'gltf',
  'glb',
  'fbx',
  'unity_extract',
  'unitypackage',
  'uasset',
  'godot',
  'bevy',
] as const

export type PackFormat = (typeof PACK_LATCH_FORMATS)[number]

const LICENSE =
  'Purchased assets remain licensed to the user; Aether only loads formats after user export/convert. No DRM strip.'

export type LatchedAsset = {
  id: string
  source: string
  format: string
  status: 'latched' | 'needs_export'
  engine: string
  meshes: number
  textures: number
  clips: string[]
  recipe?: unknown
  note: string
}

function detectFormat(source: string, explicit?: string): string {
  if (explicit && (PACK_LATCH_FORMATS as readonly string[]).includes(explicit)) return explicit
  const lower = source.toLowerCase()
  if (lower.endsWith('.glb') || lower.includes('.glb?')) return 'glb'
  if (lower.endsWith('.gltf') || lower.includes('.gltf?')) return 'gltf'
  if (lower.endsWith('.fbx')) return 'fbx'
  if (lower.endsWith('.unitypackage')) return 'unitypackage'
  if (lower.endsWith('.uasset')) return 'uasset'
  if (lower.includes('unity') && (lower.includes('/mesh') || lower.includes('/texture')))
    return 'unity_extract'
  if (lower.endsWith('.tscn') || lower.endsWith('.tres')) return 'godot'
  if (lower.includes('bevy')) return 'bevy'
  if (lower.startsWith('pack://gltf') || lower.startsWith('stub://')) return 'gltf'
  if (lower.startsWith('pack://fbx')) return 'fbx'
  if (lower.startsWith('pack://unity')) return 'unity_extract'
  return 'gltf'
}

function recipeFor(format: string): unknown {
  if (format === 'unitypackage') {
    return {
      steps: [
        'Purchase/own the Asset Store pack (license stays with you).',
        'In Unity: extract, then export FBX or glTF.',
        'Call import_asset / pack_latch on the exported file.',
      ],
      never: 'Do not upload DRM-wrapped packages for Aether to crack.',
    }
  }
  if (format === 'uasset') {
    return {
      steps: [
        'Own the Unreal Marketplace asset under its license.',
        'Export StaticMesh/SkeletalMesh to FBX or glTF.',
        'Call import_asset / pack_latch on the exported interchange format.',
      ],
      honesty: 'Full .uasset parse is not supported; labeled importer for exported FBX/glTF only.',
    }
  }
  return undefined
}

export class PackLatch {
  private next = 0
  readonly assets = new Map<string, LatchedAsset>()
  readonly prefabBinds = new Map<string, string>()
  readonly entityBinds = new Map<number, string>()

  clear() {
    this.assets.clear()
    this.prefabBinds.clear()
    this.entityBinds.clear()
  }

  scrubEntity(id: number) {
    this.entityBinds.delete(id)
  }

  importAsset(args: {
    source: string
    format?: string
    engine?: string
    license_ack?: boolean
  }): LatchedAsset & { invention: string; license: string } {
    const source = String(args.source ?? '')
    if (!source.trim()) throw new Error('source required')
    const format = detectFormat(source, args.format)
    const engine =
      args.engine ??
      (format === 'unitypackage' || format === 'unity_extract'
        ? 'unity'
        : format === 'uasset'
          ? 'unreal'
          : format === 'godot'
            ? 'godot'
            : format === 'bevy'
              ? 'bevy'
              : 'generic')
    const needsExport = format === 'unitypackage' || format === 'uasset'
    if (!needsExport && !args.license_ack && (engine === 'unity' || engine === 'unreal')) {
      throw new Error(
        'license_ack:true required for marketplace-sourced imports (user retains license; Aether does not pirate)',
      )
    }
    this.next += 1
    const id = `pack_${this.next}`
    const asset: LatchedAsset = {
      id,
      source,
      format,
      status: needsExport ? 'needs_export' : 'latched',
      engine,
      meshes: needsExport ? 0 : 1,
      textures: needsExport ? 0 : source.startsWith('pack://') ? 1 : 0,
      clips: source.startsWith('stub://')
        ? source
            .slice(7)
            .split(',')
            .map((s) => s.trim())
            .filter(Boolean)
        : source.startsWith('pack://')
          ? ['idle']
          : [],
      recipe: recipeFor(format),
      note: needsExport
        ? `PackLatch will not parse raw ${format}. Export to glTF/FBX first. ${LICENSE}`
        : LICENSE,
    }
    this.assets.set(id, asset)
    return { ...asset, invention: 'PackLatch', license: LICENSE }
  }

  list() {
    return {
      invention: 'PackLatch',
      formats: [...PACK_LATCH_FORMATS],
      assets: [...this.assets.values()].map((a) => ({
        id: a.id,
        source: a.source,
        format: a.format,
        status: a.status,
        engine: a.engine,
        meshes: a.meshes,
        textures: a.textures,
        clips: a.clips,
      })),
      prefab_binds: Object.fromEntries(this.prefabBinds),
      entity_binds: [...this.entityBinds.entries()].map(([id, asset]) => ({ id, asset })),
      count: this.assets.size,
      license: LICENSE,
    }
  }

  bindPrefab(assetId: string, prefab?: string, entityId?: number) {
    const asset = this.assets.get(assetId)
    if (!asset) throw new Error(`unknown asset: ${assetId}`)
    if (asset.status !== 'latched') {
      throw new Error(
        `asset ${assetId} status=${asset.status} — follow recipe / export to glTF|FBX before bind`,
      )
    }
    const prefabName = prefab ?? 'gltf'
    this.prefabBinds.set(prefabName, assetId)
    if (entityId != null) this.entityBinds.set(entityId, assetId)
    return { asset_id: assetId, prefab: prefabName, id: entityId, invention: 'PackLatch', ok: true }
  }

  /** One-shot import+bind — adoption bar vs AssetDB+MCP. */
  latchOneShot(args: {
    source: string
    format?: string
    engine?: string
    license_ack?: boolean
    prefab?: string
  }) {
    const imported = this.importAsset(args)
    if (imported.status !== 'latched') {
      return {
        ok: false as const,
        invention: 'PackLatch',
        imported,
        note: 'needs_export — follow recipe then re-call pack_latch / import_asset',
      }
    }
    const bound = this.bindPrefab(imported.id, args.prefab)
    return {
      ok: true as const,
      invention: 'PackLatch',
      asset_id: bound.asset_id,
      prefab: bound.prefab,
      source: imported.source,
      format: imported.format,
      meshes: imported.meshes,
      textures: imported.textures,
      clips: imported.clips,
      license: LICENSE,
      one_shot: true as const,
    }
  }
}
