import * as THREE from 'three'

/** Plays embedded glTF AnimationClips via AnimationMixer. */
export class GltfAnimator {
  private readonly mixers = new Map<number, THREE.AnimationMixer>()
  private readonly actions = new Map<number, THREE.AnimationAction>()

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
    let mixer = this.mixers.get(entityId)
    if (!mixer) {
      mixer = new THREE.AnimationMixer(root)
      this.mixers.set(entityId, mixer)
    }
    const clip =
      clips.find((c) => c.name === clipName) ??
      clips.find((c) => c.name.toLowerCase().includes(clipName.toLowerCase())) ??
      clips[0]
    if (!clip) return false
    const prev = this.actions.get(entityId)
    if (prev && fade > 0) prev.fadeOut(fade)
    else prev?.stop()
    const action = mixer.clipAction(clip)
    action.setLoop(loop ? THREE.LoopRepeat : THREE.LoopOnce, Infinity)
    action.timeScale = speed
    action.reset()
    if (fade > 0) action.fadeIn(fade).play()
    else action.play()
    this.actions.set(entityId, action)
    return true
  }

  tick(dt: number): void {
    for (const mixer of this.mixers.values()) mixer.update(dt)
  }

  remove(entityId: number): void {
    this.actions.get(entityId)?.stop()
    this.actions.delete(entityId)
    this.mixers.delete(entityId)
  }

  clear(): void {
    this.actions.clear()
    this.mixers.clear()
  }
}
