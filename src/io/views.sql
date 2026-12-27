-- How the database is read (plan §3.5). Views hold nothing, so a new version simply makes them again.

CREATE VIEW current_drives AS
SELECT d.drive_id, d.label, d.filesystem, d.capacity,
       (SELECT role FROM drive_roles WHERE drive_id = d.drive_id
        ORDER BY id DESC LIMIT 1)              AS role,            -- NULL = not said yet
       (SELECT max(started_at) FROM scans WHERE drive_id = d.drive_id
        AND completed = 1 AND folder = '')     AS last_full_scan   -- NULL = never
FROM drive_details AS d
WHERE id = (SELECT max(id) FROM drive_details WHERE drive_id = d.drive_id);

CREATE VIEW current_locations AS
SELECT id, file_id, drive_id, path, recorded_at
FROM locations AS l
WHERE missing = 0
  AND id = (SELECT max(id) FROM locations
            WHERE file_id = l.file_id AND drive_id = l.drive_id AND path = l.path);

-- The last check of each copy, wherever it was then: secondsticks renaming a copy does not change what
-- is in it, so a check from before still says something about it.
CREATE VIEW last_checks AS
WITH RECURSIVE been (location_id, earlier_id) AS (
  SELECT id, id FROM locations WHERE missing = 0
  UNION ALL
  SELECT b.location_id, l.renamed_from FROM been AS b JOIN locations AS l ON l.id = b.earlier_id
  WHERE l.renamed_from IS NOT NULL
)
SELECT b.location_id, max(c.id) AS check_id
FROM been AS b JOIN checks AS c ON c.location_id = b.earlier_id
GROUP BY b.location_id;

CREATE VIEW current_copies AS
SELECT l.file_id, f.size, l.drive_id, d.label, d.role, l.path,
       c.full_hash, c.method, c.checked_at     -- NULL = this copy was never checked
FROM current_locations AS l
JOIN files AS f ON f.id = l.file_id
JOIN current_drives AS d ON d.drive_id = l.drive_id
LEFT JOIN last_checks AS last ON last.location_id = l.id
LEFT JOIN checks AS c ON c.id = last.check_id;

CREATE VIEW checked_files AS
SELECT c.id, l.file_id, l.drive_id, l.path, c.full_hash, c.method, c.checked_at
FROM checks AS c JOIN locations AS l ON l.id = c.location_id;

CREATE VIEW full_hash_conflicts AS
SELECT file_id, drive_id, path, full_hash, method, checked_at
FROM checked_files
WHERE file_id IN (SELECT file_id FROM checked_files
                  GROUP BY file_id HAVING count(DISTINCT full_hash) > 1);

CREATE VIEW proxies AS
SELECT value ->> 'original' AS original_id,
       file_id              AS proxy_id,
       value ->> 'preset'   AS preset
FROM annotations
WHERE kind = 'proxy_of';
