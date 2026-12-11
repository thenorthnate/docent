-- How to launch each ACP agent (PLAN §4). The environment is stored as
-- typed, unencrypted, so Settings tells the user to keep secrets out of it.
CREATE TABLE agent_profiles (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL UNIQUE COLLATE NOCASE,
    command   TEXT NOT NULL,
    -- A JSON array of strings.
    args_json TEXT NOT NULL,
    -- A JSON array of `{"name", "value"}`, in the order typed.
    env_json  TEXT NOT NULL
);
