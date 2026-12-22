CREATE TABLE review_steps (
    id BLOB PRIMARY KEY NOT NULL,
    review_id BLOB NOT NULL REFERENCES reviews (id),
    position INTEGER NOT NULL,
    tool TEXT NOT NULL,
    target TEXT NOT NULL,
    outcome TEXT NOT NULL,
    UNIQUE (review_id, position)
);

CREATE TABLE review_steps_dropped (
    review_id BLOB PRIMARY KEY NOT NULL REFERENCES reviews (id)
);
