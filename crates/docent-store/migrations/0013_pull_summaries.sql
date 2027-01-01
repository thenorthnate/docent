-- Each PR's latest finished summary (PLAN §5.5). It is shown only while the
-- PR's changes, the repo's profile and the lens's prompt are all still the
-- ones it was written from.
CREATE TABLE pull_summaries (
    repo_id        INTEGER NOT NULL REFERENCES repos (id),
    number         INTEGER NOT NULL,
    -- Not the base branch's tip: that moves without changing the PR.
    merge_base_sha TEXT NOT NULL,
    head_sha       TEXT NOT NULL,
    profile_id     INTEGER NOT NULL REFERENCES agent_profiles (id) ON DELETE CASCADE,
    -- The lens's instructions, whole, as in explain_answers.
    prompt         TEXT NOT NULL,
    summary_md     TEXT NOT NULL,
    PRIMARY KEY (repo_id, number)
);

CREATE INDEX pull_summaries_profile ON pull_summaries (profile_id);
