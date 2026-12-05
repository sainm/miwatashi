ALTER TABLE run_events DROP CONSTRAINT run_events_kind_check;
ALTER TABLE run_events DROP CONSTRAINT run_events_check;
ALTER TABLE run_events ADD COLUMN payload_json JSONB;
ALTER TABLE run_events ADD CONSTRAINT run_events_kind_check CHECK (kind IN (
    'run.created', 'run.note_added', 'run.evidence_added',
    'execution.queued', 'execution.started', 'execution.progress',
    'execution.cancel_requested', 'execution.finished',
    'finding.proposed', 'finding.updated', 'finding.confirmed'
));
ALTER TABLE run_events ADD CONSTRAINT run_events_source_check CHECK (
    (kind = 'run.evidence_added' AND text IS NOT NULL
      AND source_id IS NOT NULL AND source_line IS NOT NULL AND source_line > 0)
    OR (kind <> 'run.evidence_added' AND source_id IS NULL AND source_line IS NULL)
);
ALTER TABLE run_events ADD CONSTRAINT run_events_payload_check CHECK (
    (kind IN ('run.created', 'run.note_added', 'run.evidence_added') AND payload_json IS NULL)
    OR (kind NOT IN ('run.created', 'run.note_added', 'run.evidence_added')
        AND payload_json IS NOT NULL AND jsonb_typeof(payload_json) = 'object' AND text IS NULL)
);

CREATE TABLE run_executions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id BIGINT NOT NULL REFERENCES runs(id),
    request_id TEXT NOT NULL,
    request_spec_json JSONB NOT NULL CHECK (jsonb_typeof(request_spec_json) = 'object'),
    status TEXT NOT NULL CHECK (status IN (
        'queued', 'running', 'cancel_requested', 'succeeded', 'failed', 'cancelled'
    )),
    mode TEXT NOT NULL CHECK (mode IN ('fixture', 'connected')),
    adapter TEXT NOT NULL,
    adapter_version TEXT NOT NULL,
    result_kind TEXT CHECK (result_kind IN (
        'findings_proposed', 'source_unavailable', 'no_match', 'insufficient_evidence'
    )),
    failure_code TEXT,
    queued_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at TIMESTAMPTZ,
    cancel_requested_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    UNIQUE (run_id, request_id),
    UNIQUE (run_id, id),
    CHECK ((status = 'succeeded') = (result_kind IS NOT NULL)),
    CHECK ((status = 'failed') = (failure_code IS NOT NULL)),
    CHECK ((status IN ('succeeded', 'failed', 'cancelled')) = (finished_at IS NOT NULL))
);

CREATE UNIQUE INDEX one_active_execution ON run_executions (run_id)
    WHERE status IN ('queued', 'running', 'cancel_requested');
CREATE INDEX executions_by_queue ON run_executions (status, queued_at, id);

CREATE TABLE execution_sources (
    execution_id BIGINT NOT NULL REFERENCES run_executions(id),
    source_id BIGINT NOT NULL REFERENCES local_sources(id),
    PRIMARY KEY (execution_id, source_id)
);

CREATE TABLE run_findings (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id BIGINT NOT NULL,
    execution_id BIGINT NOT NULL,
    target_json JSONB NOT NULL CHECK (jsonb_typeof(target_json) = 'object'),
    impact_state TEXT NOT NULL CHECK (impact_state IN ('impact', 'no_impact', 'unknown', 'not_examined')),
    rationale TEXT NOT NULL,
    open_questions_json JSONB NOT NULL CHECK (jsonb_typeof(open_questions_json) = 'array'),
    review_state TEXT NOT NULL DEFAULT 'draft' CHECK (review_state IN ('draft', 'confirmed')),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    confirmed_at TIMESTAMPTZ,
    confirm_request_id TEXT,
    FOREIGN KEY (run_id, execution_id) REFERENCES run_executions (run_id, id),
    UNIQUE (run_id, id),
    CHECK ((review_state = 'confirmed') = (confirmed_at IS NOT NULL)),
    CHECK ((review_state = 'confirmed') = (confirm_request_id IS NOT NULL))
);
CREATE INDEX findings_by_execution ON run_findings (run_id, execution_id, id);

CREATE TABLE finding_evidence (
    run_id BIGINT NOT NULL,
    finding_id BIGINT NOT NULL,
    evidence_sequence INTEGER NOT NULL,
    PRIMARY KEY (finding_id, evidence_sequence),
    FOREIGN KEY (run_id, finding_id) REFERENCES run_findings (run_id, id),
    FOREIGN KEY (run_id, evidence_sequence) REFERENCES run_events (run_id, sequence)
);
