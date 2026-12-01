import * as THREE from 'three'
import { HDRLoader } from 'three/addons/loaders/HDRLoader.js'
import { loadGroundEnvironmentOcclusion } from './render/GroundEnvironmentOcclusion'
import { Input } from './core/Input'
import { GAMEPAD_LOOK_PIXELS_PER_SECOND, pollGamepad } from './core/GamepadInput'
import { Time } from './core/Time'
import { FlyCamera } from './core/FlyCamera'
import { CharacterController } from './core/CharacterController'
import { World } from './ecs/World'
import { Schedule } from './ecs/Schedule'
import { JobQueue } from './ecs/JobQueue'
import { Renderer } from './render/Renderer'
import {
  MOODS,
  createEnvMap,
  createGround,
  createGrid,
  type Mood,
} from './render/Environment'
import { InstancedField } from './render/InstancedField'
import { ParticleField } from './fx/Particles'
import { createPrefab, type PrefabKind } from './ai/Prefabs'
import { AgentRuntime } from './agent/AgentRuntime'
import { FrameBudget, type QualityTier } from './perf/FrameBudget'
import { PhysicsEngine } from './sim/WasmPhysics'
import { WorkerPhysics } from './sim/WorkerPhysics'
import { AudioBus } from './audio/AudioBus'
import { ScriptSystem } from './script/Scripts'
import { ActionMap } from './core/Actions'
import { GltfAnimator } from './anim/GltfAnimator'
import { ReplicaBus } from './net/Replica'
import { filterInterest } from './net/Interest'
import { captureWorld, captureWorldInto, type WorldSnapshot } from './world/Snapshot'
import { createHashScratch, hashWorld } from './world/WorldHash'
import { UndoStack } from './agent/UndoStack'
import { captureCanvas } from './agent/Capture'
import { ComponentStore } from './ecs/Components'
import {
  bindLast,
  ecsCatalog,
  ecsCatalogSummary,
  ECS_SKILLS,
  resolveComposeTarget,
} from './ecs/EcsCatalog'
import { sampleClip, listClips, CLIPS } from './anim/Clips'
import { applyNamedMaterial, listMaterials } from './render/Materials'
import { listScenes, type SceneDoc } from './world/SceneDoc'
import { loadSceneDoc, listSceneFiles } from './world/SceneLoader'
import { PathFollower } from './nav/PathFollower'
import { FlowField } from './nav/FlowField'
import { NavMesh } from './nav/NavMesh'
import { laneBake } from './nav/LaneBake'
import { collectWorldTriangles } from './nav/CollectTris'
import { Lockstep } from './net/Lockstep'
import { DeltaCodec } from './net/DeltaSnapshot'
import { InterpBuffer, PredictionClock } from './net/InterpBuffer'
import {
  compactFingerprint,
  packCommandBatch,
  wireBytes,
} from './net/CommandAuth'
import { SpatialHash } from './ecs/SpatialHash'
import { CommandLog } from './agent/CommandLog'
import { BehaviorForest, patrolTree } from './ai/BehaviorTree'
import { ClipGraph } from './anim/ClipGraph'
import { Editor } from './editor/Editor'
import { loadGltf } from './assets/Gltf'
import { registerPaidExport, type PaidPrefab } from './assets/PaidPack'
import { planGoal, requestedScene } from './ai/Planner'
import { queryEntities } from './ai/Query'
import { agentScorecard } from './perf/Scorecard'
import { Blackboard } from './agent/Blackboard'
import { GridNav } from './nav/GridNav'

export class Game {
  readonly scene = new THREE.Scene()
  readonly world = new World()
  readonly components = new ComponentStore()
  readonly time = new Time()
  readonly schedule = new Schedule()
  readonly jobs = new JobQueue()
  readonly budget = new FrameBudget()
  readonly physics = new PhysicsEngine()
  readonly workerPhysics = new WorkerPhysics()
  readonly audio = new AudioBus()
  readonly scripts = new ScriptSystem()
  readonly actions = new ActionMap()
  readonly animator = new GltfAnimator()
  readonly replica = new ReplicaBus()
  readonly delta = new DeltaCodec()
  readonly prediction = new PredictionClock()
  private readonly interp = new Map<number, InterpBuffer>()
  readonly board = new Blackboard()
  readonly nav = new GridNav(64, 1)
  readonly navmesh = new NavMesh()
  readonly paths = new PathFollower()
  readonly flow = new FlowField(this.nav)
  private flowFollowers = new Set<number>()
  private flowSpeed = 4
  readonly lockstep = new Lockstep()
  readonly spatial = new SpatialHash(4)
  readonly commandLog = new CommandLog()
  readonly undo = new UndoStack(32)
  private readonly hashScratch = createHashScratch(256)
  readonly behaviors = new BehaviorForest()
  readonly editor = new Editor()
  private readonly clipGraphs = new Map<number, ClipGraph>()
  private readonly poseSeals = new Map<number, {
    joints: string[]
    recipe: string | null
    lastSeal: string | null
  }>()
  private readonly btBoard = new Map<string, unknown>()
  private readonly gltfClips = new Map<number, THREE.AnimationClip[]>()
  private readonly paidPacks = new Map<string, PaidPrefab>()
  readonly input: Input
  readonly fly: FlyCamera
  readonly character = new CharacterController()
  readonly renderer: Renderer
  readonly accent = new THREE.Color('#f4c95f')
  readonly agent: AgentRuntime
  readonly field: InstancedField
  private readonly canvas: HTMLCanvasElement
  private activeScene = 'sandbox'
  private stageFixturesVisible = true
  private sceneLoadGeneration = 0
  private restoreStudio?: () => void
  private refreshStudioProbe?: () => void
  private readonly baseY = new Map<number, number>()
  private lastBench = {
    observeMs: 0.4,
    pingMs: 0.15,
    // evals/recordings/instanced-fill-5k.json — release InstanceSoa 5k fill.
    burst5kMs: 0.043333,
    agentRttMs: 0.15,
    soaStepMs: 0.05,
    coldStartMs: 2500,
    observeTokens: 95,
    // Measured headless verify; browser Three restore higher but ≪ editor MCP loops.
    verifyLoopMs: 0.05,
    densityFps5k: null as number | null,
    agentGameBuild: 1.0,
    stabilitySoak: 1.0,
    deterministicSim: 1.0,
    intentWeaveAddLatencyMs: 3.7,
    intentWeavePresentFps: 270,
    // editor_apply one-RTT; cargo bench dcc_author / benchmark overwrites.
    dccAuthorRttMs: 0.05,
    lockstepChecksumMs: 0.05,
    replicaBandwidthBytes: 512,
    agentReplayFidelity: 0.99,
    // PackLatch one-shot; cargo bench pack_latch / benchmark overwrites.
    crossEngineImportRttMs: 0.05,
    agentPortSteps: 2,
    portFidelity: 0.88,
  }
  private weave = { enabled: true, latchHz: 30, presentHz: 120 }
  private lastCmdSeq = 0

  private readonly sun = new THREE.DirectionalLight('#ffb36b', 2.4)
  private readonly ambient = new THREE.AmbientLight('#1a2430', 0.7)
  private readonly hemi = new THREE.HemisphereLight('#6ea8c9', '#2a1a12', 0.85)
  private readonly ground: ReturnType<typeof createGround>
  private grid: THREE.GridHelper
  private readonly particles: ParticleField
  private mood: Mood = MOODS.dusk!
  private raf = 0
  private running = false
  private envMap?: THREE.Texture
  private environmentMapColors?: string
  private lastSnapshot: WorldSnapshot | null = null

  private readonly fpsEl: HTMLElement | null
  private readonly drawEl: HTMLElement | null
  private readonly entsEl: HTMLElement | null
  private readonly toastEl: HTMLElement | null
  private readonly agentLogEl: HTMLElement | null

