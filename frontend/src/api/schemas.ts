import { z } from 'zod'

const identifier = z.string().min(1).max(100).regex(/^[A-Za-z0-9_-]+$/)
const positiveInteger = z.number().int().min(1)
const timestamp = z.string().refine(value => Number.isFinite(Date.parse(value)))

export const errorCodeSchema = z.enum([
  'invalid_input',
  'payload_limit',
  'session_required',
  'permission_denied',
  'not_found',
  'revision_conflict',
  'request_conflict',
  'execution_active',
  'execution_terminal',
  'finding_confirmed',
  'invalid_transition',
  'evidence_required',
  'stale_validation',
  'external_call_failed',
  'runtime_unconfigured',
  'knowledge_unconfigured',
  'storage_failed',
])

export const errorBodySchema = z.object({ error: z.string(), code: errorCodeSchema.optional() })

export const healthSchema = z.object({ status: z.string(), service: z.string(), version: z.string() })

export const runSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  title: z.string(),
  objective: z.string(),
  designDiff: z.object({ id: positiveInteger, name: z.string(), importedAt: timestamp }).nullable(),
  createdAt: timestamp,
})

export const eventSourceSchema = z.object({ id: positiveInteger, name: z.string(), line: positiveInteger })

export const runEventKindSchema = z.enum([
  'run.created',
  'run.note_added',
  'run.evidence_added',
  'execution.queued',
  'execution.started',
  'execution.progress',
  'execution.cancel_requested',
  'execution.finished',
  'finding.proposed',
  'finding.updated',
  'finding.confirmed',
  'run.context_registered',
  'run.candidate_updated',
  'run.assessment_updated',
  'run.report_generated',
  'run.archived',
  'run.review_submitted',
  'run.review_decided',
])

export const runEventSchema = z.object({
  sequence: positiveInteger,
  kind: runEventKindSchema,
  text: z.string().nullable().optional(),
  occurredAt: timestamp,
  source: eventSourceSchema.optional(),
  payload: z.record(z.string(), z.unknown()).optional(),
})

export const localSourceSchema = z.object({ id: positiveInteger, name: z.string(), importedAt: timestamp })
export const evidenceContextSchema = z.object({
  source: localSourceSchema,
  anchorLine: positiveInteger,
  lines: z.array(z.object({ line: positiveInteger, text: z.string(), clipped: z.boolean() })).min(1).max(11),
  omittedBefore: z.boolean(),
  omittedAfter: z.boolean(),
})
export type EvidenceContext = z.infer<typeof evidenceContextSchema>
export const localSourceVersionsSchema = z.object({ versions: z.array(localSourceSchema).max(100), truncated: z.boolean() })
export const localSourceDiffSchema = z.object({
  before: localSourceSchema, after: localSourceSchema,
  diff: z.object({
    algorithm: z.enum(['line_lcs', 'replacement_block']),
    additions: z.number().int().nonnegative(), removals: z.number().int().nonnegative(),
    omittedRows: z.number().int().nonnegative(),
    rows: z.array(z.object({
      kind: z.enum(['removed', 'added']), sourceId: positiveInteger, line: positiveInteger,
      text: z.string(), clipped: z.boolean(),
    })).max(160),
  }),
})
export type LocalSourceDiff = z.infer<typeof localSourceDiffSchema>

export const changeReviewDecisionSchema = z.enum(['confirmed', 'rejected', 'needs_more_evidence'])
export const changeReviewSchema = z.object({
  id: positiveInteger, beforeId: positiveInteger, afterId: positiveInteger,
  sourceId: positiveInteger, sourceLine: positiveInteger, sourceName: z.string(),
  excerpt: z.string(), evidenceSequence: positiveInteger, candidateId: positiveInteger,
  candidateRevision: positiveInteger, candidateLabel: z.string(), candidateState: z.enum(['impact', 'no_impact', 'unknown', 'not_examined']), candidateRationale: z.string(),
  decision: changeReviewDecisionSchema, reason: z.string(), reviewerId: z.string(), reviewedAt: timestamp,
})
export const changeReviewListSchema = z.object({ reviews: z.array(changeReviewSchema).max(500), truncated: z.boolean() })
export type ChangeReview = z.infer<typeof changeReviewSchema>
export type ChangeReviewInput = Pick<ChangeReview, 'beforeId' | 'afterId' | 'sourceId' | 'sourceLine' | 'candidateId' | 'candidateRevision' | 'decision' | 'reason'>



