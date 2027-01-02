-- Moves to Waiting on author are undone in Open reviews (PLAN §5.4), which
-- only has PRs opened in Docent, so a move on any other could never be undone.
DELETE FROM waiting_on_author
WHERE NOT EXISTS (
    SELECT 1 FROM worktrees
    WHERE worktrees.repo_id = waiting_on_author.repo_id
        AND worktrees.number = waiting_on_author.number
        AND worktrees.last_opened > 0
);
