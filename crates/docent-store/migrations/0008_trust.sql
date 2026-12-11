-- What the user has trusted (PLAN §5.6). No row means untrusted. `scope` is
-- 'repo' for **Trust repo and all future branches**, and every query names the
-- scope it means, so a narrower trust can't be read as trust in the repo.
CREATE TABLE trust (
    id            INTEGER PRIMARY KEY,
    repo_id       INTEGER NOT NULL REFERENCES repos (id),
    scope         TEXT NOT NULL CHECK (scope IN ('repo', 'branch', 'pr')),
    -- The forge's own ID for the repo. Another repo can take the name of one
    -- that was renamed or deleted, and must not take its trust.
    forge_repo_id TEXT NOT NULL,
    -- Milliseconds since 1970.
    granted_at    INTEGER NOT NULL
);

CREATE UNIQUE INDEX trust_repo ON trust (repo_id) WHERE scope = 'repo';
