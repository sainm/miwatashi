CREATE TABLE runs (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL,
    request_id TEXT NOT NULL,
    title TEXT NOT NULL,
    objective TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, request_id)
);

CREATE TABLE run_events (
    run_id BIGINT NOT NULL REFERENCES runs(id),
    sequence INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('run.created', 'run.note_added', 'run.evidence_added')),
    text TEXT,
    request_id TEXT,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    source_id BIGINT,
    source_line INTEGER,
    PRIMARY KEY (run_id, sequence),
    UNIQUE (run_id, request_id),
    CHECK (
        (kind = 'run.evidence_added' AND text IS NOT NULL AND source_id IS NOT NULL AND source_line IS NOT NULL AND source_line > 0)
        OR (kind <> 'run.evidence_added' AND source_id IS NULL AND source_line IS NULL)
    )
);
