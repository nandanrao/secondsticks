-- The film's database (plan §3), version 2. Rows are only ever added, except by undoing a run. The
-- views are in views.sql.

CREATE TABLE files (
  id          TEXT PRIMARY KEY,   -- quick fingerprint, q1:...
  size        INTEGER NOT NULL,
  created_at  TEXT NOT NULL
);

CREATE TABLE drives (
  id          TEXT PRIMARY KEY,   -- volume UUID
  created_at  TEXT NOT NULL
);

CREATE TABLE drive_details (
  id           INTEGER PRIMARY KEY,  -- the newest row is the highest
  drive_id     TEXT NOT NULL REFERENCES drives(id),
  label        TEXT NOT NULL,     -- BF_1
  filesystem   TEXT NOT NULL,     -- apfs, hfs, exfat...
  capacity     INTEGER NOT NULL,  -- bytes
  recorded_at  TEXT NOT NULL
);

CREATE TABLE drive_roles (
  id           INTEGER PRIMARY KEY,  -- the newest row is the highest
  drive_id     TEXT NOT NULL REFERENCES drives(id),
  role         TEXT NOT NULL CHECK (role IN ('main', 'backup', 'retired')),
  recorded_at  TEXT NOT NULL
);

CREATE TABLE scans (
  id           INTEGER PRIMARY KEY,
  drive_id     TEXT NOT NULL REFERENCES drives(id),
  folder       TEXT NOT NULL,     -- from the top of the drive; empty = all of it
  started_at   TEXT NOT NULL,     -- the run
  finished_at  TEXT NOT NULL,
  completed    INTEGER NOT NULL,  -- 1 = every folder and file in it was read
  types        INTEGER NOT NULL DEFAULT 1  -- the version of the list of file types it looked for
);

CREATE TABLE locations (
  id           INTEGER PRIMARY KEY,  -- the newest row is the highest
  file_id      TEXT NOT NULL REFERENCES files(id),
  drive_id     TEXT NOT NULL REFERENCES drives(id),
  path         TEXT NOT NULL,     -- from the top of the drive; includes the filename
  missing      INTEGER NOT NULL DEFAULT 0,  -- 1 = no longer here
  recorded_at  TEXT NOT NULL,
  renamed_from INTEGER REFERENCES locations(id)  -- where this copy was until secondsticks renamed it
);

CREATE TABLE checks (
  id          INTEGER PRIMARY KEY,  -- the newest row is the highest
  location_id INTEGER NOT NULL REFERENCES locations(id),  -- the copy that was read, where it was then
  full_hash   TEXT NOT NULL,      -- BLAKE3 of the full contents of this copy
  method      TEXT NOT NULL CHECK (method IN ('verify', 'copy_source', 'copy_readback')),
  checked_at  TEXT NOT NULL
);

CREATE TABLE annotations (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  file_id     TEXT NOT NULL REFERENCES files(id),
  kind        TEXT NOT NULL,      -- probe, transcript, slate_read...
  source      TEXT NOT NULL,      -- ffprobe 9.1, gemini/gemini-helium, human...
  start_s     REAL,               -- both NULL = the whole file
  end_s       REAL,
  value       TEXT NOT NULL,      -- JSON
  created_at  TEXT NOT NULL
);

CREATE TABLE day_devices (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  day         TEXT NOT NULL,      -- 21
  device      TEXT NOT NULL,      -- Camera A, ZOOM F3, LAV 1
  offset_s    REAL,               -- seconds to add to its clock; NULL = unknown
  source      TEXT NOT NULL,      -- start-time vote, nearest day, human...
  value       TEXT NOT NULL,      -- JSON: files that agreed, runner-up
  created_at  TEXT NOT NULL
);

CREATE INDEX drive_details_drive   ON drive_details (drive_id);
CREATE INDEX drive_roles_drive     ON drive_roles (drive_id);
CREATE INDEX scans_drive           ON scans (drive_id);
CREATE INDEX locations_file_path   ON locations (file_id, drive_id, path);
CREATE INDEX locations_drive_path  ON locations (drive_id, path);
CREATE INDEX locations_renamed_from ON locations (renamed_from);
CREATE INDEX checks_location       ON checks (location_id);
CREATE INDEX annotations_file_kind ON annotations (file_id, kind);
CREATE INDEX annotations_original  ON annotations (value ->> 'original')
  WHERE kind = 'proxy_of';
