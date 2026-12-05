import { useSyncExternalStore } from 'react'
import { z } from 'zod'
import { apiPath, requestTimeoutMs } from '../api/config'
import { ApiClientError, describeApiError, httpError } from '../api/errors'

const projectSchema = z.object({
  id: z.string(),
  displayName: z.string(),
  revision: z.number().int().min(1),
  roles: z.array(z.string()).optional(),
  createdAt: z.string().optional(),
  updatedAt: z.string().optional(),
})

export type ProductProject = z.infer<typeof projectSchema>

export type ProductProjectState = {
  projects: ProductProject[]
  projectId: string | null
  loading: boolean
  error: string | null
}

const STORAGE_KEY = 'miwatashi-product-project'

function storedProjectId(): string | null {
  try {
    return window.localStorage.getItem(STORAGE_KEY)
  } catch {
    return null
  }
}

function persistProjectId(projectId: string): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, projectId)
  } catch {
    return
  }
}

let state: ProductProjectState = { projects: [], projectId: storedProjectId(), loading: false, error: null }
const listeners = new Set<() => void>()
let inflight: Promise<void> | null = null

function publish(next: Partial<ProductProjectState>): void {
  state = { ...state, ...next }
  for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export function useProductProjects(): ProductProjectState {
  return useSyncExternalStore(subscribe, () => state)
}

export function selectProductProject(projectId: string): void {
  persistProjectId(projectId)
  publish({ projectId })
}

export async function loadProductProjects(): Promise<void> {
  if (inflight) return inflight
  publish({ loading: true, error: null })
  inflight = (async () => {
    try {
      const response = await fetch(apiPath('/api/projects'), {
        headers: { Accept: 'application/json' },
        signal: AbortSignal.timeout(requestTimeoutMs),
        cache: 'no-store',
      })
      if (!response.ok) throw await httpError(response)
      const parsed = z.array(projectSchema).safeParse(await response.json())
      if (!parsed.success) throw new ApiClientError('contract', { cause: parsed.error })
      const projects = parsed.data
      const known = projects.some(project => project.id === state.projectId)
      const projectId = known ? state.projectId : projects[0]?.id ?? null
      if (projectId && projectId !== state.projectId) persistProjectId(projectId)
      publish({ projects, projectId, loading: false, error: null })
    } catch (cause) {
      publish({ loading: false, error: describeApiError(cause) })
    } finally {
      inflight = null
    }
  })()
  return inflight
}
