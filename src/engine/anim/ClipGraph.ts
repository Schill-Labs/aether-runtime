import type { GltfAnimator } from './GltfAnimator'
import type * as THREE from 'three'

/** 1D blend between two clips driven by a named agent param (not a visual AnimBP tree). */
export type ClipBlend = {
  a: string
  b: string
  param: string
}

export type ClipNode = {
  name: string
  clip: string
  loop?: boolean
  speed?: number
  blend?: ClipBlend
}

export type ClipEdge = {
  from: string
  to: string
  fade?: number
  when_param?: string
  when_gte?: number
  when_lte?: number
}

function gateOk(edge: ClipEdge, params: Map<string, number>): boolean {
  if (!edge.when_param) return true
  const v = params.get(edge.when_param) ?? 0
  if (edge.when_gte != null && v < edge.when_gte) return false
  if (edge.when_lte != null && v > edge.when_lte) return false
  return true
}

/**
 * Agent motion recipe over GltfAnimator — declarative nodes/edges + blend params.
 * Invented for tool-loop authoring + world_hash verify (not a Unity AnimBP port).
 */
export class ClipGraph {
  private readonly nodes = new Map<string, ClipNode>()
  private readonly edges: ClipEdge[] = []
  private readonly params = new Map<string, number>()
  private current: string | null = null
  private playing: string | null = null
  private playingB: string | null = null
  private blendWeight = 0
  private lastFade = 0
  private entityId = -1
  private clips: THREE.AnimationClip[] = []
  private root: THREE.Object3D | null = null

  define(nodes: ClipNode[], edges: ClipEdge[] = []): void {
    this.nodes.clear()
    this.edges.length = 0
    this.params.clear()
    for (const n of nodes) this.nodes.set(n.name, n)
    this.edges.push(...edges)
    this.current = null
    this.playing = null
    this.playingB = null
    this.blendWeight = 0
    this.lastFade = 0
  }

  bind(entityId: number, root: THREE.Object3D, clips: THREE.AnimationClip[]): void {
    this.entityId = entityId
    this.root = root
    this.clips = clips
    this.current = null
  }

  setParam(name: string, value: number): void {
    this.params.set(name, Math.min(1, Math.max(0, value)))
    this.syncBlendFromParams(null)
  }

  setParams(pairs: Record<string, number>): void {
    for (const [k, v] of Object.entries(pairs)) {
      this.params.set(k, Math.min(1, Math.max(0, Number(v) || 0)))
    }
    this.syncBlendFromParams(null)
  }

  start(animator: GltfAnimator, nodeName: string): boolean {
    return this.transition(animator, nodeName, 0)
  }

  go(animator: GltfAnimator, nodeName: string, force = false): boolean {
    return this.playNode(animator, nodeName, force)
  }

  playNode(
    animator: GltfAnimator,
    nodeName: string,
    force = false,
    fade?: number,
  ): boolean {
    if (!this.current) return this.transition(animator, nodeName, fade ?? 0)
    if (this.current === nodeName) {
      if (fade != null) this.lastFade = fade
      return true
    }
    const edge = this.edges.find((e) => e.from === this.current && e.to === nodeName)
    if (!edge && !force) return false
    if (edge && !force && !gateOk(edge, this.params)) return false
    return this.transition(animator, nodeName, fade ?? edge?.fade ?? 0.25)
  }

  playClip(animator: GltfAnimator, clip: string, fade = 0.2): boolean {
    if (!this.root) return false
    const ok = animator.play(this.entityId, clip, this.clips, this.root, fade, true, 1)
    if (!ok) return false
    this.playing = clip
    this.playingB = null
    this.blendWeight = 0
    this.lastFade = fade
    for (const [name, n] of this.nodes) {
      if (n.clip === clip) {
        this.current = name
        break
      }
    }
    return true
  }

  state() {
    const blendParam =
      this.current && this.nodes.get(this.current)?.blend
        ? this.nodes.get(this.current)!.blend!.param
        : null
    return {
      entityId: this.entityId,
      current: this.current,
      nodes: [...this.nodes.keys()],
      edges: this.edges.map((e) => `${e.from}->${e.to}`),
      playing: this.playing,
      playing_b: this.playingB,
      blend: this.blendWeight,
      blend_param: blendParam,
      params: Object.fromEntries(this.params),
      fade: this.lastFade,
    }
  }

  /** Compact digest for world_hash. */
  digest(): string {
    const parts = [
      String(this.entityId),
      this.current ?? '-',
      this.playing ?? '-',
    ]
    if (this.playingB) {
      parts.push(`b=${this.playingB}`)
      parts.push(`w=${this.blendWeight.toFixed(2)}`)
    }
    for (const [k, v] of [...this.params.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
      parts.push(`${k}=${v.toFixed(2)}`)
    }
    return parts.join(':')
  }

  clear(): void {
    this.current = null
    this.playing = null
    this.playingB = null
    this.blendWeight = 0
    this.lastFade = 0
    this.clips = []
    this.root = null
    this.entityId = -1
    this.nodes.clear()
    this.edges.length = 0
    this.params.clear()
  }

  private syncBlendFromParams(animator: GltfAnimator | null): void {
    if (!this.current) return
    const node = this.nodes.get(this.current)
    if (!node?.blend) return
    this.blendWeight = this.params.get(node.blend.param) ?? 0
    this.playing = node.blend.a
    this.playingB = node.blend.b
    if (animator && this.root) {
      animator.playBlend(
        this.entityId,
        node.blend.a,
        node.blend.b,
        this.blendWeight,
        this.clips,
        this.root,
        node.loop !== false,
        node.speed ?? 1,
      )
    }
  }

  private transition(animator: GltfAnimator, nodeName: string, fade: number): boolean {
    const node = this.nodes.get(nodeName)
    if (!node || !this.root) return false
    if (node.blend) {
      this.blendWeight = this.params.get(node.blend.param) ?? 0
      const ok = animator.playBlend(
        this.entityId,
        node.blend.a,
        node.blend.b,
        this.blendWeight,
        this.clips,
        this.root,
        node.loop !== false,
        node.speed ?? 1,
      )
      if (!ok) return false
      this.playing = node.blend.a
      this.playingB = node.blend.b
    } else {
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
      this.playing = node.clip
      this.playingB = null
      this.blendWeight = 0
    }
    this.current = nodeName
    this.lastFade = fade
    return true
  }
}