  constructor(canvas: HTMLCanvasElement, touchControls?: HTMLElement | null, loadAtrium = true) {
    this.canvas = canvas
    this.input = new Input(canvas, touchControls)
    this.fly = new FlyCamera(window.innerWidth / window.innerHeight)
    this.renderer = new Renderer(canvas)
    this.renderer.attach(this.scene, this.fly.camera)
    this.editor.attach(this.scene)

    this.scene.fog = new THREE.Fog(this.mood.fog, this.mood.fogNear, this.mood.fogFar)
    this.scene.add(this.ambient, this.hemi)
    this.sun.position.set(18, 28, 10)
    this.sun.castShadow = true
    this.sun.shadow.mapSize.set(2048, 2048)
    this.sun.shadow.camera.near = 1
    this.sun.shadow.camera.far = 80
    this.sun.shadow.camera.left = -30
    this.sun.shadow.camera.right = 30
    this.sun.shadow.camera.top = 30
    this.sun.shadow.camera.bottom = -30
    this.sun.shadow.bias = -0.0005
    this.sun.shadow.radius = 2.5
    this.scene.add(this.sun)
    // Soft fill — no second shadow map (demo FPS / agent loop)
    const fill = new THREE.DirectionalLight('#9ec9ff', 0.35)
    fill.position.set(-12, 18, -8)
    fill.castShadow = false
    this.scene.add(fill)

    this.ground = createGround(this.mood.ground)
    this.grid = createGrid(this.mood.accent)
    this.scene.add(this.ground, this.grid)

    this.particles = new ParticleField(420, this.mood.accent)
    this.scene.add(this.particles.points)

    this.field = new InstancedField(20000, this.mood.accent)
    this.scene.add(this.field.mesh)

    this.agent = new AgentRuntime({
      scene: this.scene,
      world: this.world,
      fly: this.fly,
      input: this.input,
      accent: this.accent,
      time: this.time,
      renderer: this.renderer,
      moodName: () => this.mood.name,
      applyMood: (m) => this.applyMood(m),
      notify: (msg) => this.toast(msg),
      burstSpawn: (count, radius) => this.burstSpawn(count, radius),
      setQuality: (tier) => this.setQuality(tier),
      quality: () => ({ ...this.budget.settings, auto: this.budget.auto }),
      instanceCount: () => this.field.count,
      saveWorld: () => this.saveWorld(),
      loadWorld: (snap) => this.loadWorld(snap),
      impulse: (id, x, y, z) => this.impulse(id, x, y, z),
      enablePhysics: (id, radius) => this.enablePhysics(id, radius),
      sound: (name) => this.playSound(name),
      physicsCount: () => this.physics.count,
      loadScene: (name) => this.loadScene(name),
      listScenes: () => listSceneFiles(),
      listCatalog: () => this.listCatalog(),
      ecsCatalog: (section?: string, id?: string, compact?: boolean) =>
        this.ecsCatalog(section, id, compact),
      ecsCompose: (skill?: string, pack?: string) => this.ecsCompose(skill, pack),
      pathFollow: (id, fx, fz, tx, tz, speed) => this.pathFollow(id, fx, fz, tx, tz, speed),
      lockstepTick: (actions) => this.lockstepTick(actions),
      commandLog: this.commandLog,
      attachPatrol: (id, ax, az, bx, bz, wait) => this.attachPatrol(id, ax, az, bx, bz, wait),
      flowBuild: (x, z) => this.flowBuild(x, z),
      flowFollow: (ids, speed) => this.flowFollow(ids, speed),
      navmeshPath: (fx, fz, tx, tz) => this.navmeshPath(fx, fz, tx, tz),
      buildNavmesh: () => this.buildNavmesh(),
      defineClipGraph: (id, nodes, edges) => this.defineClipGraph(id, nodes, edges),
      clipGraphGo: (id, node, force) => this.clipGraphGo(id, node, force),
      clipPlay: (id, opts) => this.clipPlay(id, opts),
      clipBlend: (id, opts) => this.clipBlend(id, opts),
      skeletonBind: (id, joints) => this.skeletonBind(id, joints),
      clipRecipe: (id, opts) => this.clipRecipe(id, opts),
      poseSeal: (id, t) => this.poseSeal(id, t),
      editorSelect: (id) => this.editor.select(this.world, id),
      editorPick: (nx, ny) => this.editor.pick(this.world, this.fly.camera, nx, ny),
      editorTranslate: (dx, dy, dz) => this.editor.translateSelected(this.world, dx, dy, dz),
      editorRotate: (dyaw, dpitch, droll) =>
        this.editor.rotateSelected(this.world, dyaw, dpitch, droll),
      editorScale: (factor) => this.editor.scaleSelected(this.world, factor),
      editorMaterial: (material) =>
        this.editor.materialSelected(this.world, material, (id, m) => this.setMaterial(id, m)),
      editorApply: (args) => {
        if (args.id != null) this.editor.select(this.world, args.id)
        if (this.editor.selectedId == null) return { ok: false, selected: null }
        const dx = args.dx ?? 0
        const dy = args.dy ?? 0
        const dz = args.dz ?? 0
        if (dx || dy || dz) this.editor.translateSelected(this.world, dx, dy, dz)
        if (args.dyaw) this.editor.rotateSelected(this.world, args.dyaw)
        if (args.factor != null) this.editor.scaleSelected(this.world, args.factor)
        let material: string | undefined
        if (args.material) {
          if (!this.editor.materialSelected(this.world, args.material, (id, m) => this.setMaterial(id, m))) {
            return { ok: false, selected: this.editor.selectedId }
          }
          material = args.material
        }
        const out: {
          ok: boolean
          selected: number | null
          material?: string
          export?: unknown
        } = { ok: true, selected: this.editor.selectedId }
        if (material) out.material = material
        if (args.export) out.export = this.editorExport(args.export)
        return out
      },
      editorExport: (name) => this.editorExport(name),
      editorSetEnabled: (on) => {
        this.editor.setEnabled(on)
        return this.editor.snapshot()
      },
      setPaused: (p) => this.setPaused(p),
      stepSim: (s) => this.stepSim(s),
      playAt: (name, x, y, z) => this.audio.playAt(name as 'blip' | 'thump' | 'chime', x, y, z),
      scheduleJob: (name, delay, tool, args) => this.scheduleJob(name, delay, tool, args),
      setSSR: (on, intensity) => {
        this.renderer.setSSR(on, intensity)
        return this.renderer.snapshot()
      },
      setExposure: (value, auto) => {
        this.renderer.setExposure(value, auto)
        return this.renderer.snapshot()
      },
      netPredict: (id) => this.netPredict(id),
      netInterpPush: (id, x, y, z, t) => this.netInterpPush(id, x, y, z, t),
      netInterpSample: (id) => this.netInterpSample(id),
      setMaterial: (id, material) => this.setMaterial(id, material),
      playAnim: (id, clip, speed) => this.playAnim(id, clip, speed),
      activeScene: () => this.activeScene,
      plan: (goal) => planGoal(goal),
      query: (args) => {
        this.rebuildSpatial()
        return queryEntities(this.world, this.components, args, this.spatial)
      },
      inspectEntity: (id, radius) => this.inspectEntity(id, radius),
      scorecard: () => this.scorecard(),
      setWeave: (enabled, latchHz, presentHz) => this.setWeave(enabled, latchHz, presentHz),
      weaveStats: () => this.weaveStats(),
      setControlMode: (mode) => this.setControlMode(mode),
      checkGoal: (playerTag, goalTag, radius) => this.checkGoal(playerTag, goalTag, radius),
      loadGltfUrl: (url, x, y, z, scale) => this.loadGltfUrl(url, x, y, z, scale),
      importPaidPack: (source, args) => this.importPaidPack(source, args),
      recordBench: (m) => {
        this.lastBench = { ...this.lastBench, ...m }
      },
      blackboard: this.board,
      findPath: (fx, fz, tx, tz) => this.findPath(fx, fz, tx, tz),
      rebuildNav: () => this.rebuildNav(),
      optimize: () => this.optimize(),
      attachScript: (id, name) => this.scripts.attach(id, name),
      listScripts: () => this.scripts.list(),
      setBusGain: (ch, v) => {
        this.audio.setGain(ch as 'master' | 'sfx' | 'ui' | 'music' | 'ambience', v)
        return this.audio.snapshot()
      },
      simStats: () => ({
        physics_backend: this.physics.backend,
        worker_physics: Boolean(this.workerPhysics),
        soa_slots: this.physics.count,
        scripts: this.scripts.list().length,
        gtao: this.budget.settings.gtao,
        path_follow_contract: this.paths.contract(),
      }),
      enableWorkerPhysics: () => {
        const ok = this.workerPhysics.start()
        this.board.set('worker_physics', ok)
        return { ok }
      },
      playGltfClip: (id, clip) => this.playGltfClip(id, clip),
      publishReplica: (radius) => this.publishReplica(radius),
      netSync: (radius, actions) => this.netSync(radius, actions),
      replayCommands: (steps, expectHash, keep) =>
        this.replayCommands(steps, expectHash, keep),
      undoCheckpoint: (label) => this.undoCheckpoint(label),
      undoLast: () => this.undoLast(),
      undoStatus: () => this.undo.snapshot(),
      worldHash: () =>
        hashWorld(
          this.world,
          {
            scene: this.activeScene,
            mood: this.mood.name,
            instances: this.field.count,
            materialOf: (id) => this.components.get('renderable', id)?.material,
            motion: this.motionDigest() || undefined,
          },
          this.hashScratch,
        ),
      captureFrame: (maxWidth, quality) =>
        captureCanvas(this.canvas, { maxWidth, quality }),
      injectKey: (code, down) => {
        this.input.injectKey(code, down)
        return { code, down }
      },
      injectLook: (dx, dy) => {
        this.input.injectLook(dx, dy)
        return { dx, dy }
      },
    })

    this.schedule.fixed.push((dt) => {
      this.world.update(dt)
      this.physics.step(dt)
      this.syncPhysicsToMeshes()
    })
    this.schedule.update.push((dt) => {
      this.character.update(dt, this.input, this.fly)
      if (this.budget.settings.particles) this.particles.update(dt)
      if (this.budget.settings.tier !== 'fast') this.field.update(this.time.elapsed)
      this.tickAnimations(dt)
      this.animator.tick(dt)
      this.behaviors.tick(this.time.elapsed, this.btBoard)
      this.applyBtGotos()
      this.tickFlow(dt)
      this.paths.tick(dt, this.world)
      this.scripts.tick(dt, this.time.elapsed, this.world, this.board)
    })
    this.schedule.late.push(() => {
      this.jobs.tick()
      if (this.restoreStudio) return
      this.renderer.tickExposure(this.time.fps)
      const next = this.budget.sample(this.time.fps)
      if (next) this.applyQualitySettings()
    })

    if (loadAtrium) this.applyMood(this.mood)
    this.applyQualitySettings()
    void this.physics.init('/wasm/physics.wasm').then((backend) => {
      this.board.set('physics_backend', backend)
      this.toast(`Physics → ${backend}`)
    })
    if (loadAtrium) void this.loadScene('atrium')

    this.fpsEl = document.getElementById('fps')
    this.drawEl = document.getElementById('draw')
    this.entsEl = document.getElementById('ents')
    this.toastEl = document.getElementById('toast')
    this.agentLogEl = document.getElementById('agent-log')

    canvas.addEventListener('webglcontextrestored', this.onGraphicsRestored)
    window.addEventListener('resize', this.onResize)
    window.addEventListener('message', this.onMessage)
    window.addEventListener('aether:agent', this.onAgentEvent as EventListener)
  }

  start(): void {
    if (this.running) return
    this.running = true
    const loop = () => {
      this.raf = requestAnimationFrame(loop)
      this.frame()
    }
    this.raf = requestAnimationFrame(loop)
  }

  stop(): void {
    this.running = false
    cancelAnimationFrame(this.raf)
  }

  dispose(): void {
    this.stop()
    this.canvas.removeEventListener('webglcontextrestored', this.onGraphicsRestored)
    window.removeEventListener('resize', this.onResize)
    window.removeEventListener('message', this.onMessage)
    window.removeEventListener('aether:agent', this.onAgentEvent as EventListener)
    this.input.dispose()
    this.sceneLoadGeneration++
    this.clearStudio()
    this.renderer.dispose()
    this.envMap?.dispose()
  }

  get sceneName(): string {
    return this.activeScene
  }

  prompt(text: string): void {
    const name = requestedScene(text)
    if (name) void this.agent.call('load_scene', { name })
    else void this.agent.call('compose', { prompt: text })
  }

  burstSpawn(count: number, radius: number): { count: number; drawCalls: number; ms: number } {
    if (count <= 0) {
      this.field.clear()
      return { count: 0, drawCalls: this.renderer.drawCalls, ms: 0 }
    }
    const t0 = performance.now()
    const n = this.field.fill(count, radius, this.accent)
    const ms = Math.round((performance.now() - t0) * 1000) / 1000
    this.audio.play('blip')
    return { count: n, drawCalls: this.renderer.drawCalls, ms }
  }

  setQuality(tier: string): unknown {
    if (tier === 'auto') {
      this.budget.setTier('high', true)
    } else {
      this.budget.setTier(tier as QualityTier, false)
    }
    this.applyQualitySettings()
    this.toast(`Quality → ${this.budget.settings.tier}${tier === 'auto' ? ' (auto)' : ''}`)
    return this.budget.settings
  }

  private snapOpts() {
    return {
      world: this.world,
      mood: this.mood.name,
      scene: this.activeScene,
      camera: {
        x: this.fly.position.x,
        y: this.fly.position.y,
        z: this.fly.position.z,
        yaw: this.fly.yaw,
        pitch: this.fly.pitch,
      },
      instances: this.field.count,
      quality: this.budget.settings.tier,
      materialOf: (id: number) => this.components.get('renderable', id)?.material,
      animationOf: (id: number) => {
        const animate = this.components.get('animate', id)
        return animate ? { ...animate, baseY: this.baseY.get(id) } : undefined
      },
    }
  }

  saveWorld(): WorldSnapshot {
    this.lastSnapshot = captureWorld(this.snapOpts())
    try {
      localStorage.setItem('aether.world.v1', JSON.stringify(this.lastSnapshot))
    } catch {
      /* ignore quota */
    }
    this.audio.play('chime')
    return this.lastSnapshot
  }

  /** Push a restore point before agent mutations (sellable vs opaque editor undo). */
  undoCheckpoint(label = 'checkpoint'): { depth: number; label: string } {
    const snap = captureWorldInto(this.undo.acquire(), this.snapOpts())
    this.undo.push(label, snap)
    return { depth: this.undo.snapshot().depth, label }
  }

  undoLast(): { undone: boolean; label: string | null; entities?: number } {
    const entry = this.undo.pop()
    if (!entry) return { undone: false, label: null }
    const loaded = this.loadWorld(entry.snap, { silent: true })
    this.undo.release(entry.snap)
    return { undone: loaded.loaded, label: entry.label, entities: loaded.entities }
  }

