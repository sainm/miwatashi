-- Existing releases and pending candidates remain readable. Legacy pending
-- candidates do not have an approved policy; stage a new candidate to evaluate.
ALTER TABLE engine_releases
    ADD COLUMN quality_policy_json JSONB
    CHECK (quality_policy_json IS NULL OR jsonb_typeof(quality_policy_json) = 'object');

-- Runtime attestation metadata is private and not part of the Evals API.
ALTER TABLE eval_results
    ADD COLUMN runtime_fingerprint TEXT;
