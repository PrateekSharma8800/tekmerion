-- Links for a forgotten password. A link works once, and for one hour.
CREATE TABLE resets (
    secret  TEXT PRIMARY KEY,              -- SHA-256 of what is in the link
    user_id TEXT NOT NULL REFERENCES users (id),
    made_at INTEGER NOT NULL               -- Unix time
) STRICT;