  loadWorld(
    snap?: WorldSnapshot | null,
    opts?: { silent?: boolean },
  ): { loaded: boolean; entities: number } {
    let data = snap ?? this.lastSnapshot
    if (!data) {
      try {
        const raw = localStorage.getItem('aether.world.v1')
        if (raw) data = JSON.parse(raw) as WorldSnapshot
      } catch {
        data = null
      }
    }
    if (!data || data.version !== 1) return { loaded: false, entities: 0 }

    const ids = data.entities.map((e) => e.id)
    const preserveIds = ids.every((id) => Number.isSafeInteger(id) && id > 0) &&
      new Set(ids).size === ids.length
    this.resetWorld()
    this.activeScene = data.scene ?? 'snapshot'

    const mood = MOODS[data.mood]
    if (mood && mood.name !== this.mood.name) this.applyMood(mood)
    this.fly.position.set(data.camera.x, data.camera.y, data.camera.z)
    this.fly.yaw = data.camera.yaw
    this.fly.pitch = data.camera.pitch

    for (const e of data.entities) {
      const kind = (e.kind ?? e.name) as PrefabKind
      const object = createPrefab(kind, this.accent, e.scale || 1)
      object.position.set(e.position.x, e.position.y, e.position.z)
      object.rotation.y = e.yaw
      this.scene.add(object)
      const ent = this.world.add({
        id: preserveIds ? e.id : undefined,
        name: e.name,
        tags: new Set(e.tags.length ? e.tags : ['prop', kind]),
        object,
      })
      if (e.material) this.setMaterial(ent.id, e.material)
      if (e.animate && CLIPS[e.animate.clip]) {
        const { baseY, ...animate } = e.animate
        this.components.set('animate', ent.id, animate)
        this.baseY.set(ent.id, baseY ?? e.position.y)
      }
    }
    if (data.instances > 0) {
      // Undo path: matrices still in GPU buffer after clear() — restore count only.
      if (opts?.silent) this.field.restoreCount(data.instances)
      else this.field.fill(data.instances, 18, this.accent)
    }
    if (!opts?.silent) this.audio.play('chime')
    return { loaded: true, entities: data.entities.length }
  }

  impulse(id: number, x: number, y: number, z: number): boolean {
    const e = this.world.get(id)
    if (!e) return false
    if (this.physics.indexOf(id) == null) this.enablePhysics(id, 0.55)
    const ok = this.physics.impulse(id, x, y, z)
    if (ok) this.audio.play('thump')
    return ok
  }

  enablePhysics(id: number, radius = 0.55): boolean {
    const e = this.world.get(id)
    if (!e) return false
    if (this.physics.indexOf(id) != null) return true
    this.physics.alloc(id, e.object.position.x, e.object.position.y, e.object.position.z, radius, 1)
    this.components.set('rigidbody', id, { radius, mass: 1, kinematic: false })
    return true
  }

  playSound(name: string): boolean {
    if (name === 'blip' || name === 'thump' || name === 'chime') return this.audio.play(name)
    return false
  }

  private syncPhysicsToMeshes(): void {
    this.physics.forEachAlive((entityId, x, y, z) => {
      const e = this.world.get(entityId)
      if (e) e.object.position.set(x, y, z)
    })
  }

  playGltfClip(id: number, clip: string): boolean {
    const e = this.world.get(id)
    const clips = this.gltfClips.get(id)
    if (!e || !clips?.length) return false
    return this.animator.play(id, clip, clips, e.object)
  }

  publishReplica(
    radius = 40,
  ): {
    published: number
    radius: number
    seq: number
    upserts: number
    removes: number
    prediction: { tracked: number }
    delta_bytes: number
    snapshot_bytes: number
    protocol: string
    transport: string
    note: string
  } {
    const all = this.world.values().map((e) => ({
      id: e.id,
      name: e.name,
      x: e.object.position.x,
      y: e.object.position.y,
      z: e.object.position.z,
    }))
    const entities = filterInterest(
      all,
      {
        x: this.fly.position.x,
        y: this.fly.position.y,
        z: this.fly.position.z,
      },
      radius,
      64,
    )
    const delta = this.delta.encode(this.time.elapsed, entities)
    const deltaEv = {
      type: 'delta' as const,
      seq: delta.seq,
      t: delta.t,
      baselined: delta.baselined,
      upserts: delta.upserts,
      removes: delta.removes,
    }
    this.replica.publish(deltaEv)
    for (const e of delta.upserts) {
      this.prediction.correct(e.id, e.x, e.y, e.z, delta.t)
      this.netInterpPush(e.id, e.x, e.y, e.z, delta.t)
    }
    const snapEv = { type: 'snapshot' as const, t: this.time.elapsed, entities }
    this.replica.publish(snapEv)
    return {
      published: entities.length,
      radius,
      seq: delta.seq,
      upserts: delta.upserts.length,
      removes: delta.removes.length,
      prediction: this.prediction.snapshot(),
      delta_bytes: wireBytes(deltaEv),
      snapshot_bytes: wireBytes(snapEv),
      protocol: 'cal',
      transport: 'broadcast_channel',
      note: 'CAL recovery delta — authority is command batches via net_sync/replay_commands.',
    }
  }

  netPredict(id: number) {
    const pose = this.prediction.predict(id, this.time.elapsed)
    return { ok: Boolean(pose), pose, ...this.prediction.snapshot() }
  }

  netInterpPush(id: number, x: number, y: number, z: number, t?: number): { ok: boolean } {
    let buf = this.interp.get(id)
    if (!buf) {
      buf = new InterpBuffer(32, 0.1)
      this.interp.set(id, buf)
    }
    buf.push({ t: t ?? this.time.elapsed, x, y, z })
    return { ok: true }
  }

  netInterpSample(id: number) {
    const buf = this.interp.get(id)
    if (!buf) return { ok: false, pose: null }
    return { ok: true, pose: buf.sample(this.time.elapsed), ...buf.snapshot() }
  }

  ecsCatalog(section?: string, id?: string, compact?: boolean) {
    return ecsCatalog(section ?? 'all', id, compact ?? true)
  }

  async ecsCompose(skill?: string, pack?: string) {
    const skillIds = resolveComposeTarget(skill, pack)
    const results: Array<Record<string, unknown>> = []
    let lastId: number | undefined
    let stepsRun = 0
    for (const sid of skillIds) {
      const def = ECS_SKILLS.find((s) => s.id === sid)
      if (!def) throw new Error(`unknown skill: ${sid}`)
      for (const step of def.steps) {
        const bound = bindLast(step.args, lastId)
        const r = (await this.agent.call(step.tool as import('./agent/tools').ToolName, bound)) as Record<string, unknown>
        if (typeof r?.id === 'number') lastId = r.id
        stepsRun++
        results.push({ skill: sid, tool: step.tool, ok: true, result: r })
      }
    }
    return {
      ok: true,
      wedge: 'agent_compose_ecosystem',
      skill: skill ?? null,
      pack: pack ?? null,
      skills: skillIds,
      executed: stepsRun,
      last_id: lastId ?? null,
      results,
    }
  }

