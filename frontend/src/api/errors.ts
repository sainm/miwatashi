import { apiErrorFallback, apiErrorHints, apiErrorMessages } from '../app/strings'
import { errorBodySchema } from './schemas'
import type { ErrorCode } from './schemas'

export type ApiErrorKind = 'network' | 'http' | 'contract'

export class ApiClientError extends Error {
  readonly kind: ApiErrorKind
  readonly status: number | null
  readonly code: ErrorCode | null
  readonly serverMessage: string | null

  constructor(kind: ApiErrorKind, options: { status?: number | null; code?: ErrorCode | null; serverMessage?: string | null; cause?: unknown } = {}) {
    super(`${kind} error`, { cause: options.cause })
    this.name = 'ApiClientError'
    this.kind = kind
    this.status = options.status ?? null
    this.code = options.code ?? null
    this.serverMessage = options.serverMessage ?? null
  }
}

export function isApiClientError(value: unknown): value is ApiClientError {
  return value instanceof ApiClientError
}

export function errorCodeOf(value: unknown): ErrorCode | null {
  return isApiClientError(value) ? value.code : null
}

export async function httpError(response: Response): Promise<ApiClientError> {
  let text = ''
  try {
    text = await response.text()
  } catch {
    text = ''
  }
  if (text) {
    try {
      const raw: unknown = JSON.parse(text)
      const parsed = errorBodySchema.safeParse(raw)
      if (parsed.success) return new ApiClientError('http', { status: response.status, code: parsed.data.code ?? null, serverMessage: parsed.data.error })
    } catch {
      return new ApiClientError('http', { status: response.status, serverMessage: null })
    }
  }
  return new ApiClientError('http', { status: response.status })
}

export function describeApiError(value: unknown): string {
  if (!isApiClientError(value)) return value instanceof Error ? value.message : apiErrorFallback.unknownStatus
  if (value.kind === 'network') return apiErrorFallback.network
  if (value.kind === 'contract') return apiErrorFallback.contract
  const base = value.serverMessage
    ?? (value.code ? apiErrorMessages[value.code] : null)
    ?? (value.status ? apiErrorFallback.status[value.status] ?? apiErrorFallback.unknownStatus : apiErrorFallback.unknownStatus)
  const hint = value.code ? apiErrorHints[value.code] : undefined
  return hint ? `${base} ${hint}` : base
}
