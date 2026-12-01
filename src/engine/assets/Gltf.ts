import * as THREE from 'three'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'

const loader = new GLTFLoader()
const cache = new Map<string, { root: THREE.Group; clips: THREE.AnimationClip[] }>()

/** Load glTF/GLB from URL — real asset path other engines take for granted. */
export async function loadGltf(
  url: string,
): Promise<{ root: THREE.Group; clips: THREE.AnimationClip[] }> {
  const hit = cache.get(url)
  if (hit) return { root: hit.root.clone(true), clips: hit.clips.map((c) => c.clone()) }
  const gltf = await loader.loadAsync(url)
  const root = gltf.scene
  root.traverse((o) => {
    if (o instanceof THREE.Mesh) {
      o.castShadow = true
      o.receiveShadow = true
    }
  })
  const clips = gltf.animations ?? []
  cache.set(url, { root, clips })
  return { root: root.clone(true), clips: clips.map((c) => c.clone()) }
}

export function clearGltfCache(): void {
  cache.clear()
}
