-- Baseline: the schema every database had before migrations were versioned. `IF NOT EXISTS` makes this a no-op
-- on those databases, so they are adopted (recorded as version 1) without touching their data.
-- `users.role` has no default so that a new insert can never silently create an administrator. Databases created
-- before this rule keep their old `DEFAULT 'admin'`; that is harmless because every insert sets the role
-- explicitly and unrecognized roles are denied when parsed.
CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS servers (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uuid TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL,
    template_id TEXT NOT NULL,
    container_id TEXT,
    status TEXT NOT NULL DEFAULT 'created',
    port INTEGER NOT NULL,
    memory_mb INTEGER NOT NULL,
    cpu_shares INTEGER NOT NULL,
    environment TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
