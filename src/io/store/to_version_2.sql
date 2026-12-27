-- From version 1 to 2 (plan §3.9): scans say which file types they looked for, and checks refer to the
-- location that was read.

DROP VIEW current_copies;
DROP VIEW full_hash_conflicts;
DROP VIEW current_locations;
DROP VIEW current_drives;
DROP VIEW proxies;

ALTER TABLE scans ADD COLUMN types INTEGER NOT NULL DEFAULT 1;
ALTER TABLE locations ADD COLUMN renamed_from INTEGER REFERENCES locations(id);
CREATE INDEX locations_renamed_from ON locations (renamed_from);

ALTER TABLE checks RENAME TO old_checks;
DROP INDEX checks_file_path;
CREATE TABLE checks (
  id          INTEGER PRIMARY KEY,
  location_id INTEGER NOT NULL REFERENCES locations(id),
  full_hash   TEXT NOT NULL,
  method      TEXT NOT NULL CHECK (method IN ('verify', 'copy_source', 'copy_readback')),
  checked_at  TEXT NOT NULL
);
-- The newest row about that copy when it was checked. If that says missing, or there is none, the location
-- is NULL, which the new table refuses.
INSERT INTO checks (id, location_id, full_hash, method, checked_at)
SELECT c.id,
       (SELECT CASE l.missing WHEN 0 THEN l.id END FROM locations AS l
        WHERE l.file_id = c.file_id AND l.drive_id = c.drive_id AND l.path = c.path
          AND l.recorded_at <= c.checked_at
        ORDER BY l.id DESC LIMIT 1),
       c.full_hash, c.method, c.checked_at
FROM old_checks AS c ORDER BY c.id;
DROP TABLE old_checks;
CREATE INDEX checks_location ON checks (location_id);
