/** Bevy-inspired staged systems — fixed → update → late. */

export type SystemFn = (dt: number) => void

export class Schedule {
  readonly fixed: SystemFn[] = []
  readonly update: SystemFn[] = []
  readonly late: SystemFn[] = []

  runFixed(dt: number): void {
    for (const s of this.fixed) s(dt)
  }

  runUpdate(dt: number): void {
    for (const s of this.update) s(dt)
  }

  runLate(dt: number): void {
    for (const s of this.late) s(dt)
  }
}
