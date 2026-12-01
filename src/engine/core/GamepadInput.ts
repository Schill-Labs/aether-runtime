export type GamepadInput = {
  strafe: number
  forward: number
  lookX: number
  lookY: number
  jump: boolean
  sprint: boolean
  descend: boolean
}

export const GAMEPAD_LOOK_PIXELS_PER_SECOND = 1100
const DEADZONE = 0.2

function stick(x = 0, y = 0): [number, number] {
  const length = Math.hypot(x, y)
  if (!Number.isFinite(length) || length <= DEADZONE) return [0, 0]
  const scale = (Math.min(1, length) - DEADZONE) / ((1 - DEADZONE) * length)
  return [x * scale, y * scale]
}

export function pollGamepad(): GamepadInput | undefined {
  if (
    document.hidden ||
    !document.hasFocus() ||
    document.activeElement?.matches('input, textarea, [contenteditable]:not([contenteditable="false"])')
  ) {
    return
  }

  let pads: (Gamepad | null)[] | undefined
  try {
    pads = navigator.getGamepads?.()
  } catch {
    // A frame may deny the Gamepad API through its permissions policy.
    return
  }
  const pad = pads?.find((device) => device?.connected && device.mapping === 'standard')
  if (!pad) return

  const [strafe, vertical] = stick(pad.axes[0], pad.axes[1])
  const [lookX, lookY] = stick(pad.axes[2], pad.axes[3])
  const pressed = (index: number) => pad.buttons[index]?.pressed === true
  return {
    strafe: (Number(pressed(15)) - Number(pressed(14))) || strafe,
    forward: (Number(pressed(12)) - Number(pressed(13))) || -vertical,
    lookX,
    lookY,
    jump: pressed(0),
    sprint: pressed(10),
    descend: pressed(1),
  }
}
