import * as THREE from 'three'
import materialDefinitions from './materials.json' with { type: 'json' }

export type MaterialDef = {
  color: string
  emissive: string
  emissiveIntensity: number
  metalness: number
  roughness: number
  opacity: number
  clearcoat?: number
  clearcoatRoughness?: number
  envMapIntensity?: number
  transmission?: number
  ior?: number
  thickness?: number
}

export const MATERIALS: Record<string, MaterialDef> = materialDefinitions

const cache = new Map<string, THREE.MeshPhysicalMaterial>()

export function getMaterial(name: string): THREE.MeshPhysicalMaterial {
  const hit = cache.get(name)
  if (hit) return hit
  const def = MATERIALS[name] ?? MATERIALS.metal_dark!
  const mat = new THREE.MeshPhysicalMaterial({
    color: def.color,
    emissive: def.emissive,
    emissiveIntensity: def.emissiveIntensity,
    metalness: def.metalness,
    roughness: def.roughness,
    transparent: def.opacity < 1 || (def.transmission ?? 0) > 0,
    opacity: def.opacity,
    clearcoat: def.clearcoat ?? 0,
    clearcoatRoughness: def.clearcoatRoughness ?? 0.1,
    envMapIntensity: def.envMapIntensity ?? 1,
    transmission: def.transmission ?? 0,
    ior: def.ior ?? 1.5,
    thickness: def.thickness ?? 0.5,
  })
  cache.set(name, mat)
  return mat
}

export function listMaterials(): string[] {
  return Object.keys(MATERIALS)
}

export function applyNamedMaterial(root: THREE.Object3D, name: string): void {
  const mat = getMaterial(name)
  root.traverse((obj) => {
    if (obj instanceof THREE.Mesh) obj.material = mat
  })
}
