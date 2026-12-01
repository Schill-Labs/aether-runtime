/** Capture viewport for agent visual verify (use sparingly — prefer observe/hash). */

export function captureCanvas(
  canvas: HTMLCanvasElement,
  opts?: { maxWidth?: number; quality?: number },
): { ok: boolean; mime: string; dataUrl?: string; width: number; height: number; bytes?: number } {
  const maxW = opts?.maxWidth ?? 640
  const quality = opts?.quality ?? 0.72
  const w = canvas.width
  const h = canvas.height
  if (!w || !h) return { ok: false, mime: 'image/jpeg', width: 0, height: 0 }

  const scale = Math.min(1, maxW / w)
  const tw = Math.max(1, Math.round(w * scale))
  const th = Math.max(1, Math.round(h * scale))
  const off = document.createElement('canvas')
  off.width = tw
  off.height = th
  const ctx = off.getContext('2d')
  if (!ctx) return { ok: false, mime: 'image/jpeg', width: tw, height: th }
  ctx.drawImage(canvas, 0, 0, tw, th)
  const dataUrl = off.toDataURL('image/jpeg', quality)
  return {
    ok: true,
    mime: 'image/jpeg',
    dataUrl,
    width: tw,
    height: th,
    bytes: Math.round((dataUrl.length * 3) / 4),
  }
}
