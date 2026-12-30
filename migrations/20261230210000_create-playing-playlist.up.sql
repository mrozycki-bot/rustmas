-- The playlist which plays, continued after a restart together with `playing_animation`. No row if
-- none does.
CREATE TABLE IF NOT EXISTS
    playing_playlist (
        id INTEGER NOT NULL PRIMARY KEY CHECK (id = 0),
        playlist INTEGER NOT NULL,
        entry INTEGER NOT NULL,
        seconds_left INTEGER NOT NULL,
        paused INTEGER NOT NULL,
        -- JSON arrays of the entries: the order of this round, and those which failed in it.
        entry_order TEXT NOT NULL,
        failed TEXT NOT NULL
    );
