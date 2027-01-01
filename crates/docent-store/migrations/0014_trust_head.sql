-- **Trust this branch only** and **Trust this PR** (PLAN §5.6), each tied to
-- the commit that was checked out when the user trusted it. One row per branch
-- or PR: trusting it at a newer commit replaces the older one.
ALTER TABLE trust ADD COLUMN branch TEXT CHECK ((scope = 'branch') = (branch IS NOT NULL));
ALTER TABLE trust ADD COLUMN number INTEGER CHECK ((scope = 'pr') = (number IS NOT NULL));
-- NULL for a repo, whose trust covers every commit.
ALTER TABLE trust ADD COLUMN head_sha TEXT CHECK ((scope = 'repo') = (head_sha IS NULL));

CREATE UNIQUE INDEX trust_branch ON trust (repo_id, branch) WHERE scope = 'branch';
CREATE UNIQUE INDEX trust_pr ON trust (repo_id, number) WHERE scope = 'pr';
