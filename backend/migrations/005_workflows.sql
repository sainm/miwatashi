ALTER TABLE run_events DROP CONSTRAINT run_events_kind_check;
ALTER TABLE run_events ADD CONSTRAINT run_events_kind_check CHECK (kind IN (
    'run.created', 'run.note_added', 'run.evidence_added',
    'execution.queued', 'execution.started', 'execution.progress',
    'execution.cancel_requested', 'execution.finished',
    'finding.proposed', 'finding.updated', 'finding.confirmed',
    'run.context_registered', 'run.candidate_updated', 'run.assessment_updated',
    'run.report_generated', 'run.archived', 'run.review_submitted', 'run.review_decided'
));

ALTER TABLE run_executions
    ADD COLUMN engine_release_id BIGINT REFERENCES engine_releases (id) ON DELETE RESTRICT,
    ADD COLUMN profile_version_id BIGINT REFERENCES profile_versions (id) ON DELETE RESTRICT,
    ADD CONSTRAINT run_executions_product_mode_check
        CHECK ((mode = 'connected') = (engine_release_id IS NOT NULL));

CREATE TABLE run_contexts (
    run_id BIGINT PRIMARY KEY REFERENCES runs (id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE RESTRICT,
    engine_release_id BIGINT REFERENCES engine_releases (id) ON DELETE RESTRICT,
    profile_version_id BIGINT REFERENCES profile_versions (id) ON DELETE RESTRICT,
    knowledge_connection_id BIGINT REFERENCES knowledge_connections (id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE run_candidates (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id BIGINT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('business_process', 'business_rule', 'technical_asset')),
    target_json JSONB NOT NULL CHECK (jsonb_typeof(target_json) = 'object'),
    impact_state TEXT NOT NULL CHECK (impact_state IN ('impact', 'no_impact', 'unknown', 'not_examined')),
    rationale TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (run_id, id)
);

CREATE TABLE run_process_assessments (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id BIGINT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    candidate_id BIGINT,
    process_key TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('unknown', 'not_examined', 'impact', 'no_impact')),
    note TEXT NOT NULL DEFAULT '',
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (run_id, process_key),
    FOREIGN KEY (run_id, candidate_id) REFERENCES run_candidates (run_id, id)
);

CREATE TABLE threads (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (id, project_id)
);

CREATE TABLE messages (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    thread_id BIGINT NOT NULL REFERENCES threads (id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('user', 'assistant', 'system')),
    mode TEXT NOT NULL CHECK (mode IN ('question', 'investigation')),
    text TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'completed' CHECK (status IN ('queued', 'running', 'completed', 'failed')),
    request_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (thread_id, request_id)
);
CREATE INDEX messages_by_thread ON messages (thread_id, id);

CREATE TABLE message_runs (
    message_id BIGINT NOT NULL REFERENCES messages (id) ON DELETE CASCADE,
    run_id BIGINT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    PRIMARY KEY (message_id, run_id)
);

CREATE TABLE knowledge_snapshots (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    connection_id BIGINT NOT NULL REFERENCES knowledge_connections (id) ON DELETE CASCADE,
    snapshot_key TEXT NOT NULL,
    captured_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (connection_id, snapshot_key)
);

CREATE TABLE run_external_evidence (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id BIGINT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    snapshot_id BIGINT NOT NULL REFERENCES knowledge_snapshots (id) ON DELETE RESTRICT,
    locator TEXT NOT NULL,
    excerpt TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (run_id, snapshot_id, locator)
);

CREATE TABLE knowledge_submissions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    run_id BIGINT REFERENCES runs (id) ON DELETE SET NULL,
    state TEXT NOT NULL CHECK (state IN ('submitted', 'approved', 'returned')),
    reason TEXT NOT NULL,
    decision_comment TEXT,
    decided_by TEXT REFERENCES subjects (id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    decided_at TIMESTAMPTZ,
    CHECK ((state = 'submitted') = (decided_at IS NULL)),
    CHECK ((state = 'submitted') = (decided_by IS NULL))
);
CREATE INDEX knowledge_submissions_pending
    ON knowledge_submissions (project_id, created_at, id)
    WHERE state = 'submitted';

CREATE TABLE run_archives (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id BIGINT NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision > 0),
    report_json JSONB NOT NULL CHECK (jsonb_typeof(report_json) = 'object'),
    content_hash TEXT NOT NULL,
    archived_by TEXT NOT NULL REFERENCES subjects (id) ON DELETE RESTRICT,
    archived_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (run_id, id)
);

