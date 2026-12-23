-- What the backend continues with after a restart.

-- The animation playing and the values it has, saved or not. No row with the lights off.
CREATE TABLE IF NOT EXISTS
    playing_animation (
        id INTEGER NOT NULL PRIMARY KEY CHECK (id = 0),
        animation TEXT NOT NULL,
        parameters TEXT NOT NULL
    );

-- Only the event generators whose parameters have been changed.
CREATE TABLE IF NOT EXISTS
    event_generator_parameters (
        generator TEXT NOT NULL PRIMARY KEY,
        parameters TEXT NOT NULL
    );
