CREATE TABLE dismissed_findings (
    id BLOB PRIMARY KEY NOT NULL,
    repository_id BLOB NOT NULL REFERENCES repositories (id),
    review_id BLOB NOT NULL REFERENCES reviews (id),
    severity TEXT NOT NULL,
    path TEXT,
    line INTEGER,
    body TEXT NOT NULL,
    original_body TEXT,
    lesson_id BLOB,
    dismissed_at TEXT NOT NULL
);

CREATE INDEX dismissed_findings_repository_dismissed ON dismissed_findings (repository_id, dismissed_at);
CREATE INDEX dismissed_findings_lesson_id ON dismissed_findings (lesson_id);

CREATE TABLE fix_attempts (
    repository_id BLOB NOT NULL REFERENCES repositories (id),
    number INTEGER NOT NULL,
    attempts INTEGER NOT NULL,
    attempted_at TEXT NOT NULL,
    PRIMARY KEY (repository_id, number)
);

ALTER TABLE reviews ADD COLUMN outcome_checked_at TEXT;
ALTER TABLE reviews ADD COLUMN outcome_settled_at TEXT;
ALTER TABLE findings ADD COLUMN original_body TEXT;
ALTER TABLE findings ADD COLUMN lesson_id BLOB;
ALTER TABLE findings ADD COLUMN outcome TEXT;
ALTER TABLE findings ADD COLUMN outcome_at TEXT;
ALTER TABLE lessons ADD COLUMN origin TEXT;

CREATE INDEX findings_lesson_id ON findings (lesson_id);