CREATE TABLE run_review_submissions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    run_id BIGINT NOT NULL,
    archive_id BIGINT NOT NULL,
    request_id TEXT NOT NULL,
    reason TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('submitted', 'approved', 'returned')),
    submitted_by TEXT NOT NULL REFERENCES subjects (id) ON DELETE RESTRICT,
    reviewer_id TEXT REFERENCES subjects (id) ON DELETE RESTRICT,
    decision_comment TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    decided_at TIMESTAMPTZ,
    FOREIGN KEY (run_id, archive_id) REFERENCES run_archives (run_id, id),
    UNIQUE (run_id, request_id),
    CHECK ((state = 'submitted') = (decided_at IS NULL)),
    CHECK ((state = 'submitted') = (reviewer_id IS NULL))
);
CREATE UNIQUE INDEX one_open_review_per_archive
    ON run_review_submissions (archive_id)
    WHERE state IN ('submitted', 'approved');

CREATE TABLE market_packages (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    category TEXT NOT NULL,
    semver TEXT NOT NULL,
    draft_json JSONB NOT NULL CHECK (jsonb_typeof(draft_json) = 'object'),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, name, semver),
    UNIQUE (id, project_id)
);

CREATE TABLE market_submissions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    package_id BIGINT NOT NULL REFERENCES market_packages (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_hash TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('submitted', 'approved', 'returned')),
    submitted_by TEXT NOT NULL REFERENCES subjects (id) ON DELETE RESTRICT,
    reviewer_id TEXT REFERENCES subjects (id) ON DELETE RESTRICT,
    comment TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    decided_at TIMESTAMPTZ,
    UNIQUE (package_id, revision, content_hash),
    CHECK ((state = 'submitted') = (decided_at IS NULL)),
    CHECK ((state = 'submitted') = (reviewer_id IS NULL))
);
CREATE UNIQUE INDEX one_open_market_submission
    ON market_submissions (package_id)
    WHERE state IN ('submitted', 'approved');

CREATE TABLE market_releases (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    package_id BIGINT NOT NULL REFERENCES market_packages (id) ON DELETE CASCADE,
    submission_id BIGINT NOT NULL REFERENCES market_submissions (id) ON DELETE RESTRICT,
    release_no INTEGER NOT NULL CHECK (release_no > 0),
    content_hash TEXT NOT NULL,
    content_json JSONB NOT NULL CHECK (jsonb_typeof(content_json) = 'object'),
    published_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (package_id, release_no),
    UNIQUE (package_id, id)
);

CREATE TABLE market_release_assets (
    market_release_id BIGINT NOT NULL REFERENCES market_releases (id) ON DELETE CASCADE,
    asset_version_id BIGINT NOT NULL REFERENCES asset_releases (id) ON DELETE RESTRICT,
    PRIMARY KEY (market_release_id, asset_version_id)
);

CREATE TABLE plugin_grants (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    market_release_id BIGINT NOT NULL REFERENCES market_releases (id) ON DELETE RESTRICT,
    state TEXT NOT NULL CHECK (state IN ('enabled', 'disabled', 'revoked')),
    consent_json JSONB NOT NULL CHECK (jsonb_typeof(consent_json) = 'object'),
    granted_by TEXT NOT NULL REFERENCES subjects (id) ON DELETE RESTRICT,
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, market_release_id),
    UNIQUE (id, project_id)
);

