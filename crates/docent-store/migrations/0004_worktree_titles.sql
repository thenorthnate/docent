-- The PR's title as the forge last gave it, for the Review drawer's Open
-- reviews. NULL for worktrees recorded before titles were kept, and until
-- the forge has been asked.
ALTER TABLE worktrees ADD COLUMN title TEXT;