export const searchHitSchema = z.object({ source: eventSourceSchema, text: z.string() })

export const searchResultSchema = z.object({ hits: z.array(searchHitSchema), truncated: z.boolean() })

export const targetSchema = z.object({
  kind: z.string(),
  label: z.string(),
  domainId: z.string().optional(),
  processId: z.string().optional(),
  roleIds: z.array(z.string()).optional(),
  assetRef: z.string().optional(),
})

export const executionStatusSchema = z.enum(['queued', 'running', 'cancel_requested', 'succeeded', 'failed', 'cancelled'])

export const executionModeSchema = z.enum(['fixture', 'connected'])

export const executionResultKindSchema = z.enum(['findings_proposed', 'source_unavailable', 'no_match', 'insufficient_evidence'])

export const executionFailureCodeSchema = z.enum([
  'engine_unavailable',
  'engine_timeout',
  'engine_interrupted',
  'engine_invalid_output',
  'plugin_unauthorized',
  'engine_asset_unsupported',
  'engine_quality_runtime_changed',
  'engine_mcp_opt_in_required',
  'engine_mcp_unconfigured',
  'engine_mcp_unavailable',
  'engine_mcp_invalid_data',
  'storage_failed',
])

export const executionSchema = z.object({
  id: positiveInteger,
  runId: positiveInteger,
  status: executionStatusSchema,
  mode: executionModeSchema,
  adapter: z.string(),
  adapterVersion: z.string(),
  sourceIds: z.array(positiveInteger),
  externalEvidenceIds: z.array(positiveInteger).max(8).optional(),
  externalSnapshotId: positiveInteger.optional(),
  resultKind: executionResultKindSchema.nullable().optional(),
  failureCode: executionFailureCodeSchema.nullable().optional(),
  queuedAt: timestamp,
  startedAt: timestamp.nullable().optional(),
  finishedAt: timestamp.nullable().optional(),
  engineReleaseId: positiveInteger.nullable().optional(),
})

export const impactStateSchema = z.enum(['impact', 'no_impact', 'unknown', 'not_examined'])

export const reviewStateSchema = z.enum(['draft', 'confirmed'])

export const findingSchema = z.object({
  id: positiveInteger,
  runId: positiveInteger,
  executionId: positiveInteger,
  target: targetSchema,
  impactState: impactStateSchema,
  rationale: z.string(),
  openQuestions: z.array(z.string()),
  evidenceSequences: z.array(positiveInteger),
  reviewState: reviewStateSchema,
  revision: positiveInteger,
  confirmedAt: timestamp.nullable().optional(),
})

export const executionDetailSchema = z.object({ execution: executionSchema, findings: z.array(findingSchema) })

const jsonObject = z.record(z.string(), z.unknown())

export const engineValidationSchema = z.object({
  id: positiveInteger,
  engineId: positiveInteger,
  revision: positiveInteger,
  contentHash: z.string(),
  result: z.enum(['passed', 'failed']),
  detail: jsonObject,
  createdAt: timestamp,
})

export const engineSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  name: z.string(),
  draft: jsonObject,
  revision: positiveInteger,
  latestValidation: engineValidationSchema.optional(),
  latestReleaseId: positiveInteger.nullable().optional(),
  createdAt: timestamp,
  updatedAt: timestamp,
})

