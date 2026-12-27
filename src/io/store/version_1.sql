-- The film's database (plan §3). Rows are only ever added, except by undoing a run.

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
  completed    INTEGER NOT NULL   -- 1 = every folder and file in it was read
);

CREATE TABLE locations (
  id           INTEGER PRIMARY KEY,  -- the newest row is the highest
  file_id      TEXT NOT NULL REFERENCES files(id),
  drive_id     TEXT NOT NULL REFERENCES drives(id),
  path         TEXT NOT NULL,     -- from the top of the drive; includes the filename
  missing      INTEGER NOT NULL DEFAULT 0,  -- 1 = no longer here
  recorded_at  TEXT NOT NULL
);

CREATE TABLE checks (
  id          INTEGER PRIMARY KEY,  -- the newest row is the highest
  file_id     TEXT NOT NULL REFERENCES files(id),
  drive_id    TEXT NOT NULL REFERENCES drives(id),
  path        TEXT NOT NULL,      -- from the top of the drive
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
CREATE INDEX checks_file_path      ON checks (file_id, drive_id, path);
CREATE INDEX annotations_file_kind ON annotations (file_id, kind);
CREATE INDEX annotations_original  ON annotations (value ->> 'original')
  WHERE kind = 'proxy_of';

CREATE VIEW current_drives AS
SELECT d.drive_id, d.label, d.filesystem, d.capacity,
       (SELECT role FROM drive_roles WHERE drive_id = d.drive_id
        ORDER BY id DESC LIMIT 1)              AS role,            -- NULL = not said yet
       (SELECT max(started_at) FROM scans WHERE drive_id = d.drive_id
        AND completed = 1 AND folder = '')     AS last_full_scan   -- NULL = never
FROM drive_details AS d
WHERE id = (SELECT max(id) FROM drive_details WHERE drive_id = d.drive_id);

CREATE VIEW current_locations AS
SELECT file_id, drive_id, path, recorded_at
FROM locations AS l
WHERE missing = 0
  AND id = (SELECT max(id) FROM locations
            WHERE file_id = l.file_id AND drive_id = l.drive_id AND path = l.path);

CREATE VIEW current_copies AS
SELECT l.file_id, f.size, l.drive_id, d.label, d.role, l.path,
       c.full_hash, c.method, c.checked_at     -- NULL = this copy was never checked
FROM current_locations AS l
JOIN files AS f ON f.id = l.file_id
JOIN current_drives AS d ON d.drive_id = l.drive_id
LEFT JOIN checks AS c ON c.id = (
  SELECT max(id) FROM checks
  WHERE file_id = l.file_id AND drive_id = l.drive_id AND path = l.path
    AND checked_at >= l.recorded_at);

CREATE VIEW full_hash_conflicts AS
SELECT file_id, drive_id, path, full_hash, method, checked_at
FROM checks
WHERE file_id IN (SELECT file_id FROM checks
                  GROUP BY file_id HAVING count(DISTINCT full_hash) > 1);

CREATE VIEW proxies AS
SELECT value ->> 'original' AS original_id,
       file_id              AS proxy_id,
       value ->> 'preset'   AS preset
FROM annotations
WHERE kind = 'proxy_of';
