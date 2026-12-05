import { useEffect, useState } from 'react'
import { Badge } from '../ui/components'

type Health = { status: 'ok'; service: 'miwatashi-api'; version: string }

export function ApiStatus() {
  const [health, setHealth] = useState<Health | null>()
  useEffect(() => {
    const controller = new AbortController()
    async function check() {
      try {
        const signal = AbortSignal.any([controller.signal, AbortSignal.timeout(3000)])
        const response = await fetch('/api/health', { signal, cache: 'no-store' })
        if (!response.ok) throw new Error('Health check failed')
        const body: Partial<Health> | null = await response.json()
        if (body?.status !== 'ok' || body.service !== 'miwatashi-api' || typeof body.version !== 'string') {
          throw new Error('Unexpected health response')
        }
        if (!controller.signal.aborted) setHealth({ status: body.status, service: body.service, version: body.version })
      } catch {
        if (!controller.signal.aborted) setHealth(null)
      }
    }
    void check()
    const interval = window.setInterval(() => void check(), 10000)
    return () => { controller.abort(); window.clearInterval(interval) }
  }, [])

  return health
    ? <Badge tone="green">API 接続 v{health.version}</Badge>
    : <Badge tone={health === null ? 'gold' : 'neutral'}>{health === null ? 'API 未接続' : 'API 確認中'}</Badge>
}
