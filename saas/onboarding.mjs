/**
 * First-session onboarding helpers (AE-61).
 * Reuses gate entitlements — does not mint keys (Checkout / upsertEntitlement owns that).
 */

/** Default one-shot playable goal (matches AGENTS.md / Ease Kit). */
export const FIRST_PLAYABLE_GOAL = 'neon yard with cinematic camera'

/**
 * Agent boot snippet shown after workspace create.
 * @param {{ goal?: string }} [opts]
 */
export function bootSnippet(opts = {}) {
  const goal = opts.goal || FIRST_PLAYABLE_GOAL
  return [
    `// After aether:ready — first session`,
    `await aether.call('boot_playable', { goal: ${JSON.stringify(goal)} })`,
    `// multi-step / win loops:`,
    `// await aether.call('run_plan', { goal: 'orb rush playable' })`,
    `// schemas: /agent/tools.json`,
  ].join('\n')
}

/** Relative runtime URL that auto-runs boot_playable once entitled. */
export function firstPlayablePath(goal = FIRST_PLAYABLE_GOAL) {
  const q = new URLSearchParams({ first: '1', goal })
  return `/app/?${q}`
}
