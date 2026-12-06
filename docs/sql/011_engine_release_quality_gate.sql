-- Existing releases remain published; new staged candidates cannot run investigations.
ALTER TABLE engine_releases
    ADD COLUMN stage_pending BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN quality_gate_json JSONB,
    ADD CONSTRAINT engine_release_quality_gate_check
        CHECK (quality_gate_json IS NULL OR (NOT stage_pending AND jsonb_typeof(quality_gate_json) = 'object'));

-- A first gated release can run its cases without a previous release.
-- The API still rejects same-release comparisons for releases outside the gate lifecycle.
ALTER TABLE eval_runs DROP CONSTRAINT eval_runs_check;
