export type AppMode = 'demo' | 'product'

const environment: Record<string, unknown> = import.meta.env

function urlMode(): AppMode | null {
  const fromSearch = new URLSearchParams(window.location.search).get('mode')
  if (fromSearch === 'product' || fromSearch === 'demo') return fromSearch
  const hash = window.location.hash
  const index = hash.indexOf('?')
  if (index === -1) return null
  const fromHash = new URLSearchParams(hash.slice(index + 1)).get('mode')
  return fromHash === 'product' || fromHash === 'demo' ? fromHash : null
}

function resolveMode(): AppMode {
  const flag = urlMode()
  if (flag) return flag
  const configured = environment.VITE_MIWATASHI_MODE
  if (configured === 'product' || configured === 'demo') return configured
  return environment.MODE === 'app' ? 'product' : 'demo'
}

export const appMode: AppMode = resolveMode()

export const isProductMode = appMode === 'product'

export function modeHref(mode: AppMode, path: string): string {
  const params = new URLSearchParams(window.location.search)
  params.set('mode', mode)
  return `?${params.toString()}#${path}`
}
