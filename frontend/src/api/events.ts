import { apiPath } from './config'
import { ApiClientError, httpError, isApiClientError } from './errors'
import { runEventSchema } from './schemas'
import type { RunEvent } from './schemas'

export type EventStreamState = 'connecting' | 'open' | 'reconnecting' | 'failed' | 'closed'

export type EventStreamOptions = {
  projectId: string
  runId: number
  after?: number
  onEvent: (event: RunEvent) => void
  onState: (state: EventStreamState, error?: ApiClientError) => void
}

const idleLimitMs = 30000
const retryBaseMs = 1000
const retryMaxMs = 10000

function delay(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise(resolve => {
    const onAbort = () => { window.clearTimeout(timer); resolve() }
    const timer = window.setTimeout(() => { signal.removeEventListener('abort', onAbort); resolve() }, ms)
    signal.addEventListener('abort', onAbort, { once: true })
  })
}

function withIdleLimit<T>(promise: Promise<T>, ms: number, signal: AbortSignal): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const finish = () => { window.clearTimeout(timer); signal.removeEventListener('abort', onAbort) }
    const onAbort = () => { finish(); reject(new ApiClientError('network', { cause: new Error('aborted') })) }
    const timer = window.setTimeout(() => { signal.removeEventListener('abort', onAbort); reject(new ApiClientError('network', { cause: new Error('idle') })) }, ms)
    signal.addEventListener('abort', onAbort, { once: true })
    promise.then(value => { finish(); resolve(value) }, error => { finish(); reject(error) })
  })
}

function splitFrames(buffer: string): { frames: string[]; rest: string } {
  const parts = buffer.split(/\r?\n\r?\n/)
  const rest = parts.pop() ?? ''
  return { frames: parts, rest }
}

function readFrame(frame: string): { id: number | null; data: string } | null {
  const lines = frame.split(/\r?\n/)
  const data: string[] = []
  let id: number | null = null
  for (const line of lines) {
    if (!line || line.startsWith(':')) continue
    const index = line.indexOf(':')
    const field = index === -1 ? line : line.slice(0, index)
    const value = index === -1 ? '' : line.slice(index + 1).replace(/^ /, '')
    if (field === 'id') {
      const parsed = Number.parseInt(value, 10)
      if (Number.isFinite(parsed)) id = parsed
    }
    if (field === 'data') data.push(value)
  }
  return data.length ? { id, data: data.join('\n') } : null
}

async function readStream(
  projectId: string,
  runId: number,
  cursor: number,
  signal: AbortSignal,
  onEvent: (event: RunEvent) => void,
  onOpen: () => void,
): Promise<number> {
  const response = await fetch(apiPath(`/api/runs/${runId}/events`, { projectId, after: cursor }), {
    headers: { Accept: 'text/event-stream', 'Last-Event-ID': String(cursor) },
    signal,
    cache: 'no-store',
  })
  if (!response.ok) throw await httpError(response)
  if (!response.body) throw new ApiClientError('contract', { status: response.status })
  onOpen()
  const reader = response.body.getReader()
  const decoder = new TextDecoder()
  let buffer = ''
  let last = cursor
  for (;;) {
    const { done, value } = await withIdleLimit(reader.read(), idleLimitMs, signal)
    if (done) return last
    buffer += decoder.decode(value, { stream: true })
    const { frames, rest } = splitFrames(buffer)
    buffer = rest
    for (const frame of frames) {
      const parsedFrame = readFrame(frame)
      if (!parsedFrame) continue
      let raw: unknown
      try {
        raw = JSON.parse(parsedFrame.data)
      } catch {
        continue
      }
      const event = runEventSchema.safeParse(raw)
      if (!event.success) continue
      onEvent(event.data)
      last = Math.max(last, event.data.sequence, parsedFrame.id ?? 0)
    }
  }
}

export function subscribeRunEvents({ projectId, runId, after = 0, onEvent, onState }: EventStreamOptions): () => void {
  const controller = new AbortController()
  void (async () => {
    let cursor = after
    let attempt = 0
    while (!controller.signal.aborted) {
      onState(attempt === 0 ? 'connecting' : 'reconnecting')
      try {
        cursor = await readStream(projectId, runId, cursor, controller.signal, onEvent, () => onState('open'))
      } catch (error) {
        if (controller.signal.aborted) break
        const status = isApiClientError(error) ? error.status : null
        if (status !== null && status >= 400 && status < 500) {
          onState('failed', isApiClientError(error) ? error : undefined)
          return
        }
      }
      attempt += 1
      await delay(Math.min(retryBaseMs * 2 ** (attempt - 1), retryMaxMs), controller.signal)
    }
    onState('closed')
  })()
  return () => controller.abort()
}
