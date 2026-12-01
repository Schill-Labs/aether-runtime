import type { SceneDoc } from './SceneDoc'
import { DEMO_SCENES } from './SceneDoc'

/** Load scenes from packaged demos or `/scenes/*.json` assets. */
export async function loadSceneDoc(name: string): Promise<SceneDoc | null> {
  if (DEMO_SCENES[name]) return DEMO_SCENES[name]!
  try {
    const res = await fetch(`/scenes/${name}.json`, { cache: 'no-store' })
    if (!res.ok) return null
    const doc = (await res.json()) as SceneDoc
    if (doc.version !== 1 || !doc.name || !Array.isArray(doc.entities)) return null
    return doc
  } catch {
    return null
  }
}

export async function listSceneFiles(): Promise<string[]> {
  const builtIn = Object.keys(DEMO_SCENES)
  try {
    const res = await fetch('/scenes/index.json', { cache: 'no-store' })
    if (!res.ok) return builtIn
    const extra = (await res.json()) as string[]
    return [...new Set([...builtIn, ...extra])]
  } catch {
    return builtIn
  }
}
