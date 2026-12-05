import type { Impact, Source } from './model'

export type BusinessProcess = { id: string; name: string; stage: string; actor: string; sourceIds: string[]; expected: string }
export type BusinessDomain = { id: string; projectId: string; name: string; summary: string; processes: BusinessProcess[] }
export type ProcessAssessment = { domainId: string; processId: string; impact: Impact; statement: string; unknown: string; evidenceIds: string[] }

export function processSources(domain: BusinessDomain, sources: Source[]) {
  const ids = new Set(domain.processes.flatMap(item => item.sourceIds))
  return sources.filter(item => ids.has(item.id))
}
