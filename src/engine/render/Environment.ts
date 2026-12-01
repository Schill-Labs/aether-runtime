import * as THREE from 'three'

export type Mood = {
  name: string
  fog: THREE.ColorRepresentation
  fogNear: number
  fogFar: number
  ambient: THREE.ColorRepresentation
  hemiSky: THREE.ColorRepresentation
  hemiGround: THREE.ColorRepresentation
  sun: THREE.ColorRepresentation
  sunIntensity: number
  exposure: number
  bloom: number
  ground: THREE.ColorRepresentation
  accent: THREE.ColorRepresentation
}

export const MOODS: Record<string, Mood> = {
  dusk: {
    name: 'dusk',
    fog: '#0b1520',
    fogNear: 18,
    fogFar: 120,
    ambient: '#1a2430',
    hemiSky: '#6ea8c9',
    hemiGround: '#2a1a12',
    sun: '#ffb36b',
    sunIntensity: 2.4,
    exposure: 1.05,
    bloom: 0.55,
    ground: '#121820',
    accent: '#f4c95f',
  },
  courtyard: {
    name: 'courtyard',
    fog: '#8eabc8',
    fogNear: 35,
    fogFar: 140,
    ambient: '#78746c',
    hemiSky: '#d0dff3',
    hemiGround: '#51483e',
    sun: '#ffe9c8',
    sunIntensity: 3.1,
    exposure: 1.05,
    bloom: 0.18,
    ground: '#6f6358',
    accent: '#d5ba91',
  },
  neon: {
    name: 'neon',
    fog: '#050814',
    fogNear: 12,
    fogFar: 90,
    ambient: '#0c1020',
    hemiSky: '#203060',
    hemiGround: '#120818',
    sun: '#7af0dc',
    sunIntensity: 1.4,
    exposure: 0.95,
    bloom: 0.85,
    ground: '#0a0e18',
    accent: '#3de0c5',
  },
  storm: {
    name: 'storm',
    fog: '#101820',
    fogNear: 8,
    fogFar: 70,
    ambient: '#141c24',
    hemiSky: '#4a6070',
    hemiGround: '#1a1410',
    sun: '#c8d6e0',
    sunIntensity: 1.1,
    exposure: 0.9,
    bloom: 0.35,
    ground: '#151a20',
    accent: '#9ec9ff',
  },
  ember: {
    name: 'ember',
    fog: '#1a0c08',
    fogNear: 14,
    fogFar: 100,
    ambient: '#241410',
    hemiSky: '#804020',
    hemiGround: '#1a0804',
    sun: '#ff6b2d',
    sunIntensity: 2.1,
    exposure: 1.1,
    bloom: 0.7,
    ground: '#1a100c',
    accent: '#ff8a3d',
  },
  crystal: {
    name: 'crystal',
    fog: '#081820',
    fogNear: 16,
    fogFar: 110,
    ambient: '#102028',
    hemiSky: '#a8e8ff',
    hemiGround: '#102018',
    sun: '#dff7ff',
    sunIntensity: 2.0,
    exposure: 1.15,
    bloom: 0.65,
    ground: '#0c181c',
    accent: '#7af0dc',
  },
}

export function createGround(color: THREE.ColorRepresentation) {
  const geo = new THREE.CircleGeometry(80, 96)
  const mat = new THREE.MeshStandardMaterial({
    color,
    roughness: 0.32,
    metalness: 0.55,
  })
  const mesh = new THREE.Mesh(geo, mat)
  mesh.rotation.x = -Math.PI / 2
  mesh.receiveShadow = true
  mesh.name = 'ground'
  return mesh
}

export function createGrid(accent: THREE.ColorRepresentation): THREE.GridHelper {
  const grid = new THREE.GridHelper(80, 40, accent, '#1a2430')
  grid.position.y = 0.01
  const mat = grid.material as THREE.Material | THREE.Material[]
  if (Array.isArray(mat)) mat.forEach((m) => { m.transparent = true; m.opacity = 0.35 })
  else {
    mat.transparent = true
    mat.opacity = 0.35
  }
  return grid
}

/** Retain the equirectangular source so WebGL can regenerate PMREM on demand. */
export function createEnvMap(mood: Mood): THREE.DataTexture {
  const size = 256
  const data = new Uint8Array(size * size * 4)
  const sky = new THREE.Color(mood.hemiSky)
  const ground = new THREE.Color(mood.hemiGround)
  const sun = new THREE.Color(mood.sun)
  for (let y = 0; y < size; y++) {
    const v = y / (size - 1)
    for (let x = 0; x < size; x++) {
      const u = x / (size - 1)
      const i = (y * size + x) * 4
      const t = Math.pow(v, 1.2)
      const c = sky.clone().lerp(ground, t)
      const dx = u - 0.72
      const dy = v - 0.28
      const sunW = Math.exp(-(dx * dx + dy * dy) * 40)
      c.lerp(sun, sunW * 0.85)
      data[i] = Math.min(255, c.r * 255)
      data[i + 1] = Math.min(255, c.g * 255)
      data[i + 2] = Math.min(255, c.b * 255)
      data[i + 3] = 255
    }
  }
  const tex = new THREE.DataTexture(data, size, size, THREE.RGBAFormat)
  tex.needsUpdate = true
  tex.mapping = THREE.EquirectangularReflectionMapping
  tex.colorSpace = THREE.SRGBColorSpace
  return tex
}
