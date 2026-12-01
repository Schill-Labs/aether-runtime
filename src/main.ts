import './styles.css'
import { Game } from './engine/Game'
import { AGENT_TOOLS, type AgentResult } from './engine/agent/tools'

const canvas = document.querySelector<HTMLCanvasElement>('#viewport')
if (!canvas) throw new Error('Missing #viewport canvas')

function isPreviewScene(scene: string | null | undefined): scene is 'photoreal_studio' | 'sponza' {
  return scene === 'photoreal_studio' || scene === 'sponza'
}

const graphicsRecovery = document.getElementById('graphics-recovery')!
const graphicsStatus = document.getElementById('graphics-recovery-status')!
const graphicsRetry = document.getElementById('graphics-retry')!
let recoveryTimeout: number | undefined

function showGraphicsRecovery(reload: boolean) {
  graphicsRecovery.hidden = false
  graphicsStatus.textContent = reload ? 'Graphics could not recover.' : 'Restoring graphics…'
  graphicsRetry.hidden = !reload
}

function onGraphicsLost() {
  clearTimeout(recoveryTimeout)
  showGraphicsRecovery(false)
  recoveryTimeout = window.setTimeout(() => showGraphicsRecovery(true), 3000)
}

canvas.addEventListener('webglcontextlost', onGraphicsLost)
canvas.addEventListener('webglcontextrestored', () => {
  clearTimeout(recoveryTimeout)
  graphicsRecovery.hidden = true
})
canvas.addEventListener('webglcontextcreationerror', () => showGraphicsRecovery(true))
graphicsRetry.addEventListener('click', () => {
  const scene = window.aether?.sceneName
  if (isPreviewScene(scene)) {
    const url = new URL(location.href)
    url.searchParams.delete('first')
    url.searchParams.delete('boot')
    url.searchParams.set('scene', scene)
    location.replace(url)
  } else {
    location.reload()
  }
})

const bootParams = new URLSearchParams(location.search)
const sceneParam = bootParams.get('scene')
const defaultBoot = !bootParams.has('first') && !bootParams.has('boot')
const previewScene = defaultBoot && isPreviewScene(sceneParam) ? sceneParam : null
const packagedGoal = defaultBoot && !previewScene ? document.documentElement.dataset.aetherDefaultGoal : undefined
const game = new Game(canvas, document.getElementById('touch-controls'), !packagedGoal && !previewScene)
if (game.renderer.contextLost) onGraphicsLost()
if (!packagedGoal) game.start()

async function openPreview(name: string, fallback = false) {
  const result = await game.agent.call('load_scene', { name })
  if (!result.ok && fallback) await game.loadScene('atrium')
  canvas?.focus()
}
document.getElementById('open-studio')?.addEventListener('click', () => void openPreview('photoreal_studio'))
if (previewScene) void openPreview(previewScene, true)

const form = document.querySelector<HTMLFormElement>('#ai-form')
const input = document.querySelector<HTMLInputElement>('#prompt')

form?.addEventListener('submit', (e) => {
  e.preventDefault()
  const text = input?.value.trim() ?? ''
  if (!text) return
  game.prompt(text)
  if (input) input.value = ''
  canvas.focus()
})

window.addEventListener('keydown', (e) => {
  if (e.key === '/' && !(e.target instanceof HTMLInputElement)) {
    e.preventDefault()
    input?.focus()
    input?.select()
  }
  if (e.key === 'Escape') {
    canvas.focus()
    if (document.pointerLockElement) document.exitPointerLock()
  }
  if (e.key === 'e' && !(e.target instanceof HTMLInputElement) && !e.metaKey && !e.ctrlKey) {
    const on = !game.editor.enabled
    game.editor.setEnabled(on)
    void game.agent.call('ping')
    const toast = document.getElementById('toast')
    if (toast) {
      toast.hidden = false
      toast.textContent = on ? 'Editor on — click to select' : 'Editor off'
      setTimeout(() => {
        toast.hidden = true
      }, 2200)
    }
  }
})

canvas.addEventListener('pointerdown', (e) => {
  if (!game.editor.enabled || e.button !== 0) return
  if (document.pointerLockElement) return
  const rect = canvas.getBoundingClientRect()
  const nx = ((e.clientX - rect.left) / rect.width) * 2 - 1
  const ny = -(((e.clientY - rect.top) / rect.height) * 2 - 1)
  game.editor.pick(game.world, game.fly.camera, nx, ny)
})

declare global {
  interface Window {
    aether: Game & {
      call: typeof game.agent.call
      tools: typeof AGENT_TOOLS
      manifest: () => ReturnType<typeof game.agent.manifest>
    }
  }
}

window.aether = Object.assign(game, {
  call: game.agent.call.bind(game.agent),
  tools: AGENT_TOOLS,
  manifest: () => game.agent.manifest(),
})

// Boot signal for headless agents waiting on readiness
window.dispatchEvent(
  new CustomEvent('aether:ready', {
    detail: { protocol: 'aether.agent.v1', tools: AGENT_TOOLS.length },
  }),
)

game.agent.call('ping')

if (packagedGoal) {
  const goal = bootParams.get('goal') || packagedGoal
  void Promise.resolve(game.agent.call('boot_playable', { goal })).then(async (result) => {
    const boot = result.data as { results?: AgentResult[] } | undefined
    if (!result.ok || !boot?.results?.[0]?.ok) await game.agent.call('boot_playable', { goal: 'atrium' })
    game.start()
  })
}

// SaaS first-session: /app/?first=1&goal=… → one-shot boot_playable (entitlement gate is saas/)
if (bootParams.get('first') === '1' || bootParams.get('boot') === 'playable') {
  const goal = bootParams.get('goal') || 'neon yard with cinematic camera'
  void Promise.resolve(game.agent.call('boot_playable', { goal })).then((result) => {
    const toast = document.getElementById('toast')
    if (toast) {
      toast.hidden = false
      toast.textContent = result.ok
        ? `First playable — boot_playable(${JSON.stringify(goal)})`
        : result.error ?? 'Unable to start the first playable'
      setTimeout(() => {
        toast.hidden = true
      }, 4500)
    }
  })
} else {
  setTimeout(() => {
    const toast = document.getElementById('toast')
    if (toast) {
      toast.hidden = false
      toast.textContent = 'Agent API live — window.aether.call("observe") · tools at /agent/tools.json'
      setTimeout(() => {
        toast.hidden = true
      }, 4500)
    }
  }, 600)
}
