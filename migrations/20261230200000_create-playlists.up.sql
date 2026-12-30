-- IDs are never used again (AUTOINCREMENT), as clients and the schedule refer to them.
CREATE TABLE IF NOT EXISTS
    playlists (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        shuffle INTEGER NOT NULL,
        revision INTEGER NOT NULL
    );

-- The animation may be one which isn't registered (anymore).
CREATE TABLE IF NOT EXISTS
    playlist_entries (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        playlist INTEGER NOT NULL REFERENCES playlists (id) ON DELETE CASCADE,
        position INTEGER NOT NULL,
        animation TEXT NOT NULL,
        parameters TEXT NOT NULL, -- JSON
        duration_seconds INTEGER NOT NULL
    );

CREATE INDEX IF NOT EXISTS playlist_entries_playlist ON playlist_entries (playlist, position);
