CREATE TABLE local_sources (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL,
    name TEXT NOT NULL,
    content TEXT NOT NULL,
    imported_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX local_sources_latest ON local_sources (project_id, name, id DESC);

ALTER TABLE run_events
    ADD CONSTRAINT run_events_source_id_fkey FOREIGN KEY (source_id) REFERENCES local_sources(id);

CREATE UNIQUE INDEX run_evidence_location ON run_events (run_id, source_id, source_line) WHERE source_id IS NOT NULL;
