import { executionEventPayloadSchema, type Execution, type RunEvent } from '../../api/schemas'

export function readPlanRanking(event: RunEvent) {
  if (event.kind !== 'execution.progress') return null
  const payload = executionEventPayloadSchema.safeParse(event.payload)
  if (!payload.success || !payload.data.message) return null
  const { executionId, stage, message, taskOrder } = payload.data
  if (stage !== 'plan_rank_started' && stage !== 'plan_rank_applied' && stage !== 'plan_rank_fallback' && stage !== 'plan_rank_skipped') return null
  if ((stage === 'plan_rank_applied' || stage === 'plan_rank_fallback') && !taskOrder?.length) return null
  return { executionId, stage, message, taskOrder } as const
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
