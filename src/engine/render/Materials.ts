import * as THREE from 'three'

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

export const MATERIALS: Record<string, MaterialDef> = {
  metal_dark: {
    color: '#1c2430',
    emissive: '#000000',
    emissiveIntensity: 0,
    metalness: 0.92,
    roughness: 0.22,
    opacity: 1,
    envMapIntensity: 1.15,
  },
  gold_emit: {
    color: '#f4c95f',
    emissive: '#f4c95f',
    emissiveIntensity: 1.35,
    metalness: 0.65,
    roughness: 0.16,
    opacity: 1,
    clearcoat: 0.4,
    clearcoatRoughness: 0.18,
    envMapIntensity: 1.3,
  },
  teal_glass: {
    color: '#3de0c5',
    emissive: '#1a8a7a',
    emissiveIntensity: 0.25,
    metalness: 0.05,
    roughness: 0.04,
    opacity: 1,
    transmission: 0.85,
    ior: 1.45,
    thickness: 0.6,
    envMapIntensity: 1.4,
  },
  ember: {
    color: '#ff6b4a',
    emissive: '#ff6b4a',
    emissiveIntensity: 1.15,
    metalness: 0.35,
    roughness: 0.32,
    opacity: 1,
    envMapIntensity: 0.9,
  },
  ice: {
    color: '#9ec9ff',
    emissive: '#cfefff',
    emissiveIntensity: 0.2,
    metalness: 0.05,
    roughness: 0.06,
    opacity: 1,
    transmission: 0.7,
    ior: 1.31,
    thickness: 0.8,
    clearcoat: 1,
    clearcoatRoughness: 0.05,
    envMapIntensity: 1.5,
  },
  ceramic: {
    color: '#e8e0d4',
    emissive: '#000000',
    emissiveIntensity: 0,
    metalness: 0.05,
    roughness: 0.45,
    opacity: 1,
    clearcoat: 0.6,
    clearcoatRoughness: 0.25,
    envMapIntensity: 0.85,
  },
}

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
