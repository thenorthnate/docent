-- Finished Explain answers (PLAN §5.5), so none is asked for twice. One is
-- shown only while the PR's commits, the repo's profile and the lens's prompt
-- are all still the ones it was asked with.
CREATE TABLE explain_answers (
    id         INTEGER PRIMARY KEY,
    repo_id    INTEGER NOT NULL REFERENCES repos (id),
    number     INTEGER NOT NULL,
    base_sha   TEXT NOT NULL,
    head_sha   TEXT NOT NULL,
    profile_id INTEGER NOT NULL REFERENCES agent_profiles (id) ON DELETE CASCADE,
    -- The lens's instructions, whole: they are short, and need no hash.
    prompt     TEXT NOT NULL,
    path       TEXT NOT NULL,
    old_start  INTEGER NOT NULL,
    old_lines  INTEGER NOT NULL,
    new_start  INTEGER NOT NULL,
    new_lines  INTEGER NOT NULL,
    -- The line asked about. Both NULL for the whole hunk.
    side       TEXT CHECK (side IN ('LEFT', 'RIGHT')),
    line       INTEGER CHECK (line >= 1),
    -- Empty when the hunk was just to be explained.
    question   TEXT NOT NULL,
    answer_md  TEXT NOT NULL,
    CHECK ((side IS NULL) = (line IS NULL))
);

CREATE INDEX explain_answers_pr ON explain_answers (repo_id, number);
CREATE INDEX explain_answers_profile ON explain_answers (profile_id);
