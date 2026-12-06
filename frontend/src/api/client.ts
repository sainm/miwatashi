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
  evalCaseSchema,
  evalCaseVersionSchema,
  evalRunDetailSchema,
  evalRunSchema,
  evidenceContextSchema,
  executionDetailSchema,
  executionSchema,
  findingSchema,
  healthSchema,
  investigationPlanSchema,
  investigationDashboardSchema,
  externalKnowledgeSearchSchema,
  externalKnowledgeGraphSchema,
  runExternalEvidenceSchema,
  knowledgeConnectionSchema,
  knowledgeSnapshotSchema,
  messageSchema,
  preferencesSchema,
  threadSchema,
  localSourceSchema,
  localSourceVersionsSchema,
  localSourceDiffSchema,
  changeReviewListSchema,
  changeReviewSchema,
  marketPackageSchema,
  marketReleaseSchema,
  marketSubmissionSchema,
  pluginGrantSchema,
  profileSchema,
  profileVersionSchema,
  projectMemberSchema,
  projectSettingsSchema,
  projectSchema,
  runReportSchema,
  runCandidateSchema,
  runAssessmentSchema,
  runArchiveSchema,
  runReviewSubmissionSchema,
  runEventSchema,
  runSchema,
  searchResultSchema,
} from './schemas'
import type { ChangeReviewInput, Asset, AssetKind, AssetRelease, AssetSuggestion, AssetTrial, AssetValidation, Engine, EngineRelease, EngineValidation, EvalCase, EvalCaseVersion, EvalRun, EvalRunDetail, Execution, ExecutionDetail, Finding, Health, ImpactState, LocalSource, MarketPackage, MarketRelease, MarketSubmission, PluginGrant, Profile, ProfileVersion, ProjectMember, ProjectSettings, Role, Run, RunArchive, RunEvent, RunReviewSubmission, SearchResult, SubmissionState, Target } from './schemas'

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
  input: { projectId: string; title: string; objective: string; requestId?: string; designDiff?: { name: string; content: string } },
  signal?: AbortSignal,
): Promise<WriteResult<Run>> {
  const { status, data } = await send('/api/runs', {
    method: 'POST',
    schema: runSchema,
    body: {
      projectId: input.projectId, requestId: input.requestId ?? newRequestId(),
      title: input.title, objective: input.objective, designDiff: input.designDiff,
    },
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

export async function getEvidenceContext(
  projectId: string, runId: number, sequence: number, archiveId?: number, signal?: AbortSignal,
) {
  return (await send(`/api/runs/${runId}/evidence/${sequence}/context`, {
    schema: evidenceContextSchema, query: archiveId ? { projectId, archiveId } : { projectId }, signal,
  })).data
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
  input: { sourceIds?: number[]; requestId?: string; includeVerifiedExternalEvidence?: boolean; includeReadOnlyMcp?: boolean; externalSnapshotId?: number },
  signal?: AbortSignal,
): Promise<WriteResult<Execution>> {
  const { status, data } = await send(`/api/runs/${runId}/executions`, {
    method: 'POST',
    schema: executionSchema,
    query: { projectId },
    body: { requestId: input.requestId ?? newRequestId(), sourceIds: input.sourceIds, includeVerifiedExternalEvidence: input.includeVerifiedExternalEvidence, includeReadOnlyMcp: input.includeReadOnlyMcp, externalSnapshotId: input.externalSnapshotId },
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

export async function listLocalSourceVersions(projectId: string, sourceId: number, signal?: AbortSignal) {
  return (await send('/api/local-sources/versions', { schema: localSourceVersionsSchema, query: { projectId, sourceId }, signal })).data
}

export async function compareLocalSourceVersions(projectId: string, beforeId: number, afterId: number, signal?: AbortSignal) {
  return (await send('/api/local-sources/diff', { schema: localSourceDiffSchema, query: { projectId, beforeId, afterId }, signal })).data
}

export async function listChangeReviews(projectId: string, runId: number, beforeId: number, afterId: number, signal?: AbortSignal) {
  return (await send(`/api/runs/${runId}/change-reviews`, {
    schema: changeReviewListSchema, query: { projectId, beforeId, afterId }, signal,
  })).data
}

export async function recordChangeReview(projectId: string, runId: number, body: ChangeReviewInput, signal?: AbortSignal) {
  return (await send(`/api/runs/${runId}/change-reviews`, {
    method: 'POST', schema: changeReviewSchema, query: { projectId }, body, signal,
  })).data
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
  input: {
    revision: number; assetVersionIds?: number[]; requestId?: string; stageForEvaluation?: boolean
    qualityPolicy?: { requiredCaseVersionIds: number[]; maxLatencyMs: number }
    promote?: { candidateReleaseId: number; evalRunId: number; maxLatencyMs: number; reviewedCaseVersionIds: number[] }
  },
  signal?: AbortSignal,
): Promise<WriteResult<EngineRelease>> {
  const { status, data } = await send(`/api/projects/${projectId}/engines/${engineId}/releases`, {
    method: 'POST',
    schema: engineReleaseSchema,
    body: {
      requestId: input.requestId ?? newRequestId(), revision: input.revision, assetVersionIds: input.assetVersionIds ?? [],
      stageForEvaluation: input.stageForEvaluation, qualityPolicy: input.qualityPolicy, promote: input.promote,
    },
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
  input: { revision: number; engineReleaseId?: number | null; profileVersionId?: number | null; knowledgeConnectionId?: number | null },
  signal?: AbortSignal,
): Promise<ProjectSettings> {
  // サーバーは「キーなし＝変更しない」「null＝解除」を区別する。渡された項目だけ送る。
  const body: Record<string, unknown> = { revision: input.revision }
  if (input.engineReleaseId !== undefined) body.engineReleaseId = input.engineReleaseId
  if (input.profileVersionId !== undefined) body.profileVersionId = input.profileVersionId
  if (input.knowledgeConnectionId !== undefined) body.knowledgeConnectionId = input.knowledgeConnectionId
  const { data } = await send(`/api/projects/${projectId}/settings`, {
    method: 'PUT',
    schema: projectSettingsSchema,
    body,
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
  input: { revision: number; runtimeProfile: string; input: string; includeReadOnlyMcp?: boolean },
  signal?: AbortSignal,
): Promise<AssetTrial> {
  const { data } = await send(`/api/projects/${projectId}/assets/${assetId}/trials`, {
    method: 'POST',
    schema: assetTrialSchema,
    body: { revision: input.revision, runtimeProfile: input.runtimeProfile, input: input.input, includeReadOnlyMcp: input.includeReadOnlyMcp },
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

export async function listMarketPackages(projectId: string, signal?: AbortSignal): Promise<MarketPackage[]> {
  const { data } = await send(`/api/projects/${projectId}/market/packages`, { schema: z.array(marketPackageSchema), signal })
  return data
}

export async function createMarketPackage(
  projectId: string,
  input: { name: string; category: string; semver: string; draft: Record<string, unknown>; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<MarketPackage>> {
  const { status, data } = await send(`/api/projects/${projectId}/market/packages`, {
    method: 'POST',
    schema: marketPackageSchema,
    body: {
      requestId: input.requestId ?? newRequestId(),
      name: input.name,
      category: input.category,
      semver: input.semver,
      draft: input.draft,
    },
    signal,
  })
  return { status, created: created(status), data }
}

export async function createMarketSubmission(
  projectId: string,
  packageId: number,
  input: { revision: number; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<MarketSubmission>> {
  const { status, data } = await send(`/api/projects/${projectId}/market/packages/${packageId}/submissions`, {
    method: 'POST',
    schema: marketSubmissionSchema,
    body: { requestId: input.requestId ?? newRequestId(), revision: input.revision },
    signal,
  })
  return { status, created: created(status), data }
}

export async function decideMarketSubmission(
  projectId: string,
  submissionId: number,
  input: { decision: 'approved' | 'returned'; comment?: string; requestId?: string },
  signal?: AbortSignal,
): Promise<MarketSubmission> {
  const { data } = await send(`/api/projects/${projectId}/market/submissions/${submissionId}/decision`, {
    method: 'POST',
    schema: marketSubmissionSchema,
    body: {
      requestId: input.requestId ?? newRequestId(),
      decision: input.decision,
      ...(input.comment === undefined ? {} : { comment: input.comment }),
    },
    signal,
  })
  return data
}

/** 承認済みの配布版を探す。プロジェクト単位の認可を通らない全体のカタログ。 */
export async function listMarketReleases(
  query: { category?: string; q?: string } = {},
  signal?: AbortSignal,
): Promise<MarketRelease[]> {
  const params: Record<string, string> = {}
  if (query.category) params.category = query.category
  if (query.q) params.q = query.q
  const { data } = await send('/api/market/releases', { schema: z.array(marketReleaseSchema), query: params, signal })
  return data
}

export async function listPluginGrants(projectId: string, signal?: AbortSignal): Promise<PluginGrant[]> {
  const { data } = await send(`/api/projects/${projectId}/grants`, { schema: z.array(pluginGrantSchema), signal })
  return data
}

export async function createPluginGrant(
  projectId: string,
  input: { marketReleaseId: number; consent: Record<string, unknown>; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<PluginGrant>> {
  const { status, data } = await send(`/api/projects/${projectId}/grants`, {
    method: 'POST',
    schema: pluginGrantSchema,
    body: {
      requestId: input.requestId ?? newRequestId(),
      marketReleaseId: input.marketReleaseId,
      consent: input.consent,
    },
    signal,
  })
  return { status, created: created(status), data }
}

export async function updatePluginGrant(
  projectId: string,
  grantId: number,
  input: { revision: number; state: 'enabled' | 'disabled' | 'revoked' },
  signal?: AbortSignal,
): Promise<PluginGrant> {
  const { data } = await send(`/api/projects/${projectId}/grants/${grantId}`, {
    method: 'PATCH',
    schema: pluginGrantSchema,
    body: { revision: input.revision, state: input.state },
    signal,
  })
  return data
}

export async function listProjectMembers(projectId: string, signal?: AbortSignal): Promise<ProjectMember[]> {
  const { data } = await send(`/api/projects/${projectId}/members`, { schema: z.array(projectMemberSchema), signal })
  return data
}

export async function revokeProjectRole(projectId: string, body: { subjectId: string; role: Role; requestId: string }) {
  return (await send(`/api/projects/${projectId}/members/revocations`, {
    method: 'POST', body, schema: z.object({
      id: z.number().int().positive(), projectId: z.string(), subjectId: z.string(), role: z.string(),
      revokedBy: z.string(), revokedAt: z.string(),
    }),
  })).data
}

export async function addProjectMember(
  projectId: string,
  input: { subjectId: string; role: Role; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<ProjectMember>> {
  const { status, data } = await send(`/api/projects/${projectId}/members`, {
    method: 'POST',
    schema: projectMemberSchema,
    body: { requestId: input.requestId ?? newRequestId(), subjectId: input.subjectId, role: input.role },
    signal,
  })
  return { status, created: created(status), data }
}

export async function listProfiles(projectId: string, signal?: AbortSignal): Promise<Profile[]> {
  const { data } = await send(`/api/projects/${projectId}/profiles`, { schema: z.array(profileSchema), signal })
  return data
}

export async function createProfile(
  projectId: string,
  input: { key: string; name: string; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<Profile>> {
  const { status, data } = await send(`/api/projects/${projectId}/profiles`, {
    method: 'POST',
    schema: profileSchema,
    body: { requestId: input.requestId ?? newRequestId(), key: input.key, name: input.name },
    signal,
  })
  return { status, created: created(status), data }
}

export async function listProfileVersions(projectId: string, profileId: number, signal?: AbortSignal): Promise<ProfileVersion[]> {
  const { data } = await send(`/api/projects/${projectId}/profiles/${profileId}/versions`, {
    schema: z.array(profileVersionSchema),
    signal,
  })
  return data
}

export async function createProfileVersion(
  projectId: string,
  profileId: number,
  input: { content: Record<string, unknown>; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<ProfileVersion>> {
  const { status, data } = await send(`/api/projects/${projectId}/profiles/${profileId}/versions`, {
    method: 'POST',
    schema: profileVersionSchema,
    body: { requestId: input.requestId ?? newRequestId(), content: input.content },
    signal,
  })
  return { status, created: created(status), data }
}

export async function listRunArchives(projectId: string, runId: number, signal?: AbortSignal): Promise<RunArchive[]> {
  const { data } = await send(`/api/runs/${runId}/archives`, { schema: z.array(runArchiveSchema), query: { projectId }, signal })
  return data
}

export async function createRunArchive(
  projectId: string,
  runId: number,
  input: { revision?: number; requestId?: string; executionId?: number } = {},
  signal?: AbortSignal,
): Promise<WriteResult<RunArchive>> {
  const { status, data } = await send(`/api/runs/${runId}/archives`, {
    method: 'POST',
    schema: runArchiveSchema,
    query: { projectId },
    body: { requestId: input.requestId ?? newRequestId(), ...(input.revision === undefined ? {} : { revision: input.revision }), executionId: input.executionId },
    signal,
  })
  return { status, created: created(status), data }
}

export async function createRunReviewSubmission(
  projectId: string,
  runId: number,
  input: { archiveId: number; reason: string; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<RunReviewSubmission>> {
  const { status, data } = await send(`/api/runs/${runId}/review-submissions`, {
    method: 'POST',
    schema: runReviewSubmissionSchema,
    query: { projectId },
    body: { requestId: input.requestId ?? newRequestId(), archiveId: input.archiveId, reason: input.reason },
    signal,
  })
  return { status, created: created(status), data }
}

export async function listProjectReviewSubmissions(
  projectId: string,
  state?: SubmissionState,
  signal?: AbortSignal,
): Promise<RunReviewSubmission[]> {
  const { data } = await send(`/api/projects/${projectId}/review-submissions`, {
    schema: z.array(runReviewSubmissionSchema),
    query: state ? { state } : {},
    signal,
  })
  return data
}

export async function decideRunReviewSubmission(
  projectId: string,
  runId: number,
  submissionId: number,
  input: { decision: 'approved' | 'returned'; comment?: string; requestId?: string },
  signal?: AbortSignal,
): Promise<RunReviewSubmission> {
  const { data } = await send(`/api/runs/${runId}/review-submissions/${submissionId}/decision`, {
    method: 'POST',
    schema: runReviewSubmissionSchema,
    query: { projectId },
    body: {
      requestId: input.requestId ?? newRequestId(),
      decision: input.decision,
      ...(input.comment === undefined ? {} : { comment: input.comment }),
    },
    signal,
  })
  return data
}

export async function listEvalCases(projectId: string, signal?: AbortSignal): Promise<EvalCase[]> {
  const { data } = await send(`/api/projects/${projectId}/evals/cases`, { schema: z.array(evalCaseSchema), signal })
  return data
}

export async function createEvalCase(
  projectId: string,
  input: { key: string; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<EvalCase>> {
  const { status, data } = await send(`/api/projects/${projectId}/evals/cases`, {
    method: 'POST',
    schema: evalCaseSchema,
    body: { requestId: input.requestId ?? newRequestId(), key: input.key },
    signal,
  })
  return { status, created: created(status), data }
}

export async function listEvalCaseVersions(projectId: string, caseId: number, signal?: AbortSignal): Promise<EvalCaseVersion[]> {
  const { data } = await send(`/api/projects/${projectId}/evals/cases/${caseId}/versions`, {
    schema: z.array(evalCaseVersionSchema), signal,
  })
  return data
}

export async function createEvalCaseVersion(
  projectId: string,
  caseId: number,
  input: { objective: string; expected: Record<string, unknown>; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<EvalCaseVersion>> {
  const { status, data } = await send(`/api/projects/${projectId}/evals/cases/${caseId}/versions`, {
    method: 'POST',
    schema: evalCaseVersionSchema,
    body: { requestId: input.requestId ?? newRequestId(), objective: input.objective, expected: input.expected },
    signal,
  })
  return { status, created: created(status), data }
}

export async function listEvalRuns(projectId: string, signal?: AbortSignal): Promise<EvalRun[]> {
  const { data } = await send(`/api/projects/${projectId}/evals/runs`, { schema: z.array(evalRunSchema), signal })
  return data
}

export async function createEvalRun(
  projectId: string,
  input: { baselineReleaseId: number; comparisonReleaseId: number; runtimeProfile: string; caseVersionIds: number[]; sourceMode?: 'agent_only' | 'local_sources'; sourceIds?: number[]; requestId?: string },
  signal?: AbortSignal,
): Promise<WriteResult<EvalRun>> {
  const { status, data } = await send(`/api/projects/${projectId}/evals/runs`, {
    method: 'POST',
    schema: evalRunSchema,
    body: {
      requestId: input.requestId ?? newRequestId(),
      baselineReleaseId: input.baselineReleaseId,
      comparisonReleaseId: input.comparisonReleaseId,
      runtimeProfile: input.runtimeProfile,
      caseVersionIds: input.caseVersionIds,
      sourceMode: input.sourceMode,
      sourceIds: input.sourceIds,
    },
    signal,
  })
  return { status, created: created(status), data }
}

export async function replayEvalRun(projectId: string, evalRunId: number, requestId = newRequestId()): Promise<WriteResult<EvalRun>> {
  const { status, data } = await send(`/api/projects/${projectId}/evals/runs/${evalRunId}/replays`, {
    method: 'POST', schema: evalRunSchema, body: { requestId },
  })
  return { status, created: status === 202, data }
}

export async function getEvalRun(projectId: string, evalRunId: number, signal?: AbortSignal): Promise<EvalRunDetail> {
  const { data } = await send(`/api/projects/${projectId}/evals/runs/${evalRunId}`, { schema: evalRunDetailSchema, signal })
  return data
}

export async function listThreads(projectId: string, signal?: AbortSignal) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/threads`, { schema: z.array(threadSchema), signal })).data
}

export async function createThread(projectId: string, title: string, requestId: string) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/threads`, {
    method: 'POST', body: { title, requestId }, schema: threadSchema,
  })).data
}

export async function listMessages(projectId: string, threadId: number, signal?: AbortSignal) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/threads/${threadId}/messages`, { schema: z.array(messageSchema), signal })).data
}

export async function createMessage(projectId: string, threadId: number, body: { text: string; mode: 'question' | 'investigation'; requestId: string }) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/threads/${threadId}/messages`, {
    method: 'POST', body, schema: messageSchema,
  })).data
}

export async function getPreferences(signal?: AbortSignal) {
  return (await send('/api/preferences', { schema: preferencesSchema, signal })).data
}

export async function updatePreferences(body: { displayName: string | null; revision: number; density: string; language: string }) {
  return (await send('/api/preferences', { method: 'PUT', body, schema: preferencesSchema })).data
}

export async function listKnowledgeConnections(projectId: string, signal?: AbortSignal) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/knowledge/connections`, {
    schema: z.array(knowledgeConnectionSchema), signal,
  })).data
}

export async function listKnowledgeSnapshots(projectId: string, connectionId: number, signal?: AbortSignal) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/knowledge/connections/${connectionId}/snapshots`, {
    schema: z.array(knowledgeSnapshotSchema), signal,
  })).data
}


export async function searchExternalKnowledge(projectId: string, connectionId: number, snapshotId: number, query: string, signal?: AbortSignal) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/knowledge/connections/${connectionId}/snapshots/${snapshotId}/search`, {
    method: 'POST', body: { query }, schema: externalKnowledgeSearchSchema, signal,
  })).data
}

export async function traceExternalKnowledge(
  projectId: string, connectionId: number, snapshotId: number,
  body: { sourceId: string; direction: import('./schemas').KnowledgeGraphDirection; depth: number },
  signal?: AbortSignal,
) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/knowledge/connections/${connectionId}/snapshots/${snapshotId}/graph`, {
    method: 'POST', body, schema: externalKnowledgeGraphSchema, signal,
  })).data
}

export async function listRunExternalEvidence(projectId: string, runId: number, signal?: AbortSignal) {
  return (await send(`/api/runs/${runId}/external-evidence`, {
    query: { projectId }, schema: z.array(runExternalEvidenceSchema.extend({ snapshotKey: z.string() })), signal,
  })).data
}

export type ExternalEvidenceLookup = { kind: 'search'; query: string } | {
  kind: 'graph'; trace: { sourceId: string; direction: import('./schemas').KnowledgeGraphDirection; depth: number }
}
export async function attachExternalEvidence(projectId: string, runId: number, body: {
  snapshotId: number; locator: string; excerpt: string;
  verification: { connectionId: number; sourceId: string; lookup: ExternalEvidenceLookup };
}) {
  return (await send(`/api/runs/${runId}/external-evidence`, {
    method: 'POST', query: { projectId }, body, schema: runExternalEvidenceSchema,
  })).data
}

export async function createProject(body: { projectId: string; displayName: string; requestId: string }) {
  return (await send('/api/projects', { method: 'POST', body, schema: projectSchema })).data
}

export async function updateProject(projectId: string, body: { revision: number; displayName: string }) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}`, { method: 'PATCH', body, schema: projectSchema })).data
}

export async function listRunCandidates(projectId: string, runId: number, signal?: AbortSignal) {
  return (await send(`/api/runs/${runId}/candidates`, { query: { projectId }, schema: z.array(runCandidateSchema), signal })).data
}

type CandidateFields = { target: Record<string, unknown>; impactState: ImpactState; rationale: string }
export async function saveRunCandidate(projectId: string, runId: number,
  fields: CandidateFields & ({ id: number; revision: number } | { kind: string; requestId: string })) {
  if ('id' in fields) {
    const { id, ...body } = fields
    return (await send(`/api/runs/${runId}/candidates/${id}`, { method: 'PATCH', query: { projectId }, schema: runCandidateSchema, body })).data
  }
  return (await send(`/api/runs/${runId}/candidates`, { method: 'POST', query: { projectId }, schema: runCandidateSchema, body: fields })).data
}

export async function listRunAssessments(projectId: string, runId: number, signal?: AbortSignal) {
  return (await send(`/api/runs/${runId}/assessments`, { query: { projectId }, schema: z.array(runAssessmentSchema), signal })).data
}

export async function putRunAssessment(projectId: string, runId: number, key: string,
  body: { requestId: string; revision?: number; candidateId: number | null; state: ImpactState; note: string }) {
  return (await send(`/api/runs/${runId}/assessments/${encodeURIComponent(key)}`, {
    method: 'PUT', query: { projectId }, schema: runAssessmentSchema, body,
  })).data
}

export async function getRunReport(projectId: string, runId: number, signal?: AbortSignal, executionId?: number) {
  return (await send(`/api/runs/${runId}/report`, { query: { projectId, ...(executionId === undefined ? {} : { executionId }) }, schema: runReportSchema, signal })).data
}


export async function getInvestigationPlan(projectId: string, runId: number, signal?: AbortSignal) {
  return (await send(`/api/runs/${runId}/plan`, { query: { projectId }, schema: investigationPlanSchema, signal })).data
}


export async function getInvestigationDashboard(projectId: string, signal?: AbortSignal) {
  return (await send(`/api/projects/${encodeURIComponent(projectId)}/investigation-dashboard`, {
    schema: investigationDashboardSchema, signal,
  })).data
}
