/** Lightweight frame job queue — defer work across frames without blocking the agent loop. */

export type Job = {
  id: number
  name: string
  /** Remaining frames before run (0 = next tick) */
  delay: number
  run: () => void
}

export class JobQueue {
  private nextId = 1
  private readonly jobs: Job[] = []

  schedule(name: string, run: () => void, delayFrames = 0): number {
    const id = this.nextId++
    this.jobs.push({ id, name, delay: Math.max(0, delayFrames), run })
    return id
  }

  cancel(id: number): boolean {
    const i = this.jobs.findIndex((j) => j.id === id)
    if (i < 0) return false
    this.jobs.splice(i, 1)
    return true
  }

  tick(): { ran: string[] } {
    const ran: string[] = []
    for (let i = this.jobs.length - 1; i >= 0; i--) {
      const job = this.jobs[i]!
      if (job.delay > 0) {
        job.delay--
        continue
      }
      this.jobs.splice(i, 1)
      try {
        job.run()
        ran.push(job.name)
      } catch {
        ran.push(`${job.name}:error`)
      }
    }
    return { ran }
  }

  snapshot() {
    return {
      pending: this.jobs.length,
      jobs: this.jobs.map((j) => ({ id: j.id, name: j.name, delay: j.delay })),
    }
  }
}
