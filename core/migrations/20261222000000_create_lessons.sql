CREATE TABLE lessons (
    id BLOB PRIMARY KEY NOT NULL,
    repository_id BLOB NOT NULL REFERENCES repositories (id),
    status TEXT NOT NULL,
    text TEXT NOT NULL,
    path TEXT,
    evidence TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX lessons_repository_status ON lessons (repository_id, status);

CREATE TABLE learned_feedback (
    repository_id BLOB NOT NULL REFERENCES repositories (id),
    key TEXT NOT NULL,
    PRIMARY KEY (repository_id, key)
);