export const engineReleaseSchema = z.object({
  id: positiveInteger,
  engineId: positiveInteger,
  releaseNo: positiveInteger,
  revision: positiveInteger,
  contentHash: z.string(),
  content: jsonObject,
  budget: jsonObject,
  assetVersionIds: z.array(positiveInteger),
  candidate: z.literal(true).optional(),
  qualityPolicy: z.object({
    requiredCaseVersionIds: z.array(positiveInteger),
    maxLatencyMs: positiveInteger,
    baselineReleaseId: positiveInteger.nullable(),
    runtimeProfile: z.string(),
  }).optional(),
  qualityGate: z.object({
    evalRunId: positiveInteger,
    maxLatencyMs: positiveInteger,
    reviewedCaseVersionIds: z.array(positiveInteger),
    caseResults: z.array(z.object({ caseVersionId: positiveInteger, adapterElapsedMs: positiveInteger })),
  }).passthrough().optional(),
  publishedAt: timestamp,
})

export const projectSettingsSchema = z.object({
  projectId: identifier,
  engineReleaseId: positiveInteger.nullable().optional(),
  profileVersionId: positiveInteger.nullable().optional(),
  knowledgeConnectionId: positiveInteger.nullable().optional(),
  revision: positiveInteger,
  updatedAt: timestamp,
})

export const assetKindSchema = z.enum(['skill', 'mcp', 'agent'])

export const assetValidationSchema = z.object({
  id: positiveInteger,
  assetId: positiveInteger,
  revision: positiveInteger,
  contentHash: z.string(),
  result: z.enum(['passed', 'failed']),
  detail: jsonObject,
  createdAt: timestamp,
})

export const assetTrialSchema = z.object({
  id: positiveInteger,
  assetId: positiveInteger,
  revision: positiveInteger,
  contentHash: z.string(),
  runtimeProfile: z.string(),
  result: z.enum(['passed', 'failed', 'blocked']),
  detail: jsonObject,
  createdAt: timestamp,
})

export const assetReleaseSchema = z.object({
  id: positiveInteger,
  assetId: positiveInteger,
  releaseNo: positiveInteger,
  revision: positiveInteger,
  contentHash: z.string(),
  content: jsonObject,
  dependencyIds: z.array(positiveInteger),
  publishedAt: timestamp,
})

export const assetSuggestionSchema = z.object({
  id: positiveInteger,
  assetId: positiveInteger,
  baseRevision: positiveInteger,
  state: z.enum(['queued', 'running', 'succeeded', 'failed']),
  proposal: jsonObject.nullable().optional(),
  failureCode: z.string().nullable().optional(),
  createdAt: timestamp,
  finishedAt: timestamp.nullable().optional(),
})

export const assetSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  kind: assetKindSchema,
  name: z.string(),
  draft: jsonObject,
  revision: positiveInteger,
  latestReleaseId: positiveInteger.nullable().optional(),
  createdAt: timestamp,
  updatedAt: timestamp,
})

export const submissionStateSchema = z.enum(['submitted', 'approved', 'returned'])

export const marketPackageSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  name: z.string(),
  category: z.string(),
  semver: z.string(),
  draft: jsonObject,
  revision: positiveInteger,
  createdAt: timestamp,
  updatedAt: timestamp,
})

export const marketSubmissionSchema = z.object({
  id: positiveInteger,
  packageId: positiveInteger,
  revision: positiveInteger,
  contentHash: z.string(),
  state: submissionStateSchema,
  submittedBy: z.string().optional(),
  reviewerId: z.string().nullable().optional(),
  comment: z.string().nullable().optional(),
  createdAt: timestamp,
  decidedAt: timestamp.nullable().optional(),
})

export const marketReleaseSchema = z.object({
  id: positiveInteger,
  packageId: positiveInteger,
  releaseNo: positiveInteger,
  contentHash: z.string(),
  content: jsonObject,
  assetVersionIds: z.array(positiveInteger),
  publishedAt: timestamp,
})

export const pluginGrantSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  marketReleaseId: positiveInteger,
  state: z.enum(['enabled', 'disabled', 'revoked']),
  consent: jsonObject,
  revision: positiveInteger,
  createdAt: timestamp,
  updatedAt: timestamp,
})

export const roleSchema = z.enum(['reader', 'investigator', 'author', 'reviewer', 'admin'])

export const projectMemberSchema = z.object({
  projectId: identifier,
  subjectId: z.string(),
  role: roleSchema,
  displayName: z.string(),
})

export const profileSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  key: z.string(),
  name: z.string(),
  latestVersionId: positiveInteger.nullable().optional(),
})

