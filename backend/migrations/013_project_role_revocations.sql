-- Keep actor, target and the exact removed role even after membership disappears.
CREATE TABLE project_role_revocations (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects (id) ON DELETE CASCADE,
    revoked_by TEXT NOT NULL REFERENCES subjects (id),
    subject_id TEXT NOT NULL REFERENCES subjects (id),
    role TEXT NOT NULL CHECK (role IN ('reader', 'investigator', 'author', 'reviewer', 'admin')),
    request_id TEXT NOT NULL,
    revoked_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (project_id, revoked_by, request_id)
);