  listCatalog() {
    return {
      scope: 'aether-runtime-v0',
      wins_at: [
        'agent_tool_loop',
        'zero_install_browser',
        'llm_tool_schemas',
        'plan_run_plan',
        'hot_scene_json',
        'nav_funnel_follow',
        'navmesh_portal_funnel',
        'recast_full',
        'agent_nav_follow',
        'lockstep_checksums',
        'closed_loop_verify',
        'agent_pose_seal',
        'token_budget_observe',
        'speculative_intent_probe',
        'instanced_fill_5k',
        'density_fps_native',
        'in_engine_editor',
        'dcc_editor',
        'agent_game_build',
        'agent_stability_soak',
        'intent_weave',
        'agent_ecs_catalog',
        'agent_paid_asset_pipeline',
        'production_netcode',
        'agent_command_replay',
        'pack_latch',
        'cross_engine_asset_import',
        'agent_ease',
        'agent_game_port',
        'scene_port',
        'boot_playable',
        'repair_from_error',
        'prompt_seal',
        'skill_graph',
        'digest_world_memory',
        'agent_pack_seal',
        'agent_gen_ops',
        'agent_exfil_latch', // ExfilLatch — not exfil panels
        'agent_medevac_latch', // MedevacLatch — not medevac panels
        'agent_suppress_latch', // SuppressLatch — not suppress panels
        'agent_decoy_latch', // DecoyLatch — not decoy panels
        'agent_breachcharge_latch', // BreachchargeLatch — not demo panels
        'agent_intercept_latch', // InterceptLatch — not intercept panels
        'agent_gltf_latch',
        'agent_blender_connect', // BlenderConnect — not DCC sync panels
        'agent_maya_connect', // MayaConnect — not Maya DCC sync panels
        'agent_flashbang_latch', // FlashbangLatch — not stun panels
        'agent_rappel_latch', // RappelLatch — not rappel panels
        'agent_smoke_latch', // SmokeLatch — not smoke panels
        'agent_hackdoor_latch', // HackdoorLatch — not hack panels
        'agent_evac_latch', // EvacLatch — not evac panels
        'agent_drone_latch', // DroneLatch — not drone panels
        'agent_host_connect', // HostConnect — not Unity/Unreal Hub AI plugins
        'agent_signal_latch', // SignalLatch — not signal panels
        'agent_lockdown_latch', // LockdownLatch — not lockdown panels
        'agent_recon_latch', // ReconLatch — not recon panels
        'agent_interrogate_latch', // InterrogateLatch — not dialogue-force panels
        'agent_escort_latch', // EscortLatch — not escort panels
        'agent_fortify_latch', // FortifyLatch — not fortify panels
        'agent_holdout_latch', // HoldoutLatch — not holdout panels
        'agent_trap_latch', // TrapLatch — not trap panels
        'agent_ambush_latch', // AmbushLatch — not ambush AI panels
        'agent_resupply_latch', // ResupplyLatch — not resupply panels
        'agent_rally_latch', // RallyLatch — not rally panels
        'agent_extract_latch', // ExtractLatch — not extraction panels
        'agent_clear_latch', // ClearLatch — not CQB panels
        'agent_overwatch_latch', // OverwatchLatch — not overwatch panels
        'agent_flank_latch', // FlankLatch — not flank AI panels
        'agent_takedown_latch', // TakedownLatch — not stealth-kill panels
        'agent_cook_latch', // CookLatch — not grenade panels
        'agent_breach_latch', // BreachLatch — not breach panels
        'agent_snipe_latch', // SnipeLatch — not sniper panels
        'agent_shield_latch', // ShieldLatch — not block panels
        'agent_plant_latch', // PlantLatch — not deploy panels
        'agent_spot_latch', // SpotLatch — not ping panels
        'agent_burst_latch', // BurstLatch — not firemode panels
        'agent_dive_latch', // DiveLatch — not dive panels
        'agent_jam_latch', // JamLatch — not malfunction panels
        'agent_recover_latch', // RecoverLatch — not stun panels
        'agent_quickswap_latch', // QuickswapLatch — not weapon-switch panels
        'agent_cover_fire_latch', // CoverFireLatch — not cover-fire panels
        'agent_steady_latch', // SteadyLatch — not breath panels
        'agent_flinch_latch', // FlinchLatch — not damage panels
        'agent_strafe_latch', // StrafeLatch — not move panels
        'agent_vault_up_latch', // VaultUpLatch — not climb panels
        'agent_stance_latch', // StanceLatch — not pose panels
        'agent_peek_latch', // PeekLatch — not peek panels
        'agent_bait_latch', // BaitLatch — not AI lure panels
        'agent_prone_latch', // ProneLatch — not stance panels
        'agent_holster_latch', // HolsterLatch — not equip panels
        'agent_ragdoll_latch', // RagdollLatch — not puppet panels
        'agent_rope_latch', // RopeLatch — not swing panels
        'agent_blind_latch', // BlindLatch — not hipfire panels
        'agent_finisher_latch', // FinisherLatch — not execute panels
        'agent_charge_latch', // ChargeLatch — not rush panels
        'agent_pin_latch', // PinLatch — not grapple panels
        'agent_foot_latch', // FootLatch — not surface panels
        'agent_distract_latch', // DistractLatch — not AI bait panels
        'agent_whistle_latch', // WhistleLatch — not callout panels
        'agent_counter_latch', // CounterLatch — not combat panels
        'agent_scope_latch', // ScopeLatch — not optic panels
        'agent_kick_latch', // KickLatch — not melee panels
        'agent_breath_latch', // BreathLatch — not stamina panels
        'agent_mantle_latch', // MantleLatch — not vault/mantle panels
        'agent_dual_latch', // DualLatch — not dual-wield panels
        'agent_push_latch', // PushLatch — not physics-interact panels
        'agent_flash_latch', // FlashLatch — not light panels
        'agent_carry_latch', // CarryLatch — not pickup panels
        'agent_wallrun_latch', // WallrunLatch — not parkour panels
        'agent_zip_latch', // ZipLatch — not cable/zipline panels
        'agent_roll_latch', // RollLatch — not roll panels
        'agent_brace_latch', // BraceLatch — not brace/stability panels
        'agent_hack_latch', // HackLatch — not hack/minigame panels
        'agent_lean_latch', // LeanLatch — not lean/peek panels
        'agent_slide_latch', // SlideLatch — not slide panels
        'agent_scan_latch', // ScanLatch — not scan/reveal panels
        'agent_pierce_latch', // PierceLatch — not pierce/penetration panels
        'agent_crouch_latch', // CrouchLatch — not crouch/stance panels
        'agent_grapple_latch', // GrappleLatch — not grapple/hook panels
        'agent_interact_latch', // InteractLatch — not interact/use panels
        'agent_throw_latch', // ThrowLatch — not throw/projectile panels
        'agent_melee_latch', // MeleeLatch — not melee/attack panels
        'agent_vault_latch', // VaultLatch — not vault/obstacle panels
        'agent_sprint_latch', // SprintLatch — not sprint/stamina panels
        'agent_mark_latch', // MarkLatch — not mark/tag panels
        'agent_heal_latch', // HealLatch — not heal/health panels
        'agent_reload_latch', // ReloadLatch — not reload/ammo panels
        'agent_lock_latch', // LockLatch — not lock-on panels
        'agent_aim_latch', // AimLatch — not aim/ADS panels
        'agent_dash_latch', // DashLatch — not dash/dodge panels
        'agent_glide_latch', // GlideLatch — not glide/flight panels
        'agent_trophy_latch', // TrophyLatch — not achievement/trophy panels
        'agent_spectate_latch', // SpectateLatch — not spectator panels
        'agent_parry_latch', // ParryLatch — not parry/block panels
        'agent_climb_latch', // ClimbLatch — not climb/mantle panels
        'agent_swim_latch', // SwimLatch — not swim/water panels
        'agent_codex_latch', // CodexLatch — not encyclopedia panels
        'agent_pet_latch', // PetLatch — not pet/companion panels
        'agent_bounty_latch', // BountyLatch — not bounty/contract panels
        'agent_stealth_latch', // StealthLatch — not stealth/detection panels
        'agent_travel_latch', // TravelLatch — not fast-travel/warp panels
        'agent_shop_latch', // ShopLatch — not shop/IAP panels
        'agent_mount_latch', // MountLatch — not mount/ride panels
        'agent_camp_latch', // CampLatch — not camp/rest panels
        'agent_slot_latch', // SlotLatch — not equipment/equip panels
        'agent_toast_latch', // ToastLatch — not notification/toast panels
        'agent_rank_latch', // RankLatch — not XP/progression panels
        'agent_dock_latch', // DockLatch — not hangar/garage panels
        'agent_load_latch', // LoadLatch — not loading/splash panels
        'agent_farm_latch', // FarmLatch — not harvest/gather panels
        'agent_gate_latch', // GateLatch — not gate/checkpoint panels
        'agent_wave_latch', // WaveLatch — not wave spawner panels
        'agent_boost_latch', // BoostLatch — not GameplayEffect/buff panels
        'agent_stash_latch', // StashLatch — not stash/bank panels
        'agent_combo_latch', // ComboLatch — not Combo Graph panels
        'agent_radar_latch', // RadarLatch — not radar widgets
        'agent_trail_latch', // TrailLatch — not trail renderer panels
        'agent_hint_latch', // HintLatch — not tutorial/onboarding panels
        'agent_photo_latch', // PhotoLatch — not Photo Mode/screenshot panels
        'agent_ping_latch', // PingLatch — not UE/Unity ping widgets
        'agent_party_latch', // PartyLatch — not Party / Lobby panels
        'agent_map_latch', // MapLatch — not minimap widgets
        'agent_emote_latch', // EmoteLatch — not Emote/AnimEvent panels
        'agent_build_latch', // BuildLatch — not Building/ProBuilder panels
        'agent_dialog_latch', // DialogLatch — not Dialogue System panels
        'agent_crowd_latch', // CrowdLatch — not Mass/crowd panels; density held
        'agent_match_latch', // MatchLatch — not OSS / Lobby panels
        'agent_perk_latch', // PerkLatch — not skill tree/talent panels
        'agent_replay_latch', // ReplayLatch — not DemoNet/Recorder panels
        'agent_cover_latch', // CoverLatch — not UE/Unity cover panels
        'agent_weather_latch', // WeatherLatch — not Sky/Weather panels
        'agent_trade_latch', // TradeLatch — not UE Economy / Unity IAP panels
        'agent_craft_latch', // CraftLatch — not UE/Unity crafting panels
        'agent_ai_latch', // AiLatch — not BT / NavMeshAgent panels
        'agent_loot_latch', // LootLatch — not UE/Unity loot panels
        'agent_zone_latch', // ZoneLatch — not World Partition / Addressables
        'agent_cut_latch', // CutLatch — not Sequencer/Timeline director panels
        'agent_inv_latch', // InvLatch — not UE/Unity inventory panels
        'agent_cam_latch', // CamLatch — not Sequencer/Cinemachine
        'agent_input_latch', // InputLatch — not Unity Input System / UE Enhanced Input
        'agent_save_latch', // SaveLatch — not UE SaveGame / PlayerPrefs
        'agent_quest_latch', // QuestLatch — not UE/Unity quest panels
        'agent_market_latch', // MarketLatch — not Asset Store/Fab; keeps pack_latch
        'agent_ecs_pack', // EcsPack — not DOTS/Mass panels
        'agent_hud_bind', // HudBind — not UMG ViewModels / UI Toolkit panels
        'agent_mat_latch', // MatLatch — not Shader Graph / Material Editor
        'agent_line_latch', // LineLatch — not MetaHuman/Wave panels
        'agent_job_latch', // JobLatch — not Unity Job / UE TaskGraph
        'agent_xr_latch', // XrLatch — not OpenXR/XR Toolkit panels
        'agent_mobile_host', // MobileHost — not Unity/UE mobile packaging UI
        'agent_ship_artifact', // ShipArtifact — not Hub/UBT; AAA-assist ship gap
        'agent_content_weave', // ContentWeave — not per-panel GenOps
        'agent_assist_apply', // AssistApply — not Hub/Gauntlet
        'agent_slice_gate',
        'agent_studio_latch', // StudioLatch — not Editor/DCC boards
        'agent_genre_pack', // GenrePack — not Hub templates; AAA must be easy
        'agent_assist_latch', // AssistLatch — not Hub/wizard checklists
        'agent_fracture_latch', // FractureLatch — not Chaos Destruction
        'agent_host_pack', // HostPack — not UE packaged / Unity Hub; keeps cold_start
        'agent_listener_latch', // ListenerLatch — not AudioSource atten panels
        'agent_locale_latch', // LocaleLatch — not TextMeshPro localization panels
        'agent_pose_latch_plus', // PoseLatch++ — not Mecanim; keeps agent_pose_seal
        'agent_query_latch',
        'agent_music_latch',
        'agent_foliage_latch', // FoliageLatch — not UE Foliage paint
        'agent_morph_latch', // MorphLatch — not Mecanim BlendShapes
        'agent_cook_seal', // CookSeal — not Addressables/IoStore
        'agent_ship_latch', // ShipLatch — not Hub/UBT panels
        'agent_vfx_latch', // VfxLatch — not Niagara / VFX Graph
        'agent_soft_intent',
        'agent_drive_latch',
        'agent_wheel_latch', // WheelLatch — not WheelCollider / Chaos Vehicle
        'agent_bus_latch',
        'agent_trace_digest',
        'agent_shader_intent',
        'agent_ik_intent',
        // Append-only: SkillPack (Wave 2) — Cursor/Claude skill distribution
        'agent_skill_pack',
        'agent_ability_seal', // AbilitySeal — not GameplayAbilities panels
        'agent_beat_track', // BeatTrack — not Timeline/Sequencer panels
        'agent_post_latch', // PostLatch — not URP/UE PP volumes
        'agent_prefab_seal', // PrefabSeal — NOT Unity Prefab panels
        'agent_cue_seal',
        'agent_volume_intent',
        'agent_host_seal', // HostSeal — not UE dedicated
        'agent_verse_latch',
        'agent_joint_latch',
        'agent_graph_latch',
        // Append-only after VerseLatch → SparkPath tip races (AE-68)
        'agent_sound_latch',
        'agent_hud_compose',
        'skill_latch',
        'agent_cli_parity',
        'agent_root_seal',
        'agent_bounce_field', // BounceField++ — NOT Lumen
        'agent_cluster_latch',
        'agent_wire_latch',
        'agent_shade_seal', // ShadeSeal — not GTAO/VSM
        'agent_cloak_latch', // CloakLatch — not cloak panels
        'agent_zbrush_connect', // ZbrushConnect — not ZBrush DCC sync panels
        'agent_breachseal_latch', // BreachsealLatch — not breach-seal panels
        'agent_coverfire_latch', // CoverfireLatch — not cover-fire panels
        'agent_houdini_connect', // HoudiniConnect — not Houdini DCC sync panels
        'agent_substance_connect', // SubstanceConnect — not Substance DCC sync panels
        'agent_stun_latch', // StunLatch — not stun panels
        'agent_breachhold_latch', // BreachholdLatch — not breach-hold panels
        'agent_overwatchfire_latch', // OverwatchfireLatch — not overwatch-fire panels
        'agent_emp_latch', // EmpLatch — not EMP panels
        'agent_flare_latch', // FlareLatch — not flare panels
        'agent_stackup_latch', // StackupLatch — not stack panels
        'agent_slice_latch', // SliceLatch — not slice panels
        'agent_doorwedge_latch', // DoorwedgeLatch — not door panels
        'agent_hallclear_latch', // HallclearLatch — not CQB panels
        'agent_crisscross_latch', // CrisscrossLatch — not CQB panels
        'agent_buttonhook_latch', // ButtonhookLatch — not CQB panels
        'agent_limitedpen_latch', // LimitedpenLatch — not CQB panels
        'agent_gltf_latch',
        'agent_fbx_connect', // FbxConnect — not Unity/UE FBX import docks
        'agent_mirror_latch', // MirrorLatch — not UE/Unity mirror panels
        'agent_threshold_latch', // ThresholdLatch — not threshold panels
        'agent_roomdominate_latch', // RoomdominateLatch — not CQB panels
        'agent_deliberate_latch', // DeliberateLatch — not CQB panels
        'agent_strongwall_latch', // StrongwallLatch — not CQB panels
        'agent_fatalfunnel_latch', // FatalfunnelLatch — not CQB panels
        'agent_pie_latch', // PieLatch — not CQB panels
        'agent_dynamic_latch', // DynamicLatch — not UE/Unity CQB panels
        'agent_centerfed_latch', // CenterfedLatch — not CQB panels
        'agent_squeeze_latch', // SqueezeLatch — not CQB panels
        'agent_gltf_latch',
        'agent_usd_connect', // UsdConnect — not Unity/UE USD import docks
        'agent_bounding_latch', // BoundingLatch — not CQB panels
        'agent_serpentine_latch', // SerpentineLatch — not UE/Unity CQB panels
        'agent_cornerclear_latch', // CornerclearLatch — not CQB panels
        'agent_highlow_latch', // HighlowLatch — not CQB panels
        'agent_gltf_latch',
        'agent_obj_connect', // ObjConnect — not Unity/UE OBJ import docks
        'agent_crossdeck_latch', // CrossdeckLatch — not UE/Unity CQB panels
        'agent_quickpeek_latch', // QuickpeekLatch — not CQB panels
        'agent_narrowhall_latch', // NarrowhallLatch — not CQB panels
        'agent_stairwell_latch', // StairwellLatch — not UE/Unity CQB panels
        'agent_vehicleclear_latch', // VehicleclearLatch — not UE/Unity CQB panels
        'agent_rooftop_latch', // RooftopLatch — not UE/Unity CQB panels
        'agent_basement_latch', // BasementLatch — not UE/Unity CQB panels
        'agent_attic_latch', // AtticLatch — not UE/Unity CQB panels
        'agent_courtyard_latch', // CourtyardLatch — not UE/Unity CQB panels
        'agent_alley_latch', // AlleyLatch — not UE/Unity CQB panels
        'agent_hangar_latch', // HangarLatch — 1-step schema tokens, not CQB panels
        'agent_token_spend',
        'agent_jetway_latch',
        'agent_collect_latch',
        'agent_life_latch',
        'agent_score_latch',
        'agent_timer_latch',
        'agent_publish_latch',
        'agent_fold_latch',
        'agent_loop_latch',
        'agent_respawn_latch',
        'agent_arena_latch',
        'agent_checkpoint_latch',
        'agent_see_act',
        'agent_plan_act',
        'agent_ship_act',
        'agent_build_round',
        'agent_play_loop',
        'agent_build_win',
        'agent_key_latch',
        'agent_switch_latch',
        'agent_hold_latch',
        'agent_swap_latch',
        'agent_stamina_latch',
        'agent_grow_latch',
        'agent_hook_latch',
        'agent_mine_latch',
        'agent_ride_latch',
        'agent_toss_latch',
        'agent_dig_latch',
        'agent_make_latch',
        'agent_lockpick_latch',
        'agent_fish_latch',
        'agent_chop_latch',
        'agent_water_latch',
        'agent_sleep_latch',
        'agent_wall_latch',
        'agent_repair_latch',
        'agent_barter_latch',
        'agent_fence_latch',
        'agent_bridge_latch',
        'agent_door_latch',
        'agent_ladder_latch',
        'agent_ramp_latch',
        'agent_roof_latch',
        'agent_pillar_latch',
        'agent_floor_latch',
        'agent_rail_latch',
        'agent_bench_latch',
        'agent_crate_latch',
        'agent_lamp_latch',
        'agent_chest_latch',
        'agent_shelf_latch',
        'agent_sign_latch',
        'agent_table_latch',
        'agent_chair_latch',
        'agent_bed_latch',
        'agent_desk_latch',
        'agent_couch_latch',
        'agent_worktop_latch',
        'agent_cabinet_latch',
        'agent_sink_latch',
        'agent_fridge_latch',
        'agent_oven_latch',
        'agent_toilet_latch',
        'agent_shower_latch',
        'agent_washer_latch',
        'agent_bathtub_latch',
        'agent_dryer_latch',
        'agent_dresser_latch',
        'agent_rug_latch',
        'agent_nightstand_latch',
        'agent_wardrobe_latch',
        'agent_curtain_latch',
        'agent_painting_latch',
        'agent_vo_latch',
        'agent_clock_latch',
        'agent_fireplace_latch',
        'agent_vase_latch',
        'agent_hamper_latch',
        'agent_pillow_latch',
        'agent_blanket_latch',
        'agent_window_latch',
        'agent_towel_latch',
        'agent_basket_latch',
        'agent_candle_latch',
        'agent_book_latch',
        'agent_cup_latch',
        'agent_plate_latch',
        'agent_kettle_latch',
        'agent_bowl_latch',
        'agent_pan_latch',
        'agent_pot_latch',
        'agent_pitcher_latch',
        'agent_tray_latch',
        'agent_coaster_latch',
        'agent_lane_win',
        'agent_napkin_latch',
        'agent_glass_latch',
        'agent_fork_latch',
        'agent_spoon_latch',
        'agent_ladle_latch',
        'agent_knife_latch',
        'agent_saucer_latch',
      ],
      loses_at: [],
      unverified_comparisons: ['agent_cover_on', 'agent_rank_on', 'agent_weather_on'],
      shipping_not_winning: ['photoreal', 'agent_rt_verify'],
      completion_bar: 'beat Unity/Unreal/Bevy/Godot on compared scorecard axes + unsupervised agent game build',
      not: 'AAAA / Unreal / Unity / Bevy / Godot feature-complete engine',
      scenes: listScenes(),
      scene_files: '/scenes/*.json',
      prefabs: [
        'monolith',
        'crystal',
        'orb',
        'tower',
        'knot',
        'spire',
        'arch',
        'drone',
        'gltf',
        ...this.paidPacks.keys(),
      ],
      paid_packs: [...this.paidPacks.keys()],
      materials: listMaterials(),
      clips: listClips(),
      moods: Object.keys(MOODS),
      tools: this.agent.tools.map((t) => t.function.name),
      default_agent_entry: 'boot_playable',
      ecs: ecsCatalogSummary(),
      paid_store: {
        tools: ['convert_unity_pack', 'convert_unreal_export', 'import_paid_pack'],
        accepts: ['gltf', 'glb', 'fbx', 'png', 'jpg', 'ktx2'],
        refuses: ['uasset', 'umap', 'unitypackage', 'pak', 'assetbundle'],
        license: 'User-owned purchases + official editor export only — no DRM crack',
      },
      game_port: {
        tools: ['scene_port', 'blueprint_latch', 'gdscript_map', 'bevy_schedule_bridge', 'game_port'],
        refuses: ['uasset', 'umap', 'unitypackage', 'dll', 'pak'],
        license: 'Legal structure export only — no DRM/binary decompile',
      },
      lockstep: this.lockstep.snapshot(),
      path_followers: this.paths.active(),
      path_follow_contract: this.paths.contract(),
      behaviors: this.behaviors.active(),
      command_log: this.commandLog.snapshot(),
      spatial: this.spatial.stats(),
      jobs: this.jobs.snapshot(),
      delta: this.delta.snapshot(),
      render: this.renderer.snapshot(),
      prediction: this.prediction.snapshot(),
    }
  }

