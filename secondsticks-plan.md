# secondsticks — Plan

Second Sticks builds a reliable catalog of everything shot on an independent fiction film: what each file is,
where it is, what is said in it, what it shows, and which slate it carries. An agent runs it and a person
checks the result. A separate Premiere plugin will later bring the catalog into the edit.

> **The name.** "Second sticks" is what the 2nd AC calls when the first clap is fluffed and the slate
> has to be struck again. The tool is a second pass at the sticks.

**How to read this**

- **Part 1 (§1–7)** is the current design: finding files, cataloging them, proxies, and finding and
  reading slates. §5 has the interface of every command.
- **Part 2 (§8–11)** is later work, not yet redesigned.
- Nothing in Part 1 is built yet, except an early `scan` that saves nothing and the export code (§11).

---

# Part 1 — Current design

## 1. Goals and Non-Goals

**The problem.** A small film has no data manager, and often no timecode. Footage arrives in folders with
reset cameras, renamed rolls, misnamed sound files and missing slates. Someone sorts it by hand
before editing can start.

### 1.1 Goals

1. **Know every file.** One catalog for the whole film that survives renames, moves, copies and unplugged
   drives.
2. **Learn about each file in simple, separate layers.** Details, speech, slates, descriptions. Each is useful
   alone, and can be redone or improved without disturbing the rest.
3. **Find and read every slate twice**, by sound and by picture, so that each checks the other.
4. **Be run by an agent, with a person checking.** The person talks to an agent, for example in the Claude
   desktop app; the agent runs the commands and brings back what needs a decision.
5. **Say what is uncertain.** Flag it for a person rather than guess, and never lose the person's answer.
6. **Work for many films.** Folder layouts, languages, scene lists and models are settings, not code.
7. **Make editing proxies,** which need nothing but the catalog.

**The job ends at a good catalog.** That means:

- every slate is found and read
- every file has its scene and take, or is marked as having none, such as room tone and wild tracks
- the files of each take are grouped, and how they line up is known
- all of it has been checked against the script
- every problem is fixed, or a person has seen it

### 1.2 Non-goals

- **Not the way into Premiere.** That is a separate module, a Premiere plugin that reads the finished
  catalog (§11). It can be built and changed without touching this one.
- **Not an offload tool yet.** It catalogs footage that has already been copied. Copying is planned (§2.4), not built.
- **Not a renamer of sources.** It never changes source files. In a plan's target it may move and rename files, including
  changing filenames to match the source, after a clear warning and approval (§2.4).
- **Not an agent.** It is the set of tools an agent uses.
- **Not for documentaries** or other work shot without slates.
- **Not a fixer of broken footage**, such as variable frame rate. It reports it.

### 1.3 Who it is for

The user's own films first. Folder layouts, languages and models stay settings, so other films can use it later.

### 1.4 Rules that never bend

| Rule | Why |
|---|---|
| Never rename, move or change a source file | Premiere matches proxies by filename, and changes break offload checksums. People may rename or move files themselves; a rescan recognises them |
| In a plan's target, move or rename files only after a clear warning and approval (§2.4) | The person must know that names on the target will change |
| Never change a file's contents, never overwrite and never delete, on any drive | Footage cannot be shot again |
| Generated files stay out of the media folders | They can be deleted and rebuilt |
| The database only gains rows (one exception, §3.6) | Nothing learned or decided is lost |
| Running something twice changes nothing the second time, except that each scan is noted (§3.7) | Safe to repeat, and paid work is not repeated |
| A file is identified by its contents, not its name | Names change and repeat across cards |

---

## 2. Architecture

Four layers in this tool, then a separate module for Premiere. Each uses only the ones above it.

```
  FILES        what exists, and where             scan
    │
  EVIDENCE     what we learned about each file    probe, transcribe, slate find,
    │                                             slate read, describe
    │          what we learned about each day     days
    │
  DECISIONS    each file's scene and take,        matching, sync          (later)
    │          which files belong together,
    │          and how they line up
    │
  SCRIPT       check it all against the script,   script check            (later)
    │          and fill gaps
    │
  CATALOG DONE ─────────────────────────────────────────────────────────────────
    │
  PREMIERE     bins, proxies, synced takes        separate plugin         (later)
```

- **One database in the middle.** Commands never talk to each other, only to it.
- **Evidence is not truth.** A slate reading, a recorder's label and a folder name can disagree, so all are kept.
  Deciding between them is a separate step.
- **Evidence is about one file** and is an annotation. **Decisions relate several files** and get their own
  tables.
- **Models are replaceable parts**, behind one interface (§4).
- **The agent is outside.** A person or an agent (such as Claude Code) decides what to run, looks at what was
  flagged and redoes parts.
- `proxy` needs only `scan`, so it can run long before any decisions.
- **The plugin never opens the database.** It reads an export with a fixed shape, so either side can change
  alone.

### 2.1 The commands

In the usual order. `$` means it calls a paid model.

