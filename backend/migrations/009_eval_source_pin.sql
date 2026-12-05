-- Older evaluations did not record a transactional input snapshot.
ALTER TABLE eval_runs ADD COLUMN source_mode TEXT NOT NULL DEFAULT 'legacy_unpinned'
    CHECK (source_mode IN ('legacy_unpinned', 'agent_only', 'local_sources'));

CREATE TABLE eval_run_sources (
    eval_run_id BIGINT NOT NULL REFERENCES eval_runs (id) ON DELETE CASCADE,
    source_id BIGINT NOT NULL REFERENCES local_sources (id) ON DELETE RESTRICT,
    PRIMARY KEY (eval_run_id, source_id)
);
