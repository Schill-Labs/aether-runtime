import * as THREE from 'three'

const shared = {
  box: new THREE.BoxGeometry(1, 1, 1),
  sphere: new THREE.SphereGeometry(0.5, 32, 24),
  cone: new THREE.ConeGeometry(0.55, 1.4, 6),
  octa: new THREE.OctahedronGeometry(0.7, 0),
  torus: new THREE.TorusKnotGeometry(0.45, 0.14, 128, 16),
  cyl: new THREE.CylinderGeometry(0.35, 0.55, 1.6, 8),
}

export type PrefabKind =
  | 'monolith'
  | 'crystal'
  | 'orb'
  | 'tower'
  | 'knot'
  | 'spire'
  | 'arch'
  | 'drone'

function mat(opts: {
  color: THREE.ColorRepresentation
  emissive?: THREE.ColorRepresentation
  emissiveIntensity?: number
  metalness?: number
  roughness?: number
  transparent?: boolean
  opacity?: number
}): THREE.MeshStandardMaterial {
  return new THREE.MeshStandardMaterial({
    color: opts.color,
    emissive: opts.emissive ?? 0x000000,
    emissiveIntensity: opts.emissiveIntensity ?? 0,
    metalness: opts.metalness ?? 0.7,
    roughness: opts.roughness ?? 0.25,
    transparent: opts.transparent ?? false,
    opacity: opts.opacity ?? 1,
  })
}

