CREATE TABLE IF NOT EXISTS
    schedule (
        id INTEGER NOT NULL PRIMARY KEY CHECK (id = 0),
        followed INTEGER NOT NULL,
        revision INTEGER NOT NULL,
        -- The random times are computed from it, so it never changes.
        seed INTEGER NOT NULL
    );

INSERT INTO
    schedule (id, followed, revision, seed)
VALUES
    (0, 1, 1, random());

-- The first rule which applies wins.
CREATE TABLE IF NOT EXISTS
    schedule_rules (
        position INTEGER NOT NULL PRIMARY KEY,
        -- JSON
        rule TEXT NOT NULL
    );

-- One row while something changed by hand goes on instead of the schedule.
CREATE TABLE IF NOT EXISTS
    schedule_hold (
        id INTEGER NOT NULL PRIMARY KEY CHECK (id = 0),
        -- In seconds since 1970. NULL if only the user ends it.
        until INTEGER
    );
