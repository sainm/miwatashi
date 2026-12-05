import { z } from 'zod'
import type { RunEvent } from '../../api/schemas'

const externalCitationSchema = z.object({
  externalEvidenceId: z.number().int().positive(),
  snapshotKey: z.string(),
  verifiedSourceId: z.string(),
  locator: z.string(),
})

export function evidenceLabel(event: RunEvent): string {
  if (event.source) return `${event.source.name} L${event.source.line} ／ 版 #${event.source.id}`
  const citation = externalCitationSchema.safeParse(event.payload)
  if (citation.success) {
    const { snapshotKey, verifiedSourceId, locator } = citation.data
    return `外部 ${verifiedSourceId} ／ ${locator} ／ ${snapshotKey}`
  }
  return `根拠 #${event.sequence}`
}
