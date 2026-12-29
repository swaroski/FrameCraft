import { spawn, type ChildProcess } from 'node:child_process'
import { ACTIONS, type Actions, type Job, type JobOptions, type Layer, type Project, type Scene } from './generated.js'
export * from './generated.js'

export class FrameCraftError extends Error {}

export interface Connection {
  /** Address printed by `video serve`. */
  url: string
  token: string
}

class Base {
  private child?: ChildProcess
  constructor(private c: Connection) {
    for (const [method, [name, job]] of Object.entries(ACTIONS)) (this as any)[method] = (args: object = {}, o?: JobOptions) => job ? this.job(name, args, o) : this.call(`/api/run/${name}`, args)
  }
  /** Starts a private server for a folder. Call `close` when done. */
  static async local(folder = '.', { bin = 'video', scripts = false } = {}): Promise<FrameCraft> {
    const child = spawn(bin, ['serve', folder, '--listen', '127.0.0.1:0', ...(scripts ? ['--allow-scripts'] : [])], { stdio: ['ignore', 'pipe', 'ignore'] })
    const text = await new Promise<string>((ok, no) => {
      let s = ''
      child.on('error', e => no(new FrameCraftError(`cannot start "${bin}": ${e.message}`)))
      child.on('exit', c => no(new FrameCraftError(`"${bin} serve" ended with code ${c}`)))
      child.stdout!.on('data', d => { s += d; if (/token \S+\n/.test(s)) ok(s) })
    })
    const f = new FrameCraft({ url: /http\S+/.exec(text)![0], token: /token (\S+)/.exec(text)![1] })
    ;(f as any).child = child
    // The server must not keep a finished script alive.
    child.unref()
    ;(child.stdout as any).unref?.()
    return f
  }
  close(): void { this.child?.kill() }
  async request(path: string, o: RequestInit = {}): Promise<Response> {
    const r = await fetch(this.c.url + path, { ...o, headers: { authorization: `Bearer ${this.c.token}`, ...(o.headers as Record<string, string>) } })
    if (!r.ok) throw new FrameCraftError(((await r.json().catch(() => ({}))) as { error?: string }).error ?? `the server answered ${r.status}`)
    return r
  }
  private async call(path: string, args: object): Promise<any> {
    return (await this.request(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(args) })).json()
  }
  private async job(name: string, args: object, o: JobOptions = {}): Promise<any> {
    let j: Job = await this.call(`/api/run/${name}${o.webhook ? `?webhook=${encodeURIComponent(o.webhook)}` : ''}`, args)
    let seen = ''
    while (j.status === 'queued' || j.status === 'running') {
      await new Promise(r => setTimeout(r, 200))
      j = await (await this.request(`/api/jobs/${j.id}`)).json() as Job
      const now = `${j.stage}${j.done}`
      if (now !== seen) { seen = now; o.onProgress?.(j) }
    }
    if (j.status !== 'done') throw new FrameCraftError(j.error || j.status)
    return j.result
  }
  /** One frame as a PNG. */
  async frame(project: string, time: number, width = 960): Promise<Uint8Array> {
    return new Uint8Array(await (await this.request(`/api/frame?${new URLSearchParams({ project, time: String(time), width: String(width), layers: 'false' })}`)).arrayBuffer())
  }
}
/** Client for a FrameCraft server, with one method per action. */
export type FrameCraft = Base & Actions
export const FrameCraft = Base as unknown as { new(c: Connection): FrameCraft; local: typeof Base.local }

/** A complete project, checked by the compiler. */
export const film = (p: Partial<Project> & { scenes: Scene[] }): Project => ({ version: 2, title: 'Untitled', ...p }) as Project
export const scene = (id: string, s: Omit<Partial<Scene>, 'id'>): Scene => ({ id, ...s }) as Scene
/** A layer with its id first: `layer('text', 'title', { text: 'Hello' })`. */
export const layer = <T extends Layer['type']>(type: T, id: string, props: Partial<Omit<Extract<Layer, { type: T }>, 'id' | 'type'>> = {}): Layer => ({ id, type, ...props }) as unknown as Layer
/** Keyframes from `[time, value, ease?]` rows. */
export const keys = <V>(...rows: Array<[number, V, string?]>): Array<[number, V, string?]> => rows
