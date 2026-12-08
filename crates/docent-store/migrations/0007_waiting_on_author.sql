-- Manual "Waiting on author" moves (PLAN §5.2), local only. A PR is its repo
-- and number, as in `worktrees`. `moved_at` is RFC 3339 in UTC to the
-- second, the forge's own format, so the two compare as text.
CREATE TABLE waiting_on_author (
    repo_id  INTEGER NOT NULL REFERENCES repos (id),
    number   INTEGER NOT NULL,
    moved_at TEXT NOT NULL,
    head_sha TEXT NOT NULL,
    PRIMARY KEY (repo_id, number)
);
