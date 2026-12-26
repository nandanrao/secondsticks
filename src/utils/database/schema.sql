CREATE TABLE files (
  id          TEXT PRIMARY KEY,   -- BLAKE3 of the full contents
  size        INTEGER NOT NULL,
  created_at  TEXT NOT NULL
);

CREATE TABLE locations (
  file_id      TEXT NOT NULL REFERENCES files(id),
  path         TEXT NOT NULL,     -- includes the filename
  missing      INTEGER NOT NULL DEFAULT 0,  -- 1 = no longer here
  recorded_at  TEXT NOT NULL
);

CREATE TABLE annotations (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  file_id     TEXT NOT NULL REFERENCES files(id),
  kind        TEXT NOT NULL,
  source      TEXT NOT NULL,
  start_s     REAL,               -- both NULL = the whole file
  end_s       REAL,
  value       TEXT NOT NULL,      -- JSON
  created_at  TEXT NOT NULL
);

CREATE TABLE day_devices (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  day         TEXT NOT NULL,
  device      TEXT NOT NULL,
  offset_s    REAL,               -- seconds to add to its clock; NULL = unknown
  source      TEXT NOT NULL,
  value       TEXT NOT NULL,      -- JSON
  created_at  TEXT NOT NULL
);

-- Which sound was recorded during which clip. The latest row for a clip and a sound counts.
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
CREATE INDEX locations_file_path   ON locations (file_id, path);
CREATE INDEX locations_path        ON locations (path);
CREATE INDEX annotations_file_kind ON annotations (file_id, kind);
CREATE INDEX annotations_original  ON annotations (value ->> 'original')
  WHERE kind = 'proxy_of';

CREATE VIEW current_locations AS
SELECT file_id, path, recorded_at
FROM locations AS l
WHERE missing = 0
  AND rowid = (SELECT max(rowid) FROM locations
               WHERE file_id = l.file_id AND path = l.path);

-- Only the latest link counts, so a new one does not leave the proxy with two originals.
CREATE VIEW proxies AS
SELECT value ->> 'original' AS original_id,
       file_id              AS proxy_id,
       value ->> 'preset'   AS preset
FROM annotations AS a
WHERE kind = 'proxy_of'
  AND id = (SELECT max(id) FROM annotations
            WHERE file_id = a.file_id AND kind = 'proxy_of');

PRAGMA user_version = 2;
