-- Which agent profile each account uses (PLAN §4). No row means none: there
-- is no global fallback. Its own table, so connecting an account never
-- touches it. Deleting a profile clears its assignments here and in `repos`,
-- so a new profile that gets the same id doesn't inherit them.
CREATE TABLE account_profiles (
    account_id INTEGER PRIMARY KEY REFERENCES accounts (id),
    profile_id INTEGER NOT NULL REFERENCES agent_profiles (id) ON DELETE CASCADE
);

-- A repo's own profile, instead of its account's. The column was there from
-- the start but never written, and SQLite can't add a foreign key to it.
ALTER TABLE repos DROP COLUMN profile_id;
ALTER TABLE repos ADD COLUMN profile_id INTEGER REFERENCES agent_profiles (id) ON DELETE SET NULL;