export const profileVersionSchema = z.object({
  id: positiveInteger,
  profileId: positiveInteger,
  versionNo: positiveInteger,
  content: jsonObject,
  contentHash: z.string(),
  publishedAt: timestamp,
})

export const runArchiveSchema = z.object({
  id: positiveInteger,
  runId: positiveInteger,
  revision: positiveInteger,
  contentHash: z.string(),
  report: jsonObject.optional(),
  archivedBy: z.string().optional(),
  archivedAt: timestamp,
})

export const runReviewSubmissionSchema = z.object({
  id: positiveInteger,
  runId: positiveInteger,
  archiveId: positiveInteger,
  state: submissionStateSchema,
  reason: z.string(),
  submittedBy: z.string().optional(),
  reviewerId: z.string().nullable().optional(),
  decisionComment: z.string().nullable().optional(),
  createdAt: timestamp,
  decidedAt: timestamp.nullable().optional(),
})

export const planCheckSchema = z.object({
  question: z.string().min(3).max(320),
  evidenceNeeded: z.enum(['document', 'run_log', 'configuration', 'owner_confirmation']),
})
export type PlanCheck = z.infer<typeof planCheckSchema>

const localSearchTraceSchema = z.object({
  state: z.enum(['matched', 'no_match', 'not_selected', 'limited', 'source_unavailable']),
  sourceIds: z.array(positiveInteger).max(32),
  sources: z.array(z.object({ sourceId: positiveInteger, name: z.string() })).max(32),
  queries: z.array(z.object({
    label: z.string(), matchCount: z.number().int().nonnegative(),
    hits: z.array(z.object({ sourceId: positiveInteger, line: positiveInteger })).max(3),
  })).max(17),
  skippedTasks: z.number().int().nonnegative(),
  skippedLines: z.number().int().nonnegative(),
  contextHits: z.array(z.object({ sourceId: positiveInteger, line: positiveInteger })).max(102).optional(),
})

const externalSourceGapSchema = z.object({
  sourceId: z.string().min(1).max(120),
  relatedSourceId: z.string().min(1).max(120).nullable(),
  reason: z.enum(['source_unavailable', 'timeout', 'permission_denied']),
})
export type ExternalSourceGap = z.infer<typeof externalSourceGapSchema>

export const executionEventPayloadSchema = z.object({
  executionId: positiveInteger,
  status: executionStatusSchema.optional(),
  resultKind: executionResultKindSchema.nullable().optional(),
  failureCode: executionFailureCodeSchema.nullable().optional(),
  stage: z.string().optional(),
  localSearch: localSearchTraceSchema.optional(),
  externalSnapshotSearch: z.object({
    snapshotId: positiveInteger,
    snapshotKey: z.string(),
    state: z.enum(['matched', 'partial', 'no_match', 'source_unavailable']),
    sourceGaps: z.array(externalSourceGapSchema).max(8).optional(),
    hitCount: z.number().int().nonnegative().max(20).nullable(),
    pinnedCount: z.number().int().nonnegative().max(8),
    unavailableReason: z.string().nullable(),
  }).optional(),
  runtimeBudget: z.object({
    phase: z.enum(['prepare', 'plan', 'load_sources', 'ranking', 'local_search', 'investigation', 'supplement', 'finish']),
    reason: z.enum(['configured', 'task_limit', 'model_turn_limit', 'timeout', 'no_input_evidence', 'finished']),
    timeoutSeconds: z.number().int().min(0).max(3600),
    maxModelTurns: z.number().int().min(1).max(3),
    attemptedModelTurns: z.number().int().min(0).max(3),
    taskLabels: z.array(z.string()).max(24),
  }).optional(),
  taskOrder: z.array(z.string().max(400)).max(24).optional(),
  proposedChecks: z.array(planCheckSchema).max(3).optional(),
  openQuestions: z.array(z.string()).max(10).optional(),
  message: z.string().optional(),
})

export const findingEventPayloadSchema = z.object({
  executionId: positiveInteger.optional(),
  findingId: positiveInteger,
  revision: positiveInteger.optional(),
})

