CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    model TEXT NOT NULL,
    token_budget INTEGER NOT NULL,
    daily_review_limit INTEGER NOT NULL
);

CREATE TABLE repositories (
    id BLOB PRIMARY KEY NOT NULL,
    owner TEXT NOT NULL COLLATE NOCASE,
    name TEXT NOT NULL COLLATE NOCASE,
    branch_pattern TEXT NOT NULL,
    auto_post INTEGER NOT NULL,
    feedback_mark TEXT,
    UNIQUE (owner, name)
);

CREATE TABLE reviews (
    id BLOB PRIMARY KEY NOT NULL,
    repository_id BLOB NOT NULL REFERENCES repositories (id),
    number INTEGER NOT NULL,
    title TEXT NOT NULL,
    head_sha TEXT NOT NULL,
    created_at TEXT NOT NULL,
    status TEXT NOT NULL,
    attempts INTEGER NOT NULL,
    reason TEXT,
    summary TEXT NOT NULL,
    coverage TEXT NOT NULL,
    input_tokens INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    served_models TEXT NOT NULL,
    github_review_id INTEGER,
    github_comment_ids TEXT,
    UNIQUE (repository_id, number, head_sha)
);

CREATE INDEX reviews_status ON reviews (status, created_at);

CREATE TABLE findings (
    id BLOB PRIMARY KEY NOT NULL,
    review_id BLOB NOT NULL REFERENCES reviews (id),
    severity TEXT NOT NULL,
    verdict TEXT NOT NULL,
    rejection_reason TEXT,
    path TEXT,
    line INTEGER,
    side TEXT,
    placement TEXT NOT NULL,
    scenario TEXT,
    body TEXT NOT NULL
);

CREATE INDEX findings_review_id ON findings (review_id);
