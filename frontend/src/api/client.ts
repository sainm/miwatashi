import { z } from 'zod'
import { apiPath, newRequestId, requestTimeoutMs } from './config'
import { ApiClientError, httpError } from './errors'
import {
  executionDetailSchema,
  executionSchema,
  findingSchema,
  healthSchema,
  localSourceSchema,
  runEventSchema,
  runSchema,
  searchResultSchema,
} from './schemas'
import type { Execution, ExecutionDetail, Finding, Health, ImpactState, LocalSource, Run, RunEvent, SearchResult, Target } from './schemas'

export type WriteResult<T> = { status: number; created: boolean; data: T }

type SendOptions<S extends z.ZodType> = {
  method?: 'GET' | 'POST' | 'PATCH'
  query?: Record<string, string | number>
  body?: unknown
  schema: S
  signal?: AbortSignal
}

async function send<S extends z.ZodType>(path: string, options: SendOptions<S>): Promise<{ status: number; data: z.infer<S> }> {
  const signals = [AbortSignal.timeout(requestTimeoutMs)]
  if (options.signal) signals.push(options.signal)
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (options.body !== undefined) headers['Content-Type'] = 'application/json'
  let response: Response
  try {
    response = await fetch(apiPath(path, options.query), {
      method: options.method ?? 'GET',
      headers,
      body: options.body === undefined ? undefined : JSON.stringify(options.body),
      signal: AbortSignal.any(signals),
      cache: 'no-store',
    })
  } catch (cause) {
    throw new ApiClientError('network', { cause })
  }
  if (!response.ok) throw await httpError(response)
  let raw: unknown
  try {
    raw = await response.json()
  } catch (cause) {
    throw new ApiClientError('contract', { status: response.status, cause })
  }
  const parsed = options.schema.safeParse(raw)
  if (!parsed.success) throw new ApiClientError('contract', { status: response.status, cause: parsed.error })
  return { status: response.status, data: parsed.data }
}

const created = (status: number) => status === 201 || status === 202

export async function getHealth(signal?: AbortSignal): Promise<Health> {
  const { data } = await send('/api/health', { schema: healthSchema, signal })
  return data
}

export async function listRuns(projectId: string, signal?: AbortSignal): Promise<Run[]> {
  const { data } = await send('/api/runs', { schema: z.array(runSchema), query: { projectId }, signal })
  return data
}

export async function getRun(projectId: string, runId: number, signal?: AbortSignal): Promise<Run> {
  const { data } = await send(`/api/runs/${runId}`, { schema: runSchema, query: { projectId }, signal })
  return data
}

export async function createRun(
  input: { projectId: string; title: string; objective: string; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<Run>> {
  const { status, data } = await send('/api/runs', {
    method: 'POST',
    schema: runSchema,
    body: { projectId: input.projectId, requestId: input.requestId ?? newRequestId(), title: input.title, objective: input.objective },
    signal,
  })
  return { status, created: created(status), data }
}

export async function addRunNote(
  projectId: string,
  runId: number,
  input: { text: string; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<RunEvent>> {
  const { status, data } = await send(`/api/runs/${runId}/notes`, {
    method: 'POST',
    schema: runEventSchema,
    query: { projectId },
    body: { requestId: input.requestId ?? newRequestId(), text: input.text },
    signal,
  })
  return { status, created: created(status), data }
}

export async function addRunEvidence(
  projectId: string,
  runId: number,
  input: { sourceId: number; line: number },
  signal?: AbortSignal,
): Promise<WriteResult<RunEvent>> {
  const { status, data } = await send(`/api/runs/${runId}/evidence`, {
    method: 'POST',
    schema: runEventSchema,
    query: { projectId },
    body: { sourceId: input.sourceId, line: input.line },
    signal,
  })
  return { status, created: created(status), data }
}

export async function listExecutions(projectId: string, runId: number, signal?: AbortSignal): Promise<Execution[]> {
  const { data } = await send(`/api/runs/${runId}/executions`, { schema: z.array(executionSchema), query: { projectId }, signal })
  return data
}

export async function createExecution(
  projectId: string,
  runId: number,
  input: { sourceIds?: number[]; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<Execution>> {
  const { status, data } = await send(`/api/runs/${runId}/executions`, {
    method: 'POST',
    schema: executionSchema,
    query: { projectId },
    body: { requestId: input.requestId ?? newRequestId(), sourceIds: input.sourceIds },
    signal,
  })
  return { status, created: created(status), data }
}

export async function getExecution(projectId: string, runId: number, executionId: number, signal?: AbortSignal): Promise<ExecutionDetail> {
  const { data } = await send(`/api/runs/${runId}/executions/${executionId}`, { schema: executionDetailSchema, query: { projectId }, signal })
  return data
}

export async function cancelExecution(projectId: string, runId: number, executionId: number, signal?: AbortSignal): Promise<WriteResult<Execution>> {
  const { status, data } = await send(`/api/runs/${runId}/executions/${executionId}/cancel`, {
    method: 'POST',
    schema: executionSchema,
    query: { projectId },
    signal,
  })
  return { status, created: created(status), data }
}

export async function patchFinding(
  projectId: string,
  runId: number,
  findingId: number,
  input: { revision: number; rationale: string; impactState: ImpactState; target: Target; openQuestions: string[]; evidenceSequences: number[] },
  signal?: AbortSignal,
): Promise<Finding> {
  const { data } = await send(`/api/runs/${runId}/findings/${findingId}`, {
    method: 'PATCH',
    schema: findingSchema,
    query: { projectId },
    body: input,
    signal,
  })
  return data
}

export async function confirmFinding(
  projectId: string,
  runId: number,
  findingId: number,
  input: { revision: number; requestId?: string },
  signal?: AbortSignal,
): Promise<Finding> {
  const { data } = await send(`/api/runs/${runId}/findings/${findingId}/confirm`, {
    method: 'POST',
    schema: findingSchema,
    query: { projectId },
    body: { revision: input.revision, requestId: input.requestId ?? newRequestId() },
    signal,
  })
  return data
}

export async function listLocalSources(projectId: string, signal?: AbortSignal): Promise<LocalSource[]> {
  const { data } = await send('/api/local-sources', { schema: z.array(localSourceSchema), query: { projectId }, signal })
  return data
}

export async function importLocalSource(
  input: { projectId: string; name: string; content: string },
  signal?: AbortSignal,
): Promise<WriteResult<LocalSource>> {
  const { status, data } = await send('/api/local-sources', { method: 'POST', schema: localSourceSchema, body: input, signal })
  return { status, created: created(status), data }
}

export async function searchLocalSources(projectId: string, query: string, signal?: AbortSignal): Promise<SearchResult> {
  const { data } = await send('/api/local-sources/search', { schema: searchResultSchema, query: { projectId, q: query }, signal })
  return data
}