export type ErrorCode = z.infer<typeof errorCodeSchema>
export const evalCaseSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  key: z.string(),
  latestVersionId: positiveInteger.nullable(),
  createdAt: timestamp,
})

export const evalCaseVersionSchema = z.object({
  id: positiveInteger,
  caseId: positiveInteger,
  versionNo: positiveInteger,
  objective: z.string(),
  expected: jsonObject,
  contentHash: z.string(),
  publishedAt: timestamp,
})

export const evalSourceModeSchema = z.enum(['legacy_unpinned', 'agent_only', 'local_sources'])

export const evalRunStateSchema = z.enum(['queued', 'running', 'succeeded', 'failed'])

export const evalRunSchema = z.object({
  id: positiveInteger,
  projectId: identifier,
  baselineReleaseId: positiveInteger,
  comparisonReleaseId: positiveInteger,
  runtimeProfile: z.string(),
  caseVersionIds: z.array(positiveInteger).default([]),
  sourceMode: evalSourceModeSchema.default('legacy_unpinned'),
  sourceIds: z.array(positiveInteger).default([]),
  state: evalRunStateSchema,
  failureCode: z.string().nullable(),
  createdAt: timestamp,
  finishedAt: timestamp.nullable(),
})

export const evalResultStatusSchema = z.enum(['passed', 'failed', 'error', 'not_evaluated'])

export const evalResultSchema = z.object({
  id: positiveInteger,
  evalRunId: positiveInteger,
  caseVersionId: positiveInteger,
  side: z.enum(['baseline', 'comparison']),
  status: evalResultStatusSchema,
  detail: jsonObject,
  createdAt: timestamp,
})

export const evalRunDetailSchema = z.object({
  evalRun: evalRunSchema,
  results: z.array(evalResultSchema),
})

export type Health = z.infer<typeof healthSchema>
export type Run = z.infer<typeof runSchema>
export type EventSource = z.infer<typeof eventSourceSchema>
export type RunEvent = z.infer<typeof runEventSchema>
export type RunEventKind = z.infer<typeof runEventKindSchema>
export type LocalSource = z.infer<typeof localSourceSchema>
export type SearchHit = z.infer<typeof searchHitSchema>
export type SearchResult = z.infer<typeof searchResultSchema>
export type Target = z.infer<typeof targetSchema>
export type Execution = z.infer<typeof executionSchema>
export type ExecutionStatus = z.infer<typeof executionStatusSchema>
export type ExecutionResultKind = z.infer<typeof executionResultKindSchema>
export type ExecutionFailureCode = z.infer<typeof executionFailureCodeSchema>
export type Finding = z.infer<typeof findingSchema>
export type ImpactState = z.infer<typeof impactStateSchema>
export type ReviewState = z.infer<typeof reviewStateSchema>
export type ExecutionDetail = z.infer<typeof executionDetailSchema>
export type EngineValidation = z.infer<typeof engineValidationSchema>
export type Engine = z.infer<typeof engineSchema>
export type EngineRelease = z.infer<typeof engineReleaseSchema>
export type ProjectSettings = z.infer<typeof projectSettingsSchema>
export type AssetKind = z.infer<typeof assetKindSchema>
export type Asset = z.infer<typeof assetSchema>
export type AssetValidation = z.infer<typeof assetValidationSchema>
export type AssetTrial = z.infer<typeof assetTrialSchema>
export type AssetRelease = z.infer<typeof assetReleaseSchema>
export type AssetSuggestion = z.infer<typeof assetSuggestionSchema>
export type SubmissionState = z.infer<typeof submissionStateSchema>
export type MarketPackage = z.infer<typeof marketPackageSchema>
export type MarketSubmission = z.infer<typeof marketSubmissionSchema>
export type MarketRelease = z.infer<typeof marketReleaseSchema>
export type PluginGrant = z.infer<typeof pluginGrantSchema>
export type Role = z.infer<typeof roleSchema>
export type ProjectMember = z.infer<typeof projectMemberSchema>
export type Profile = z.infer<typeof profileSchema>
export type ProfileVersion = z.infer<typeof profileVersionSchema>
export type RunArchive = z.infer<typeof runArchiveSchema>
export type RunReviewSubmission = z.infer<typeof runReviewSubmissionSchema>
export type ExecutionEventPayload = z.infer<typeof executionEventPayloadSchema>
export type FindingEventPayload = z.infer<typeof findingEventPayloadSchema>
export type EvalCase = z.infer<typeof evalCaseSchema>
export type EvalCaseVersion = z.infer<typeof evalCaseVersionSchema>
export type EvalRun = z.infer<typeof evalRunSchema>
export type EvalRunState = z.infer<typeof evalRunStateSchema>
export type EvalResult = z.infer<typeof evalResultSchema>
export type EvalResultStatus = z.infer<typeof evalResultStatusSchema>
export type EvalRunDetail = z.infer<typeof evalRunDetailSchema>

