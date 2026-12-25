-- The positions of the lights in use: the newest row. Older rows are kept, to go back to by deleting
-- newer ones while the backend is stopped. Without any row, the example layout is used.
CREATE TABLE IF NOT EXISTS
    applied_points (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        applied_at TEXT NOT NULL,
        -- The capture session the points were copied from, and what its positions were then.
        session TEXT NOT NULL,
        inputs_revision INTEGER NOT NULL,
        positions_version INTEGER, -- NULL for imported points
        offset TEXT NOT NULL, -- JSON
        points TEXT NOT NULL -- JSON, ready to use
    );
