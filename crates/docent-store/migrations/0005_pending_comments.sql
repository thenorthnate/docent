-- Comments for a PR's pending review, kept here until it is submitted.
CREATE TABLE pending_comments (
    id         INTEGER PRIMARY KEY,
    repo_id    INTEGER NOT NULL REFERENCES repos (id),
    number     INTEGER NOT NULL,
    path       TEXT NOT NULL,
    -- All three NULL for a file comment. `line` is the last line, and
    -- `line_start` the first when there is more than one.
    side       TEXT CHECK (side IN ('LEFT', 'RIGHT')),
    line       INTEGER CHECK (line >= 1),
    line_start INTEGER CHECK (line_start >= 1 AND line_start < line),
    body_md    TEXT NOT NULL,
    -- The PR head the lines were read at.
    head_sha   TEXT NOT NULL,
    -- Its lines changed at a later head.
    stale      INTEGER NOT NULL DEFAULT 0 CHECK (stale IN (0, 1)),
    -- NULL is General; a review lens from M4.
    kind       TEXT,
    CHECK ((side IS NULL) = (line IS NULL)),
    CHECK (line IS NOT NULL OR line_start IS NULL)
);

CREATE INDEX pending_comments_pr ON pending_comments (repo_id, number);
