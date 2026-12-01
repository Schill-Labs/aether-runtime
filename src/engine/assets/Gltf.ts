import * as THREE from 'three'
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js'

const loader = new GLTFLoader()
type Model = { root: THREE.Group; clips: THREE.AnimationClip[] }
const cache = new Map<string, Promise<Model>>()

async function fetchModel(url: string): Promise<Model> {
  const gltf = await loader.loadAsync(url)
  gltf.scene.traverse((object) => {
    if (object instanceof THREE.Mesh) {
      object.castShadow = true
      object.receiveShadow = true
    }
  })
  return { root: gltf.scene, clips: gltf.animations ?? [] }
}

export async function loadGltf(url: string): Promise<Model> {
  let pending = cache.get(url)
  if (!pending) {
    pending = fetchModel(url)
    cache.set(url, pending)
  }
  let model: Model
  try {
    model = await pending
  } catch (error) {
    if (cache.get(url) === pending) cache.delete(url)
    throw error
  }
  return { root: model.root.clone(true), clips: model.clips.map((clip) => clip.clone()) }
}

export function clearGltfCache(): void {
  cache.clear()
}
