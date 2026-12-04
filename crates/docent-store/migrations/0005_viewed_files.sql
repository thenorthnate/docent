-- The local Viewed checkbox (PLAN §5.4). A PR is its repo and number, as in
-- `worktrees`. A file counts as viewed only while `blob_id` is still its
-- head-side blob; it is NULL for a file the PR deletes.
CREATE TABLE viewed_files (
    repo_id   INTEGER NOT NULL REFERENCES repos (id),
    number    INTEGER NOT NULL,
    path      TEXT NOT NULL,
    blob_id   TEXT,
    -- Milliseconds since 1970.
    viewed_at INTEGER NOT NULL,
    PRIMARY KEY (repo_id, number, path)
);
