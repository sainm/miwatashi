ALTER TABLE run_external_evidence ADD CONSTRAINT run_external_evidence_run_id_id_key UNIQUE (run_id, id);

CREATE TABLE execution_external_evidence (
    run_id BIGINT NOT NULL,
    execution_id BIGINT NOT NULL,
    evidence_id BIGINT NOT NULL,
    PRIMARY KEY (execution_id, evidence_id),
    FOREIGN KEY (run_id, execution_id) REFERENCES run_executions (run_id, id) ON DELETE CASCADE,
    FOREIGN KEY (run_id, evidence_id) REFERENCES run_external_evidence (run_id, id)
);

-- An external evidence event uses a different namespace from local file/line citations.
ALTER TABLE run_events ADD COLUMN external_evidence_id BIGINT GENERATED ALWAYS AS (
    CASE WHEN kind = 'run.evidence_added' AND source_id IS NULL
        THEN (payload_json->>'externalEvidenceId')::bigint END
) STORED;
ALTER TABLE run_events ADD FOREIGN KEY (run_id, external_evidence_id)
    REFERENCES run_external_evidence (run_id, id);
CREATE UNIQUE INDEX run_events_external_evidence_unique ON run_events (run_id, external_evidence_id)
    WHERE external_evidence_id IS NOT NULL;
ALTER TABLE run_events DROP CONSTRAINT run_events_source_check;
ALTER TABLE run_events ADD CONSTRAINT run_events_source_check CHECK (
    (kind = 'run.evidence_added' AND text IS NOT NULL AND (
        (source_id IS NOT NULL AND source_line IS NOT NULL AND source_line > 0 AND external_evidence_id IS NULL)
        OR (source_id IS NULL AND source_line IS NULL AND external_evidence_id IS NOT NULL)
    ))
    OR (kind <> 'run.evidence_added' AND source_id IS NULL AND source_line IS NULL)
);
ALTER TABLE run_events DROP CONSTRAINT run_events_payload_check;
ALTER TABLE run_events ADD CONSTRAINT run_events_payload_check CHECK (
    (kind IN ('run.created', 'run.note_added') AND payload_json IS NULL)
    OR (kind = 'run.evidence_added' AND (
        (source_id IS NOT NULL AND payload_json IS NULL)
        OR (external_evidence_id IS NOT NULL AND jsonb_typeof(payload_json) = 'object')
    ))
    OR (kind NOT IN ('run.created', 'run.note_added', 'run.evidence_added')
        AND payload_json IS NOT NULL AND jsonb_typeof(payload_json) = 'object' AND text IS NULL)
);
