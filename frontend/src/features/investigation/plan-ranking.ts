import { executionEventPayloadSchema, type Execution, type RunEvent } from '../../api/schemas'

export function readPlanRanking(event: RunEvent) {
  if (event.kind !== 'execution.progress') return null
  const payload = executionEventPayloadSchema.safeParse(event.payload)
  if (!payload.success || !payload.data.message) return null
  const { executionId, stage, message, taskOrder, proposedChecks } = payload.data
  if (stage !== 'plan_rank_started' && stage !== 'plan_rank_applied' && stage !== 'plan_rank_fallback' && stage !== 'plan_rank_skipped') return null
  if ((stage === 'plan_rank_applied' || stage === 'plan_rank_fallback') && !taskOrder) return null
  return { executionId, stage, message, taskOrder, proposedChecks } as const
}

export function planRankFor(execution?: Execution, events?: RunEvent[]) {
  if (!execution || !events) return null
  let latest = null
  let sequence = 0
  for (const event of events) {
    if (event.sequence <= sequence) continue
    const value = readPlanRanking(event)
    if (value?.executionId !== execution.id) continue
    latest = value
    sequence = event.sequence
  }
  return latest
}

export function readUnresolved(event: RunEvent) {
  if (event.kind !== 'execution.finished') return null
  const { data } = executionEventPayloadSchema.safeParse(event.payload)
  return data?.status === 'succeeded' && data.openQuestions?.length
    ? { executionId: data.executionId, questions: data.openQuestions } : null
}

export function unresolvedFor(execution?: Execution, events?: RunEvent[]) {
  if (!execution || !events || execution.status !== 'succeeded') return []
  for (const event of events) {
    const item = readUnresolved(event)
    if (item?.executionId === execution.id) return item.questions
  }
  return []
}
