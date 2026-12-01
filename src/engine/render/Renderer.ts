import * as THREE from 'three'
import { EffectComposer } from 'three/addons/postprocessing/EffectComposer.js'
import { RenderPass } from 'three/addons/postprocessing/RenderPass.js'
import { UnrealBloomPass } from 'three/addons/postprocessing/UnrealBloomPass.js'
import { SMAAPass } from 'three/addons/postprocessing/SMAAPass.js'
import { OutputPass } from 'three/addons/postprocessing/OutputPass.js'
import { ShaderPass } from 'three/addons/postprocessing/ShaderPass.js'
import { GTAOPass } from 'three/addons/postprocessing/GTAOPass.js'
import { createSSRPass } from './SSRPass'

const GrainShader = {
  uniforms: {
    tDiffuse: { value: null as THREE.Texture | null },
    time: { value: 0 },
    amount: { value: 0.035 },
    vignette: { value: 0.55 },
  },
  vertexShader: /* glsl */ `
    varying vec2 vUv;
    void main() {
      vUv = uv;
      gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
    }
  `,
  fragmentShader: /* glsl */ `
    uniform sampler2D tDiffuse;
    uniform float time;
    uniform float amount;
    uniform float vignette;
    varying vec2 vUv;
    float hash(vec2 p) {
      return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
    }
    void main() {
      vec4 color = texture2D(tDiffuse, vUv);
      float n = hash(vUv * vec2(1920.0, 1080.0) + time) - 0.5;
      color.rgb += n * amount;
      float d = distance(vUv, vec2(0.5));
      color.rgb *= smoothstep(1.05, 0.35, d * (0.65 + vignette));
      gl_FragColor = color;
    }
  `,
}

export class Renderer {
  readonly renderer: THREE.WebGLRenderer
  readonly composer: EffectComposer
  readonly bloom: UnrealBloomPass
  readonly grain: ShaderPass
  readonly ssr: ShaderPass
  private gtao: GTAOPass | null = null
  private smaa: SMAAPass | null = null
  private renderPass: RenderPass | null = null
  private readonly outputPass = new OutputPass()
  private scene: THREE.Scene | null = null
  private camera: THREE.Camera | null = null
  private usePost = true
  private enableBloom = true
  private enableSmaa = true
  private enableGrain = true
  private enableGtao = false
  private enableSsr = true
  private exposureTarget = 1.05
  private autoExposure = true

  constructor(canvas: HTMLCanvasElement) {
    this.renderer = new THREE.WebGLRenderer({
      canvas,
      antialias: false,
      powerPreference: 'high-performance',
      stencil: false,
    })
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2))
    this.renderer.outputColorSpace = THREE.SRGBColorSpace
    this.renderer.toneMapping = THREE.ACESFilmicToneMapping
    this.renderer.toneMappingExposure = 1.05
    this.renderer.shadowMap.enabled = true
    this.renderer.shadowMap.type = THREE.VSMShadowMap
    this.renderer.info.autoReset = false

    this.composer = new EffectComposer(this.renderer)
    this.bloom = new UnrealBloomPass(new THREE.Vector2(1, 1), 0.42, 0.5, 0.88)
    this.grain = new ShaderPass(GrainShader)
    this.ssr = createSSRPass(0.26)
    this.resize()
  }

  attach(scene: THREE.Scene, camera: THREE.Camera): void {
    this.scene = scene
    this.camera = camera
    this.renderPass = new RenderPass(scene, camera)
    this.gtao?.dispose()
    this.gtao = null
    this.rebuildPasses()
  }

  applyQuality(opts: {
    pixelRatioCap: number
    bloom: boolean
    smaa: boolean
    grain: boolean
    shadows: boolean
    gtao?: boolean
    ssr?: boolean
  }): void {
    this.enableBloom = opts.bloom
    this.enableSmaa = opts.smaa
    this.enableGrain = opts.grain
    this.enableGtao = Boolean(opts.gtao)
    if (opts.ssr != null) this.enableSsr = opts.ssr
    this.usePost = opts.bloom || opts.smaa || opts.grain || this.enableGtao || this.enableSsr
    this.renderer.shadowMap.enabled = opts.shadows
    const pixelRatio = Math.min(window.devicePixelRatio, opts.pixelRatioCap)
    if (pixelRatio !== this.renderer.getPixelRatio()) {
      this.renderer.setPixelRatio(pixelRatio)
      this.composer.setPixelRatio(pixelRatio)
    }
    this.rebuildPasses()
  }

  setSSR(enabled: boolean, intensity = 0.26): void {
    this.enableSsr = enabled
    this.ssr.uniforms.intensity!.value = intensity
    this.usePost = this.enableBloom || this.enableSmaa || this.enableGrain || this.enableGtao || this.enableSsr
    this.rebuildPasses()
  }

  setExposure(value: number, auto = true): void {
    this.exposureTarget = value
    this.autoExposure = auto
    this.renderer.toneMappingExposure = value
  }

  /** Nudge exposure toward target based on fps budget (proxy for scene luminance load). */
  tickExposure(fps: number): void {
    if (!this.autoExposure) return
    const cur = this.renderer.toneMappingExposure
    let target = this.exposureTarget
    if (fps > 0 && fps < 40) target *= 0.92
    else if (fps > 70) target = Math.min(1.25, this.exposureTarget * 1.02)
    this.renderer.toneMappingExposure = cur + (target - cur) * 0.08
  }

  resize(w = window.innerWidth, h = window.innerHeight): void {
    this.renderer.setSize(w, h, false)
    this.composer.setSize(w, h)
  }

  render(time: number): void {
    this.renderer.info.reset()
    if (!this.usePost || !this.scene || !this.camera) {
      if (this.scene && this.camera) this.renderer.render(this.scene, this.camera)
      return
    }
    this.grain.uniforms.time!.value = time
    this.composer.render()
  }

  get contextLost(): boolean {
    return this.renderer.getContext().isContextLost()
  }

  get drawCalls(): number {
    return this.renderer.info.render.calls
  }

  get exposure(): number {
    return this.renderer.toneMappingExposure
  }

  snapshot() {
    return {
      exposure: this.renderer.toneMappingExposure,
      auto_exposure: this.autoExposure,
      ssr: this.enableSsr,
      gtao: this.enableGtao,
      bloom: this.enableBloom,
    }
  }

  dispose(): void {
    this.gtao?.dispose()
    this.smaa?.dispose()
    this.bloom.dispose()
    this.grain.dispose()
    this.ssr.dispose()
    this.outputPass.dispose()
    this.composer.dispose()
    this.renderer.dispose()
  }

  private rebuildPasses(): void {
    if (!this.scene || !this.camera || !this.renderPass) return
    while (this.composer.passes.length) this.composer.removePass(this.composer.passes[0]!)
    this.composer.addPass(this.renderPass)
    if (this.enableGtao) {
      this.gtao ??= new GTAOPass(this.scene, this.camera, 1, 1)
      this.composer.addPass(this.gtao)
    }
    if (this.enableSsr) this.composer.addPass(this.ssr)
    if (this.enableBloom) this.composer.addPass(this.bloom)
    if (this.enableSmaa) this.composer.addPass(this.smaa ??= new SMAAPass())
    if (this.enableGrain) this.composer.addPass(this.grain)
    this.composer.addPass(this.outputPass)
  }
}
