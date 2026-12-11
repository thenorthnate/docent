-- The merge base the PR's diff was read from, whose files are the old side.
-- NULL for a comment saved before this was recorded.
ALTER TABLE pending_comments ADD COLUMN merge_base_sha TEXT;