CREATE TABLE plugin_grant_events (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    grant_id BIGINT NOT NULL REFERENCES plugin_grants (id) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK (state IN ('enabled', 'disabled', 'revoked')),
    actor_id TEXT NOT NULL REFERENCES subjects (id) ON DELETE RESTRICT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE engine_release_market_assets (
    release_id BIGINT NOT NULL REFERENCES engine_releases (id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    grant_id BIGINT NOT NULL,
    market_release_id BIGINT NOT NULL,
    asset_version_id BIGINT NOT NULL,
    PRIMARY KEY (release_id, market_release_id, asset_version_id),
    FOREIGN KEY (grant_id, project_id) REFERENCES plugin_grants (id, project_id) ON DELETE RESTRICT,
    FOREIGN KEY (market_release_id) REFERENCES market_releases (id) ON DELETE RESTRICT,
    FOREIGN KEY (asset_version_id) REFERENCES asset_releases (id) ON DELETE RESTRICT
);

CREATE TABLE eval_cases (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, key),
    UNIQUE (id, project_id)
);

CREATE TABLE eval_case_versions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    case_id BIGINT NOT NULL REFERENCES eval_cases (id) ON DELETE CASCADE,
    version_no INTEGER NOT NULL CHECK (version_no > 0),
    objective TEXT NOT NULL,
    expected_json JSONB NOT NULL CHECK (jsonb_typeof(expected_json) = 'object'),
    content_hash TEXT NOT NULL,
    published_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (case_id, version_no)
);

CREATE TABLE eval_runs (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    baseline_release_id BIGINT NOT NULL REFERENCES engine_releases (id) ON DELETE RESTRICT,
    comparison_release_id BIGINT NOT NULL REFERENCES engine_releases (id) ON DELETE RESTRICT,
    runtime_profile TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued', 'running', 'succeeded', 'failed')),
    failure_code TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    CHECK (baseline_release_id <> comparison_release_id),
    CHECK ((state IN ('succeeded', 'failed')) = (finished_at IS NOT NULL)),
    CHECK ((state = 'failed') = (failure_code IS NOT NULL))
);

CREATE TABLE eval_run_cases (
    eval_run_id BIGINT NOT NULL REFERENCES eval_runs (id) ON DELETE CASCADE,
    case_version_id BIGINT NOT NULL REFERENCES eval_case_versions (id) ON DELETE RESTRICT,
    side TEXT NOT NULL CHECK (side IN ('baseline', 'comparison')),
    PRIMARY KEY (eval_run_id, case_version_id, side)
);

CREATE TABLE eval_results (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    eval_run_id BIGINT NOT NULL REFERENCES eval_runs (id) ON DELETE CASCADE,
    case_version_id BIGINT NOT NULL REFERENCES eval_case_versions (id) ON DELETE RESTRICT,
    side TEXT NOT NULL CHECK (side IN ('baseline', 'comparison')),
    status TEXT NOT NULL CHECK (status IN ('passed', 'failed', 'error', 'not_evaluated')),
    detail_json JSONB NOT NULL CHECK (jsonb_typeof(detail_json) = 'object'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (eval_run_id, case_version_id, side),
    FOREIGN KEY (eval_run_id, case_version_id, side)
        REFERENCES eval_run_cases (eval_run_id, case_version_id, side)
);

CREATE TABLE user_preferences (
    subject_id TEXT PRIMARY KEY REFERENCES subjects (id) ON DELETE CASCADE,
    density TEXT NOT NULL DEFAULT 'comfortable' CHECK (density IN ('comfortable', 'compact')),
    language TEXT NOT NULL DEFAULT 'ja' CHECK (language ~ '^[a-z]{2}(-[A-Za-z0-9]{2,8})*$'),
    display_name TEXT,
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
