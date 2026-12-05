import { z } from 'zod'
import { apiPath, newRequestId, requestTimeoutMs } from './config'
import { ApiClientError, httpError } from './errors'
import {
  assetReleaseSchema,
  assetSchema,
  assetSuggestionSchema,
  assetTrialSchema,
  assetValidationSchema,
  engineReleaseSchema,
  engineSchema,
  engineValidationSchema,
  executionDetailSchema,
  executionSchema,
  findingSchema,
  healthSchema,
  localSourceSchema,
  projectSettingsSchema,
  runEventSchema,
  runSchema,
  searchResultSchema,
} from './schemas'
import type { Asset, AssetKind, AssetRelease, AssetSuggestion, AssetTrial, AssetValidation, Engine, EngineRelease, EngineValidation, Execution, ExecutionDetail, Finding, Health, ImpactState, LocalSource, ProjectSettings, Run, RunEvent, SearchResult, Target } from './schemas'

export type WriteResult<T> = { status: number; created: boolean; data: T }

type SendOptions<S extends z.ZodType> = {
  method?: 'GET' | 'POST' | 'PATCH' | 'PUT'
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

export async function listEngines(projectId: string, signal?: AbortSignal): Promise<Engine[]> {
  const { data } = await send(`/api/projects/${projectId}/engines`, { schema: z.array(engineSchema), signal })
  return data
}

export async function getEngine(projectId: string, engineId: number, signal?: AbortSignal): Promise<Engine> {
  const { data } = await send(`/api/projects/${projectId}/engines/${engineId}`, { schema: engineSchema, signal })
  return data
}

export async function createEngine(
  projectId: string,
  input: { name: string; draft: Record<string, unknown>; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<Engine>> {
  const { status, data } = await send(`/api/projects/${projectId}/engines`, {
    method: 'POST',
    schema: engineSchema,
    body: { requestId: input.requestId ?? newRequestId(), name: input.name, draft: input.draft },
    signal,
  })
  return { status, created: created(status), data }
}

export async function patchEngine(
  projectId: string,
  engineId: number,
  input: { revision: number; draft: Record<string, unknown> },
  signal?: AbortSignal,
): Promise<Engine> {
  const { data } = await send(`/api/projects/${projectId}/engines/${engineId}`, {
    method: 'PATCH',
    schema: engineSchema,
    body: { revision: input.revision, draft: input.draft },
    signal,
  })
  return data
}

export async function validateEngine(
  projectId: string,
  engineId: number,
  revision: number,
  signal?: AbortSignal,
): Promise<EngineValidation> {
  const { data } = await send(`/api/projects/${projectId}/engines/${engineId}/validations`, {
    method: 'POST',
    schema: engineValidationSchema,
    body: { revision },
    signal,
  })
  return data
}

export async function listEngineReleases(projectId: string, engineId: number, signal?: AbortSignal): Promise<EngineRelease[]> {
  const { data } = await send(`/api/projects/${projectId}/engines/${engineId}/releases`, { schema: z.array(engineReleaseSchema), signal })
  return data
}

export async function publishEngineRelease(
  projectId: string,
  engineId: number,
  input: { revision: number; assetVersionIds?: number[]; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<EngineRelease>> {
  const { status, data } = await send(`/api/projects/${projectId}/engines/${engineId}/releases`, {
    method: 'POST',
    schema: engineReleaseSchema,
    body: { requestId: input.requestId ?? newRequestId(), revision: input.revision, assetVersionIds: input.assetVersionIds ?? [] },
    signal,
  })
  return { status, created: created(status), data }
}

export async function getProjectSettings(projectId: string, signal?: AbortSignal): Promise<ProjectSettings> {
  const { data } = await send(`/api/projects/${projectId}/settings`, { schema: projectSettingsSchema, signal })
  return data
}

export async function updateProjectSettings(
  projectId: string,
  input: { revision: number; engineReleaseId?: number | null },
  signal?: AbortSignal,
): Promise<ProjectSettings> {
  const { data } = await send(`/api/projects/${projectId}/settings`, {
    method: 'PUT',
    schema: projectSettingsSchema,
    body: { revision: input.revision, engineReleaseId: input.engineReleaseId ?? null },
    signal,
  })
  return data
}

export async function listAssets(projectId: string, kind?: AssetKind, signal?: AbortSignal): Promise<Asset[]> {
  const { data } = await send(`/api/projects/${projectId}/assets`, {
    schema: z.array(assetSchema),
    query: kind ? { kind } : {},
    signal,
  })
  return data
}

export async function getAsset(projectId: string, assetId: number, signal?: AbortSignal): Promise<Asset> {
  const { data } = await send(`/api/projects/${projectId}/assets/${assetId}`, { schema: assetSchema, signal })
  return data
}

export async function createAsset(
  projectId: string,
  input: { kind: AssetKind; name: string; draft: Record<string, unknown>; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<Asset>> {
  const { status, data } = await send(`/api/projects/${projectId}/assets`, {
    method: 'POST',
    schema: assetSchema,
    body: { requestId: input.requestId ?? newRequestId(), kind: input.kind, name: input.name, draft: input.draft },
    signal,
  })
  return { status, created: created(status), data }
}

export async function patchAsset(
  projectId: string,
  assetId: number,
  input: { revision: number; draft: Record<string, unknown> },
  signal?: AbortSignal,
): Promise<Asset> {
  const { data } = await send(`/api/projects/${projectId}/assets/${assetId}`, {
    method: 'PATCH',
    schema: assetSchema,
    body: { revision: input.revision, draft: input.draft },
    signal,
  })
  return data
}

export async function validateAsset(
  projectId: string,
  assetId: number,
  revision: number,
  signal?: AbortSignal,
): Promise<AssetValidation> {
  const { data } = await send(`/api/projects/${projectId}/assets/${assetId}/validations`, {
    method: 'POST',
    schema: assetValidationSchema,
    body: { revision },
    signal,
  })
  return data
}

export async function trialAsset(
  projectId: string,
  assetId: number,
  input: { revision: number; runtimeProfile: string; input: string },
  signal?: AbortSignal,
): Promise<AssetTrial> {
  const { data } = await send(`/api/projects/${projectId}/assets/${assetId}/trials`, {
    method: 'POST',
    schema: assetTrialSchema,
    body: { revision: input.revision, runtimeProfile: input.runtimeProfile, input: input.input },
    signal,
  })
  return data
}

export async function listAssetReleases(projectId: string, assetId: number, signal?: AbortSignal): Promise<AssetRelease[]> {
  const { data } = await send(`/api/projects/${projectId}/assets/${assetId}/releases`, { schema: z.array(assetReleaseSchema), signal })
  return data
}

export async function publishAssetRelease(
  projectId: string,
  assetId: number,
  input: { revision: number; dependencyIds?: number[]; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<AssetRelease>> {
  const { status, data } = await send(`/api/projects/${projectId}/assets/${assetId}/releases`, {
    method: 'POST',
    schema: assetReleaseSchema,
    body: { requestId: input.requestId ?? newRequestId(), revision: input.revision, dependencyIds: input.dependencyIds ?? [] },
    signal,
  })
  return { status, created: created(status), data }
}

export async function suggestAsset(
  projectId: string,
  assetId: number,
  input: { baseRevision: number; instruction: string; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<AssetSuggestion>> {
  const { status, data } = await send(`/api/projects/${projectId}/assets/${assetId}/suggestions`, {
    method: 'POST',
    schema: assetSuggestionSchema,
    body: { requestId: input.requestId ?? newRequestId(), baseRevision: input.baseRevision, instruction: input.instruction },
    signal,
  })
  return { status, created: created(status), data }
}

export async function getAssetSuggestion(
  projectId: string,
  assetId: number,
  suggestionId: number,
  signal?: AbortSignal,
): Promise<AssetSuggestion> {
  const { data } = await send(`/api/projects/${projectId}/assets/${assetId}/suggestions/${suggestionId}`, {
    schema: assetSuggestionSchema,
    signal,
  })
  return data
}
