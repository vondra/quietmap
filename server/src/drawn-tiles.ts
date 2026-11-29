// Tiles a release binary draws on demand, one process a tile: a few draw at once behind a short
// queue, each kind of tile behind its own (a data layer's tile takes milliseconds and does not wait
// behind the surroundings' tenths of a second). A map that panned on cancels its tiles: one whose visitor leaves gives up its place in
// the queue, or has its drawing killed.
import { spawn } from 'node:child_process'
import { basename } from 'node:path'
import type { FastifyReply } from 'fastify'

const TIMEOUT_MS = 10_000
const STDERR_TAIL_BYTES = 1000

/** Runs `bin` for one tile and gives its stdout; aborting `signal` kills it. */
function run(bin: string, args: string[], signal: AbortSignal): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const child = spawn(bin, args, { stdio: ['ignore', 'pipe', 'pipe'], signal, killSignal: 'SIGKILL' })
    const chunks: Buffer[] = []
    let stderr = ''
    const timer = setTimeout(() => child.kill('SIGKILL'), TIMEOUT_MS)
    child.stdout.on('data', (chunk: Buffer) => chunks.push(chunk))
    child.stderr.setEncoding('utf8')
    child.stderr.on('data', (chunk: string) => {
      stderr = (stderr + chunk).slice(-STDERR_TAIL_BYTES)
    })
    child.on('error', (error) => {
      clearTimeout(timer)
      reject(error)
    })
    child.on('close', (code, exitSignal) => {
      clearTimeout(timer)
      if (code === 0) resolve(Buffer.concat(chunks))
      else reject(new Error(`${basename(bin)} ${exitSignal ? `signal ${exitSignal}` : `exit code ${code}`}: ${stderr.trim()}`))
    })
  })
}

/** The tile, `'busy'` when the queue is full, `'left'` when its visitor went before it was drawn. */
export type Drawn = Buffer | 'busy' | 'left'

/** A queue of `concurrency` drawings at once and `queueLength` waiting: its function draws one
 *  tile for `reply`'s visitor with `bin`; a failed drawing throws. */
export function drawingQueue(concurrency: number, queueLength: number): (reply: FastifyReply, bin: string, args: string[]) => Promise<Drawn> {
  // A finished tile hands its slot straight to the next one waiting.
  let running = 0
  const queue: ((start: boolean) => void)[] = []
  const acquire = (): { ready: Promise<boolean>; leave: () => void } | null => {
    if (running < concurrency) {
      running += 1
      return { ready: Promise.resolve(true), leave: () => {} }
    }
    if (queue.length >= queueLength) return null
    let wake: (start: boolean) => void = () => {}
    const ready = new Promise<boolean>(resolve => { wake = resolve })
    queue.push(wake)
    const leave = () => {
      const at = queue.indexOf(wake)
      if (at < 0) return
      queue.splice(at, 1)
      wake(false)
    }
    return { ready, leave }
  }
  const release = () => {
    const next = queue.shift()
    if (next) next(true)
    else running -= 1
  }
  return async (reply, bin, args) => {
    // A visitor gone before the tile was asked for closes no more.
    if (reply.raw.destroyed) return 'left'
    const slot = acquire()
    if (!slot) return 'busy'
    const left = new AbortController()
    reply.raw.once('close', () => {
      if (reply.raw.writableFinished) return
      slot.leave()
      left.abort()
    })
    if (!(await slot.ready)) return 'left'
    try {
      return await run(bin, args, left.signal)
    } catch (error) {
      if (left.signal.aborted) return 'left'
      throw error
    } finally {
      release()
    }
  }
}
