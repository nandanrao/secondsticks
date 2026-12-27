# secondsticks — Plan

Second Sticks builds a reliable catalog of everything shot on an independent fiction film: what each file is,
where it is, what is said in it, what it shows, and which slate it carries. An agent runs it and a person
checks the result. A separate Premiere plugin will later bring the catalog into the edit.

> **The name.** "Second sticks" is what the 2nd AC calls when the first clap is fluffed and the slate
> has to be struck again. The tool is a second pass at the sticks.

**How to read this**

- **Part 1 (§1–7)** is the current design, from finding files to synced takes. §5 has the interface of every command.
- **Part 2 (§8–11)** is later work, not yet redesigned.
- Every command in §5 is built, but `sync` is about to be replaced by the layout in §5.14. How well each did on real footage is in §6.4. Not yet tried in Premiere: our proxies
  (§6.7) and the export (§5.17).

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
- everything the tool could not settle has an answer, or a person has seen it

### 1.2 Non-goals

- **Not the way into Premiere.** That is a separate module, a Premiere plugin that reads the finished
  catalog (§11). It can be built and changed without touching this one.
- **Not an offload tool.** It catalogs footage that has already been copied.
- **Not a renamer.** It never changes source files.
- **Not an agent.** It is the set of tools an agent uses.
- **Not for documentaries** or other work shot without slates.
- **Not a fixer of broken footage**, such as variable frame rate. It reports it.

### 1.3 Who it is for

The user's own films first. Folder layouts, languages and models stay settings, so other films can use it later.

### 1.4 Rules that never bend

