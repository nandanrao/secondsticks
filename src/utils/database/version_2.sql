-- Brings a version 1 database to version 2. Only adds.
CREATE TABLE pairs (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  clip_id     TEXT NOT NULL REFERENCES files(id),
  sound_id    TEXT NOT NULL REFERENCES files(id),
  together    INTEGER NOT NULL,   -- 0 = they do not belong together after all
  offset_s    REAL,               -- how far into the clip the sound starts; NULL = unknown
  source      TEXT NOT NULL,
  value       TEXT NOT NULL,      -- JSON
  created_at  TEXT NOT NULL
);

CREATE INDEX pairs_clip_sound      ON pairs (clip_id, sound_id);

PRAGMA user_version = 2;
