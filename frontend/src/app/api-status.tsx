import { useEffect, useState } from 'react'
import { getHealth } from '../api/client'
import { Badge } from '../ui/components'
import { isProductMode } from './mode'

type Status = { version: string } | null | undefined

export function ApiStatus() {
  const [health, setHealth] = useState<Status>()
  useEffect(() => {
    if (!isProductMode) return
    const controller = new AbortController()
    async function check() {
      try {
        const result = await getHealth(controller.signal)
        if (result.status !== 'ok' || result.service !== 'miwatashi-api') throw new Error('Unexpected health response')
        if (!controller.signal.aborted) setHealth({ version: result.version })
      } catch {
        if (!controller.signal.aborted) setHealth(null)
      }
    }
    void check()
    const interval = window.setInterval(() => void check(), 10000)
    return () => { controller.abort(); window.clearInterval(interval) }
  }, [])

  if (!isProductMode) return null
  return health
    ? <Badge tone="green">API 接続 v{health.version}</Badge>
    : <Badge tone={health === null ? 'gold' : 'neutral'}>{health === null ? 'API 未接続' : 'API 確認中'}</Badge>
}