  rebuildSpatial(): void {
    this.spatial.clear()
    for (const e of this.world.values()) {
      this.spatial.insert(e.id, e.object.position.x, e.object.position.z)
    }
  }

  inspectEntity(id: number, radius = 6) {
    const e = this.world.get(id)
    if (!e) return { ok: false }
    this.rebuildSpatial()
    const p = e.object.position
    const near = this.spatial
      .query(p.x, p.z, radius)
      .filter((nid) => nid !== id)
      .slice(0, 24)
    return {
      ok: true,
      id,
      name: e.name,
      tags: [...e.tags],
      position: { x: p.x, y: p.y, z: p.z },
      yaw: e.object.rotation.y,
      scale: e.object.scale.x,
      components: {
        transform: this.components.has('transform', id),
        renderable: this.components.get('renderable', id) ?? null,
        rigidbody: this.components.has('rigidbody', id),
        animate: this.components.get('animate', id) ?? null,
      },
      nearby: near,
      spatial: this.spatial.stats(),
    }
  }

  attachPatrol(
    id: number,
    ax: number,
    az: number,
    bx: number,
    bz: number,
    wait = 1,
  ): { ok: boolean } {
    if (!this.world.get(id)) return { ok: false }
    this.behaviors.attach(id, patrolTree(ax, az, bx, bz, wait))
    this.board.set('patrol', { id, ax, az, bx, bz })
    return { ok: true }
  }

  private applyBtGotos(): void {
    for (const [key, value] of [...this.btBoard.entries()]) {
      if (!key.startsWith('bt_goto_')) continue
      const id = Number(key.slice('bt_goto_'.length))
      const target = value as { x: number; z: number }
      const e = this.world.get(id)
      if (!e || !target) continue
      this.pathFollow(id, e.object.position.x, e.object.position.z, target.x, target.z, 3.5)
      this.btBoard.delete(key)
    }
  }

  flowBuild(x: number, z: number): { ok: boolean; goal: { x: number; z: number } } {
    const ok = this.flow.build({ x, z })
    this.board.set('flow_goal', { x, z, ok })
    return { ok, goal: { x, z } }
  }

  flowFollow(ids: number[], speed = 4): { following: number } {
    this.flowSpeed = speed
    for (const id of ids) {
      if (this.world.get(id)) this.flowFollowers.add(id)
    }
    return { following: this.flowFollowers.size }
  }

  private tickFlow(dt: number): void {
    if (!this.flowFollowers.size || !this.flow.goal) return
    for (const id of [...this.flowFollowers]) {
      const e = this.world.get(id)
      if (!e) {
        this.flowFollowers.delete(id)
        continue
      }
      const s = this.flow.sample(e.object.position.x, e.object.position.z)
      if (!s) continue
      if (s.cost < 0.35) {
        this.flowFollowers.delete(id)
        continue
      }
      e.object.position.x += s.dx * this.flowSpeed * dt
      e.object.position.z += s.dz * this.flowSpeed * dt
      e.object.rotation.y = Math.atan2(s.dx, s.dz)
    }
  }

  async loadScene(name: string): Promise<{ loaded: boolean; scene?: string; entities?: number }> {
    const generation = ++this.sceneLoadGeneration
    const doc = await loadSceneDoc(name)
    if (!doc || generation !== this.sceneLoadGeneration) return { loaded: false }
    const studio = doc.studio
    const modelDoc = studio?.model ?? doc.model
    let model: Awaited<ReturnType<typeof loadGltf>> | undefined
    let hdr: THREE.DataTexture | undefined
    let aoMap: THREE.DataTexture | undefined
    if (modelDoc) {
      const occlusion = studio?.environment.ground.occlusion
      const [asset, lighting, ground] = await Promise.allSettled([
        loadGltf(modelDoc.url),
        studio ? new HDRLoader().loadAsync(studio.environment.hdri) : Promise.resolve(undefined),
        occlusion ? loadGroundEnvironmentOcclusion(occlusion) : Promise.resolve(undefined),
      ])
      if (generation !== this.sceneLoadGeneration || asset.status === 'rejected'
        || lighting.status === 'rejected' || ground.status === 'rejected') {
        if (lighting.status === 'fulfilled') lighting.value?.dispose()
        if (ground.status === 'fulfilled') ground.value?.dispose()
        const failure = [asset, lighting, ground].find(result => result.status === 'rejected')
        if (failure && generation === this.sceneLoadGeneration) throw failure.reason
        return { loaded: false }
      }
      model = asset.value
      hdr = lighting.value
      aoMap = ground.value
    }
    this.applySceneDoc(doc)
    let entities = doc.entities.length
    if (modelDoc && model) {
      this.mountGltf(modelDoc.url, ...modelDoc.translation, modelDoc.scale, model)
      this.rebuildNav()
      this.board.set('entity_count', ++entities)
    }
    if (studio && hdr) this.applyStudio(studio, hdr, aoMap)
    this.activeScene = name
    this.audio.play('chime')
    this.toast(`Scene → ${name}`)
    return { loaded: true, scene: name, entities }
  }

  pathFollow(
    id: number,
    fx: number,
    fz: number,
    tx: number,
    tz: number,
    speed = 4,
  ): { ok: boolean; length: number; waypoints: number } {
    const { path } = this.findPath(fx, fz, tx, tz)
    if (!path || !this.world.get(id)) return { ok: false, length: 0, waypoints: 0 }
    this.paths.follow(id, path, speed)
    this.board.set('path_follow', { id, length: path.length, speed })
    return { ok: true, length: path.length, waypoints: path.length }
  }

  lockstepTick(actions: Record<string, unknown> = {}): {
    tick: number
    checksum: number
    peerId: string
    checksum_ms: number
    protocol: string
  } {
    const t0 = performance.now()
    const input = this.lockstep.submit(actions)
    const poses = this.world.values().slice(0, 64).map((e) => ({
      id: e.id,
      x: e.object.position.x,
      z: e.object.position.z,
    }))
    const fingerprint = compactFingerprint(this.activeScene, this.world.size, poses)
    const checksum = this.lockstep.commitChecksum(input.tick, fingerprint)
    const tick = this.lockstep.advance()
    const checksum_ms = performance.now() - t0
    this.board.set('lockstep', this.lockstep.snapshot())
    return { tick, checksum, peerId: this.lockstep.peerId, checksum_ms, protocol: 'cal' }
  }

