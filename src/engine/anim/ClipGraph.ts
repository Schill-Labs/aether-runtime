import type { GltfAnimator } from './GltfAnimator'
import type * as THREE from 'three'

export type ClipNode = {
  name: string
  clip: string
  loop?: boolean
  speed?: number
}

export type ClipEdge = {
  from: string
  to: string
  fade?: number
}

/** Clip state machine over GltfAnimator — agent-authored skeletal/procedural graphs. */
export class ClipGraph {
  private readonly nodes = new Map<string, ClipNode>()
  private readonly edges: ClipEdge[] = []
  private current: string | null = null
  private entityId = -1
  private clips: THREE.AnimationClip[] = []
  private root: THREE.Object3D | null = null

  define(nodes: ClipNode[], edges: ClipEdge[] = []): void {
    this.nodes.clear()
    this.edges.length = 0
    for (const n of nodes) this.nodes.set(n.name, n)
    this.edges.push(...edges)
  }

  bind(entityId: number, root: THREE.Object3D, clips: THREE.AnimationClip[]): void {
    this.entityId = entityId
    this.root = root
    this.clips = clips
    this.current = null
  }

  start(animator: GltfAnimator, nodeName: string): boolean {
    return this.transition(animator, nodeName, 0)
  }

  go(animator: GltfAnimator, nodeName: string, force = false): boolean {
    if (!this.current) return this.start(animator, nodeName)
    if (this.current === nodeName) return true
    const edge = this.edges.find((e) => e.from === this.current && e.to === nodeName)
    if (!edge && !force) return false
    return this.transition(animator, nodeName, edge?.fade ?? 0.25)
  }

  state() {
    return {
      entityId: this.entityId,
      current: this.current,
      nodes: [...this.nodes.keys()],
      edges: this.edges.map((e) => `${e.from}->${e.to}`),
    }
  }

  clear(): void {
    this.current = null
    this.clips = []
    this.root = null
    this.entityId = -1
    this.nodes.clear()
    this.edges.length = 0
  }

  private transition(animator: GltfAnimator, nodeName: string, fade: number): boolean {
    const node = this.nodes.get(nodeName)
    if (!node || !this.root) return false
    const ok = animator.play(
      this.entityId,
      node.clip,
      this.clips,
      this.root,
      fade,
      node.loop !== false,
      node.speed ?? 1,
    )
    if (!ok) return false
    this.current = nodeName
    return true
  }
}
