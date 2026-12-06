-- Existing investigations keep their evidence; citations do not identify a
-- design-diff upload reliably enough to infer an execution input.
ALTER TABLE local_sources
    ADD CONSTRAINT local_sources_project_id_id_key UNIQUE (project_id, id);

ALTER TABLE runs
    ADD COLUMN design_diff_source_id BIGINT,
    ADD CONSTRAINT runs_design_diff_source_fkey
        FOREIGN KEY (project_id, design_diff_source_id)
        REFERENCES local_sources (project_id, id) ON DELETE RESTRICT;
