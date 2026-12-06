import { z } from 'zod'
import type { RunEvent } from '../../api/schemas'

const externalCitationSchema = z.object({
  externalEvidenceId: z.number().int().positive(),
  snapshotId: z.number().int().positive().optional(),
  snapshotKey: z.string(),
  verifiedSourceId: z.string(),
  locator: z.string(),
  contentHash: z.string().optional(),
})

export function savedExternalCitation(event: RunEvent) {
  return externalCitationSchema.safeParse(event.payload).data
}

export function evidenceLabel(event: RunEvent): string {
  if (event.source) return `${event.source.name} L${event.source.line} ／ 版 #${event.source.id}`
  const citation = savedExternalCitation(event)
  if (citation) {
    const { snapshotKey, verifiedSourceId, locator } = citation
    return `外部 ${verifiedSourceId} ／ ${locator} ／ ${snapshotKey}`
  }
  return `根拠 #${event.sequence}`
}
