-- NULL is a legacy/manual quote, not provenance verified against an adapter.
ALTER TABLE run_external_evidence ADD COLUMN verified_source_id TEXT;
