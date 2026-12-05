import { executionEventPayloadSchema, type Execution, type RunEvent } from '../../api/schemas'

export function readSupplementEvent(event: RunEvent) {
  if (event.kind !== 'execution.progress') return null
  const payload = executionEventPayloadSchema.safeParse(event.payload)
  if (!payload.success || !payload.data.message) return null
  const { executionId, stage, message } = payload.data
  switch (stage) {
    case 'replan':
    case 'replan_adopted':
    case 'replan_retained_insufficient':
    case 'replan_retained_invalid':
    case 'replan_retained_incomplete':
      return { executionId, stage, message }
    default:
      return null
  }
}

export function supplementFor(execution?: Execution, events?: RunEvent[]) {
  if (!execution || !events) return null
  let started: RunEvent | undefined
  let outcome: RunEvent | undefined
  for (const event of events) {
    const item = readSupplementEvent(event)
    if (!item || item.executionId !== execution.id) continue
    if (item.stage === 'replan') {
      if (!started || event.sequence > started.sequence) started = event
    } else if (!outcome || event.sequence > outcome.sequence) {
      outcome = event
    }
  }
  if (!started) return null
  return { started, outcome: outcome && outcome.sequence > started.sequence ? outcome : undefined }
}
