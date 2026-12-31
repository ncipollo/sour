-- One row per run or image build, and one per decision the proxy made for it.
CREATE TABLE runs (
    run_id        TEXT PRIMARY KEY,
    kind          TEXT NOT NULL CHECK (kind IN ('run', 'image-build')),
    image         TEXT NOT NULL,
    saved_to      TEXT,
    policy        TEXT NOT NULL,
    policy_sha256 TEXT,
    started_at    TEXT NOT NULL,
    ended_at      TEXT
);

CREATE TABLE requests (
    id      INTEGER PRIMARY KEY,
    run_id  TEXT NOT NULL REFERENCES runs (run_id),
    ts      TEXT NOT NULL,
    event   TEXT NOT NULL,
    method  TEXT,
    scheme  TEXT,
    host    TEXT,
    port    INTEGER,
    path    TEXT,
    status  INTEGER,
    bytes   INTEGER,
    rule    TEXT,
    reason  TEXT,
    sni     TEXT
);

CREATE INDEX requests_host ON requests (host);
CREATE INDEX requests_path ON requests (path);
CREATE INDEX requests_run ON requests (run_id);

-- The addon refuses a database with another version.
PRAGMA user_version = 1;