export function createPrefab(
  kind: PrefabKind,
  accent: THREE.ColorRepresentation,
  scale = 1,
): THREE.Object3D {
  const root = new THREE.Group()
  root.name = kind

  switch (kind) {
    case 'monolith': {
      const body = new THREE.Mesh(
        shared.box,
        mat({ color: '#1c2430', metalness: 0.85, roughness: 0.2, emissive: accent, emissiveIntensity: 0.15 }),
      )
      body.scale.set(1.2 * scale, 4.5 * scale, 1.2 * scale)
      body.position.y = 2.25 * scale
      body.castShadow = true
      body.receiveShadow = true
      const cap = new THREE.Mesh(
        shared.box,
        mat({ color: accent, emissive: accent, emissiveIntensity: 1.4, metalness: 0.4, roughness: 0.15 }),
      )
      cap.scale.set(1.35 * scale, 0.12 * scale, 1.35 * scale)
      cap.position.y = 4.6 * scale
      cap.castShadow = true
      root.add(body, cap)
      break
    }
    case 'crystal': {
      const a = new THREE.Mesh(
        shared.octa,
        mat({
          color: accent,
          emissive: accent,
          emissiveIntensity: 0.8,
          metalness: 0.2,
          roughness: 0.05,
          transparent: true,
          opacity: 0.88,
        }),
      )
      a.scale.setScalar(1.6 * scale)
      a.position.y = 1.2 * scale
      a.castShadow = true
      const b = a.clone()
      b.scale.setScalar(0.9 * scale)
      b.rotation.y = Math.PI / 5
      b.position.y = 2.1 * scale
      root.add(a, b)
      break
    }
    case 'orb': {
      const core = new THREE.Mesh(
        shared.sphere,
        mat({ color: accent, emissive: accent, emissiveIntensity: 2.2, metalness: 0.1, roughness: 0.1 }),
      )
      core.scale.setScalar(1.1 * scale)
      core.position.y = 1.4 * scale
      core.castShadow = true
      const shell = new THREE.Mesh(
        shared.sphere,
        mat({
          color: '#ffffff',
          emissive: accent,
          emissiveIntensity: 0.3,
          metalness: 0,
          roughness: 0.1,
          transparent: true,
          opacity: 0.18,
        }),
      )
      shell.scale.setScalar(1.6 * scale)
      shell.position.y = 1.4 * scale
      root.add(core, shell)
      break
    }
    case 'tower': {
      const shaft = new THREE.Mesh(
        shared.cyl,
        mat({ color: '#222a34', metalness: 0.75, roughness: 0.3, emissive: accent, emissiveIntensity: 0.12 }),
      )
      shaft.scale.set(1.4 * scale, 3.2 * scale, 1.4 * scale)
      shaft.position.y = 2.5 * scale
      shaft.castShadow = true
      const tip = new THREE.Mesh(
        shared.cone,
        mat({ color: accent, emissive: accent, emissiveIntensity: 1.1, roughness: 0.2 }),
      )
      tip.scale.setScalar(1.3 * scale)
      tip.position.y = 5.5 * scale
      tip.castShadow = true
      root.add(shaft, tip)
      break
    }
    case 'knot': {
      const k = new THREE.Mesh(
        shared.torus,
        mat({ color: accent, emissive: accent, emissiveIntensity: 0.9, metalness: 0.9, roughness: 0.18 }),
      )
      k.scale.setScalar(1.8 * scale)
      k.position.y = 1.6 * scale
      k.castShadow = true
      root.add(k)
      break
    }
    case 'spire': {
      const s = new THREE.Mesh(
        shared.cone,
        mat({ color: '#243040', metalness: 0.8, roughness: 0.22, emissive: accent, emissiveIntensity: 0.25 }),
      )
      s.scale.set(1.1 * scale, 3.8 * scale, 1.1 * scale)
      s.position.y = 2.7 * scale
      s.castShadow = true
      root.add(s)
      break
    }
    case 'arch': {
      const left = new THREE.Mesh(shared.box, mat({ color: '#1a222c', metalness: 0.7, roughness: 0.35 }))
      left.scale.set(0.5 * scale, 3.2 * scale, 0.5 * scale)
      left.position.set(-1.2 * scale, 1.6 * scale, 0)
      left.castShadow = true
      const right = left.clone()
      right.position.x = 1.2 * scale
      const top = new THREE.Mesh(
        shared.box,
        mat({ color: accent, emissive: accent, emissiveIntensity: 0.7, metalness: 0.5, roughness: 0.2 }),
      )
      top.scale.set(3.2 * scale, 0.35 * scale, 0.55 * scale)
      top.position.y = 3.35 * scale
      top.castShadow = true
      root.add(left, right, top)
      break
    }
    case 'drone': {
      const body = new THREE.Mesh(
        shared.sphere,
        mat({ color: '#2a3440', metalness: 0.9, roughness: 0.2, emissive: accent, emissiveIntensity: 0.4 }),
      )
      body.scale.set(1.1 * scale, 0.45 * scale, 1.1 * scale)
      body.position.y = 1.2 * scale
      body.castShadow = true
      const eye = new THREE.Mesh(
        shared.sphere,
        mat({ color: accent, emissive: accent, emissiveIntensity: 2, roughness: 0.1 }),
      )
      eye.scale.setScalar(0.28 * scale)
      eye.position.set(0, 1.25 * scale, 0.45 * scale)
      root.add(body, eye)
      break
    }
  }

  return root
}

export function pickPrefab(prompt: string): PrefabKind {
  const p = prompt.toLowerCase()
  if (/crystal|gem|ice|glass/.test(p)) return 'crystal'
  if (/orb|sphere|ball|lantern/.test(p)) return 'orb'
  if (/tower|beacon|minaret/.test(p)) return 'tower'
  if (/knot|twist|helix|sculpt/.test(p)) return 'knot'
  if (/spire|needle|obelisk/.test(p)) return 'spire'
  if (/arch|gate|portal|door/.test(p)) return 'arch'
  if (/drone|bot|ship|fly/.test(p)) return 'drone'
  if (/monolith|pillar|slab|stone|city|ruin/.test(p)) return 'monolith'
  const kinds: PrefabKind[] = ['monolith', 'crystal', 'orb', 'tower', 'knot', 'spire', 'arch', 'drone']
  return kinds[Math.floor(Math.random() * kinds.length)]!
}
