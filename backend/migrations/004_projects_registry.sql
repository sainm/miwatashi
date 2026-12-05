CREATE TABLE subjects (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('user', 'service')),
    display_name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE projects (
    id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE project_members (
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    subject_id TEXT NOT NULL REFERENCES subjects (id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('reader', 'investigator', 'author', 'reviewer', 'admin')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, subject_id, role)
);
CREATE INDEX project_members_by_subject ON project_members (subject_id, project_id);

CREATE TABLE profiles (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    key TEXT NOT NULL,
    name TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, key),
    UNIQUE (id, project_id)
);

CREATE TABLE profile_versions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    profile_id BIGINT NOT NULL REFERENCES profiles (id) ON DELETE CASCADE,
    version_no INTEGER NOT NULL CHECK (version_no > 0),
    content_json JSONB NOT NULL CHECK (jsonb_typeof(content_json) = 'object'),
    content_hash TEXT NOT NULL,
    published_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (profile_id, version_no),
    UNIQUE (profile_id, id)
);

CREATE TABLE knowledge_connections (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('external_kb', 'snapshot_import')),
    ref_key TEXT NOT NULL,
    display_name TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('unverified', 'ready', 'failed')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, ref_key),
    UNIQUE (id, project_id)
);

CREATE TABLE project_settings (
    project_id TEXT PRIMARY KEY REFERENCES projects (id) ON DELETE CASCADE,
    engine_release_id BIGINT,
    profile_version_id BIGINT,
    knowledge_connection_id BIGINT,
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE engines (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    draft_json JSONB NOT NULL CHECK (jsonb_typeof(draft_json) = 'object'),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, name),
    UNIQUE (id, project_id)
);

CREATE TABLE engine_validations (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    engine_id BIGINT NOT NULL REFERENCES engines (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_hash TEXT NOT NULL,
    result TEXT NOT NULL CHECK (result IN ('passed', 'failed')),
    detail_json JSONB NOT NULL CHECK (jsonb_typeof(detail_json) = 'object'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (engine_id, revision, content_hash)
);

CREATE TABLE engine_releases (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    engine_id BIGINT NOT NULL REFERENCES engines (id) ON DELETE CASCADE,
    release_no INTEGER NOT NULL CHECK (release_no > 0),
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_hash TEXT NOT NULL,
    content_json JSONB NOT NULL CHECK (jsonb_typeof(content_json) = 'object'),
    budget_json JSONB NOT NULL CHECK (jsonb_typeof(budget_json) = 'object'),
    published_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (engine_id, release_no),
    UNIQUE (engine_id, id)
);

CREATE TABLE assets (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('skill', 'mcp', 'agent')),
    name TEXT NOT NULL,
    draft_json JSONB NOT NULL CHECK (jsonb_typeof(draft_json) = 'object'),
    revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, kind, name),
    UNIQUE (id, project_id)
);

CREATE TABLE asset_validations (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    asset_id BIGINT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_hash TEXT NOT NULL,
    result TEXT NOT NULL CHECK (result IN ('passed', 'failed')),
    detail_json JSONB NOT NULL CHECK (jsonb_typeof(detail_json) = 'object'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (asset_id, revision, content_hash)
);

CREATE TABLE asset_trials (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    asset_id BIGINT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_hash TEXT NOT NULL,
    runtime_profile TEXT NOT NULL,
    result TEXT NOT NULL CHECK (result IN ('passed', 'failed', 'blocked')),
    detail_json JSONB NOT NULL CHECK (jsonb_typeof(detail_json) = 'object'),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (asset_id, revision, content_hash, runtime_profile)
);

CREATE TABLE asset_releases (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    asset_id BIGINT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    release_no INTEGER NOT NULL CHECK (release_no > 0),
    revision INTEGER NOT NULL CHECK (revision > 0),
    content_hash TEXT NOT NULL,
    content_json JSONB NOT NULL CHECK (jsonb_typeof(content_json) = 'object'),
    published_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (asset_id, release_no),
    UNIQUE (asset_id, id)
);

CREATE TABLE asset_release_dependencies (
    release_id BIGINT NOT NULL REFERENCES asset_releases (id) ON DELETE CASCADE,
    depends_on_release_id BIGINT NOT NULL REFERENCES asset_releases (id) ON DELETE RESTRICT,
    PRIMARY KEY (release_id, depends_on_release_id),
    CHECK (release_id <> depends_on_release_id)
);

CREATE TABLE engine_release_assets (
    release_id BIGINT NOT NULL REFERENCES engine_releases (id) ON DELETE CASCADE,
    asset_version_id BIGINT NOT NULL REFERENCES asset_releases (id) ON DELETE RESTRICT,
    PRIMARY KEY (release_id, asset_version_id)
);

CREATE TABLE asset_suggestions (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    asset_id BIGINT NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    base_revision INTEGER NOT NULL CHECK (base_revision > 0),
    state TEXT NOT NULL CHECK (state IN ('queued', 'running', 'succeeded', 'failed')),
    proposal_json JSONB CHECK (proposal_json IS NULL OR jsonb_typeof(proposal_json) = 'object'),
    failure_code TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    CHECK ((state IN ('succeeded', 'failed')) = (finished_at IS NOT NULL)),
    CHECK ((state = 'succeeded') = (proposal_json IS NOT NULL)),
    CHECK ((state = 'failed') = (failure_code IS NOT NULL))
);

CREATE TABLE request_journal (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    subject_id TEXT NOT NULL REFERENCES subjects (id) ON DELETE CASCADE,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    operation TEXT NOT NULL,
    request_id TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    resource_id BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (subject_id, project_id, operation, request_id)
);

ALTER TABLE project_settings
    ADD CONSTRAINT project_settings_engine_release_fkey
    FOREIGN KEY (engine_release_id) REFERENCES engine_releases (id) ON DELETE RESTRICT;
ALTER TABLE project_settings
    ADD CONSTRAINT project_settings_profile_version_fkey
    FOREIGN KEY (profile_version_id) REFERENCES profile_versions (id) ON DELETE RESTRICT;
ALTER TABLE project_settings
    ADD CONSTRAINT project_settings_knowledge_connection_fkey
    FOREIGN KEY (knowledge_connection_id) REFERENCES knowledge_connections (id) ON DELETE RESTRICT;

INSERT INTO subjects (id, kind, display_name)
VALUES ('local-user', 'user', 'ローカル利用者')
ON CONFLICT (id) DO NOTHING;

INSERT INTO projects (id, display_name)
SELECT DISTINCT project_id, project_id FROM runs
ON CONFLICT (id) DO NOTHING;

INSERT INTO projects (id, display_name)
SELECT DISTINCT project_id, project_id FROM local_sources
ON CONFLICT (id) DO NOTHING;

INSERT INTO project_members (project_id, subject_id, role)
SELECT p.id, 'local-user', 'admin'
FROM projects p
WHERE NOT EXISTS (SELECT 1 FROM project_members m WHERE m.project_id = p.id)
ON CONFLICT (project_id, subject_id, role) DO NOTHING;

ALTER TABLE runs
    ADD CONSTRAINT runs_project_fkey
    FOREIGN KEY (project_id) REFERENCES projects (id) ON DELETE RESTRICT;
ALTER TABLE local_sources
    ADD CONSTRAINT local_sources_project_fkey
    FOREIGN KEY (project_id) REFERENCES projects (id) ON DELETE RESTRICT;