export const threadSchema = z.object({
  id: z.number().int().positive(),
  projectId: z.string(),
  title: z.string(),
  updatedAt: z.string(),
})

export const messageSchema = z.object({
  id: z.number().int().positive(),
  role: z.enum(['user', 'assistant', 'system']),
  mode: z.enum(['question', 'investigation']),
  text: z.string(),
  status: z.enum(['queued', 'running', 'completed', 'failed']),
  runIds: z.array(z.number().int().positive()),
})

export const preferencesSchema = z.object({
  subjectId: z.string(),
  density: z.enum(['comfortable', 'compact']),
  language: z.string(),
  displayName: z.string().nullable(),
  revision: z.number().int().positive(),
})

export const knowledgeConnectionSchema = z.object({
  id: z.number().int().positive(),
  kind: z.enum(['external_kb', 'snapshot_import']),
  refKey: z.string(),
  displayName: z.string(),
  state: z.string(),
})

export const externalKnowledgeSearchSchema = z.object({
  snapshotId: positiveInteger,
  snapshotKey: z.string(),
  state: z.enum(['matched', 'partial', 'no_match', 'source_unavailable']),
  sourceGaps: z.array(externalSourceGapSchema).max(8).optional(),
  unavailableReason: z.string().nullable(),
  hits: z.array(z.object({
    sourceId: z.string(),
    title: z.string(),
    locator: z.string(),
    excerpt: z.string(),
  })).max(20),
}).refine(({ state, hits, unavailableReason, sourceGaps }) => {
  if (state === 'partial') return !!sourceGaps?.length && unavailableReason === null &&
    sourceGaps.every(gap => !hits.some(hit => hit.sourceId === gap.sourceId) &&
      (!gap.relatedSourceId || hits.some(hit => hit.sourceId === gap.relatedSourceId)))
  if (sourceGaps?.length) return false
  return state === 'matched'
    ? hits.length > 0 && unavailableReason === null
    : hits.length === 0 && (state === 'no_match' ? unavailableReason === null : !!unavailableReason)
})
export type ExternalKnowledgeSearch = z.infer<typeof externalKnowledgeSearchSchema>

export const knowledgeGraphDirectionSchema = z.enum(['incoming', 'outgoing', 'both'])
export type KnowledgeGraphDirection = z.infer<typeof knowledgeGraphDirectionSchema>

export const externalKnowledgeGraphSchema = z.object({
  snapshotId: positiveInteger,
  snapshotKey: z.string(),
  sourceId: z.string(),
  direction: knowledgeGraphDirectionSchema,
  depth: z.number().int().min(1).max(3),
  state: z.enum(['matched', 'partial', 'no_match', 'source_unavailable']),
  unavailableReason: z.string().nullable(),
  edges: z.array(z.object({
    from: z.string(),
    to: z.string(),
    relation: z.string(),
    evidenceSourceId: z.string(),
    locator: z.string(),
    excerpt: z.string(),
  })).max(24),
  gaps: z.array(z.object({ sourceId: z.string(), reason: z.string() })).max(24),
  truncated: z.boolean(),
}).refine(({ state, edges, gaps, truncated, unavailableReason }) => {
  const hasGap = gaps.length > 0 || truncated
  if (state === 'partial') return hasGap && unavailableReason === null
  if (state === 'matched') return edges.length > 0 && !hasGap && unavailableReason === null
  return edges.length === 0 && !hasGap && (state === 'no_match' ? unavailableReason === null : !!unavailableReason)
})
export type ExternalKnowledgeGraph = z.infer<typeof externalKnowledgeGraphSchema>

