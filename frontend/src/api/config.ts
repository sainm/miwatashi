const environment: Record<string, unknown> = import.meta.env

const configured = typeof environment.VITE_MIWATASHI_API_BASE_URL === 'string' ? environment.VITE_MIWATASHI_API_BASE_URL : ''

export const apiBaseUrl = configured.replace(/\/+$/, '')

export const requestTimeoutMs = 15000

export function newRequestId(): string {
  const bytes = new Uint8Array(16)
  crypto.getRandomValues(bytes)
  return Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('')
}

export function apiPath(path: string, query: Record<string, string | number> = {}): string {
  const search = new URLSearchParams()
  for (const [key, value] of Object.entries(query)) search.set(key, String(value))
  const suffix = search.toString()
  return `${apiBaseUrl}${path}${suffix ? `?${suffix}` : ''}`
}
