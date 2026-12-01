import * as THREE from 'three'

/** Plays embedded glTF AnimationClips via AnimationMixer (+ optional 1D blend). */
export class GltfAnimator {
  private readonly mixers = new Map<number, THREE.AnimationMixer>()
  private readonly actions = new Map<number, THREE.AnimationAction>()
  private readonly blendB = new Map<number, THREE.AnimationAction>()

  attach(entityId: number, root: THREE.Object3D, clips: THREE.AnimationClip[]): string[] {
    const mixer = new THREE.AnimationMixer(root)
    this.mixers.set(entityId, mixer)
    return clips.map((c) => c.name)
  }

  play(
    entityId: number,
    clipName: string,
    clips: THREE.AnimationClip[],
    root: THREE.Object3D,
    fade = 0.2,
    loop = true,
    speed = 1,
  ): boolean {
    this.clearBlendB(entityId)
    let mixer = this.mixers.get(entityId)
    if (!mixer) {
      mixer = new THREE.AnimationMixer(root)
      this.mixers.set(entityId, mixer)
    }
    const clip = findClip(clips, clipName)
    if (!clip) return false
    const prev = this.actions.get(entityId)
    if (prev && fade > 0) prev.fadeOut(fade)
    else prev?.stop()
    const action = mixer.clipAction(clip)
    action.setLoop(loop ? THREE.LoopRepeat : THREE.LoopOnce, Infinity)
    action.timeScale = speed
    action.setEffectiveWeight(1)
    action.reset()
    if (fade > 0) action.fadeIn(fade).play()
    else action.play()
    this.actions.set(entityId, action)
    return true
  }

  /** 1D blend: weight 0 = clipA, 1 = clipB (agent param driven). */
  playBlend(
    entityId: number,
    clipA: string,
    clipB: string,
    weight: number,
    clips: THREE.AnimationClip[],
    root: THREE.Object3D,
    loop = true,
    speed = 1,
  ): boolean {
    let mixer = this.mixers.get(entityId)
    if (!mixer) {
      mixer = new THREE.AnimationMixer(root)
      this.mixers.set(entityId, mixer)
    }
    const a = findClip(clips, clipA)
    const b = findClip(clips, clipB)
    if (!a || !b) return false
    const w = Math.min(1, Math.max(0, weight))
    this.clearBlendB(entityId)
    const prev = this.actions.get(entityId)
    prev?.stop()
    const actA = mixer.clipAction(a)
    const actB = mixer.clipAction(b)
    for (const act of [actA, actB]) {
      act.setLoop(loop ? THREE.LoopRepeat : THREE.LoopOnce, Infinity)
      act.timeScale = speed
      act.reset().play()
    }
    actA.setEffectiveWeight(1 - w)
    actB.setEffectiveWeight(w)
    this.actions.set(entityId, actA)
    this.blendB.set(entityId, actB)
    return true
  }

  setBlendWeight(entityId: number, weight: number): boolean {
    const a = this.actions.get(entityId)
    const b = this.blendB.get(entityId)
    if (!a || !b) return false
    const w = Math.min(1, Math.max(0, weight))
    a.setEffectiveWeight(1 - w)
    b.setEffectiveWeight(w)
    return true
  }

  tick(dt: number): void {
    for (const mixer of this.mixers.values()) mixer.update(dt)
  }

  remove(entityId: number): void {
    this.clearBlendB(entityId)
    this.actions.get(entityId)?.stop()
    this.actions.delete(entityId)
    this.mixers.delete(entityId)
  }

  clear(): void {
    this.blendB.clear()
    this.actions.clear()
    this.mixers.clear()
  }

  private clearBlendB(entityId: number): void {
    this.blendB.get(entityId)?.stop()
    this.blendB.delete(entityId)
  }
}

function findClip(clips: THREE.AnimationClip[], clipName: string): THREE.AnimationClip | undefined {
  return (
    clips.find((c) => c.name === clipName) ??
    clips.find((c) => c.name.toLowerCase().includes(clipName.toLowerCase())) ??
    clips[0]
  )
}