export const knowledgeSnapshotSchema = z.object({
  id: z.number().int().positive(),
  snapshotKey: z.string(),
  capturedAt: z.string(),
})

export type Thread = z.infer<typeof threadSchema>
export type Message = z.infer<typeof messageSchema>
export type Preferences = z.infer<typeof preferencesSchema>


export const projectSchema = z.object({
  id: z.string(),
  displayName: z.string(),
  revision: z.number().int().positive(),
  roles: z.array(z.string()),
})

export const runExternalEvidenceSchema = z.object({
  id: positiveInteger,
  runId: positiveInteger,
  snapshotId: positiveInteger,
  locator: z.string(),
  excerpt: z.string(),
  contentHash: z.string(),
  verifiedSourceId: z.string().nullable(),
})
export type RunExternalEvidence = z.infer<typeof runExternalEvidenceSchema> & { snapshotKey: string }

export const runCandidateKindSchema = z.enum(['business_process', 'business_rule', 'technical_asset'])
export const runCandidateSchema = z.object({
  id: positiveInteger, runId: positiveInteger, kind: runCandidateKindSchema, target: jsonObject,
  impactState: impactStateSchema, rationale: z.string(), revision: positiveInteger,
  createdAt: timestamp, updatedAt: timestamp,
})
export const runAssessmentSchema = z.object({
  id: positiveInteger, runId: positiveInteger, candidateId: positiveInteger.nullable(),
  processKey: z.string(), state: impactStateSchema, note: z.string(), revision: positiveInteger, updatedAt: timestamp,
})
export type RunCandidate = z.infer<typeof runCandidateSchema>
export type RunAssessment = z.infer<typeof runAssessmentSchema>

export const runReportSchema = z.object({
  runId: z.number().int().positive(),
  objective: z.string(),
  generatedAt: timestamp.optional(),
  outcomeOnly: z.boolean().optional(),
  execution: z.object({
    id: positiveInteger, status: executionStatusSchema, resultKind: executionResultKindSchema.nullable(),
    failureCode: z.string().nullable(), adapter: z.string(), adapterVersion: z.string(),
    engineReleaseId: positiveInteger.nullable(), profileVersionId: positiveInteger.nullable(),
    externalSnapshotId: positiveInteger.nullable(), sourceIds: z.array(positiveInteger),
    details: z.object({ openQuestions: z.array(z.string()).optional(), examinedScopes: z.array(z.string()).optional() }).nullable(),
  }).optional(),
  externalEvidence: z.array(runExternalEvidenceSchema.extend({ snapshotKey: z.string() })),
  findings: z.array(findingSchema),
  evidence: z.array(runEventSchema).optional(),
  candidates: z.array(runCandidateSchema),
  assessments: z.array(runAssessmentSchema),
})

export type RunReport = z.infer<typeof runReportSchema>

export const investigationPlanSchema = z.object({
  engineReleaseId: positiveInteger.nullable(),
  profileVersionId: positiveInteger.nullable(),
  knowledgeConnectionId: positiveInteger.nullable(),
  tasks: z.array(z.object({
    kind: z.enum(['business_process', 'engine_viewpoint']),
    label: z.string(),
    domainId: z.string().optional(),
    domainName: z.string().optional(),
    processId: z.string().optional(),
  })),
})
export type InvestigationPlan = z.infer<typeof investigationPlanSchema>


export const investigationDashboardSchema = z.object({
  awaitingReview: z.number().int().nonnegative(),
  outstandingQuestions: z.number().int().nonnegative(),
  areas: z.array(z.object({
    domainId: z.string().nullable(), processId: z.string().nullable(),
    findings: z.number().int().positive(), awaitingReview: z.number().int().nonnegative(),
    runIds: z.array(positiveInteger),
  })),
})
export type InvestigationDashboard = z.infer<typeof investigationDashboardSchema>