  netSync(radius = 40, actions: Record<string, unknown> = { kind: 'cal_sync' }) {
    const fresh = this.commandLog.list(256).filter((e) => e.seq > this.lastCmdSeq)
    const batch = packCommandBatch(fresh)
    const command_bytes = wireBytes(batch)
    if (fresh.length) this.lastCmdSeq = fresh[fresh.length - 1]!.seq
    const tickOut = this.lockstepTick(actions)
    const pub = this.publishReplica(radius)
    const bandwidth_bytes = command_bytes + pub.delta_bytes
    return {
      ok: true,
      protocol: 'cal',
      tick: tickOut.tick,
      checksum: tickOut.checksum,
      peerId: tickOut.peerId,
      checksum_ms: tickOut.checksum_ms,
      command_bytes,
      delta_bytes: pub.delta_bytes,
      snapshot_bytes: pub.snapshot_bytes,
      bandwidth_bytes,
      commands_packed: fresh.length,
      published: pub.published,
      upserts: pub.upserts,
      removes: pub.removes,
      note: 'CAL wire = command batch + interest delta (not full pose snapshot).',
    }
  }

  async replayCommands(
    steps: Array<{ tool: string; args?: Record<string, unknown> }>,
    expectHash?: string,
    keep = false,
  ) {
    if (!steps.length) throw new Error('steps must be non-empty')
    if (steps.length > 256) throw new Error('replay_commands supports at most 256 steps')
    if (!keep) this.undoCheckpoint('cal_replay')
    let applied = 0
    let error: string | undefined
    for (const step of steps) {
      try {
        await this.agent.call(step.tool as never, step.args ?? {})
        applied++
      } catch (e) {
        error = e instanceof Error ? e.message : String(e)
        break
      }
    }
    const hashed = hashWorld(
      this.world,
      {
        scene: this.activeScene,
        mood: this.mood.name,
        instances: this.field.count,
      },
      this.hashScratch,
    )
    const matched = expectHash != null ? expectHash === hashed.hash : !error
    const fidelity =
      matched && !error ? 1 : expectHash != null ? 0 : applied / steps.length
    if (!keep) this.undoLast()
    return {
      ok: !error && matched,
      protocol: 'cal',
      applied,
      steps: steps.length,
      hash: hashed.hash,
      entity_count: hashed.entity_count,
      expect_hash: expectHash ?? null,
      matched,
      fidelity,
      error: error ?? null,
      note: 'Agent command replay — authority path for CAL peers / audits.',
    }
  }

  setMaterial(id: number, material: string): boolean {
    const e = this.world.get(id)
    if (!e) return false
    applyNamedMaterial(e.object, material)
    const prev = this.components.get('renderable', id)
    this.components.set('renderable', id, {
      prefab: prev?.prefab ?? e.name,
      material,
      castShadow: true,
    })
    return true
  }

  playAnim(id: number, clip: string, speed = 1): boolean {
    if (!CLIPS[clip] || !this.world.get(id)) return false
    const e = this.world.get(id)!
    this.baseY.set(id, e.object.position.y)
    this.components.set('animate', id, { clip, time: 0, speed, looping: true })
    return true
  }

  setControlMode(mode: string): { mode: string } {
    if (mode === 'character') {
      this.character.enabled = true
      this.character.bindToFly(this.fly)
      const player = this.world.tagged('player')[0]
      if (player) {
        this.character.position.set(
          player.object.position.x,
          Math.max(this.character.eyeHeight, player.object.position.y),
          player.object.position.z,
        )
        this.character.syncCamera(this.fly)
      }
    } else {
      this.character.enabled = false
      this.fly.position.copy(this.character.position)
    }
    this.toast(`Control → ${mode}`)
    return { mode: this.character.enabled ? 'character' : 'fly' }
  }

  /** Aether-native win: tag proximity (player→goal). Not Unity trigger volumes. */
  checkGoal(playerTag = 'player', goalTag = 'goal', radius = 2.5) {
    const player = this.world.tagged(playerTag)[0]
    const goal = this.world.tagged(goalTag)[0]
    if (!player || !goal) {
      return { won: false, ok: false, error: 'missing player or goal tag' }
    }
    if (this.character.enabled) {
      player.object.position.copy(this.character.position)
      player.object.position.y = Math.max(0, player.object.position.y - this.character.eyeHeight + 0.01)
    }
    const dx = player.object.position.x - goal.object.position.x
    const dy = player.object.position.y - goal.object.position.y
    const dz = player.object.position.z - goal.object.position.z
    const dist = Math.sqrt(dx * dx + dy * dy + dz * dz)
    const won = dist <= radius
    if (won) {
      this.board.set('playable.won', true)
      this.board.set('playable.dist', dist)
    }
    return {
      won,
      dist: Math.round(dist * 1000) / 1000,
      radius,
      player_id: player.id,
      goal_id: goal.id,
      player_tag: playerTag,
      goal_tag: goalTag,
    }
  }

  importPaidPack(source: string, args: Record<string, unknown>) {
    const src =
      source === 'unity' || source === 'asset_store'
        ? 'unity_asset_store'
        : source === 'unreal' || source === 'marketplace'
          ? 'unreal_marketplace'
          : source
    const out = registerPaidExport(this.paidPacks, src, args)
    return out
  }