| Command | Needs | Saves |
|---|---|---|
| [`init`](#51-init) | an empty folder | database, settings |
| [`scan`](#52-scan) | a drive or a folder of one | files, the drive, locations, the scan itself |
| [`drives`](#514-drives) | `scan` | nothing, or what a drive is for |
| [`copies`](#515-copies) | `scan` of each drive, and their roles | nothing; says what is backed up |
| [`verify`](#516-verify) | `scan`, and the drives plugged in | `checks` |
| [`plan`](#517-plan) | `scan` of every folder in a named backup | nothing; writes a plan file |
| [`apply`](#518-apply) | a plan file a person approved | locations, `checks`, **and files on a backup drive** |
| [details](#later-details-of-each-file) (later) | `scan` | `probe`, `scene_take`, `proxy_of` |
| [`days`](#53-days) | `scan`, folder pattern | `day_devices` rows |
| [`proxy`](#54-proxy) | `scan` | proxy files, `proxy_of` |
| [`transcribe`](#55-transcribe) `$` | `scan` | `transcript` |
| [`slate find`](#56-slate-find) `$` | `transcript` for sound, `scan` for picture | `slate_found` |
| [`slate read`](#57-slate-read) `$` | `slate_found` | `slate_read` |
| [`describe`](#58-describe) `$` | `scan` | `description` |
| [`check`](#59-check) | whatever exists | nothing; lists problems |
| [`show`](#510-show) | whatever exists | nothing; prints what is known |
| [`annotate`](#511-annotate) | a file | one correction |
| [`undo`](#512-undo) | an earlier run | nothing; removes what that run saved |

`days`, `proxy`, `transcribe`, `slate find --by picture` and `describe` need only `scan`, so they can
run in any order. A proxy, if there is one, is used for small frames because it is quicker to read.

### 2.2 Rules every command follows

- **They share only the database**, so any one can be rerun or replaced alone.
- **`[path]`** is a folder or one file. Without it, the command covers the whole film.
- **Finished work is skipped.** `--redo` runs it again and keeps the old result.
- **One bad file does not stop the rest.** The command reports it and carries on. Nothing is saved for it, so it is
  still unfinished and the next run picks it up.
- **`--dry-run`** shows what would run and, for paid commands, what it would cost.
- **`--json`** prints one result in the same shape for every command:

```json
{
  "command": "transcribe",
  "run": "2026-12-26T18:04:11.220Z",
  "done": 9,
  "skipped": 0,
  "failed": [{"file": "77ab01…", "path": "…/A028C007.MP4", "error": "Gemini returned 503 five times"}],
  "cost_usd": 0.06
}
```

| Exit code | Meaning |
|---|---|
| 0 | everything worked |
| 1 | it ran, but some files failed or are waiting for a drive, or `verify` found or knows of full hashes that disagree |
| 2 | it could not run: no project, bad settings, missing key, or a plan that cannot be applied or was not approved |

`run` is the time stamped on every row the command wrote (§3.6).

### 2.3 Fixing problems

`check` lists problems. `show` gives everything known about one file. Then either run a step again,
perhaps with another model, or save the right answer with `annotate`. `undo` takes back a whole run. A corrected problem stops being
listed, because `check` works the list out fresh each time.

**What an agent may do alone**

| Alone | Ask the person |
|---|---|
| run the steps in order | anything that spends more than an agreed amount |
| run again to pick up files that failed | sound and picture disagree on a slate |
| try another model on an unclear slate | a file seems to be in the wrong day or scene |
| report progress and cost | any correction the evidence does not settle; undoing anything a person corrected |

This table will become a short guide shipped with the tool, so an agent in the Claude desktop app knows how
to work. Its Claude Code side can run the commands directly; ordinary chats would need a small connector later.

**The person needs to see and hear what they are deciding.** `slate read` therefore keeps the frames it read and
a short sound clip around each slate, in `work/slates/`. `show` and `check` give their paths.

### 2.4 Making one tree match another

**Built,** with one use case: backing up, through [`plan`](#517-plan) and [`apply`](#518-apply). The reasons for the design are in
`documentation/backup.md`.

Copying a tree, reorganising a disk and offloading a card are the same job: here is what is where, here is what should be.
They differ only in the wanted tree.

| Layer | What it does | What it knows |
|---|---|---|
| **Use cases**, such as backing up | make the wanted tree, set the policy, warn and ask | what the job is for |
| **Engine** | compares, orders and runs | trees; nothing about backups |
| **Actions** | copy, rename, verify | one file |

- **There is no delete action.** A file in the target that is not wanted is a **leftover**. The engine lists leftovers and the caller
  decides: a backup plan that has them cannot be applied.
- **Planning and scanning are separate.** The planner takes trees as plain values and never scans or looks at a disk.
- **The scope** is the folders of the target that the wanted tree describes completely. Files outside it are never moved and are not
  leftovers. If a file is to be copied to a drive that has it outside the scope, the plan says where. A use case must
  keep its source out of the scope, because everything in the scope may be renamed.

**Comparing**

- Files are matched by identity (§3.2), never by name.
- A file with several places on a drive is paired by filename first, then folder, then path order. If there are too few
  places, the rest are copies, perhaps from the same drive.
- Each rename says whether the filename changes, changes only in case, or stays while the folder changes, so that filename changes
  can be shown apart.
- A file whose full hashes disagree (§3.8) is reported, not copied or accepted.
- **A plan with conflicts cannot be put in order.** Conflicts are a path held by a file that stays, a file where a folder must be or
  the reverse, two wanted files with one name, a file that is nowhere, and hashes that disagree. A folder stays when it is
  emptied, so a file can never take its place.

**Names.** HFS+ and default APFS ignore case and treat both spellings of an accent as one, so names are compared that way and kept as
given. A different accent spelling is not a rename. A different case is, but only in the filename: renaming a file cannot
change a folder that is already there.

**Order.** All renames, then all copies. A chain of renames starts at its free end. In a circle, such as a swap, one file is first
**parked** under a temporary name in the same folder: `A.MOV` becomes `secondsticks-parked-1-A.MOV`. If the run stops there:

- `scan` still sees it, because its name ends as it did before, and it is still in the scope
- comparing again finds it by its contents, and pairs it as if it still had its old name, so the job ends the same way

**Checking.** Before a plan is run, it is checked against the free space, less a reserve, and against files and folders on the target
that the catalog does not have, because `scan` keeps only the types it knows (§5.2).

**Running.** Renames go one at a time, in order. Then copies: one at a time on a spinning disk or a disk that does not say what it is,
two on an SSD. Each action is saved as soon as it is done. One that fails is reported and the rest go on: nothing can be overwritten, so a step that
relied on it fails too, and safely.

---

## 3. The Database

One SQLite database per **film**, covering every shoot day, card and drive. It lives in the film's
project folder, not on a footage drive.

```
BAD_FEMINIST/                ← project folder
├── secondsticks.db          ← everything known; back this up
├── secondsticks.yaml        ← settings
├── proxies/                 ← can be rebuilt
├── work/                    ← saved frames, contact sheets, slate clips. Can be rebuilt
├── out/                     ← exports (§11)
├── backups/                 ← the database as it was before each `undo`
└── logs/
```

### 3.1 Tables

| Table | Holds |
|---|---|
| `files` | what exists |
| `drives` | which drives have been seen |
| `drive_details` | what each drive has been called, its filesystem and size |
| `drive_roles` | what each drive is for |
| `scans` | when each drive or folder was looked at, and whether all of it was |
| `locations` | where each file has been |
| `checks` | the full hash each copy had when it was read |
| `annotations` | everything learned about a file |
| `day_devices` | which devices ran on a shoot day, and how their clocks differ |

```sql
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
  types        INTEGER NOT NULL DEFAULT 1  -- the version of the list of file types it looked for (§5.2)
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
```

Rows are only ever added.

### 3.2 `files`

- **The ID is a quick fingerprint** of the file's size and a few samples of its contents. It takes about 640 KB of reading,
  however large the file is, so a whole drive can be cataloged in minutes rather than hours.
- It depends on nothing else: not the name, date, folder or drive. Copies share an ID wherever they are, and after losing the
  database a rescan gives every file the same ID.
- **It finds copies; it does not prove them.** Damage between the samples does not change it. Only a full hash of each copy
  proves that it is whole (§3.8).
- A change to a file's size, start or end gives it a new ID, so it becomes a new file.

**The recipe, version `q1`.** It never changes, because every ID would change with it. A better recipe would get a new prefix.

1. **Under 1 MiB** (1,048,576 bytes): read the whole file.
2. **Otherwise** read ten chunks of 65,536 bytes. Chunk `i`, from 0 to 9, starts at byte `floor(i × (size − 65536) / 9)`, so the
   first starts the file and the last ends it.
3. **If fewer than 4 of the 8 middle chunks hold more than one byte value**, read the whole file instead. Otherwise silent
   recordings of one length would all look the same.
4. Take the BLAKE3 hash (32 bytes) of these, one after the other:

| Bytes | What |
|---|---|
| 16 | the text `secondsticks q1` and a newline (0x0A) |
| 1 | `W` if the whole file was read, `S` if sampled |
| 8 | the size in bytes, unsigned, smallest byte first |
| the rest | the whole contents, or the ten chunks in order |

5. The ID is `q1:` and the hash as 64 lowercase hex digits.

The first 25 bytes always have the same layout, so a whole file can never be confused with a sampled one. Fixed examples, worked
out by a separate program, are in the tests:

| Contents | ID |
|---|---|
| empty | `q1:f532a16f4c82fe213e5b3ca5024cc20aacf36b9a9dae37864fa0b6eddd9ca2b2` |
| `abc` | `q1:38f1fa463e539a2293aa85caf276cdf5aea75cfbf3816c37198db259d2e6569d` |
| 1,048,576 zeros (read whole) | `q1:17fd61a3286725bdc7d030a9dbb43838121c788da9f314b4a427ab4d7bf38443` |
| 3,000,001 bytes, byte `i` being `(i × 2654435761 mod 2³²) >> 24` (sampled) | `q1:284370a6a1778594aa4ec2bf01e0cb85640d450632129088d77be4d5450e0273` |

A file whose size or modified time changes while it is being read, or that is replaced, fails and is not recorded.

### 3.3 `locations`

An append-only log of where each file has been. A row is written only when something changes.

A place is a drive (§3.7) and a path from the top of that drive. The full path is worked out only while the drive is
plugged in, because the same drive can appear at a different place next time.

A file can be in several places at once, so each place is tracked on its own: **the newest row for a
file, drive and path says whether the file is still there.** Two copies on one drive, one deleted, the other renamed:

| path | missing | recorded_at | What happened |
|---|---|---|---|
| `SHOOT_01/A.MP4` | 0 | Oct 5 | first seen |
| `SHOOT_02/A.MP4` | 0 | Oct 6 | a copy appears |
| `SHOOT_01/A.MP4` | 1 | Oct 9 | that copy was deleted |
| `SHOOT_02/A.MP4` | 1 | Oct 12 | renamed: gone from the old name |
| `SHOOT_02/B.MP4` | 0 | Oct 12 | found under the new one |

A file that comes back gets a new row with `missing = 0`. A file is truly missing only when it has
no current location on any drive. If a path now holds different contents, the old file is missing there and the
new file is present.

Looking at one folder of one drive says nothing about anywhere else, so it never marks files missing on another drive or
outside that folder. A file that is there but cannot be read is not missing either.

Paths are kept exactly as the drive gives them. Drives can spell an accented letter in two ways, and HFS+ always uses the
longer one, so compare paths on two drives only after bringing both to one spelling.

A file moved to another drive looks like a copy until the old drive is scanned again. Anything
about to use a file checks that it is still at that path first.

### 3.4 `annotations`

One row per thing learned.

- **Each kind has one shape**, defined in §5 and checked by the code on every read and write, because
  SQLite does not check JSON.
- **The latest row is the current answer,** whoever or whatever made it. Older rows are kept.
- **Several slates:** a file can hold several, so for `slate_found` and `slate_read` the current answer
  is *every* row from the latest run, kept separately for sound and picture. A later correction replaces both for
  that one slate (§5.11).
- **Finished work:** a kind is done for a file when it has a row from the source that would be used now.
- **`source`** says what made it: `ffprobe 9.1`, `gemini/gemini-helium`, `human`, `agent`. Slate rows add
  how: `sound:gemini/gemini-helium`, `picture:gemini/gemini-helium`.
- **`start_s` and `end_s`** are seconds from the start of that file. Both empty means the whole file.
- **Confidence** goes inside `value`; scores from different sources cannot be compared.

### 3.5 Views and indexes

```sql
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
```

`current_locations` can return several rows per file, one per copy, including copies on unplugged and retired drives.
`current_copies` adds the size, the drive's name and role, and the last check of that copy. A check is tied to one appearance
of a copy, so a check of an earlier copy at the same path does not count (§3.8). `checked_files` gives each check with the place that
was read. `proxies` leaves paths out so
that each proxy appears once.

**Read through the views.** Code outside the store asks for `proxies`, `current_locations` and the others; it
does not know that a proxy link is JSON or that locations are a log. The storage can then change
without changing its readers.

SQLite does not enforce that `original` is a real file, so the store checks it when writing.

Tested with 20,000 originals and 18,000 proxies: every lookup, including "which originals still need
a proxy?", took well under a second. Write that query with `NOT IN` over the views. A `NOT EXISTS`
form re-read every proxy for each original and took 5.7 s.

### 3.6 Undoing a run

Every row a command writes carries the **same timestamp**: the moment that run started. [`undo`](#512-undo) deletes the
rows with that timestamp, in one transaction:

```
DELETE FROM annotations WHERE created_at  = :run;
DELETE FROM day_devices WHERE created_at  = :run;
DELETE FROM checks      WHERE checked_at  = :run;
DELETE FROM scans       WHERE started_at  = :run;
DELETE FROM locations   WHERE recorded_at = :run;
DELETE FROM drive_roles WHERE recorded_at = :run;
DELETE FROM drive_details WHERE recorded_at = :run;
DELETE FROM files       WHERE created_at  = :run;
DELETE FROM drives      WHERE created_at  = :run;
```

No run edits older rows, so this puts the database back as it was before that run, and the previous answers become the latest
again. It is the only time rows are deleted. Timestamps have milliseconds, and two commands may not write at once, so
no two runs share one. A run always gets a later time than the last one, even if the computer's clock was set back.

What this means for each kind of row:

- **Names and roles** go back to what they were before.
- **Checks** are lost, and have to be read again.
- **A scan** no longer counts, so the drive was last seen at the scan before.

**A run that copied or renamed files on a drive cannot be undone.** Taking back its rows would leave the files as they are and the
catalog wrong about them.

A run cannot be undone while later rows rely on it. For locations that means a later row or check of the same copy, or a
later completed scan of that place: it found the log to be right, which would no longer be so.

### 3.7 Drives and scans

The footage is spread over several drives, not all plugged in at once, so the database has to know which is which.

- **A drive is its volume UUID.** Its name and where it is mounted are not used: two drives can have one name, and macOS
  mounts the second as `BF_1 1`.
- **Names are a log, like locations.** `drives` holds only the UUID. When a drive's name, filesystem or size changes, a new
  `drive_details` row is added, and the newest one counts. A renamed drive keeps all its files.
- **Roles are a log too:** `main`, `backup` or `retired`, or none until a person says. Files on a `retired` drive stay in the
  log, but are not copies to rely on.
- **A volume with no UUID is refused**, such as a network folder. So is the sealed macOS volume, whose UUID changes with
  each update; the Mac's own files are on its data volume.
- **An exact clone of a disk has the same UUID.** Two plugged in together are refused. One at a time they look like the same
  drive, so do not make backups by cloning a whole disk block by block.
- **A drive that is erased gets a new UUID** and becomes a new drive. The files on the old one still look present, because
  nothing can scan it again. Mark it `retired`.

**`scans`** says when a drive was last fully seen. Every scan that ends adds one row, even if nothing changed: "nothing
changed since Tuesday" is worth knowing. It is the one exception to adding no rows on a second run.

- `completed` is 1 only if every folder and file in it could be read. It is saved together with the files found missing, as the last
  step, so an interrupted scan cannot count. A scan that was killed leaves no row; one that had to stop leaves a 0.
- A scan covers its `folder` and everything inside, and nothing else.

### 3.8 `checks`

A full hash says that **one copy, on one drive, was whole at one time**. It is evidence about that copy, so it is never saved
on the file. A check refers to the `locations` row that says the copy is there, so it is about one appearance of that copy. If
the file goes missing and comes back, it is a new row, with no checks yet.

- **A copy that secondsticks itself renames keeps its checks.** Its new `locations` row points at the old one in `renamed_from`, and
  `last_checks` follows those links. No check is copied or changed: it still says when the bytes were read, and at which path.
  A rename that a scan found has no such link, because somebody else moved the file and only its samples were compared.
- It is plain BLAKE3 of the whole contents, the same as the `b3sum` tool prints. The cost is one full read. Disk speed is the
  limit: about 27 minutes for a real 703 GB drive at the 420–440 MB/s measured on it.
- **It must be read from the drive.** macOS keeps recently read files in memory, and hashing that would prove nothing. `verify`
  first drops the file from memory, then reads with the cache off.
- `method` says why it was read: `verify`, `copy_source` (read while copying from it) or `copy_readback` (read back after
  copying to it).
- `checked_at` is the run, so a check in a long run may have been read later than it says, never earlier.
- **One file, two different full hashes** means that a copy is damaged, or that two different files share a fingerprint. Both are
  kept. `full_hash_conflicts` lists every check of such files, including old ones, so damage to a file's only copy
  shows too.

### 3.9 Changing the tables

The number in SQLite's `user_version` says which version of the tables a database has. A command that opens an older one first
copies it into `backups/`, then updates it in one transaction. If anything does not fit, nothing changes and the command stops.
An older secondsticks refuses a newer database.

| Version | What changed |
|---|---|
| 2 | `scans.types`; `checks` refer to `locations` instead of repeating the file, drive and path; `locations.renamed_from` |

---

## 4. Model Calls

Every call to an outside model goes through one interface, so models can be swapped in settings.

| Call | In | Out |
|---|---|---|
| `ask` | a prompt plus text, images, video or audio | JSON in a shape we define |
| `transcribe` | one audio file, languages, names and terms | text and segments with times; word times and speakers if the model gives them |

### 4.1 Built first: Gemini, two ways

Both use `GEMINI_API_KEY` and return the same transcript shape.

| | `gemini-helium` | `gemini-transcribe-1` |
|---|---|---|
| Serves | `ask`, and `transcribe` through our prompt | `transcribe` only |
| Times | per phrase, if asked; word times not documented | every word, files up to 8 hours |
| Speakers | if asked | up to 8, files up to 15 minutes |
| Names and terms | in the prompt | list of up to 1,000 |
| Rough cost per hour of audio | $0.17 plus the text it writes | $0.19 |

Other Gemini 4 models work through the first adapter by changing the name. Prices and limits were read
from Google's pages in December 2026.

### 4.2 Choosing

One model per job, in the film's settings (§5.1). `--model NAME` overrides it for one run.

| Job | Used by |
|---|---|
| `transcribe` | `transcribe` |
| `read` (text) | `slate find` and `slate read`, by sound |
| `look` (images) | `slate find` and `slate read`, by picture; `describe` |

- Each model declares what it accepts. A mismatch fails before anything is uploaded.
- Retries, rate limits, cost estimates and token counts are handled here, once.
- Originals are never uploaded: only small audio copies, frames and contact sheets.
- **Use a paid key.** On Gemini's free tier, Google may use uploads to improve its products and people may
  review them. Keys live in the environment or `.env`, never in settings.

### 4.3 Next: a local agent

An adapter that runs an agent such as Claude Code as a command, with the prompt and image files, for the
`look` job. It must return the same JSON. It uses a subscription instead of paying per token. The
frames still go to that agent's provider. **Not checked yet:** how much a whole film uses, and whether the
subscription's terms cover this.

Fireworks is a possible later provider. In December 2026 its MiniMax M4 took images and text only, so it
could serve `look` and `read` but not sound.

---

## 5. The Commands

Each one lists what it takes, what it does, what it saves and what can go wrong. Examples follow one take:
**scene 69A take 1**, camera clip `A028C001` and Zoom file `69A_001_Tr1.WAV`, from Day 21.

- **Real** examples use values read from those files. File IDs are invented, since nothing has been
  fingerprinted yet, and long ones are shortened.
- **Made up** examples show the shape only. No model has been run on this film.

### 5.1 `init`

Starts a film.

| | |
|---|---|
| **Takes** | nothing; run it in a new, empty folder |
| **Saves** | `secondsticks.db` (empty) and `secondsticks.yaml` (to fill in) |
| **Fails if** | there is already a project here or in a parent folder |

Other commands find the project in the current folder or a parent, and fail clearly if there is none.

**Settings for this film:**

```yaml
film:
  name: Bad Feminist
  languages: [en, es]
  vocabulary: [Lupe, Joe]        # names and terms, helps transcription
  scenes: scenes.txt             # optional: valid scenes, one per line

folders:                         # how offloads are laid out (§5.3)
  camera: "01_VIDEO/DAY {day}/*/{roll}/CLIP"
  sound: "A02_AUDIO/DAY {day}/**"

models:
  transcribe: gemini/gemini-helium   # starting point; the test in §6.5 decides
  read: gemini/gemini-helium
  look: gemini/gemini-helium

proxies_as_originals: false      # true when the camera files are elsewhere (§6.4)

backups:                         # for `plan` (§5.17); any number, each with a name
  film:
    copy:                        # a drive, a colon and a folder; "BF_1:" is the whole drive
      - {from: "BF_1:SHOOT", to: "Backup:BF_1"}
    also_move_from: ["Backup:OLD"]   # optional: more folders on the target to move files out of

ignore: ["BF_1:Transcodes", "**/Proxies"]   # folders to leave out of every backup
```

An `ignore` entry fits a folder or file and everything in it. `*` stands for part of a name and `**` for any folders. Without a drive, it
is about every drive.

- `init` writes this file with a comment on every setting.
- Every command checks it first. An unknown setting or a value of the wrong type stops with the line number, so
  a typo or bad indentation is never silently ignored.
- Folder patterns need quotes, because `{` and `*` mean something in YAML.

### 5.2 `scan`

Finds the footage and its companion files on a drive, or in a folder of one, and records what each file is and where it is. Free, and only
reads from the drive.

| | |
|---|---|
| **Takes** | `scan <folder> [--redo] [--dry-run]` |
| **Saves** | `files`, the drive, `locations`, `scans` |
| **Skips** | a file already known at that path with the same size, unless `--redo` |
| **Fails if** | the folder cannot be read, its drive has no UUID, or the drive is pulled out |

**What it does**

1. Lists files of the known types, going by file extension alone, and counts everything else by extension, so an unknown
   camera format shows up in the result.
2. Makes the quick fingerprint of each new file (§3.2), one at a time in path order, which suits a spinning disk.
3. Records the drive and each new location. Before every save it asks the file system whether the same drive is still
   there.
4. Marks files that are gone from inside this folder as missing. Files elsewhere and on other drives are left alone, so
   an unplugged drive does not look like lost footage.
5. Reports what is new, moved, copied, back again, missing or unreadable.

Each file is saved as it finishes, so an interrupted scan carries on where it stopped. Only one scan runs at a time in a
project (§3.6).

**Known types** (`core/media.rs`)

| Kind | Extensions |
|---|---|
| video | camera, delivery and proxy formats, such as `mxf`, `mp4`, `mov` |
| audio | such as `wav`, `aif`, `mp3` |
| companion | `xml`, `cpf`, `mif`, `hprj`, `mhl`, `txt`: what cameras and recorders write next to footage, and checksum lists |

- **All are handled alike:** fingerprinted, cataloged, compared, copied and moved. The kind is only for showing them on separate lines,
  and for later steps such as `probe` that need video or audio.
- Companion files are often tiny and can have the same contents, so one file ID can have hundreds of places. Each place is tracked.
- **A scan says nothing about types that were not on the list yet.** The list has a version, saved with each scan (`scans.types`).
  When a type is added the version goes up, and a drive counts as completely scanned again only after a new scan. That
  scan is quick, because known files are not read again. Until then `drives` and `copies` say what is missing.

**What it leaves out**

- Hidden companion files, whose names start with a dot.
- `._` files, where macOS keeps details about another file, even when they are named like media.
- The system's own folders at the top of a drive, including its trash: `.Trashes`, `.Spotlight-V100` and the like. A folder
  somebody named `TRASH` is scanned.
- Links, and folders where another drive is mounted. Both are reported.

**When something cannot be read**

| | What happens |
|---|---|
| A file | reported; what was known there stays; the scan is not complete |
| A folder inside | reported; the rest is cataloged; **nothing** is marked missing, since a file that seems gone may be in there; the scan is not complete |

**Known gap:** a file changed without changing size is not noticed, unless `--redo` is given. A changed or damaged file can
also keep its ID; only a full hash shows it (§3.8).

#### Later: details of each file

**Not built, and no longer part of `scan`**, so that scanning a drive stays quick. A later step will run over the
cataloged files whose drive is plugged in. It will save `probe`, `scene_take`, and `proxy_of` for existing proxies (§5.4), and report
variable frame rate. Where this plan says that another command needs only `scan`, it needs this step too.

**`probe`** — one per file. A few fields everything else relies on, plus all of ffprobe's output.
*Real:*

```json
{
  "type": "video",
  "duration_s": 75.5,
  "recorded_at": "2026-09-28T20:38:00",
  "device": null,
  "video": {"width": 4096, "height": 2160, "fps": "24/1", "frames": 1812,
            "variable_frame_rate": false, "timecode": "21:07:53:02"},
  "audio": [{"sample_rate": 48000, "channels": 2, "codec": "pcm_s16be"}],
  "ffprobe": {"streams": ["…"], "format": {"…": "…"}}
}
```

- A value ffprobe does not report is `null`, never a guess.
- `recorded_at` is the device's own clock, with no time zone. Use a WAV's recorded date and time, **not
  its `TimeReference`**, which is zero on the F3 files looked at and not the time of day on the F6.
- `device` is the model the file names, such as `ZOOM F3`. This camera's MP4s name none.
- Video means a real picture stream, not cover art. Variable frame rate is flagged when ffprobe's two rates
  differ by more than 0.1%.

**`scene_take`** — only if the recorder wrote it. Source: `recorder`. *Real:*

```json
{"scene": "69A", "take": 1, "tracks": ["Tr1"]}
```

This is evidence, not truth: `BADFEM_61A_001.WAV` says scene **24** inside.

**`check` flags:** a file that cannot be probed; variable frame rate; a file with no current location.

**When proxies stand in for originals**, see the setting in §6.4.

### 5.3 `days`

Works out which devices ran on each shoot day and how far apart their clocks are. Free, and uses no
sound or models. What it is used for is not settled; it should help matching later.

| | |
|---|---|
| **Takes** | `days`; the `[folders]` pattern in settings |
| **Saves** | one `day_devices` row per device per day, only when something changed |
| **Fails if** | there is no folder pattern, or it matches no files |

**What it does**

1. **Day:** match the pattern against the end of each file's current path. The folder decides, whatever
   date the file carries: this camera's clock is four hours ahead, so one shoot day covers two dates.
2. **Device:** the recorder model in the file, otherwise the folder name (`LAV 1`). Files carry no serial
   number. Rolls are all one camera, unless a second roll letter (A, B) shows two.
3. **Offset:** for each recorder, subtract each of its start times from every camera start time that day. The
   difference that repeats most, within 10 seconds, is the offset; take its middle value.
4. **If there is no clear winner:** use the same device's nearest clear day, then a pair with matching slates.
   Otherwise leave it unknown for a person.

**`day_devices`** — *real*, Day 21:

| day | device | offset_s | source | value |
|---|---|---|---|---|
| 21 | `Camera A` | 0 | `reference` | `{}` |
| 21 | `ZOOM F3` | 14933 | `start-time vote` | `{"agreed": 31, "of": 36, "runner_up": 6}` |
| 21 | `LAV 1` | *empty* | `no clock` | `{}` |
| 21 | `LAV 2` | *empty* | `no clock` | `{}` |

`offset_s` is what to **add** to that device's clock to get the reference camera's. `69A_001` started at
16:29:10; adding 14,933 seconds gives 20:38:03. `A028C001` started at 20:38:00.

- A wrong name is fixed in the folder pattern or by renaming the folder. Correcting an offset by hand can be added when
  it is needed.
- A file's day and device are worked out from its path when needed, not saved on the file.
- Good to a few seconds: enough to suggest which files belong together, not to sync.

Tried on this drive's saved details: 112 of 127 Zoom files on the four busy days started within 10
seconds of a camera clip, against at most 6 a day for the next-best offset. The pairs were not
checked against slates. Day 19 had only 4 clips and was unclear alone, but agreed with Day 20 to a second.

**`check` flags:** a device with a clock but no offset; a file with no day in any of its locations; a file in two day
folders (this drive has five).

### 5.4 `proxy`

Makes a small editing copy of every camera original that has none. Free. For Premiere.

| | |
|---|---|
| **Takes** | `proxy [path] [--to FOLDER]` |
| **Saves** | a `.mov` file; its own `files`, `locations` and `probe` rows; `proxy_of` |
| **Skips** | originals with a proxy, even if its drive is unplugged (reported); variable frame rate files (reported) |
| **Fails if** | there is not enough disk space for all of them. Nothing is started |

**Where they go:** `proxies/`, or the `--to` folder. The scanned folder's name and the folders inside it are kept,
so two cards that both hold `C0001.MP4` do not collide. An existing file is never overwritten.

```
/Volumes/Bad Feminist 4/MEDIA IN/01_VIDEO/DAY 21/VIDEO/A028/CLIP/A028C001_260928JN.MP4
proxies/Bad Feminist 4/MEDIA IN/01_VIDEO/DAY 21/VIDEO/A028/CLIP/A028C001_260928JN_Proxy.mov
```

**What it does:** encodes to a temporary file, checks frame count, frame rate, timecode and audio against the
original, renames it, then records it. A failed encode leaves nothing behind.

**`proxy_of`** — saved on the **proxy**, pointing at the original. *Real shape, invented IDs:*

```json
{"original": "b3f1…", "preset": "h264-1080"}
```

- It is linked by ID, so either file can be renamed.
- Every other command skips proxies, because they repeat the original.

**Existing proxies.** `scan` links a file named `*_Proxy` when exactly one original has the matching name, now
or earlier, **and** the same frame count, frame rate and timecode. Otherwise it is left unlinked and
reported.

**The `h264-1080` preset:**

| Setting | Value |
|---|---|
| Video | H.264 Main, 8-bit 4:2:0, about 12 Mb/s, a keyframe every 12 frames, `.mov` |
| Size | short side 1080, same shape as the original, never enlarged |
| Frame rate | exactly the original's |
| Timecode | copied explicitly; ffmpeg dropped it from Sony files by default |
| Audio | uncompressed, same streams and channels; none if the original has none |
| Color | untouched, no look baked in; range and matrix set explicitly |
| Mark | small proxy icon at bottom left |

Tested on one 56-second 4096×2160 Sony clip on an M4 Mac:

```bash
ffmpeg -i <original> -i mark.png -filter_complex \
  "[0:v:0]scale=2048:1080:out_range=tv:out_color_matrix=bt709,format=yuv420p[v]; \
   [v][1:v]overlay=40:H-h-40,format=yuv420p[o]" \
  -map "[o]" -map 0:a? -c:v h264_videotoolbox -profile:v main -b:v 12M -g 12 \
  -color_range tv -colorspace bt709 -color_trc bt709 -color_primaries bt709 \
  -c:a pcm_s16le -timecode <original start> -f mov <target>.partial
```

It ran at 4.3× real time, and frame count, timecode, audio channels and picture size matched both
the original and Premiere's proxy. Expect about 5–6 GB per hour of footage. ProRes Proxy was
rejected as the default because the real examples were over twice the size (14.8 GB per hour).

**`check` flags:** an original with no proxy; a proxy that is missing; an unlinked `_Proxy` file.

**Open:** whether our proxies attach in Premiere (§6.7, tested before this is built); Resolve, whose manual
says names must match exactly, so `_Proxy` may not link; how many encodes to run at once.

### 5.5 `transcribe`

Writes out the speech in every file that has sound. Only the words: it is told nothing about slates.

| | |
|---|---|
| **Takes** | `transcribe [path] [--model NAME]` |
| **Saves** | one `transcript` per file |
| **Skips** | proxies; files with no sound; files with a transcript from the chosen model |
| **Fails per file if** | the model still fails after retries, or returns something in the wrong shape |

**What it does:** makes a small mono copy of the sound (16 kHz FLAC, about 1 MB a minute), checks its length
matches the original, sends it, and saves the result.

- Each file is done alone, before any syncing. Camera and recorder often hold the same speech; that is cheap,
  and useful for matching later.
- All tracks in a file are mixed together. A single microphone can be added later if a line is hard to hear.
- The F3 writes each track as its own file, `69A_001_Tr1` and `_Tr2`, so both are transcribed.
- Speech stays in the language spoken and is never translated.

**`transcript`** — *made up:*

```json
{
  "text": "Sixty-nine apple, take one. Mark. ¿Dónde estabas? I was waiting for you.",
  "segments": [
    {"start": 6.2,  "end": 8.9,  "speaker": "1", "text": "Sixty-nine apple, take one. Mark."},
    {"start": 21.4, "end": 22.6, "speaker": "2", "text": "¿Dónde estabas?"},
    {"start": 23.1, "end": 24.8, "speaker": "3", "text": "I was waiting for you."}
  ],
  "words": [
    {"start": 6.21, "end": 6.55, "text": "Sixty-nine"},
    {"start": 6.60, "end": 6.98, "text": "apple"}
  ],
  "prompt_version": 1
}
```

- **`segments` are always there.** If a model gives only words, we group them at pauses and changes of
  speaker.
- **`words` is `null`** when the model gives no word times. Later steps must work without it.
- `speaker` is a label within this file only, or `null`. Speaker 1 here is not speaker 1 elsewhere.
- **No speech:** `{"text": "", "segments": [], "words": null, "prompt_version": 1}`. This counts as finished.

**`check` flags:** a file with sound and no transcript.

**Cost:** this drive holds about 25 hours of sound, so roughly $5–10.

### 5.6 `slate find`

Finds **where** every slate is. It does not say what they read.

| | |
|---|---|
| **Takes** | `slate find [path] [--by sound\|picture] [--model NAME]`; both by default |
| **Saves** | one `slate_found` per slate, or one row saying there are none |
| **Skips** | proxies; files already searched that way by the chosen model |
| **Fails per file if** | the model fails, or names a time or frame that does not exist |

**By sound** (files with a transcript): sends the transcript's segments and times to the `read` model and asks for every slate
announcement. A model rather than fixed rules, because slates may be called in English or Spanish.

**By picture** (camera clips): takes one small frame per second, lays out about 12 to a **contact sheet**, each marked with its frame number
(§5.13), and asks the `look` model which frames show a slate. Neighbouring frames are joined into one find. The
whole clip is searched, so slates at the end and several takes in one clip need no special handling.

The two searches do not depend on each other. Files without a transcript are reported as waiting, not failed.

**`slate_found`** — *made up*, two rows for `A028C001`:

| source | start_s | end_s | value |
|---|---|---|---|
| `sound:gemini/gemini-helium` | 6.2 | 8.9 | `{"words": "Sixty-nine apple, take one. Mark."}` |
| `picture:gemini/gemini-helium` | 3.0 | 9.0 | `{"frames": [72, 96, 120, 144, 168, 192, 216]}` |

**None found:** `start_s` and `end_s` empty, value `{"none": true}`. This counts as finished.

**`check` flags:** a camera clip where neither search found a slate. A sound file without one is not flagged,
because room tone and wild tracks have none.

**Cost:** 6.2 hours of video is about 1,900 sheets; the cost is unmeasured, but expected to be a few dollars. A slate shown for less than a second can fall between two frames; the sound may still
catch it. Frame size and frames per sheet are settled in testing, since a crowded sheet can hide a small
slate.

### 5.7 `slate read`

Reads each slate found: what it says, and the moment it closes.

| | |
|---|---|
| **Takes** | `slate read [path] [--by sound\|picture] [--model NAME]`; both by default |
| **Saves** | one `slate_read` per slate, per way of reading |
| **Skips** | finds already used in a reading of that kind by the chosen model |
| **Fails per file if** | the model fails, or the original is not connected |

Finds within about 5 seconds of each other are treated as one slate, **whichever way they were found**. Then
each way reads it if it can:

| | By sound (any file with sound) | By picture (camera clips) |
|---|---|---|
| **What it says** | scene and take from the transcript's words around that point | two full-quality frames a second, all sent together (§5.13, part 4) |
| **When it closes** | our own detector finds the spike in the original sound near the slate (part 6) | every frame, on contact sheets (part 5) |
| **Precision** | well within a frame | the nearest frame |

So a slate only heard still tells the picture reader where to look, and a slate only seen tells the clap
detector where to listen. The clap is never searched for without a slate.

**`slate_read`** — *made up*, two rows for `A028C001`:

By sound, source `sound:gemini/gemini-helium`:

```json
{
  "scene": "69A", "take": 1, "roll": null,
  "text": "Sixty-nine apple, take one. Mark.",
  "closes_s": 9.4127,
  "claps": [{"at_s": 9.4127, "score": 0.94}, {"at_s": 11.0312, "score": 0.38}],
  "finds": [812, 813],
  "confidence": 0.9
}
```

By picture, source `picture:gemini/gemini-helium`:

```json
{
  "scene": "69A", "take": 1, "roll": "A028",
  "text": "BAD FEMINIST / ROLL A028 / SCENE 69A / TAKE 1",
  "closes_s": 9.4167,
  "upside_down": false,
  "finds": [812, 813],
  "confidence": 0.95
}
```

- `text` is exactly what was said or written. `scene` and `take` are our reading of it: `"69A"` and `1`.
- **Anything unreadable is `null`.** The model is told not to guess. A slate that was seen but not
  heard still gets a sound row, with a clap and no scene.
- `finds` are the `slate_found` rows used. A new find elsewhere leads to a new reading.
- The model is **not** shown the scene list, so it is not nudged towards a listed scene. `check` compares
  with the list afterwards.
- The clap time comes only from our detector, never from the model.
- The frames and a short sound clip are kept in `work/slates/<file ID>/` for a person to check (§2.3).

**Special cases**

| Case | Result |
|---|---|
| Second sticks | the last strong clap before the scene starts is `closes_s`; the others stay in `claps` |
| Slate at the end | read the same way; `upside_down` is true if it was held that way |
| Soft sticks, no clap heard | sound `closes_s` is `null`; the picture gives the frame |
| No sound (MOS) | picture only |

**`check` flags**

- sound and picture disagree on scene or take
- they disagree on the closing moment by more than 2 frames
- the slate disagrees with the recorder's own `scene_take`
- the scene is not in the scene list, if there is one
- neither way could read the scene

**Free cross-check for English slates**, using fixed rules on the same words:

```
SLATE    := "scene" SCENE_ID ["take"] TAKE_NUM
SCENE_ID := <number> [<letter> | <phonetic_word>]
TAKE_NUM := <number>
```

1. Find a `scene` trigger (accept `seen`, `scenes`, `sean`).
2. Take the following ~6 words.
3. Spoken numbers → digits (`twelve` → 12, `forty seven` → 47).
4. Phonetic table: `apple|alpha|able → A`, `baker|bravo|baby → B`, `charlie → C`,
   `david|delta → D`, `easy|echo → E`, `fox|frank → F`, …
5. Homophone table: `for|four → 4`, `to|too|two → 2`, `won|one → 1`, `ate|eight → 8`,
   `tree|three → 3`, `sex|six → 6`.
6. **Fuzzy-match against the scene list** (`strsim`, ratio ≥ 0.85). No list → accept but halve
   confidence.

### 5.8 `describe`

A short description of each camera clip, for people to read and search, and a hint for grouping.

| | |
|---|---|
| **Takes** | `describe [path] [--model NAME]` |
| **Saves** | one `description` per camera clip |
| **Skips** | proxies; clips already described by the chosen model |
| **Fails per file if** | the model fails, or answers outside the fixed choices |

**What it does:** takes one frame every 10 seconds, at most 12 spread across the clip, puts them on one contact sheet and asks once. It
uses the same saved frames as `slate find`, so whichever runs second does not decode the video again. The prompt says to ignore the slate and crew.

**`description`** — *made up:*

```json
{
  "setting": "interior",
  "time_of_day": "night",
  "shot_size": "medium",
  "angle": "eye level",
  "framing": "steady",
  "location": "small kitchen with green tiles",
  "people": [{"looks": "woman, long dark hair, red jacket"}, {"looks": "man, grey shirt"}],
  "summary": "Two people argue across a kitchen table at night."
}
```

| Field | Fixed choices |
|---|---|
| `setting` | interior, exterior, both, unclear |
| `time_of_day` | day, night, dawn or dusk, unclear |
| `shot_size` | wide, full, medium, close, insert, varies, unclear |
| `angle` | eye level, high, low, overhead, varies, unclear |
| `framing` | steady, changes, unclear. Frames 10 seconds apart cannot show how the camera moves |

The wording of the other fields will vary between clips, so nothing should depend on two matching. Comparing clips
directly is later work (§9.3).

**`check` flags:** nothing.

### 5.9 `check`

Lists problems. Free, saves nothing, and works them out fresh each time.

| | |
|---|---|
| **Takes** | `check [path]` |
| **Prints** | one entry per problem, most serious first |
| **Exit code** | 0 even when it finds problems; look at the list |

A step that has not been run at all is one line ("transcribe: 633 files to do"), not hundreds of problems.

*Made up:*

```json
{
  "problem": "slate_sound_picture_disagree",
  "file": "b3f1…",
  "path": "…/DAY 21/VIDEO/A028/CLIP/A028C004_260928….MP4",
  "at_s": [5.1, 9.8],
  "sound": {"row": 840, "scene": "69A", "take": 4},
  "picture": {"row": 841, "scene": "69A", "take": 1}
}
```

Every check is listed with its command above.

### 5.10 `show`

Prints everything known about one file. Free, saves nothing.

| | |
|---|---|
| **Takes** | `show <path or ID> [--kind KIND] [--all]` |
| **Prints** | where it is, its day and device, proxies, and the current answer of each kind |
| **Fails if** | nothing matches, or a shortened ID matches several files |

`--all` adds older answers. *Partly real, shortened:*

```json
{
  "file": "b3f1…",
  "locations": [{"drive": "Bad Feminist 4", "plugged_in": true,
                 "path": "MEDIA IN/01_VIDEO/DAY 21/VIDEO/A028/CLIP/A028C001_260928JN.MP4"}],
  "day": "21", "device": "Camera A",
  "proxies": ["90cd…"],
  "annotations": {
    "probe": {"row": 1, "source": "ffprobe 9.1", "value": {"duration_s": 75.5, "…": "…"}},
    "slate_read": [
      {"row": 830, "source": "sound:gemini/gemini-helium",   "value": {"scene": "69A", "take": 1, "…": "…"}},
      {"row": 831, "source": "picture:gemini/gemini-helium", "value": {"scene": "69A", "take": 1, "…": "…"}}
    ]
  }
}
```

### 5.11 `annotate`

Saves a correction from a person or an agent. Free.

| | |
|---|---|
| **Takes** | `annotate <path or ID> <kind> <json> [--start S --end S] [--as human]` |
| **Saves** | one annotation, with the source `agent`, or `human` with `--as human` |
| **Fails if** | the kind is unknown, the JSON has the wrong shape, or the times are outside the file |

An agent uses `--as human` only to record what a person told it. The source is only a record of
who said it; it does not change which answer counts.

*Correct a misread slate:*

```
secondsticks annotate "…/A028C004_260928….MP4" slate_read '{"scene": "69A", "take": 4}' --start 5 --end 10
```

*Say that a clip really has no slate, so `check` stops listing it:*

```
secondsticks annotate "…/A033C014_261004JJ.MP4" slate_found '{"none": true}'
```

- A slate correction needs `--start` and `--end`. It replaces both the sound and picture readings of the
  slate at that time. Other slates in the file are untouched.
- Fields left out keep the model's value, so correcting the take does not lose the clap time.
- Nothing is deleted: `show --all` still lists the original readings.
- The latest answer counts, so running `slate read --redo` on that file afterwards replaces the correction.

### 5.12 `undo`

Takes back everything one run saved. Free.

| | |
|---|---|
| **Takes** | `undo` to list recent runs; `undo <run>` to take one back |
| **Removes** | every row that run added, of any kind |
| **Fails if** | later rows depend on it, such as transcripts of files that a scan added, or readings made from its finds. It lists the runs to undo first |

```
$ secondsticks undo
2026-12-26T19:12:40.118Z   slate_read     18 rows, 9 files
2026-12-26T18:04:11.220Z   transcript      9 rows, 9 files
2026-12-26T17:50:02.904Z   scan           27 files, 27 locations, 1 drive, 1 drive_detail, 1 scan
```

- It copies the database file first.
- It refuses runs that copied or renamed files on a drive (§3.6).
- It only changes the database. Proxies, frames and other files stay where they are, and the next `scan` links those proxies again.

### 5.13 Inside the commands

The harder steps are separate parts with their own interface, so each can be tested and improved alone.
Parts marked **pure** take values and return values: no files, no models.

| Part | Used by |
|---|---|
| 1. Frame store | everything that looks at pictures |
| 2. Contact sheet | `slate find`, `slate read`, `describe` |
| 3. Group finds | `slate read` |
| 4. Read the board | `slate read` |
| 5. Find the closing frame | `slate read` |
| 6. Clap detector | `slate read` |

**Parts 4, 5 and 6 and the spoken words do not depend on each other**, so they run at the same time.

**Only the command touches the database.** It reads rows, runs the parts, and saves new rows. The parts just hand
results to each other. For `slate read`:

```
  read slate_found rows from the database
    │
  3. group finds            rows → list of slates
    │
    ├─ 4. read the board    opens the video, asks the model → scene, take, text
    ├─ 5. closing frame     opens the video, asks the model → frame number
    ├─ 6. clap detector     sound samples → possible claps
    └─ spoken words         asks the model about the transcript → scene, take
    │
  save slate_read rows to the database
```

Frames are always named by **frame number**, never by seconds, so there is no rounding between a proxy and its
original. A proxy is only used once its frame count is known to match (§5.4).

#### Part 1: Frame store

| | |
|---|---|
| **In** | file, frame numbers, size (`small` or `full`) |
| **Out** | one image per frame number |

- `small` is about 480 pixels wide, from the proxy if there is one. `full` comes from the original, shrunk only to
  what the model accepts.
- **Every image is kept** in `work/frames/<file ID>/<size>/<frame>.jpg`. Asking again returns the saved one.
- It asks ffmpeg for all missing frames of a clip at once, since starting it for each frame is slow.
- This is a cache, not part of the database. Deleting `work/` loses nothing but time. The file ID is the
  fingerprint, so a saved image can never belong to a changed file.
- For this drive, one small frame per second is about 22,000 images: a rough guess is 1 GB.

#### Part 2: Contact sheet

| | |
|---|---|
| **In** | file, a list of frame numbers |
| **Out** | one image, such as `work/sheets/b3f1…/0-264-step24.jpg` |

- Up to about 12 frames, each with its **own frame number** printed large on it. The model answers with those numbers,
  which are used as they are.
- A number that is not on the sheet is an error, which catches most misreadings.
- Sheets are built from the frame store and saved too, mainly so that a person can look at them.
- **What is shared:** `describe` needs a frame every 10 seconds, and `slate find` already has one every second.
  The sheets differ, because they show different frames, but the frames are the same files.

#### Part 3: Group finds (pure)

| | |
|---|---|
| **In** | every current `slate_found` row of one file |
| **Out** | a list of slates: start, end, and the finds behind each |

Finds that overlap or are within 5 seconds of each other become one slate. A slate may have been heard, seen or both.
It opens no files, asks no model and saves nothing. It only compares times:

1. Sort the finds by start time. The first one starts a slate.
2. If the next find starts no more than 5 seconds after the current slate ends, add it, and extend the slate's
   end if the find ends later.
3. Otherwise it starts a new slate. Repeat to the end of the list.

*Made up:*

- **In:** heard at 6.2–8.9 s; seen at 3–9 s; seen at 70–76 s
- **Out:** slate 1 at 3–9 s, heard and seen; slate 2 at 70–76 s, only seen

#### Part 4: Read the board

| | |
|---|---|
| **In** | one slate from part 3, seen or only heard |
| **Out** | scene, take, roll, exact text, upside down or not; or "no slate visible" |

Take the slate's whole time plus 2 seconds either side. Send **two full-quality frames for every second** of it, as
separate images in one question. Some will be blurred or show no slate; the model uses the ones it can read.

#### Part 5: Find the closing frame

| | |
|---|---|
| **In** | the same stretch of the clip |
| **Out** | a frame number, or none |

Put **every frame** of the stretch on contact sheets, in order, and ask in one question for the first frame where the
sticks are shut after being open. Ten seconds at 24 fps is 240 frames, or 20 sheets.

The model is not told about any clap heard in the sound, so the two times are independent and can check each
other.

**Simple on purpose.** Image models are cheap, so both parts send more than is strictly needed instead of choosing
frames cleverly. Reduce it only if testing shows a real cost or that fewer images read better.

#### Part 6: Clap detector (pure)

| | |
|---|---|
| **In** | sound samples, sample rate, and the time range to search |
| **Out** | possible claps, best first: `[{"at_s": 9.4127, "score": 0.94}, …]`, or an empty list |

Works on the original sound at full quality, from 3 seconds before the slate to 3 seconds after, plus half a second
before that for comparison:

```
1. Biquad high-pass at 2 kHz (RBJ cookbook, Direct Form II transposed)
2. Envelope: rectify + one-pole smoothing, fast attack / slow release
3. Peak-pick on the envelope
4. Per candidate, compute:
     attack_slope   : envelope rise over preceding 5 ms
     crest_factor   : peak / RMS over surrounding 200 ms
     hf_ratio       : energy above 2 kHz / below  (broadband proxy)
     pre_silence    : RMS of preceding 500 ms vs file median
     decay_rate     : envelope fall over following 50 ms
5. Score. Return a RANKED LIST, never a single answer.
```

Build it directly in Rust, like everything else, and tune it against the development takes (§6). If it needs looking at,
have it write its measurements to a file and plot those. Add frequency
analysis only if it confuses claps with other sharp sounds.

### 5.14 `drives`

Lists the drives seen so far, plugged in or not, and says what each is for. Free.

| | |
|---|---|
| **Takes** | `drives` to list them; `drives role <name or UUID> main\|backup\|retired` to set a role |
| **Saves** | a role, only if it changed |
| **Fails if** | no known drive has that name, or several do. It lists their UUIDs |

- For each drive: name, role, whether it is plugged in, when the whole of it was last completely scanned, and how many files it
  holds, counted by path.
- A drive becomes known when it is scanned.

### 5.15 `copies`

Says which files are backed up. Free, saves nothing, and works with every drive unplugged.

| | |
|---|---|
| **Takes** | `copies [--gaps]` |
| **Prints** | files and bytes in each group below, the drives and their last full scans, and warnings |

Every file is in exactly one group. Copies are counted **by drive, never by path**: two on one drive are lost together.

| Group | Meaning |
|---|---|
| `verified` | on main and backup, and full hashes of a copy on each match (§3.8) |
| `matched` | on main and backup, going by the quick fingerprint only |
| `conflict` | on main and backup, but full hashes of the file have not all agreed |
| `main_only` | on main drives only, even if on several of them |
| `ignored` | on main drives only, and everywhere there on the `ignore` list (§5.1). No backup will have it |
| `backup_only` | on backup drives only |
| `no_role` | not on both, and on a drive with no role, which could be either |
| `retired_only` | on retired drives only, which do not count as copies |
| `nowhere` | cataloged once, but on no drive now |

Video and audio are shown apart from companion files, in the same groups. A file is a companion going by its newest name.

**It counts contents, not places.** If two folders have the same small XML file and the backup has it once, `copies` calls it backed
up. `plan` (§5.17) is what says whether every place in a source has its match on the backup.

It also counts, across the groups, files with several copies on one drive, files whose full hashes disagree, and files by number of
drives. It compares the size of all different files on main drives with what the backup drives can hold.

- **`--gaps`** lists the main-only files by drive and folder, and then the ignored ones under a heading of their own. With `--json` it lists each file too.
- **It only knows what scans saw.** "Not backed up" is said only when there is a backup drive and every one has been completely
  scanned, with no unfinished scan since. Until then it says "not found on a backup so far".
- It warns about every drive that was never completely scanned, was scanned before all the known types were on the list, or has no role.

### 5.16 `verify`

Reads cataloged files in full, from the drive itself, and saves the full hash of each copy (§3.8). Free, and only reads from the
drives.

| | |
|---|---|
| **Takes** | `verify [folder or drive...] [--redo] [--dry-run]`. A drive is its name or UUID. With none, every connected drive |
| **Saves** | `checks` |
| **Skips** | a copy already checked since it appeared at that path, unless `--redo` |
| **Fails if** | a named drive is not plugged in, a named folder has nothing cataloged, or another command is writing |

**What it does**

1. Takes the list of files from the catalog, not from a new look at the drive. It does not notice new files: scan first.
2. Reads each drive's files one at a time in path order, and different drives at the same time. Reading and hashing also
   overlap, so the slower of the two sets the pace.
3. Checks that each file still has the size and quick fingerprint in the catalog. If not, it reports "changed since the last
   scan" and saves nothing for it.
4. Asks the file system whether the same drive is still there, then saves, after every file. One thread does all the saving.
5. Compares with every earlier check of the same file, on any drive.

**Stopping.** Ctrl-C is safe at any time and loses at most the file being read on each drive. Run it again and it carries on. The
exception is `--redo`, which starts from the beginning; name folders to do it in parts. `scan` and `verify` cannot run at the same
time in one project (§3.6).

**When full hashes disagree** it says so at once and again at the end, lists every check of that file, and exits 1. It never says
which copy is bad, because the hashes do not show that. Disagreements found earlier are listed on every run, for the whole catalog,
and also exit 1: the log keeps them even after the copy has been replaced.

**When something goes wrong**

| | What happens |
|---|---|
| A file cannot be read | reported; the rest goes on |
| A drive disappears | that drive stops; the others go on |
| The save fails | everything stops |

- **`--dry-run`** reads up to 512 MB of the largest waiting file on each drive to measure its speed, and works out the time from
  that. A spinning disk gets slower towards its end, so the real time can be longer.
- It keeps the Mac awake with `caffeinate` until it ends. Closing a laptop's lid can still put it to sleep.
- Progress is shown for each drive: files, bytes, speed and time left. In a log it is one line a minute.
- **Speed:** 1,150–1,230 MB/s on a 6 GB test file on the Mac's own SSD, against 850–950 when reading and hashing took turns.
  Hashing alone runs at about 1,200–1,400, so an external drive is the limit, not the hashing.

### 5.17 `plan`

Says what would make the target folders of a backup match its sources, and writes that down. Free. It reads only the settings and
the catalog, so it works with every drive unplugged, and changes nothing on any drive.

| | |
|---|---|
| **Takes** | `plan <name>`, a name under `backups` in the settings (§5.1) |
| **Writes** | `out/plan-<name>-<digest>.json`. The same plan always gives the same file |
| **Prints** | each pair and when both sides were last scanned; files and bytes in place, to move, to rename and to copy; leftovers by folder; conflicts |
| **Fails if** | a folder involved is not completely known, or an `ignore` entry fits no cataloged file |

- **The wanted tree** is every cataloged file in the source folders, at the same path in the target folder, less those on the ignore list.
- **A folder is completely known** if a scan of it, or of a folder above it, finished with nothing unreadable, for all file types
  known now, and no later scan of any part of it was left unfinished. If not, the comparison would be wrong, so there is no plan.
- **Filename changes are counted apart** from files that only change folder.
- **With leftovers or conflicts it exits 2.** The file is still written, to be studied, but `apply` refuses it.
- Files on the target that the ignore list covers are not leftovers. They stay.
- The targets must be drives with the role `backup`, and no drive can be both a source and a target.
- The file has every action in order, as `from`, `to`, size and file ID, and a digest of its own contents, so that one that was cut
  short or edited is noticed.

### 5.18 `apply`

Carries out a plan file, and nothing else. **The only command that changes a footage drive.** It never deletes, never overwrites, and never changes
a source.

| | |
|---|---|
| **Takes** | `apply <plan file> [--yes]` |
| **Saves** | after each action: the new location; for a copy also two `checks`, of the source and of the copy |
| **Skips** | actions already done |
| **Refuses** | a plan with leftovers or conflicts, or one that was edited; a target that is not marked `backup`, or not APFS or HFS+ |

**Before it starts**

1. Works out which actions are left, from the catalog and from what is on the target.
2. Looks at the target: is there room, less 1% of the drive up to 10 GB, and is anything in the way? If not, or if so, it stops.
3. Shows the totals, with filename changes apart, and which drives are missing. A person types `yes`. Without a terminal it
   needs `--yes`, for an agent whose person has approved this plan.

**A copy**

1. Opens the source for reading and checks its size and quick fingerprint.
2. Makes a hidden partial file in the target folder, `.secondsticks-partial-…`, which `scan` never catalogs.
3. Reads the source once, past macOS's memory, hashing and writing at the same time.
4. Checks that the source did not change, and that its full hash is the same as in every earlier check of that file, on any drive.
5. Copies the dates and extended attributes. If that fails it says so, and the copy still counts.
6. Has the drive save everything (`F_FULLFSYNC`), reads the copy back from the drive, and compares.
7. Gives it its name, which fails if anything has that name, and has the drive save that.
8. Saves the location and both checks together.

**A rename** checks the file's size and quick fingerprint, renames it in one step that fails if the new name is taken, has the drive save it, and
adds a location that points at the old one, so its checks still count (§3.8).

**Finding things.** Everything is opened from a handle on the top of the drive, never by its full path, and no link is followed. If the drive is pulled
out the handle fails, so nothing can be written to the Mac's own disk. The volume's UUID is asked for before each action.

**When something goes wrong**

| | What happens |
|---|---|
| A file changed since the scan, or something is in its way | skipped and reported; the rest go on |
| A copy reads back differently | reported loudly. The bad copy is kept as `.secondsticks-mismatch-…`, and nothing is copied to that place until a person deletes it |
| The source's full hash is not what it was | not copied; `verify` helps to find which copy is damaged |
| A drive is missing or pulled out | its actions wait for the next run |
| Ctrl-C | the copy under way is given up; run it again to carry on |
| Killed, or the power fails | the same. A finished file that was not saved yet is found by its samples and counts as there, but not as read in full |

A partial file left behind is replaced when that copy starts again, and that is the only file it ever removes. If a new plan no longer copies to that
place, the partial file stays until a person deletes it.

## 6. Development Space and Testing

A local copy of part of one real film, *Bad Feminist*, with its Premiere projects. Development never touches the
drives and works with them unplugged. **Not created yet.**

It has two halves, because the two kinds of work need different footage:

| | Footage | Used to build and test |
|---|---|---|
| **Originals** | a few camera files, about 16 GB | `scan` on real camera files, `proxy`, attaching proxies in Premiere |
| **Proxies** | ten complete shoot days, about 97 GB | everything else: transcripts, slates, days, matching, sync |

### 6.1 Layout

`~/secondsticks-dev/`, about 113 GB of a 120 GB limit. Outside the repo, because footage must never be committed, and outside
`~/Documents`, which may sync to iCloud. The Mac had 230 GB free.

```
~/secondsticks-dev/
├── pristine/            ← copied once, checked, then read-only
│   ├── originals/       ← a few camera files, with their sound and existing proxies
│   ├── days/            ← ten days: proxies as camera files, and all their sound
│   ├── premiere/        ← the project files
│   └── truth/           ← the answer key (§6.3)
└── run/                 ← working copy; break it freely
```

- **`dev-setup`** copies into `pristine/`, checks each copy, and only reads from the drives.
- **`dev-reset`** rebuilds `run/` from `pristine/`. On this Mac's disk these are instant clones that take no space
  until changed.
- **The existing proxies sit in two flat folders.** `dev-setup` puts each into `DAY n/roll/` using its original's path
  in the Premiere project, so `days` can be tested.

### 6.2 What to copy

**Ten complete days**, because clock offsets and shooting order only make sense with a whole day. Synced takes are
those in the answer key.

| Round, day | GB | Synced takes | Why |
|---|---|---|---|
| 1, day 5 | 10.2 | 25 | round 1; camera and recorder clocks do not agree simply |
| 1, day 11 | 10.7 | 23 | round 1, 3 scenes |
| 2, day 2 | 8.3 | 45 | 6 scenes, some lavs |
| 2, day 3 | 10.2 | 52 | 10 scenes |
| 2, day 6 | 11.2 | 29 | many lavs |
| 2, day 15 | 10.6 | 48 | 9 scenes, 23.976 fps |
| 2, day 17 | 4.4 | 21 | small; good for everyday runs |
| 2, day 20 | 10.8 | 40 | 6 scenes; originals available |
| 2, day 21 | 11.3 | 35 | two lavs without clocks; originals available |
| 2, day 22 | 9.7 | 16 | lavs, long recordings, two takes with doubtful sync |
| **Total** | **97.4** | **334** | 46 scene numbers |

**Originals:** the seven renamed and split-roll clips from day 23 (`A033C006`, `C007`, `C008`, `C014`, `A031C036`, `C037`,
`A032C027`), under 5 GB, plus one take from each of days 19–23, about 10.6 GB. With them: their sound, their proxies,
the five `BADFEM_61A`/`61B` files that say scene 24 inside, and three duplicate `BADFEM_39` files.

**Premiere projects:** `BAD FEMINIST.prproj` (round 1) and `BAD FEMINIST 2 ROUND.prproj` (round 2).

**All 32 days** are tested at the end by running on the editing drive itself, read-only. It holds proxies and sound for every synced
take, so nothing more needs copying. The 22 days not copied are also the fairest test, because nothing was
tuned on them.

### 6.3 The answer key

The takes were already synced by hand in Premiere. Those sequences tell us which files belong together, how they line up,
and the scene and take.

**What is there:** 816 synced takes over 32 days (9 in round 1, 23 in round 2), 113 scenes. One ordinary sequence per
take, named `scene_take`, in a folder per scene, with one camera and one to four sound files. The edit then uses them as
multicam clips.

**How it is read:** the project file is compressed XML. For each clip in a sequence, take its start on the timeline and its in-point
in the file. The offset (§9.5) is the sound file's start on the timeline minus the camera's, corrected for in-points.
*Real,* scene 68 take 2, day 22:

| File | Starts at (s) | Offset (s) |
|---|---|---|
| `A029C006_260930BL.MP4` | 7.167 | |
| `68_002_Tr1.WAV` | 0.000 | −7.167, recorder first |
| `00453_Lav2-41.WAV` | 7.042 | −0.125 |
| `00412_Lav1-57VO.WAV` | 6.958 | −0.208 |

**How far to trust it.** Each pair was compared by matching the sound itself:

| Result | Takes |
|---|---|
| every sound file confirmed | 718 |
| some confirmed | 32 |
| only the clocks agree | 42 |
| not confirmed | 19 |
| probably wrong | 5: `130_3`, `17B_4`, `46_3`, `142B_1`, `62A_1` |

- **It is only good to about 2 frames.** Editors sync to whole frames; half of the confirmed ones are within 17 ms and 99% within 84 ms.
  So a result within 2 frames counts as right, and the key cannot show whether we do better than that.
- Use confirmed takes for scoring. A person should look at the 5 doubtful ones; they are also a good test of whether we notice bad sync.
- **Scene and take come from the sequence names, not from recorder tags,** which match them in only 588 of 792 takes.
  They have not been compared with the slates themselves.
- Nine names in round 2 appear twice, so a take is identified by its day as well.

A first extraction exists and gave these numbers. `dev-truth` will redo it as a script in the repo and save the result in
`truth/`, never in the repo.

### 6.4 What is scored

| Question | Compared with the key |
|---|---|
| **Slates** | is each clip's scene and take right, by sound, by picture, and together? |
| **Offsets by day** | is each recorder's clock offset within a few seconds of what its synced takes show? |
| **Matching** | are the right files grouped? Count both missed and wrong files |
| **Sync** | how many are within 2 frames? |
| **Honesty** | of the ones that are wrong, how many did `check` flag? |

The last matters most: a wrong answer that was flagged costs a minute, one that was not costs trust in everything else.

**Running on proxies.** The proxies here stand in for camera files that are on other drives, so:

- A setting, `proxies_as_originals: true`, makes `scan` treat a `_Proxy` file as the original when its original is
  not known. Otherwise every command would skip it (§5.4). It also helps anyone working away from the main drive.
- **A proxy's recorded date is when the proxy was made**, not the shoot. Its timecode is the original's, so `days` uses the timecode as the
  camera's clock and the folder for the day.
- Slates are harder to read on a proxy than on a 4K original, so results should be no worse on originals. Compare the two on the few
  originals copied.

### 6.5 Choosing models

On the development footage, once `scan` and both Gemini adapters exist.

**Transcription.** About 15 short clips: English, Spanish, mixed, boom, lav, noisy camera sound, slates, and one
without speech. Run `gemini-transcribe-1`, `gemini-helium` and the larger `gemini-4-neon`. Someone who
speaks both languages corrects one transcript per clip by ear, starting from different models across the clips so none is favoured.
Compare wrong words by language, slate numbers, words invented over silence, time error and cost.

Gemini 4 did better than an older Gemini transcription model on the user's other projects, in less common
languages. This film is English and Spanish and that model has been replaced, so it needs testing again.

**Slates.** Compare models, and later a local agent, on slates found, slates missed, and scene and take read
correctly. Also use this to settle frame size and frames per sheet.

A confident wrong slate is worse than none, so those count most.

### 6.6 Automated tests

- **Every command, twice:** the second run adds no rows, except one in `scans` for a scan, and makes no paid calls.
- **`scan`:** rename, move, copy, delete, restore and replace files between scans, including one of two copies.
  Annotations must stay attached.
- **`undo`:** after any command, the database matches a copy made before it; refused when later rows depend on it.
- **`days`:** a changed clock mid-day, too few clips, a device with no clock, clips that cross midnight.
- **`proxy`:** interrupt an encode, delete a proxy, two originals with one name, no sound, a rotated clip.
- **Slates:** second sticks, slate at the end, soft sticks, no sound, several slates in one clip, no slate.
- **Clap detector:** a generated clap at a known position, found to within one sample.
- **Plans (§2.4):** random trees on a disk in memory that refuses to overwrite, stopped after every step and planned again.
- **`apply`:** the same scenarios on folders and, by hand, on APFS and HFS+ disk images: killed at every stage, a full disk, a target pulled
  out, a source that changes, a copy that reads back wrong, swaps and chains. Sources are hashed before and after.
  `cargo test image_ -- --ignored --test-threads 1`
- **Failures:** damaged and empty files, WAVs with no metadata, a model that returns nonsense or refuses.
- **ffmpeg can report success after writing a truncated file.** Always compare the output's length with the
  original's, and fail if they differ by more than a frame.

### 6.7 Testing proxies in Premiere

The project copy is a duplicate of the round 2 project and refers to all 169 clips on the footage
drive. It stores **absolute paths** to the real drives, so if they are connected it will open the
real media. To keep the test isolated:

- Work on the copy in `run/premiere/`. Never open the crew's project files.
- **Eject the footage and editing drives first.**
- Turn off "Write XMP ID to Files on Import", which writes into media files.
- Most of the film will be offline. That is expected.

What to find out:

1. Does the project open on its own? It came from inside a Premiere Production.
2. Can the copied clips be relinked to `run/originals/`?
3. **Can our proxies be attached in place of the existing ones?**
4. Does attaching one find the rest, including across subfolders? If not, use a flat folder
   (§5.4).
5. With proxies on and then off, do picture, audio and existing cuts stay lined up?
6. Repeat 3–5 in a new, empty project, which is how a new film would start.

This needs a person at Premiere. Record the answers here.

### 6.8 Order of work

1. Write `dev-setup`, `dev-reset` and `dev-truth`; create the space.
2. Build `init`, `scan`, `show`, `check`, `annotate` and `undo`. Test on both halves.
3. Make a few proxies by hand with the §5.4 command and do the Premiere test. Then build `proxy`.
4. On proxies: `days`, `transcribe` (choose the model, §6.5), `slate find`, `slate read`, `describe`, adding
   their checks to `check`. Score slates and offsets.
5. Design and build matching and sync, scored against the key.
6. Run everything on all 32 days from the editing drive.

---

## 7. Technical Setup

- **Rust** (stable, 1.80+), one binary for Apple Silicon and Intel Macs, with a short `sticks` alias. Installed with Homebrew.
- **ffmpeg and ffprobe 6.0 or newer**, checked at startup.
- **Libraries:** `rusqlite`, `blake3`, `clap`, `serde`, a maintained YAML reader (`serde_yaml` is no longer maintained), `reqwest`, `tokio`, `rayon`, `biquad`, `strsim`,
  `quick-xml`, `thiserror`, `anyhow`, `tracing`.
- **Not used:** `symphonia` (we read WAV files ourselves), `dasp-rs` (breaks single-binary builds).
- WAV sound is read natively: 24-bit and **32-bit float**, which every recording on the surveyed drive uses. Other
  formats go through ffmpeg.
- ffmpeg work and model calls have separate limits on how many run at once.

**Use:** run it each night on that day's footage, so a problem such as mumbled take numbers is found while there
are shoot days left to fix it.

---

# Part 2 — Later work

**Still needed for a good catalog:** §8 and §9, including sync and the script. **After it:** §10 and §11. Expect all of it to
change once Part 1 has run on real footage.

## 8. Segmenting Continuous Rolls

**The unit of matching is `take ↔ (file, time_range)`, not `take ↔ file`.**

Devices differ in rolling discipline. The Zoom may stop and start per take while a Rode lav
rolls continuously across eight takes. A naive file-to-file join cannot express this.

For each audio file, produce **segments**:

1. Seed boundaries at every slate found (§5.6), at its clap where there is one.
2. Refine using sustained silence (>3 s below the file's noise floor + 6 dB).
3. A segment should contain at most one slate.
4. A file with exactly one slate and no long internal silence is a single segment spanning the
   whole file (the per-take case).

Emit segments as first-class objects with `(file, start_sample, end_sample)`. Everything
downstream operates on segments.

---

## 9. Matching

Deciding which files belong to the same take. **To be redesigned.** Likely direction:

1. Pair files that overlap in time, using the clock offsets from `days` (§5.3). One long recording can pair with
   several clips.
2. Check each pair with slates. Agreement is accepted, disagreement is flagged.
3. Place devices with no clock, such as the lavs, by slate, file order, length and dialogue.
4. Ask a person about the rest.

Results relate several files to each other, so they need their own table, not annotations.

### 9.1 Matching by dialogue

**Word timing** — a strong tool for this problem, and free once transcripts exist. Take the word onset sequence from each segment, find the
constant offset maximizing alignment, score by fraction of words matching within ~150 ms.

Why it works where other methods fail:
- Robust to microphone character, because it operates on *semantic events*, not signal shape. A
  chest lav and a boom disagree about spectrum but agree about when words start.
- **Discriminates between takes of the same lines.** Text similarity cannot — take 3 and take 7
  of a scene contain identical words. But delivery timing differs between takes. The
  inter-onset interval sequence is effectively a performance fingerprint.

Caveat: this needs word times (§5.5), and their accuracy is unmeasured until the test in §6.5, so
keep tolerance generous and require enough words (≥20) before trusting the score.

### 9.2 Matching by order

For a device with no clock, line its files up with the camera's in order, allowing gaps on both sides: the device
was off for a take, or recorded something the camera did not. One wrong slate is then outvoted by its
neighbours. Needleman–Wunsch alignment does this.

### 9.3 Comparing neighbouring clips

Compare each camera clip with the next one from the same camera, in shooting order. That is about 170
comparisons for the drive surveyed, not every clip against every other, and needs no clocks to agree
between devices. Put frames from both clips on one sheet and ask: same camera setup, and if not, what
changed?

| Framing | Slate | Likely meaning |
|---|---|---|
| same | same setup, next take | normal |
| changed | new setup | normal |
| changed | same setup | slate not updated? flag |
| same | new setup | slate wrong or misread? flag |
| same | missing or unreadable | probably another take of the previous setup |

Flag, never correct: a moving camera or a small reframe can look like a new setup.

**Embeddings** (a vector per clip, compared by similarity) are a later option for searching a whole
film for shots that look alike. They are not needed for comparing neighbours, give a score without a
reason, and can be made from the proxies at any time.

### 9.4 Confidence

A score exists to tell the editor which few takes to look at, so it must be honest. Never inflate it to make a run
look clean. Take numbers within a scene should mostly rise in recording order, and the same scene and take on
two camera clips flags both.

### 9.5 Sync

```
offset_seconds = clap position in the camera file − clap position in the sound file
```

Both are positions within their own file. **Positive means the camera rolled first.** With no clap in the
sound, use the frame where the sticks close, and say so.

**Without a usable clap: match the sound itself.** Compare the camera's own sound with the recorder's and find the
shift where they fit best. The user has built this on another project and it worked well, so reuse what was learned
there. Not needed yet, but likely an easy addition:

- It fills in takes with no clap: soft sticks, a missed slate, a slate only one device caught.
- It can check a clap: both methods should give the same shift.
- The clock offsets (§5.3) keep it small. It compares only files already thought to belong together, and
  searches only a few seconds either way, not a whole day against a whole day.
- It needs camera sound, so it cannot help silent clips.
- Record which method gave each result, and flag weak matches.

### 9.6 The script

> **Stub.** A process of its own, to design later. It runs after matching and before the catalog is finished.

The script is both a check on everything and another source of information:

- **Check:** do the scenes on the slates exist in the script, and does what was said match that scene?
- **Fill gaps:** dialogue can suggest the scene of a file whose slate is missing or unreadable. It gives the scene, not
  the take.
- **Coverage:** which scenes have no footage?
- **Help earlier steps:** character names for transcription, and the scene list that `check` uses, could both come from it.

Like everything else, it suggests and flags; it does not overrule a slate or a person.

To settle then: file formats (PDF, Final Draft, Fountain), script revisions, how scene numbers on the slate
relate to the script's (69A may be a shot of scene 69 or a scene of its own), improvised lines, and lines in
two languages.

---

## 10. Left Out for Now

- **Listening for slates** the transcript missed, with an audio model. Add it to `slate find` if too many are missed.
- **Clap search with no slate nearby.** A spike alone could be a door. If matching pairs an unlabelled file, look
  for its clap at the matching time.
- **Organising files into folders:** a use case of §2.4 that still needs its own wanted tree.
- **Offload reports.** Resolve 21 writes an `.mhl` and `md5sums.txt` per cloned folder. Reading them could prove
  an offload was exact.
- **Sony camera XML files**, which hold extra camera details.
- **Camera RAW** (BRAW, R3D), which ffmpeg cannot decode. Use camera-made proxies if they exist.
- **Variable frame rate.** `scan` reports it, and proxies and sync refuse it: it causes slow drift that looks like bad sync.
  If ever needed, convert to a constant rate before ingest.

---

## 11. Into Premiere

### 11.1 The plugin

**A separate module: a Premiere plugin** that reads an export of the catalog and builds the project from it: bins,
attached proxies and synced takes. Not designed yet. To find out first: what Premiere's current plugin
interface can do, above all attaching proxies and placing clips.

If the plugin works, the XML route below is not needed for Premiere, though it may still serve Resolve. It is kept
until then.


The export code exists and works from an older manifest format. It predates the database and needs revising.

**Known problems in that code:**

- Every camera is placed at frame 0, so a second camera cannot be synced.
- A camera clip can hold only one take, and clips are looked up by filename.
- The early `scan` fills in missing values with defaults, stops entirely at one variable frame rate file, and saves nothing.
  Replace it, do not extend it.

### 11.2 Whole frames

The XML can only place things on whole frames, which costs up to half a frame: 21 ms at 24 fps. The exact offset is
kept, and the rounding is always reported. An option could write shifted copies of the sound for exact sync, never
touching the originals.

### 11.3 `manifest.json`

A readable export for other tools, made on demand and never edited. The current shape is in
`src/core/model.rs` and will change once takes are designed.

### 11.4 `dailies.xml` — FCP7 XML (xmeml)

**Primary deliverable. Target xmeml, not FCPXML** — Premiere cannot import `.fcpxml` directly;
Adobe's own docs point users at a third-party converter. xmeml is what both Premiere and Resolve
read natively.

**One sequence per take, bins by scene.** Do **not** author Premiere "merged clips" — that's a
Premiere-internal concept, and authoring it via XML is where round-trips get flaky and duplicate
media references appear. Premiere automatically creates bin clips for clips inside an imported
sequence, so bin organization comes free.

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE xmeml>
<xmeml version="5">
  <project>
    <name>DAY_03 Dailies</name>
    <children>
      <bin>
        <name>Scene 12A</name>
        <children>
          <sequence id="seq-12A-3">
            <name>12A_3</name>
            <duration>3178</duration>
            <rate><timebase>24</timebase><ntsc>TRUE</ntsc></rate>
            <media>
              <video><track>
                <clipitem id="ci-1">
                  <name>A001C0023_250714_R1AB.mov</name>
                  <start>0</start><end>3178</end>
                  <in>0</in><out>3178</out>
                  <rate><timebase>24</timebase><ntsc>TRUE</ntsc></rate>
                  <file id="f-1">
                    <name>A001C0023_250714_R1AB.mov</name>
                    <pathurl>file:///Volumes/SHOOT/DAY_03/A001C0023_250714_R1AB.mov</pathurl>
                    <rate><timebase>24</timebase><ntsc>TRUE</ntsc></rate>
                    <duration>3178</duration>
                  </file>
                </clipitem>
              </track></video>
              <audio><track>
                <clipitem id="ci-2">
                  <name>ZOOM0041_Tr1.wav</name>
                  <start>123</start><end>3301</end>
                  <in>0</in><out>3178</out>
                  <file id="f-2">
                    <name>ZOOM0041_Tr1.wav</name>
                    <pathurl>file:///Volumes/SHOOT/DAY_03/AUDIO/ZOOM0041_Tr1.wav</pathurl>
                  </file>
                </clipitem>
              </track></audio>
            </media>
          </sequence>
        </children>
      </bin>
    </children>
  </project>
</xmeml>
```

**Positioning rules:**

- Video at `start=0`, `in=0`.
- Audio at `start = round(offset_seconds × fps)`.
- If a computed `start` is **negative** (the recorder rolled first), set `start=0` and trim the source
  in-point instead: `in = round(−offset_seconds × fps)`. Never emit negative `start`.
- One audio track per segment. Each lav gets its own track.
- Absolute percent-encoded `file://` URLs.
- `<ntsc>TRUE</ntsc>` for 23.976/29.97, `FALSE` for 24/25/30.
- Low-confidence takes go in a `_REVIEW` bin, not under their scene.

### 11.5 `metadata.csv` — Resolve

```csv
File Name,Scene,Shot,Take,Description,Comments,Good Take
A001C0023_250714_R1AB.mov,12A,12A,3,"Scene 12A Take 3","conf 0.96; 2 devices agree",
```

### 11.6 XMP sidecars (`--emit-xmp`)

One `<basename>.xmp` per file, `xmpDM` namespace. Premiere and Bridge read these natively, so
scene/take is visible before importing anything. **Sidecars only** — never write XMP into media.

```xml
<x:xmpmeta xmlns:x="adobe:ns:meta/">
  <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
    <rdf:Description rdf:about=""
      xmlns:xmpDM="http://ns.adobe.com/xmp/1.0/DynamicMedia/">
      <xmpDM:scene>12A</xmpDM:scene>
      <xmpDM:shotName>12A_3</xmpDM:shotName>
      <xmpDM:logComment>Take 3 — confidence 0.96</xmpDM:logComment>
    </rdf:Description>
  </rdf:RDF>
</x:xmpmeta>
```

### 11.7 `review.html`

Served by an embedded `axum` server (`rust-embed` for assets) — one binary, no build step. For
every `needs_review` item show: the slate frame if one was found, every device's ASR reading
side by side with disagreements highlighted, the transcript snippet, the proposed label
(editable), and the ordering context (neighboring takes) so the person can see why it was
flagged.

Corrections are saved with `annotate` (§5.11). Re-run `secondsticks emit` to regenerate the
XML. **Human correction is a metadata edit, never a timeline edit** — the whole payoff of keeping
the store as source of truth.

---

## Appendix — Reading on sound matching

For §9.5. Known weak spots of matching whole shoot days by sound alone are lavs as the reference and
repeated takes of the same dialogue; Syncaila's own documentation suggests splitting projects because of the second.
Comparing only likely pairs avoids most of this.

- **SyncSink / Panako** (Six & Leman, "Synchronizing Multimodal Recordings Using Audio-To-Audio Alignment", 2015).
  GPL: read it, do not copy its code.
- Wang's 2003 paper on audio fingerprinting.
- Google's work on synchronising many recordings of one event.