| Rule | Why |
|---|---|
| Never rename, move or change a source file | Premiere matches proxies by filename, and changes break offload checksums. People may rename or move files themselves; a rescan recognises them |
| Generated files stay out of the media folders | They can be deleted and rebuilt |
| The database only gains rows (one exception, §3.6) | Nothing learned or decided is lost |
| Running something twice changes nothing the second time | Safe to repeat, and paid work is not repeated |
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
  DECISIONS    which files belong together,       sync, pair
    │          how they line up,
    │          each take's scene and number       takes
    │
  SCRIPT       check it all against the script,   script check            (later)
    │          and fill gaps
    │
  CATALOG DONE ─────────────────────────────────────────────────────────────────
    │
  PREMIERE     bins, proxies, synced takes        export; separate plugin (later)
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
| [`scan`](#52-scan) | a media folder | files, locations, `probe`, `scene_take` |
| [`days`](#53-days) | `scan`, folder pattern | `day_devices` rows |
| [`proxy`](#54-proxy) | `scan` | proxy files, `proxy_of` |
| [`transcribe`](#55-transcribe) `$` | `scan` | `transcript` |
| [`slate find`](#56-slate-find) `$` | `transcript` for sound, `scan` for picture | `slate_found` |
| [`slate read`](#57-slate-read) `$` | `slate_found` | `slate_read` |
| [`describe`](#58-describe) `$` | `scan` | `description` |
| [`sync`](#514-sync) | `scan`; better with `days`, `slate_found` and `slate_read` | `pairs` rows |
| [`pair`](#515-pair) | a clip and a sound file | one `pairs` row |
| [`takes`](#516-takes) | `sync`, `slate_read` | nothing; lists every take and what is in doubt |
| [`export`](#517-export) | the same as `takes` | files in `out/` for Premiere and Resolve |
| [`show`](#510-show) | whatever exists | nothing; prints what is known |
| [`annotate`](#511-annotate) | a file | one annotation |
| [`undo`](#512-undo) | an earlier run | nothing; removes what that run saved |

`days`, `proxy`, `transcribe`, `slate find --by picture` and `describe` need only `scan`, so they can
run in any order. A proxy, if there is one, is used for small frames because it is quicker to read.

### 2.2 Rules every command follows

- **They share only the database**, so any one can be rerun or replaced alone.
- **`[path]`** is a folder or one file. Without it, the command covers the whole film.
- **Finished work is skipped.** `--redo` runs it again and keeps the old result.
- **One bad file does not stop the rest.** The command reports it and carries on. Nothing is saved for it, so it is
  still unfinished and the next run picks it up.
- **A run reports everything still unsettled** in what it covers, not only what is new (§5.9).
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
| 1 | it ran, but some files failed |
| 2 | it could not run: no project, bad settings, missing key |

`run` is the time stamped on every row the command wrote (§3.6).

### 2.3 Settling what a run could not

Each command reports what it could not settle (§5.9), and `show` gives everything known about one file. Then either
run a step again, perhaps with another model, or save the right answer with `annotate`. `undo` takes back a whole run.
Once there is an answer, the next run no longer reports it.

**What an agent may do alone**

| Alone | Ask the person |
|---|---|
| run the steps in order | anything that spends more than an agreed amount |
| run again to pick up files that failed | sound and picture disagree on a slate |
| try another model on an unclear slate | a file seems to be in the wrong day or scene |
| report progress and cost | any answer the evidence does not settle; replacing or undoing anything a person said |

This table will become a short guide shipped with the tool, so an agent in the Claude desktop app knows how
to work. Its Claude Code side can run the commands directly; ordinary chats would need a small connector later.

**The person needs to see and hear what they are deciding.** `slate read` therefore keeps the frames it read and
a short sound clip around each slate, in `work/slates/`. `show` and the report give their paths.

---

## 3. The Database

One SQLite database per **film**, covering every shoot day, card and drive. It lives in the film's
project folder, not on a footage drive.

```
EXAMPLE_FILM/                ← project folder
├── secondsticks.db          ← everything known; back this up
├── secondsticks.yaml        ← settings
├── proxies/                 ← can be rebuilt
├── work/                    ← saved frames, contact sheets, slate clips. Can be rebuilt
├── out/                     ← exports (§11)
└── logs/
```

### 3.1 Tables

| Table | Holds |
|---|---|
| `files` | what exists |
| `locations` | where each file has been |
| `annotations` | everything learned about a file |
| `day_devices` | which devices ran on a shoot day, and how their clocks differ |
| `pairs` | which sound file was recorded during which clip, and how they line up |

```sql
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

CREATE TABLE pairs (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  clip_id     TEXT NOT NULL REFERENCES files(id),
  sound_id    TEXT NOT NULL REFERENCES files(id),
  together    INTEGER NOT NULL,   -- 0 = they do not belong together after all
  offset_s    REAL,               -- how far into the clip the sound starts; NULL = unknown
  source      TEXT NOT NULL,      -- sound, slate, clock, human, agent
  value       TEXT NOT NULL,      -- JSON: the evidence, and a confidence
  created_at  TEXT NOT NULL
);
```

Rows are only ever added. The newest `pairs` row for a clip and a sound file is the current answer. `pairs` came with
version 2 of the database; an older one is upgraded when it is next opened, which only adds the table.

### 3.2 `files`

- The ID is a full BLAKE3 hash: identical contents are the same file, wherever they are and
  whatever they are called. Changed contents are a new file.
- It is a true identity, so it also proves that a copy is exact, and it survives losing the
  database: a rescan gives every file the same ID.
- The cost is one full read per file. Disk speed is the limit: about 27 minutes for a real
  703 GB drive at the 420–440 MB/s measured on it. Working day by day keeps this small.

### 3.3 `locations`

An append-only log of where each file has been. A row is written only when something changes.

A file can be in several places at once, so each path is tracked on its own: **the newest row for a
file and path says whether the file is still there.** Two copies, one deleted, the other renamed:

| path | missing | recorded_at | What happened |
|---|---|---|---|
| `/SHOOT_01/A.MP4` | 0 | Oct 5 | first seen |
| `/SHOOT_02/A.MP4` | 0 | Oct 6 | a copy appears |
| `/SHOOT_01/A.MP4` | 1 | Oct 9 | that copy was deleted |
| `/SHOOT_02/A.MP4` | 1 | Oct 12 | renamed: gone from the old name |
| `/SHOOT_02/B.MP4` | 0 | Oct 12 | found under the new one |

A file that comes back gets a new row with `missing = 0`. A file is truly missing only when it has
no current location. If a path now holds different contents, the old file is missing there and the
new file is present.

A file moved to another drive looks like a copy until the old drive is scanned again. Anything
about to use a file checks that it is still at that path first.

### 3.4 `annotations`

One row per thing learned.

- **Each kind has one shape**, defined in §5 and checked by the code on every read and write, because
  SQLite does not check JSON. A field that is not known is `null`; leaving it out is an error.
- **The latest row is the current answer,** whoever or whatever made it. Older rows are kept.
- **Several slates:** a file can hold several, so for `slate_found` and `slate_read` the current answer
  is every row that no later run has covered. A row replaces older ones about the same stretch of time, and one
  about the whole file replaces them all.
- **Sound and picture are two questions.** This is the one place where the source matters. A search or reading by
  sound replaces only older ones by sound, and the same for picture, so the two stand side by side whichever ran
  first. An answer from a person or an agent replaces both. A search that finds nothing never hides a slate a person
  gave.
- **Finished work:** a kind is done for a file when it has a row from the source that would be used now.
- **`source`** says what made it: `ffprobe 9.1`, `gemini/gemini-helium`, `human`, `agent`. Slate rows add
  how: `sound:gemini/gemini-helium`, `picture:gemini/gemini-helium`.
- **`start_s` and `end_s`** are seconds from the start of that file. Both empty means the whole file.
- **Confidence** goes inside `value`; scores from different sources cannot be compared.

### 3.5 Views and indexes

```sql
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

CREATE VIEW proxies AS
SELECT value ->> 'original' AS original_id,
       file_id              AS proxy_id,
       value ->> 'preset'   AS preset
FROM annotations AS a
WHERE kind = 'proxy_of'
  AND id = (SELECT max(id) FROM annotations
            WHERE file_id = a.file_id AND kind = 'proxy_of');
```

Only the latest link counts, so a new one does not leave a proxy with two originals.

`current_locations` can return several rows per file, one per copy. `proxies` leaves paths out so
that each proxy appears once.

**Read through the views.** Code outside the store asks for `proxies` and `current_locations`; it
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
DELETE FROM pairs       WHERE created_at  = :run;
DELETE FROM locations   WHERE recorded_at = :run;
DELETE FROM files       WHERE created_at  = :run;
```

No run edits older rows, so this puts the database back as it was before that run, and the previous answers become the latest
again. It is the only time rows are deleted. Timestamps have milliseconds, and two commands may not write at once, so
no two runs share one.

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
  fingerprinted with BLAKE3 yet, and long ones are shortened.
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
  name: Example Film
  languages: [en, es]
  vocabulary: [Ana, Sam]          # names and terms, helps transcription
  scenes: scenes.txt             # optional: valid scenes, one per line

folders:                         # how offloads are laid out (§5.3)
  camera: "01_VIDEO/DAY {day}/*/{roll}/CLIP"
  sound: "A02_AUDIO/DAY {day}/**"

models:
  transcribe: gemini/gemini-helium   # starting point; the test in §6.5 decides
  read: gemini/gemini-helium
  look: gemini/gemini-helium

proxies_as_originals: false      # true when the camera files are elsewhere (§6.4)
```

- `init` writes this file with a comment on every setting.
- Every command checks it first. An unknown setting or a value of the wrong type stops with the line number, so
  a typo or bad indentation is never silently ignored.
- Folder patterns need quotes, because `{` and `*` mean something in YAML.

### 5.2 `scan`

Finds the video and audio in a folder, and records what each file is and where it is. Free.

| | |
|---|---|
| **Takes** | `scan <folder>` |
| **Saves** | `files`, `locations`; annotations `probe`, `scene_take`, and `proxy_of` for existing proxies |
| **Skips** | a file already known at that path with the same size |
| **Fails if** | the folder, or any folder inside it, cannot be read, or it had media before and now has none, as when a drive is unplugged. Otherwise its files would look missing |

**What it does**

1. Finds video and audio, ignoring everything else.
2. Fingerprints new files by reading them in full.
3. Records each new location, and marks files that are gone from inside this folder as missing. Files
   elsewhere are left alone, so an unplugged drive does not look like lost footage.
4. Probes new files, and reads the scene, take and track names a recorder wrote.
5. Links existing proxies (§5.4).
6. Reports what is new, moved, copied, missing, unreadable or variable frame rate.

Each file is saved as it finishes, so an interrupted scan carries on where it stopped. Missing files are marked last, after
looking at the folder a second time.

A file that can be read but not probed is still recorded, without a `probe`, so the next scan tries it again and
reports it again. `--redo` reads and probes everything again.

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

**Reports as unsettled:** a file that cannot be read or probed (as failed); variable frame rate; a file last seen in this
folder that is not anywhere now; a `_Proxy` file with no original.

**When proxies stand in for originals**, see the setting in §6.4.

**Known gap:** a file changed without changing size is not noticed. A `--verify` option could reread
everything later.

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
2. **Device:** the recorder's own name in the file, otherwise the folder name (`LAV 1`). Zoom files give only a model; the
   MixPre files from round 1 include a serial number, so two of them stay apart. Rolls are all one camera, unless a
   second roll letter (A, B) shows two. A file with no picture is never a camera.
3. **Offset:** for each recorder, subtract each of its start times from every camera start time that day. The
   difference that repeats most, within 10 seconds, is the offset; take its middle value.
   A winner is clear with at least 5 starts agreeing and at least twice as many as the next best. Tracks saved as
   separate files count once.
4. **If there is no clear winner:** use the same device's nearest clear day, if at least half as many of this day's own starts
   fit it as fit the best guess. Later, use a pair with matching slates (needs `slate read`). Otherwise leave it unknown for a person.

**`day_devices`** — *real*, Day 21:

| day | device | offset_s | source | value |
|---|---|---|---|---|
| 21 | `Camera A` | 0 | `reference` | `{}` |
| 21 | `ZOOM F3` | 14933 | `start-time vote` | `{"agreed": 31, "of": 36, "runner_up": 6}` |
| 21 | `LAV 1` | *empty* | `no clock` | `{}` |
| 21 | `LAV 2` | *empty* | `no clock` | `{}` |

**`no clock` is wrong for these lavs.** Their files' dates are a clock, and `sync` will use it (§5.14).

`offset_s` is what to **add** to that device's clock to get the reference camera's. `69A_001` started at
16:29:10; adding 14,933 seconds gives 20:38:03. `A028C001` started at 20:38:00.

- A wrong name is fixed in the folder pattern or by renaming the folder. Correcting an offset by hand can be added when
  it is needed.
- A file's day and device are worked out from its path when needed, not saved on the file.
- Good to a few seconds: enough to suggest which files belong together, not to sync.

`value` also says which `camera_clock` was used: `date`, or `timecode` for proxies standing in (§6.4). Timecode has no date,
so a day that crosses midnight has two differences a day apart; the one more files share is saved. At 23.976 fps a
timecode day lasts 86,486.4 seconds.

**Result on the ten development days**, against the answer key (`dev-score`):

| Day | `days` | Key | Apart (s) |
|---|---|---|---|
| R1 5 | unknown | takes disagree | |
| R1 11 | −54989.2 | −54993.8 | 4.6 |
| R2 2 | −372.6 | −380.7 | 8.1 |
| R2 3 | −373.0 | −382.3 | 9.3 |
| R2 6 | −379.9 | −390.6 | 10.7 |
| R2 15 | 16718.2 | 16710.5 | 7.7 |
| R2 17 | −69675.3 | −69683.7 | 8.4 |
| R2 20 | 16683.7 | 16684.0 | −0.3 |
| R2 21 | 16725.3 | 16719.3 | 6.0 |
| R2 22 | 16727.3 | 16720.1 | 7.2 |

- The gap is nearly always the same way, because sound is usually started some seconds before the camera, and start times cannot show that.
- Round 1 day 5 has no answer to find: that camera's timecode only ran while recording. With originals, their recorded date may do.

Tried on this drive's saved details: 112 of 127 Zoom files on the four busy days started within 10
seconds of a camera clip, against at most 6 a day for the next-best offset. The pairs were not
checked against slates. Day 19 had only 4 clips and was unclear alone, but agreed with Day 20 to a second.

**Reports as unsettled:** a device with a clock but no offset; a file with no day in any of its locations; a file in two day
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
/Volumes/FOOTAGE 1/MEDIA IN/01_VIDEO/DAY 21/VIDEO/A028/CLIP/A028C001_260928JN.MP4
proxies/FOOTAGE 1/MEDIA IN/01_VIDEO/DAY 21/VIDEO/A028/CLIP/A028C001_260928JN_Proxy.mov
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

The icon is drawn by ffmpeg itself (a small P), so there is no picture file to ship. The idea was tested first on one
56-second 4096×2160 Sony clip on an M4 Mac:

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

**Reports as unsettled:** an original it could not make a proxy for; a proxy that is missing.

**Built and checked** on 12 originals: same frame count, frame rate, timecode, sound and size as Premiere's own proxies.
Undoing a run leaves the proxy files on disk; the next `scan` links them again.

**Open:** whether our proxies attach in Premiere (§6.7, still to do); Resolve, whose manual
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

**Reports as unsettled:** nothing beyond files that failed.

**How it is sent**

- **The loudest moment is turned down to just under full scale.** 32-bit float recordings go well above it: 20 of 90
  sampled files did, by up to 25 dB, and would have been distorted.
- Every channel is added together by number. Otherwise ffmpeg takes six microphones for surround sound and drops one.
- The copy goes to Google's file store and is deleted right after the answer. Requests say `store: false`; without
  it Google keeps them for up to 55 days.
- Eight files at once, but only one read from the drive at a time.
- Busy answers are tried again for about a minute. No credit, a refused key, or a limit that does not pass stops the run, since
  every other file would fail too. What is finished is already saved.
- A file that is silent from start to end is saved as having no speech, and never sent: two of three models made up a
  word for one.
- A time that is backwards, or past the end of the file, fails the file: the model made it up.
- A failed answer is charged for too, and counted in the cost.

**Cost:** the ten development days hold 40 hours of sound (1,090 files). `--dry-run` estimates $8 with `gemini-transcribe-1`,
$24 with `gemini-helium` and $80 with `gemini-4-neon`.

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

"None found" replaces only older finds made the same way (§3.4), so one search never hides what the other found.

**`slate_found`** — *made up*, two rows for `A028C001`:

| source | start_s | end_s | value |
|---|---|---|---|
| `sound:gemini/gemini-helium` | 6.2 | 8.9 | `{"words": "Sixty-nine apple, take one. Mark."}` |
| `picture:gemini/gemini-helium` | 3.0 | 9.0 | `{"frames": [72, 96, 120, 144, 168, 192, 216]}` |

**None found:** `start_s` and `end_s` empty, value `{"none": true}`. This counts as finished.

**Reports as unsettled:** a camera clip where neither search found a slate. A sound file without one is not reported,
because room tone and wild tracks have none.

**Cost:** measured on the ten development days: $8.41 by picture (424 clips), $3.10 by sound (1,090 files). A slate shown for less than a second can fall between two frames; the sound may still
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
  "text": "EXAMPLE FILM / ROLL A028 / SCENE 69A / TAKE 1",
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
- The model is **not** shown the scene list, so it is not nudged towards a listed scene. The
  report compares with the list afterwards.
- The clap time comes only from our detector, never from the model.
- The frames and a short sound clip are kept in `work/slates/<file ID>/` for a person to check (§2.3).

**Special cases**

| Case | Result |
|---|---|
| Second sticks | the clap that marks the take is the strongest one near the end of the announcement (part 6); the others stay in `claps` |
| Slate at the end | read the same way; `upside_down` is true if it was held that way |
| Soft sticks, no clap heard | sound `closes_s` is `null`; the picture gives the frame |
| No sound (MOS) | picture only |

**Reports as unsettled**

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

**Reports as unsettled:** nothing.

### 5.9 What a run reports as unsettled

There is no separate command for finding problems, and problems are not stored. A command that looked and could not
tell saves that as its answer, such as an empty offset or `{"none": true}`, and its report says so.

**The rule:** a report lists everything still unsettled in what the run covered, whether this run found it or an
earlier one did. Finished work is skipped, so running a command again is a quick and free way to see where it stands.

- It is worked out from the saved answers each time, so nothing can go out of date. An answer saved with `annotate` settles it.
- Each command decides this for its own answers. One that compares several kinds of answer, such as `slate read` with
  the recorder's label, reports where they disagree.
- It does not change the exit code. Only files that failed do.
- The reason a file failed is printed, not stored. The next run tries again and prints it again. For paid commands,
  decide when building `transcribe` whether that is good enough.

*Made up, from `slate read`:*

```json
"disagree": [{
  "file": "b3f1…",
  "path": "…/DAY 21/VIDEO/A028/CLIP/A028C004_260928….MP4",
  "at_s": [5.1, 9.8],
  "sound": {"row": 840, "scene": "69A", "take": 4},
  "picture": {"row": 841, "scene": "69A", "take": 1}
}]
```

Each command's section says what it reports.

### 5.10 `show`

Prints everything known about one file. Free, saves nothing.

| | |
|---|---|
| **Takes** | `show <path or ID> [--kind KIND] [--all]` |
| **Prints** | where it is, its day and device, proxies, and the current answer of each kind |
| **Fails if** | nothing matches, or a shortened ID matches several files |

`--all` adds older answers. *Shortened:*

```json
{
  "file": "b3f1…",
  "locations": ["/Volumes/FOOTAGE 1/MEDIA IN/01_VIDEO/DAY 21/VIDEO/A028/CLIP/A028C001_260928JN.MP4"],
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

Saves an annotation given by a person or an agent. Free.

It is an annotation like any other: nothing about it depends on what was there before, or on who gave it.

| | |
|---|---|
| **Takes** | `annotate <path or ID> <kind> <json> [--start S --end S] [--as human]` |
| **Saves** | one annotation, with the source `agent`, or `human` with `--as human` |
| **Fails if** | the kind is unknown, the JSON has the wrong shape or a field is missing, or the times are outside the file |

An agent uses `--as human` only to record what a person told it. The source is only a record of
who said it; it does not change which answer counts.

*Say what a misread slate really says:*

```
secondsticks annotate "…/A028C004_260928….MP4" slate_read \
  '{"scene": "69A", "take": 4, "roll": null, "closes_s": 9.41}' --start 5 --end 10
```

*Say that a clip really has no slate, so `slate find` stops reporting it:*

```
secondsticks annotate "…/A033C014_261004JJ.MP4" slate_found '{"none": true}'
```

- A slate needs `--start` and `--end`. The new row replaces every older reading of the slate at that time. Other
  slates in the file are untouched.
- **Give the whole answer.** Nothing is copied from the older one. A missing field is an error that shows what is
  needed, so a clap time cannot be lost by accident. For a slate that is `scene`, `take`, `roll` and `closes_s`;
  the other fields say how it was read, and are optional.
- Nothing is deleted: `show --all` still lists the original readings.
- The latest answer counts, so running `slate read --redo` on that file afterwards replaces an answer given here.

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
2026-12-26T17:50:02.904Z   scan           27 files, 27 locations, 27 probe, 8 scene_take
```

- It copies the database file to `backups/` first.
- An answer can be undone while a newer one of the same kind exists, since the newer one does not rest on it.
- A later `days` run counts as depending on any scan before it, since offsets come from every file's place and clock.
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

Ask twice. First show **four frames a second** on contact sheets, and ask for the last open and first shut frame. Then
send **every frame between those two**, as separate images, and ask which is the first one fully shut. One question
with every frame on sheets was tried first; the frames were too small to judge.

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

**Which clap marks the take:** of the claps scoring at least 0.4, one from 2 seconds before the announcement ends to half
a second after it counts in full. Further away, its score halves for every second. The best one is `closes_s`. The
clapper loader says "mark" and claps, so the end of the words is the best guide.

Built directly in Rust, like everything else, and tuned against the development takes (§6). If it needs looking at,
have it write its measurements to a file and plot those. Add frequency
analysis only if it confuses claps with other sharp sounds.

### 5.14 `sync`

Lays out each shoot day: puts every recording from every device on one timeline, then lines up sound and picture exactly.
Free, and needs nobody watching.

> **Agreed on 27 December 2026, not built yet.** What the program does today is at the end of this section, with why it is
> being replaced.

| | |
|---|---|
| **Takes** | `sync [path]`. Always does whole shoot days |
| **Saves** | `placements`, `day_devices` and `pairs` rows, only where the answer changed |
| **Never changes** | anything a person or an agent said with `pair`. The layout has to fit around it |
| **Fails per file if** | its sound cannot be read, or decodes to the wrong length. It can still be placed by its clock |

#### The day

The day is worked out as a whole. Files are never matched one pair at a time.

| Word | Meaning |
|---|---|
| **Device** | one row of the day: a camera, a recorder or a lav, with the kind of clock it has |
| **Recording** | one press of record. Tracks saved as separate files (`_Tr1`, `_Tr2`) are one recording |
| **Shift** | what to add to a device's own clock to get the time of day |
| **Mark** | a slate or a clap at a moment inside a recording |
| **Window** | the earliest and latest a recording can have started |
| **Take** | a stretch of the day. For each take, every device is **on**, **off** or **unknown** |

**Picture each device as a strip of paper** with its recordings marked on it. The device's own clock fixes the gaps
between them. Whole strips slide until they line up.

One rule covers every device: *place in the day = own clock + shift*. The kind of clock only decides how the shift may change
from one recording to the next.

| Clock | Where it comes from | How the shift may change |
|---|---|---|
| Time of day | timecode, a recorder's start time, or the file's date | stays the same. Saying that someone changed the clock is allowed, but costs points |
| Runs only while recording | timecode where clips start exactly as the last one ends | only grows: some unknown time passes between recordings |
| File numbers only | the lengths of the earlier files, added up | the same as above |
| Nothing | | each file alone, by its slate only |

**A lav's clock is its file's date.** These lavs write no time inside the file, but the date the file was last modified is the moment
the recording stopped, so it started that many seconds earlier. Careless copying destroys these dates, so:

- `scan` saves the date the first time it sees a file, before anything can change it.
- Dates that make one device record two things at once, or that break its file order, are not believed.

**Never broken:** a device makes one recording at a time, its recordings stay in the order of their file numbers, and tracks of one
recording move together.

#### Steps

1. **Read each clock** and decide its kind. A few impossible times are set aside; if there are many, that clock is not used.
2. **Choose a reference:** the best time-of-day clock, a camera if possible.
3. **Find each device's shift.** Every pair of matching slates votes for a shift, and so does every pair of starts. Votes within
   8 seconds count together, once per recording. The best few shifts go on to the next step.
4. **Choose the best arrangement of the whole device.** Each recording has a few possible places, with points for how well each fits. A
   dynamic programme finds the best path through them in shooting order. It may leave recordings out, or pay for a changed clock.
   One misread slate is then outvoted by the rest of the device.
5. **Do steps 3 and 4 twice,** so that the first devices gain from what the later ones showed.
6. **Give every recording a window.** One with no place must have started between its neighbours.
7. **Listen,** as below. Sound never changes the order.
8. **Ask for a second witness.** A recording not placed by a clock needs two that agree: slate seen, slate heard, start and end
   both fit, another device, or a very clear fit of the sound. Otherwise it is flagged.

```
best_path(places):                       # each is (recording, start, points), in shooting order
  a may come before b if the clock rule holds; a changed clock costs 10 points
  best[b] = points[b] + max(0, best[a] − cost)
  read the path back from the highest best
  lead = this arrangement − the best one that puts this recording somewhere else
```

| Evidence | Points |
|---|---|
| Same scene and take, within 6 s | +4 |
| Same scene number and take, another letter | +2.5 |
| Same take, and a scene that is nearly the same | +1.5 |
| Clearly another slate at that moment | −1.5 to −2 |
| The recorder's own label agrees. Labels go stale | at most +2 |
| Sound starts between 14 s before the camera and 4 s after | +0.7 |
| Both stop within 8 s | +0.5 |

Points are set by hand, and are not chances. **A lead in points is never shown as a percentage** until it has been checked on another
film.

#### Listening

The clocks are good to a few seconds, and they drift or get reset. Sound does the rest, **always inside a recording's window and never
past its neighbours**.

- **Lining up.** Each recording is lined up with its clip on its own, not only the device as a whole, because a clock can slip
  between takes. Start at the slate: the clap, and the sound around it. Without a slate, use the whole stretch they share.
- **The fit has to hold.** Compare the stretch in pieces of about 16 seconds. A real match lines up in most of them. The
  wrong ones we looked at did not, however good their single score for the whole file. If it does not hold, the clock's
  place stays and is marked as good to a few seconds only.
- **Drift.** If the pieces agree but slide steadily, by more than a frame from start to end, the clocks run at different speeds. Say so. Line up
  at the slate, or in the middle if there is none. Do not stretch the sound.
- **Filling a gap.** A recording with no other evidence may be placed by sound alone, if there is a clear match inside its window. The
  same best path keeps the order. It is always marked for a person to check.
- **Doubt.** If the sound clearly fits somewhere outside the window, say so and move nothing.

#### What is saved

This takes the database to version 3. The upgrade only adds.

```sql
ALTER TABLE locations ADD COLUMN modified_at TEXT;   -- the file's own date when it was first seen there

CREATE TABLE placements (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  day         TEXT NOT NULL,
  file_id     TEXT NOT NULL REFERENCES files(id),
  start_s     REAL,              -- on the day's timeline; NULL = unknown
  earliest_s  REAL,              -- the window; NULL = no limit
  latest_s    REAL,
  source      TEXT NOT NULL,     -- clock, slate, sound
  value       TEXT NOT NULL,     -- JSON: the evidence, the lead in points, what is in doubt
  created_at  TEXT NOT NULL
);
```

- `day_devices` holds each device's kind of clock and its shift, or several shifts with the file where each begins. `sync`
  takes over working these out from `days`, which keeps finding the devices.
- `pairs` is worked out from the layout: a sound file and a clip that share at least half of the shorter one. A sound file that ran
  through two clips goes with both. `takes` and `export` keep reading `pairs`.
- **Off is an answer.** It is given only when the device's clock is trusted and none of its unplaced recordings could be there. Otherwise it
  is unknown. No sound is better than the wrong sound.

#### When a person is asked

Ask one question about the device, not one per file: *"LAV 1's clock seems to have changed after 00411. Right?"*

| About | When |
|---|---|
| A whole day | no device has a time-of-day clock; or several devices jump by the same amount together, which means the reference changed |
| A device | its best shift is weak or close to the next best; it cannot be tied to the day; or over a third of its recordings are unplaced or flagged |
| A recording | only one witness; placed by sound alone; another slate at that moment; its own time is impossible; it lies near a changed clock; three or more in a row have nothing to support them; or the sound clearly fits elsewhere |

#### Seeing the day

`sync` also writes one page per day to `out/`: a row for each device, every recording in its place, its slate and what is in doubt. Below
it is a table of each clip and what every device was doing. This is how a person checks a day.

#### What a trial showed

A prototype ran on the ten development days. The hand-made syncs were used only for scoring.

| Pairs right, of 566, without sound | As shot | 30% of slates wrong | File dates lost | Timecode only while recording |
|---|---|---|---|---|
| Line up start times | 539 | 539 | 343 | 0 |
| Greedy: strongest match first | 547 | 369 | 475 | 423 |
| Springs between recordings, relaxed together | 530 | 508 | 416 | 347 |
| **Best arrangement** | **561** | **550** | **482** | **504** |

- With sound it finds 562, among them all 195 lav pairs, with 557 within 2 seconds of the hand sync.
- It adds 7 pairs that the key does not have on clips the key knows. In 6 the sound really was running during that clip too. The seventh
  looks like a mistake in the key.
- Two syncs in the key look wrong, both on round 2 day 22: `62A_002` sits on top of `62A_001`, and `79A_002` is on take 1 where the
  slate says take 2. **To check in Premiere.**
- On a normal day, lining up start times does as well. The best path earns its place on bad days.

**Known weak spots.** One wrong file date can pass unnoticed (about 2% of pairs, in a test that broke one file on every device).
So can some pairs when timecode only runs while recording *and* many slates are wrong (about 2%). Another 64 pairs are not in the key, and for 12 of
them neither slate nor sound agrees.

**Not tested:** real footage from several cameras, a second film, and whether "off" is right. Lining up in pieces was tried on seven pairs only.

The method borrows from matching GPS points to roads: a few candidates for each point, then the best whole route. The prototype, the
sources and all results are in `~/secondsticks-dev/layout/`, with `proposal.md` as the place to start.

#### Order of building

Each step is scored before the next, on right, missed, **wrong and added** pairs.

1. Save file dates in `scan`. Files already scanned get theirs when `scan` next sees them.
2. The layout itself, steps 1–6, as pure functions, with `placements`. Check that it gives the prototype's results.
3. `pairs`, `takes` and `export` from the layout. The old matching goes.
4. Listening, in pieces and inside the window.
5. The questions for a person, and the stress tests as automated tests on generated days.
6. The page for each day.

#### What the program does today

It compares every clip's sound with every sound file of the day, and takes the best fits one pair at a time. Slates and clocks only
check it. **It put 26 of 202 lav pairs on the wrong take**, most with 90% confidence or more, because:

- one score for a whole file can be high by accident;
- lavs were wrongly thought to have no clock, so nothing ruled out the impossible;
- the first scoring counted what was missed, not what was wrongly added.

Until the new version is built, do not trust its lavs.

### 5.15 `pair`

Says that a clip and a sound file belong together, or do not. Free. Not an annotation, since it is about two files.

| | |
|---|---|
| **Takes** | `pair <clip> <sound> [--offset S \| --not] [--as human]` |
| **Saves** | one `pairs` row, which `sync` never replaces |
| **Fails if** | the first is not a clip, the second not a sound file, or they would not overlap |

### 5.16 `takes`

Lists every take: its clip, scene, take number and sound files, and what is in doubt. Free, and saves nothing: it is
worked out from the saved answers each time.

- **A take is part of a clip.** A clip with several slates holds several takes, split where the slates are.
- **The scene and take number are a vote** between every reading: the slate in the picture, the slate heard by the camera
  and by each paired sound file, and the recorder's own label. Each counts by how often such readings were right (§6.4).
  A person's answer is final.
- **In doubt** means a confidence under 0.85, or a check that fails: a strong reading disagrees, the take is out of order,
  or another clip has the same scene and take. `why` says which.
- To settle one, use `annotate` on the clip's `slate_read`.

### 5.17 `export`

Writes every take to `out/`. Free, and changes nothing in the database.

| | |
|---|---|
| **Takes** | `export [path] [--path-prefix FOLDER]` |
| **Writes** | `dailies.xml` for Premiere and Resolve, `metadata.csv` for Resolve, `manifest.json` for other tools |

- One sequence per take, with its sound in place, in a bin for its scene. Anything in doubt goes in `_REVIEW`: a take
  `takes` is unsure of, one without a take number, or one with sound placed only by the clock.
- Sound files with no clip go in a bin of their own.
- `--path-prefix` is where the media is on the editing computer.
- `metadata.csv` has one row per filename, as Resolve wants. A clip with several takes, or two files with one name, get
  only one row. The XML has them all.

The format is in §11.4. **Not yet imported into Premiere.**

---

## 6. Development Space and Testing

A local copy of part of one real film, *Bad Feminist*, with its Premiere projects. Development never touches the
drives and works with them unplugged. Created on 26 December 2026.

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

**The key is not always right.** The user says scenes **70, 70A and 131** were done badly in Premiere, so they are never scored
(`BAD_IN_KEY` in `scripts/devspace.py`). All are in round 2:

- **131** (day 17): sound matching could not confirm 5 of its 8 takes, and two of the other three are 53 and 87 ms out.
- **70 and 70A** (day 1): the sound that is there lines up within 28 ms, so the fault is something else. None of that day's 20 lav
  files is used in any take, and `70A_1` uses a file the recorder called scene 70 take 4.

**Many takes leave out sound that exists,** so a file we match that is not in the key may still be right. Count these apart from wrong matches.

- In 70 takes on nine days of round 2, one of the Zoom's two tracks (`_Tr1`, `_Tr2`) is not in the sequence. Of the 37 in the ten copied days, 35 hold
  real sound and 2 are silent (`106B_1`, `69A_1`). Day 6 is the worst: 27 of 29 takes.
- One file is not always one microphone. The round 1 MixPre and the Zoom F6 (day 20) put every microphone in one file: five on round 1 day 11, up to six or so on
  day 20. Those takes are complete with one file.

**How far to trust it.** Each pair was compared by matching the sound itself:

| Result | Takes |
|---|---|
| every sound file confirmed | 717 |
| some confirmed | 36 |
| only the clocks agree | 44 |
| not confirmed | 15 |
| probably wrong | 4: `130_3`, `17B_4`, `46_3`, `142B_1` |

- **It is only good to about 2 frames.** Editors sync to whole frames; half of the confirmed ones are within 17 ms and 99% within 84 ms.
  So a result within 2 frames counts as right, and the key cannot show whether we do better than that.
- Use confirmed takes for scoring. A person should look at the 4 doubtful ones, and at `62A_1`, which the first survey also doubted; they are also a good test of whether we notice bad sync.
- **Scene and take come from the sequence names, not from recorder tags,** which match them in only 588 of 792 takes.
  They have not been compared with the slates themselves.
- Nine names in round 2 appear twice, so a take is identified by its day as well.

These numbers are from `dev-truth`, which saves the key in `truth/`, never in the repo. It reads the same 816 takes, files and
offsets as the first survey; a few verdicts differ.

### 6.4 What is scored

| Question | Compared with the key |
|---|---|
| **Slates** | is each clip's scene and take right, by sound, by picture, and together? |
| **Offsets by day** | is each recorder's clock offset within a few seconds of what its synced takes show? |
| **Matching** | are the right files grouped? Count missed files, wrong ones, and ones added that the key does not have |
| **Sync** | how many are within 2 frames? |
| **Honesty** | of the ones that are wrong, how many were reported as unsettled? |

The last matters most: a wrong answer that was reported costs a minute, one that was not costs trust in everything else.

**Results on the ten development days, 26 December 2026.** The rules were tuned on this same footage, so expect somewhat
worse on another film.

| Question | Result |
|---|---|
| Slate read from the picture | 265 right, 37 different, 20 unread. Many differences are only naming, such as 69 or 69A |
| Slate read from camera sound | 214 right, 52 different, 56 unread |
| Slate read from the recorder's sound | 267 right, 47 different, 17 unread |
| Clap heard | 374 of 414 within 2 frames |
| Closing frame seen | 343 of 374 within 2 frames |
| Sync | 519 of 551 confirmed pairs within 85 ms, half of them within 16 ms; 2 just outside (85–92 ms); 3 paired but not lined up; 27 missed. This counted only pairs in the key; it also put 26 lav pairs on the wrong take (§5.14) |
| Takes | 285 of 325 have the right scene and take. 34 of the 40 others are reported as in doubt |
| Takes not in doubt | 234 right, 6 different, mostly naming |

The 27 missed pairs are mostly a recorder with an unusable clock and lavs that recorded near silence.

**What it cost with `gemini-helium`:** transcripts $23.00, slates found $11.51, slates read $14.64, descriptions $2.77. That
is about $52 for 40 hours of sound and 6 hours of picture.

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

**First result, 26 December 2026:** 15 clips, $0.76 in all. Nobody has corrected the transcripts by ear yet, so this
counts only spoken slates, checked against the file names, in the 11 clips that have one.

| Model | Scene and take right | Cost per hour of sound |
|---|---|---|
| `gemini-transcribe-1` | 6 | $0.14 |
| `gemini-helium` | 9 | $0.60 |
| `gemini-4-neon` | 10 | $2.00 |

`gemini-transcribe-1` turned 132A into "1328" and left whole lines out. `gemini-helium` is the choice for now; asked to think
harder it caught more slates, for nearly twice the price. The clips and results are in `~/secondsticks-dev/model-test/`.

**Slates.** Compare models, and later a local agent, on slates found, slates missed, and scene and take read
correctly. Also use this to settle frame size and frames per sheet.

A confident wrong slate is worse than none, so those count most.

### 6.6 Automated tests

- **Every command, twice:** the second run adds no rows and makes no paid calls.
- **`scan`:** rename, move, copy, delete, restore and replace files between scans, including one of two copies.
  Annotations must stay attached.
- **`undo`:** after any command, the database matches a copy made before it; refused when later rows depend on it.
- **`days`:** a changed clock mid-day, too few clips, a device with no clock, clips that cross midnight.
- **`proxy`:** interrupt an encode, delete a proxy, two originals with one name, no sound, a rotated clip.
- **Slates:** second sticks, slate at the end, soft sticks, no sound, several slates in one clip, no slate.
- **Clap detector:** a generated clap at a known position, found to within one sample.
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
2. Build `init`, `scan`, `show`, `annotate` and `undo`. Test on both halves.
3. Make a few proxies by hand with the §5.4 command and do the Premiere test. Then build `proxy`.
4. On proxies: `days`, `transcribe` (choose the model, §6.5), `slate find`, `slate read`, `describe`.
   Score slates and offsets.
5. Design and build matching and sync, scored against the key.
6. Build the day layout, in the order given in §5.14.
7. Run everything on all 32 days from the editing drive.

---

## 7. Technical Setup

- **Rust** (stable, 1.89+, which the SQLite and YAML libraries need), one binary for Apple Silicon and Intel Macs, with a short `sticks` alias. Installed with Homebrew.
- **ffmpeg and ffprobe 6.0 or newer**, checked at startup.
- **Libraries:** `realfft` (sync), `rusqlite`, `blake3`, `clap`, `serde`, a maintained YAML reader (`serde_yaml` is no longer maintained), `reqwest`, `tokio`, `rayon`, `biquad`, `strsim`,
  `quick-xml`, `thiserror`, `anyhow`, `tracing`.
- **Not used:** `symphonia` (we read WAV files ourselves), `dasp-rs` (breaks single-binary builds).
- WAV sound is read natively: 24-bit and **32-bit float**, which every recording on the surveyed drive uses. Other
  formats go through ffmpeg.
- ffmpeg work and model calls have separate limits on how many run at once.

**Use:** run it each night on that day's footage, so a problem such as mumbled take numbers is found while there
are shoot days left to fix it.

---

# Part 2 — Later work

**Still needed for a good catalog:** the script (§9.6). The rest of §8 and §9 has been built more simply (§5.14, §5.16), and what is
left there is only worth adding if real use shows a need. **After it:** §10 and §11. Expect all of it to
change once Part 1 has run on real footage.

## 8. Segmenting Continuous Rolls

> **Mostly not needed.** `sync` finds where each clip lies within a long recording, and `takes` splits clips at their slates,
> so sound files are never cut up first. Kept as background.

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

> **Now `sync` (§5.14) and `takes` (§5.16).** Matching by order (§9.2) is part of the new `sync`. Not built: §9.1, §9.3 and §9.6.

Deciding which files belong to the same take. The original direction:

1. Pair files that overlap in time, using the clock offsets from `days` (§5.3). One long recording can pair with
   several clips.
2. Check each pair with slates. Agreement is accepted, disagreement is flagged.
3. Place devices with no clock by slate, file order, length and dialogue.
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

> **Replaced by §5.14:** clocks and slates lay out the day, then the clap and the sound line up each take.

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
- **Help earlier steps:** character names for transcription, and the scene list that `slate read` compares with, could both come from it.

Like everything else, it suggests and flags; it does not overrule a slate or a person.

To settle then: file formats (PDF, Final Draft, Fountain), script revisions, how scene numbers on the slate
relate to the script's (69A may be a shot of scene 69 or a scene of its own), improvised lines, and lines in
two languages.

---

## 10. Left Out for Now

- **Listening for slates** the transcript missed, with an audio model. Add it to `slate find` if too many are missed.
- **Clap search with no slate nearby.** A spike alone could be a door. If matching pairs an unlabelled file, look
  for its clap at the matching time.
- **Organising files into folders:** compare the current tree with the wanted one, preview, apply, and undo singly
  or together. Never renaming.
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


`export` (§5.17) writes these files from the catalog. **Known limit:** every camera is placed at frame 0, so `takes` gives each
clip its own take, and two cameras on one take are not yet joined.

### 11.2 Whole frames

The XML can only place things on whole frames, which costs up to half a frame: 21 ms at 24 fps. The exact offset is
kept, and the rounding is always reported. An option could write shifted copies of the sound for exact sync, never
touching the originals.

### 11.3 `manifest.json`

A readable export for other tools, made on demand and never edited. The current shape is in
`src/processes/export/model.rs`.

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

Changes are saved with `annotate` (§5.11). Re-run `secondsticks export` to regenerate the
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