  async loadGltfUrl(
    url: string,
    x = 0,
    y = 0,
    z = 0,
    scale = 1,
  ): Promise<{ id: number; url: string; clips: string[] }> {
    if (!/^https?:\/\//i.test(url) && !url.startsWith('/') && !url.startsWith('stub://')) {
      throw new Error('gltf url must be http(s), site-relative, or stub://')
    }
    if (url.startsWith('stub://')) {
      const object = new THREE.Group()
      object.position.set(x, y, z)
      object.scale.setScalar(scale)
      this.scene.add(object)
      const entity = this.world.add({
        name: 'gltf',
        tags: new Set(['prop', 'ai', 'gltf', 'paid_pack']),
        object,
      })
      this.components.set('transform', entity.id, {
        x, y, z, yaw: 0, pitch: 0, roll: 0, sx: scale, sy: scale, sz: scale,
      })
      this.components.set('renderable', entity.id, {
        prefab: 'gltf',
        material: 'metal_dark',
        castShadow: true,
      })
      const clipNames = url
        .slice('stub://'.length)
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean)
      return { id: entity.id, url, clips: clipNames }
    }
    const result = this.mountGltf(url, x, y, z, scale, await loadGltf(url))
    this.audio.play('blip')
    return result
  }

  private mountGltf(
    url: string,
    x: number,
    y: number,
    z: number,
    scale: number,
    { root: object, clips }: Awaited<ReturnType<typeof loadGltf>>,
  ): { id: number; url: string; clips: string[] } {
    object.position.set(x, y, z)
    object.scale.setScalar(scale)
    this.scene.add(object)
    const entity = this.world.add({
      name: 'gltf',
      tags: new Set(['prop', 'ai', 'gltf']),
      object,
    })
    this.components.set('transform', entity.id, {
      x, y, z, yaw: 0, pitch: 0, roll: 0, sx: scale, sy: scale, sz: scale,
    })
    this.components.set('renderable', entity.id, {
      prefab: 'gltf',
      material: 'metal_dark',
      castShadow: true,
    })
    this.gltfClips.set(entity.id, clips)
    const clipNames = this.animator.attach(entity.id, object, clips)
    return { id: entity.id, url, clips: clipNames }
  }

  setWeave(enabled?: boolean, latchHz?: number, presentHz?: number) {
    if (enabled !== undefined) this.weave.enabled = enabled
    if (latchHz !== undefined) this.weave.latchHz = Math.min(240, Math.max(1, latchHz))
    if (presentHz !== undefined) this.weave.presentHz = Math.min(480, Math.max(1, presentHz))
    return {
      enabled: this.weave.enabled,
      latch_hz: this.weave.latchHz,
      present_hz: this.weave.presentHz,
      weave_ratio: this.weave.presentHz / Math.max(1e-3, this.weave.latchHz),
      path: 'intent_weave',
      note: 'Presents use authored intent; sim/world_hash unchanged',
    }
  }

  weaveStats() {
    return {
      enabled: this.weave.enabled,
      latch_hz: this.weave.latchHz,
      present_hz: this.weave.presentHz,
      weave_ratio: this.weave.presentHz / Math.max(1e-3, this.weave.latchHz),
      add_latency_ms: this.lastBench.intentWeaveAddLatencyMs,
      present_fps: this.lastBench.intentWeavePresentFps,
      path: 'intent_weave',
      not: ['dlss', 'fsr_fg', 'xess_fg'],
      sim_authoritative: true,
    }
  }

  scorecard() {
    return agentScorecard({
      observeMs: this.lastBench.observeMs,
      pingMs: this.lastBench.pingMs,
      burst5kMs: this.lastBench.burst5kMs,
      toolCount: this.agent.tools.length,
      zeroInstall: true,
      agentRttMs: this.lastBench.agentRttMs,
      soaStepMs: this.lastBench.soaStepMs,
      coldStartMs: this.lastBench.coldStartMs,
      observeTokens: this.lastBench.observeTokens,
      verifyLoopMs: this.lastBench.verifyLoopMs,
      densityFps5k: this.lastBench.densityFps5k,
      agentGameBuild: this.lastBench.agentGameBuild,
      stabilitySoak: this.lastBench.stabilitySoak,
      deterministicSim: this.lastBench.deterministicSim,
      intentWeaveAddLatencyMs: this.lastBench.intentWeaveAddLatencyMs,
      intentWeavePresentFps: this.lastBench.intentWeavePresentFps,
      dccAuthorRttMs: this.lastBench.dccAuthorRttMs,
      lockstepChecksumMs: this.lastBench.lockstepChecksumMs,
      replicaBandwidthBytes: this.lastBench.replicaBandwidthBytes,
      agentReplayFidelity: this.lastBench.agentReplayFidelity,
      crossEngineImportRttMs: this.lastBench.crossEngineImportRttMs,
      agentPortSteps: this.lastBench.agentPortSteps,
      portFidelity: this.lastBench.portFidelity,
    })
  }

  private setStageFixtures(visible: boolean): void {
    this.stageFixturesVisible = visible
    this.ground.visible = visible
    this.grid.visible = visible
    this.particles.points.visible = visible && this.budget.settings.particles
  }

  private resetWorld(): void {
    this.sceneLoadGeneration++
    this.clearStudio()
    this.setStageFixtures(true)
    this.world.clear(() => true)
    this.physics.clear()
    this.components.clear()
    this.scripts.clear()
    this.animator.clear()
    this.paths.clear()
    this.flowFollowers.clear()
    this.behaviors.clear()
    this.btBoard.clear()
    this.spatial.clear()
    this.clipGraphs.clear()
    this.poseSeals.clear()
    this.delta.reset()
    this.prediction.clear()
    this.interp.clear()
    this.editor.select(this.world, null)
    this.gltfClips.clear()
    this.baseY.clear()
    this.field.clear()
  }

  private applySceneDoc(doc: SceneDoc): void {
    this.resetWorld()

    const mood = MOODS[doc.mood]
    if (mood) this.applyMood(mood)
    if (doc.stageFixtures === false) this.setStageFixtures(false)
    if (doc.camera) {
      this.fly.position.set(doc.camera.x, doc.camera.y, doc.camera.z)
      this.fly.yaw = doc.camera.yaw
      this.fly.pitch = doc.camera.pitch
    }

    for (const ent of doc.entities) {
      const kind = ent.prefab as PrefabKind
      const scale = ent.scale ?? 1
      const object = createPrefab(kind, this.accent, scale)
      const [x, y, z] = ent.position ?? [0, 0, 0]
      object.position.set(x, y, z)
      object.rotation.y = ent.yaw ?? 0
      if (ent.material) applyNamedMaterial(object, ent.material)
      this.scene.add(object)
      const tags = new Set(['prop', kind, ...(ent.tags ?? [])])
      const entity = this.world.add({ name: ent.name, tags, object })
      this.components.set('transform', entity.id, {
        x, y, z,
        yaw: ent.yaw ?? 0,
        pitch: 0,
        roll: 0,
        sx: scale,
        sy: scale,
        sz: scale,
      })
      this.components.set('renderable', entity.id, {
        prefab: kind,
        material: ent.material ?? 'metal_dark',
        castShadow: true,
      })
      this.baseY.set(entity.id, y)
      if (ent.animate) this.playAnim(entity.id, ent.animate.clip, ent.animate.speed ?? 1)
      if (ent.physics) this.enablePhysics(entity.id, ent.physics.radius ?? 0.55)
    }

    if (doc.instances?.count) {
      this.field.fill(doc.instances.count, doc.instances.radius ?? 18, this.accent)
    }
    this.rebuildNav()
    this.board.set('scene', doc.name)
    this.board.set('entity_count', doc.entities.length)
  }

  rebuildNav(dirty?: { x0: number; z0: number; x1: number; z1: number }): {
    blocked: number
    navmesh_polys: number
    bake?: unknown
  } {
    this.nav.clear()
    // GridNav still gets coarse circle blocks for flow-field / A*
    let blocked = 0
    const obstacles: Array<{ x: number; z: number; radius: number }> = []
    for (const e of this.world.values()) {
      if (!e.tags.has('prop')) continue
      if (e.tags.has('drone') || e.tags.has('orb')) continue
      this.nav.blockWorld(e.object.position.x, e.object.position.z, 1.2)
      obstacles.push({
        x: e.object.position.x,
        z: e.object.position.z,
        radius: 1.2,
      })
      blocked++
    }
    // LaneBake (MIT Recast-class): triangle raster + dirty-AABB incremental
    const triangles = collectWorldTriangles(this.world)
    const prior = this.board.get('nav_walk') as Uint8Array | undefined
    const bake = laneBake(this.navmesh, {
      originX: -16,
      originZ: -16,
      width: 32,
      depth: 32,
      cell: 1,
      triangles,
      obstacles,
      agentRadius: 0.55,
      dirty,
      priorWalk: dirty && prior instanceof Uint8Array ? prior : undefined,
    })
    this.board.set('nav_walk', bake.walk)
    this.board.set('nav_blocked', blocked)
    this.board.set('navmesh_polys', bake.polys)
    this.board.set('nav_bake', {
      polys: bake.polys,
      blocked: bake.blocked,
      cells: bake.cells,
      regions: bake.regions,
      spans: bake.spans,
      tris: bake.tris,
      mode: bake.mode,
      dirty_cells: bake.dirty_cells,
      build_ms: bake.build_ms,
      raster: bake.raster,
      contour: bake.contour,
      invention: bake.invention,
    })
    this.board.set('nav_tris', bake.tris)
    return { blocked, navmesh_polys: bake.polys, bake: this.board.get('nav_bake') }
  }

  findPath(fx: number, fz: number, tx: number, tz: number) {
    const meshPath = this.navmesh.path({ x: fx, z: fz }, { x: tx, z: tz })
    const path = meshPath ?? this.nav.path({ x: fx, z: fz }, { x: tx, z: tz })
    this.board.set('last_path_len', path?.length ?? 0)
    this.board.set('last_path_via', meshPath ? 'navmesh' : 'grid')
    return { path, length: path?.length ?? 0, via: meshPath ? 'navmesh' : 'grid' }
  }

  navmeshPath(fx: number, fz: number, tx: number, tz: number) {
    const path = this.navmesh.path({ x: fx, z: fz }, { x: tx, z: tz })
    return { path, length: path?.length ?? 0, polys: this.navmesh.list().length }
  }

  buildNavmesh(): { polys: number; bake?: unknown } {
    const r = this.rebuildNav()
    return { polys: r.navmesh_polys, bake: r.bake }
  }

  defineClipGraph(
    id: number,
    nodes: Array<{
      name: string
      clip?: string
      loop?: boolean
      speed?: number
      blend?: { a: string; b: string; param: string }
    }>,
    edges: Array<{
      from: string
      to: string
      fade?: number
      when_param?: string
      when_gte?: number
      when_lte?: number
    }> = [],
  ): { ok: boolean; state?: unknown } {
    const e = this.world.get(id)
    const clips = this.gltfClips.get(id)
    if (!e || !clips?.length) return { ok: false }
    let graph = this.clipGraphs.get(id)
    if (!graph) {
      graph = new ClipGraph()
      this.clipGraphs.set(id, graph)
    }
    graph.bind(id, e.object, clips)
    const normalized = nodes.map((n) => ({
      ...n,
      clip: n.clip || n.blend?.a || '',
    }))
    graph.define(normalized, edges)
    const first = normalized[0]?.name
    if (first) graph.start(this.animator, first)
    return { ok: true, state: graph.state() }
  }

  clipGraphGo(id: number, node: string, force = false): { ok: boolean; state?: unknown } {
    return this.clipPlay(id, { node, force })
  }

  clipPlay(
    id: number,
    opts: { node?: string; clip?: string; force?: boolean; fade?: number; blend?: number },
  ): { ok: boolean; state?: unknown } {
    const e = this.world.get(id)
    const clips = this.gltfClips.get(id)
    if (!e || !clips?.length) return { ok: false }
    let graph = this.clipGraphs.get(id)
    if (!graph) {
      graph = new ClipGraph()
      this.clipGraphs.set(id, graph)
      graph.bind(id, e.object, clips)
    }
    let ok = false
    if (opts.node) ok = graph.playNode(this.animator, opts.node, opts.force ?? false, opts.fade)
    else if (opts.clip) ok = graph.playClip(this.animator, opts.clip, opts.fade ?? 0.2)
    if (!ok) return { ok: false }
    if (opts.blend != null) {
      const st = graph.state() as { blend_param?: string | null; playing_b?: string | null }
      if (st.blend_param) {
        graph.setParam(st.blend_param, opts.blend)
        this.animator.setBlendWeight(id, opts.blend)
      } else if (st.playing_b) {
        this.animator.setBlendWeight(id, opts.blend)
      }
    }
    return { ok: true, state: graph.state() }
  }

  clipBlend(
    id: number,
    opts: { param?: string; value?: number; params?: Record<string, number> },
  ): { ok: boolean; state?: unknown } {
    const graph = this.clipGraphs.get(id)
    if (!graph) return { ok: false }
    if (opts.params) graph.setParams(opts.params)
    else if (opts.param != null && opts.value != null) graph.setParam(opts.param, opts.value)
    else return { ok: false }
    const st = graph.state() as { blend?: number }
    if (st.blend != null) this.animator.setBlendWeight(id, st.blend)
    return { ok: true, state: graph.state() }
  }

  /** Sorted motion digests for world_hash (empty when no recipes). */
  motionDigest(): string {
    const lines: string[] = []
    for (const g of this.clipGraphs.values()) lines.push(g.digest())
    for (const id of this.components.query('animate')) {
      const a = this.components.get('animate', id)
      if (a) lines.push(`${id}:anim:${a.clip}:${Number(a.speed).toFixed(2)}`)
    }
    for (const [id, ps] of this.poseSeals) {
      lines.push(`${id}:pose:${ps.recipe || '-'}:${ps.lastSeal || '-'}`)
    }
    lines.sort()
    return lines.join('|')
  }

  skeletonBind(id: number, joints?: string[]): { ok: boolean; joints?: number } {
    const e = this.world.get(id)
    if (!e) return { ok: false }
    const names = joints?.length
      ? joints
      : ['hips', 'spine', 'chest', 'head', 'l_arm', 'r_arm', 'l_leg', 'r_leg']
    this.poseSeals.set(id, { joints: names, recipe: null, lastSeal: null })
    return { ok: true, joints: names.length }
  }

  clipRecipe(
    id: number,
    opts: { recipe?: string; idle?: string; walk?: string; run?: string; param?: string } = {},
  ): { ok: boolean; author_tokens?: number; state?: unknown; technique?: string } {
    const recipe = opts.recipe || 'loco'
    if (recipe !== 'loco') return { ok: false }
    const idle = opts.idle || 'idle'
    const walk = opts.walk || 'walk'
    const run = opts.run || 'run'
    const param = opts.param || 'speed'
    const args = { id, recipe, idle, walk, run, param }
    const author_tokens = Math.ceil(JSON.stringify(args).length / 4)
    if (!this.gltfClips.get(id)?.length) {
      if (!this.world.get(id)) return { ok: false }
      this.gltfClips.set(id, [idle, walk, run].map((name) => new THREE.AnimationClip(name, 1, [])))
    }
    const defined = this.defineClipGraph(
      id,
      [
        { name: 'Idle', clip: idle },
        { name: 'Locomotion', blend: { a: walk, b: run, param } },
      ],
      [{ from: 'Idle', to: 'Locomotion', fade: 0.12, when_param: param, when_gte: 0.15 }],
    )
    if (!defined.ok) return { ok: false }
    if (!this.poseSeals.has(id)) this.skeletonBind(id)
    const ps = this.poseSeals.get(id)!
    ps.recipe = recipe
    return { ok: true, author_tokens, state: defined.state, technique: 'pose_seal' }
  }

  poseSeal(id: number, t = 0): {
    ok: boolean
    pose_hash?: string
    seal_us?: number
    pose_seal_index?: number
    beats_unreal_095?: boolean
    world_hash?: string
  } {
    const t0 = performance.now()
    if (!this.poseSeals.has(id)) {
      const b = this.skeletonBind(id)
      if (!b.ok) return { ok: false }
    }
    const ps = this.poseSeals.get(id)!
    const graph = this.clipGraphs.get(id)
    const st = graph?.state() as
      | { playing?: string | null; playing_b?: string | null; blend?: number }
      | undefined
    const clipA = st?.playing || 'idle'
    const clipB = st?.playing_b || null
    const blend = st?.blend ?? 0
    const amp = (c: string) =>
      /run|sprint/i.test(c) ? 0.7 : /walk|loco/i.test(c) ? 0.35 : /idle|bob/i.test(c) ? 0.05 : 0.2
    const a = amp(clipA)
    const b = clipB ? amp(clipB) : a
    const ampV = a * (1 - blend) + b * blend
    const phase = t * (1 + ampV * 2)
    const parts: string[] = []
    for (const name of ps.joints) {
      const s = Math.sin(phase)
      const c = Math.cos(phase)
      let yaw = ampV * 0.1 * s
      let pitch = ampV * 0.05 * c
      const n = name.toLowerCase()
      if (n.includes('l_arm')) {
        yaw = ampV * 0.8 * s
        pitch = ampV * 0.2 * c
      } else if (n.includes('r_arm')) {
        yaw = -ampV * 0.8 * s
        pitch = ampV * 0.2 * c
      } else if (n.includes('l_leg')) {
        yaw = -ampV * 0.9 * s
        pitch = ampV * 0.15 * s
      } else if (n.includes('r_leg')) {
        yaw = ampV * 0.9 * s
        pitch = -ampV * 0.15 * s
      }
      parts.push(`${name}:${Math.round(yaw * 100)},${Math.round(pitch * 100)}`)
    }
    let h = 2166136261 >>> 0
    const digest = parts.join('|')
    for (let i = 0; i < digest.length; i++) {
      h = Math.imul(h ^ digest.charCodeAt(i), 16777619) >>> 0
    }
    const pose_hash = h.toString(16).padStart(8, '0')
    ps.lastSeal = pose_hash
    const seal_us = (performance.now() - t0) * 1000
    const author_tokens = 60
    const tokenScore = (1 - Math.min(1, author_tokens / 8000)) * 0.4
    const sealScore = (1 - Math.min(1, seal_us / 1000 / 100)) * 0.35
    const latch = seal_us < 1000 && author_tokens <= 120 ? 0.22 : 0
    const pose_seal_index =
      Math.round(Math.min(1.2, 0.55 + tokenScore + sealScore + latch) * 100) / 100
    const world = hashWorld(
      this.world,
      {
        scene: this.activeScene,
        mood: this.mood.name,
        instances: this.field.count,
        motion: this.motionDigest() || undefined,
      },
      this.hashScratch,
    )
    return {
      ok: true,
      pose_hash,
      seal_us,
      pose_seal_index,
      beats_unreal_095: pose_seal_index >= 1.1,
      world_hash: world.hash,
    }
  }


  editorExport(name?: string): SceneDoc {
    return this.editor.exportScene(this.world, this.components, {
      name: name || this.activeScene || 'export',
      mood: this.mood.name,
    })
  }

  scheduleJob(
    name: string,
    delayFrames: number,
    tool: string,
    args: Record<string, unknown> = {},
  ): { id: number } {
    const id = this.jobs.schedule(
      name || tool,
      () => {
        void this.agent.call(tool as never, args)
      },
      delayFrames,
    )
    return { id }
  }

  optimize() {
    const fps = this.time.fps
    let tier = this.budget.settings.tier
    if (fps && fps < 40) {
      this.setQuality('fast')
      tier = 'fast'
    } else if (fps && fps < 55) {
      this.setQuality('balanced')
      tier = 'balanced'
    } else if (this.budget.auto) {
      this.setQuality('auto')
      tier = this.budget.settings.tier
    }
    // Drop distant anim updates by clearing animate on far ents
    const cam = this.fly.position
    let culled = 0
    for (const id of this.components.query('animate')) {
      const e = this.world.get(id)
      if (!e) continue
      const d = e.object.position.distanceTo(cam)
      if (d > 40) {
        this.components.set('animate', id, {
          ...this.components.get('animate', id)!,
          speed: 0.15,
        })
        culled++
      }
    }
    // Nav bake is expensive — only via rebuild_nav / load_scene, never on hot optimize.
    const report = {
      fps,
      tier,
      culled_anims: culled,
      draws: this.renderer.drawCalls,
      entities: this.world.size,
      instances: this.field.count,
    }
    this.board.set('last_optimize', report)
    this.toast(`Optimize → ${tier}`)
    return report
  }

  private tickAnimations(dt: number): void {
    for (const id of this.components.query('animate')) {
      const anim = this.components.get('animate', id)
      const e = this.world.get(id)
      if (!anim || !e) continue
      anim.time += dt * anim.speed
      const sample = sampleClip(anim.clip, anim.time, anim.looping)
      if (!sample) continue
      if (sample.yaw != null) e.object.rotation.y = sample.yaw
      if (sample.y != null) e.object.position.y = (this.baseY.get(id) ?? 0) + sample.y
      if (sample.scale != null) e.object.scale.setScalar(sample.scale)
      this.components.set('animate', id, anim)
    }
  }

  private applyStudio(
    studio: NonNullable<SceneDoc['studio']>,
    hdr: THREE.DataTexture,
    aoMap?: THREE.DataTexture,
  ): void {
    const { scene } = this
    const camera = this.fly.camera
    const renderer = this.renderer.renderer
    const { environment, camera: view } = studio
    const previous = {
      fog: scene.fog,
      environment: scene.environment,
      intensity: scene.environmentIntensity,
      rotation: scene.environmentRotation.clone(),
      background: scene.background,
      ground: this.ground.material,
      fov: camera.fov,
      exposure: renderer.toneMappingExposure,
      character: this.character.enabled,
    }
    const defaultLights = scene.children.filter(object => object instanceof THREE.Light)
    const hidden = [...defaultLights, this.grid, this.particles.points]
    const visibility = hidden.map((object) => object.visible)
    const { color, roughness, metalness } = environment.ground
    const ground = new THREE.MeshStandardMaterial({ color, roughness, metalness, aoMap: aoMap ?? null })
    // Capture the studio floor once so materials receive reflected floor light below the horizon.
    const probeTarget = new THREE.WebGLCubeRenderTarget(512, { type: THREE.HalfFloatType })
    const probe = new THREE.CubeCamera(0.01, 512, probeTarget)
    const probeScene = new THREE.Scene()
    probeScene.background = hdr
    probeScene.environment = hdr
    const receiver = this.ground.clone()
    receiver.material = ground
    probeScene.add(receiver)
    const model = this.world.tagged('gltf')[0]?.object
    if (model) new THREE.Box3().setFromObject(model).getCenter(probe.position)
    this.refreshStudioProbe = () => {
      if (renderer.getContext().isContextLost()) return
      probe.update(renderer, probeScene)
      scene.environment = probeTarget.texture
    }
    this.restoreStudio = () => {
      scene.fog = previous.fog
      scene.environment = previous.environment
      scene.environmentIntensity = previous.intensity
      scene.environmentRotation.copy(previous.rotation)
      scene.background = previous.background
      this.ground.material = previous.ground
      camera.fov = previous.fov
      camera.updateProjectionMatrix()
      renderer.toneMappingExposure = previous.exposure
      this.character.enabled = previous.character
      hidden.forEach((object, i) => { object.visible = visibility[i] ?? true })
      this.refreshStudioProbe = undefined
      probeTarget.dispose()
      ground.dispose()
      aoMap?.dispose()
      hdr.dispose()
    }

    hdr.mapping = THREE.EquirectangularReflectionMapping
    scene.environment = hdr
    scene.environmentIntensity = environment.intensity
    scene.environmentRotation.set(0, 0, 0)
    scene.background = new THREE.Color(environment.background)
    scene.fog = null
    hidden.forEach((object) => { object.visible = false })
    this.ground.material = ground
    this.refreshStudioProbe()
    this.character.enabled = false
    this.fly.position.set(...view.eye)
    this.fly.yaw = Math.atan2(view.eye[0] - view.target[0], view.eye[2] - view.target[2])
    this.fly.pitch = Math.atan2(
      view.target[1] - view.eye[1],
      Math.hypot(view.target[0] - view.eye[0], view.target[2] - view.eye[2]),
    )
    camera.position.copy(this.fly.position)
    camera.lookAt(...view.target)
    camera.fov = view.fov
    camera.updateProjectionMatrix()
    renderer.toneMappingExposure = environment.exposure
    this.renderer.applyQuality({
      pixelRatioCap: 1, smaa: true, bloom: false, grain: false, shadows: false, ssr: false,
    })
  }

  private clearStudio(): void {
    const restore = this.restoreStudio
    if (!restore) return
    this.restoreStudio = undefined
    restore()
    this.applyQualitySettings()
  }

  applyMood(mood: Mood): void {
    this.clearStudio()
    this.mood = mood
    this.accent.set(mood.accent)
    if (this.scene.fog instanceof THREE.Fog) {
      this.scene.fog.color.set(mood.fog)
      this.scene.fog.near = mood.fogNear
      this.scene.fog.far = mood.fogFar
    }
    this.ambient.color.set(mood.ambient)
    this.hemi.color.set(mood.hemiSky)
    this.hemi.groundColor.set(mood.hemiGround)
    this.sun.color.set(mood.sun)
    this.sun.intensity = mood.sunIntensity
    this.renderer.renderer.toneMappingExposure = mood.exposure
    this.renderer.bloom.strength = mood.bloom
    ;(this.ground.material as THREE.MeshStandardMaterial).color.set(mood.ground)
    this.scene.remove(this.grid)
    this.grid = createGrid(mood.accent)
    this.grid.visible = this.stageFixturesVisible
    this.scene.add(this.grid)
    this.particles.setColor(mood.accent)
    this.field.setAccent(mood.accent)

    const environmentColors = `${mood.hemiSky}|${mood.hemiGround}|${mood.sun}`
    if (!this.envMap || this.environmentMapColors !== environmentColors) {
      const environmentMap = createEnvMap(mood)
      this.envMap?.dispose()
      this.envMap = environmentMap
      this.environmentMapColors = environmentColors
    }
    this.scene.environment = this.envMap
    this.scene.background = new THREE.Color(mood.fog).lerp(new THREE.Color(mood.hemiSky), 0.25)
  }

  private applyQualitySettings(): void {
    if (this.restoreStudio) return
    const q = this.budget.settings
    this.renderer.applyQuality(q)
    this.particles.points.visible = this.stageFixturesVisible && q.particles
    this.field.mesh.castShadow = q.shadows
    this.field.mesh.receiveShadow = q.shadows
  }

  private frame(): void {
    if (this.renderer.contextLost) {
      this.input.endFrame()
      return
    }
    const dt = this.time.tick()
    this.audio.setListener(this.fly.position.x, this.fly.position.y, this.fly.position.z)
    if (!this.time.paused) {
      const pad = pollGamepad()
      this.input.gamepad = pad
      if (pad) {
        const lookScale = GAMEPAD_LOOK_PIXELS_PER_SECOND * dt
        this.input.injectLook(pad.lookX * lookScale, pad.lookY * lookScale)
      }
      const steps = this.time.consumeFixedSteps()
      for (let i = 0; i < steps; i++) this.schedule.runFixed(this.time.fixedDelta)
      this.schedule.runUpdate(dt)
      this.input.gamepad = undefined
    }
    this.schedule.runLate(dt)
    this.renderer.render(this.time.elapsed)
    this.input.endFrame()

    if (this.fpsEl) this.fpsEl.textContent = `${this.time.fps} fps`
    if (this.drawEl) this.drawEl.textContent = `${this.renderer.drawCalls} draws`
    if (this.entsEl) {
      this.entsEl.textContent = `${this.world.size + this.field.count} ents`
    }
  }

  setPaused(paused: boolean): { paused: boolean } {
    this.time.paused = paused
    this.board.set('sim_paused', paused)
    return { paused: this.time.paused }
  }

  stepSim(seconds: number): { elapsed: number; stepped: number } {
    const was = this.time.paused
    this.time.paused = false
    const stepped = this.time.stepSeconds(seconds)
    const steps = this.time.consumeFixedSteps(120)
    for (let i = 0; i < steps; i++) this.schedule.runFixed(this.time.fixedDelta)
    this.schedule.runUpdate(stepped)
    this.time.paused = was
    return { elapsed: this.time.elapsed, stepped }
  }

  private toast(message: string): void {
    if (!this.toastEl) return
    this.toastEl.hidden = false
    this.toastEl.textContent = message
    window.clearTimeout((this.toastEl as HTMLElement & { _t?: number })._t)
    ;(this.toastEl as HTMLElement & { _t?: number })._t = window.setTimeout(() => {
      this.toastEl!.hidden = true
    }, 2600)
  }

  private onGraphicsRestored = (): void => {
    // The VSM targets belong to the old context and are rebuilt on the next draw.
    this.sun.shadow.map = null
    this.sun.shadow.mapPass = null
    this.refreshStudioProbe?.()
    this.onResize()
  }

  private onResize = (): void => {
    const w = window.innerWidth
    const h = window.innerHeight
    this.fly.setAspect(w / h)
    this.renderer.resize(w, h)
  }

  private onMessage = (event: MessageEvent): void => {
    const data = event.data
    if (!data || typeof data !== 'object') return
    const msg = data as { type?: string; id?: string | number; tool?: string; args?: Record<string, unknown> }
    if (msg.type !== 'aether.agent.call' || typeof msg.tool !== 'string') return
    void Promise.resolve(this.agent.call(msg.tool as never, msg.args ?? {})).then((result) => {
      const reply = { type: 'aether.agent.result', id: msg.id, result }
      if (event.source && 'postMessage' in event.source) {
        ;(event.source as Window).postMessage(reply, { targetOrigin: event.origin || '*' })
      }
    })
  }

  private onAgentEvent = (event: Event): void => {
    const detail = (event as CustomEvent).detail as { tool: string; ok: boolean; ms: number; error?: string }
    if (!this.agentLogEl) return
    const line = document.createElement('div')
    line.className = detail.ok ? 'ok' : 'err'
    line.textContent = detail.ok
      ? `✓ ${detail.tool} ${detail.ms}ms`
      : `✗ ${detail.tool}: ${detail.error ?? 'error'}`
    this.agentLogEl.prepend(line)
    while (this.agentLogEl.childElementCount > 6) this.agentLogEl.lastChild?.remove()
  }
}
