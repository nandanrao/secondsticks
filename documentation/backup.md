# Backing up: how it works

The agreed design for keeping a film's files safe across several drives. It says what each part does and why. The
commands' exact interface is in `secondsticks-plan.md` §5; if the two disagree, ask the user. What is built and what is
left is in `planning/backup.md`.

## The idea

The catalog knows which file is where, on every drive, plugged in or not. Everything else is computed from it:

1. Look at the drives and update the catalog.
2. Ask the catalog what is missing.
3. Describe the tree we want, compare it with what is there, and get a list of actions.
4. A person approves the list, and only that list is carried out.

This is reconciliation: compare the current state with the wanted one and act on the difference. After any interruption,
compare again. Finished work no longer shows up, so no progress needs saving.

## Words

| Word | Meaning |
|---|---|
| File | One set of contents, whatever it is called |
| Copy | A file at one path on one drive |
| Drive | Known by its volume UUID, never by its name or mount point. Role: `main`, `backup` or `retired` |
| Matched | Two copies have the same quick fingerprint |
| Verified | Copies on a main and a backup drive were read in full, and their full hashes agree |
| Leftover | A file in the target folders that the wanted tree has no place for |
| Conflict | Something that makes the wanted tree impossible, such as another file already at a path |

Copies are counted by drive. Two copies on one drive are not a backup.

## Two hashes

| | Quick fingerprint | Full hash |
|---|---|---|
| Answers | Which file is this? Where are its copies? | Is this copy intact, byte for byte? |
| Reads | Size and ten 64 KiB samples; small or mostly blank files in full | Everything |
| Cost, 2 TB SSD | Seconds | Over an hour |
| Stored | `files.id` | `checks`, one row per copy per check |

- The fingerprint is the file's identity. It depends only on contents and size, so a rescan of a lost catalog gives the same IDs.
  The recipe (`q1`) must never change.
- A full hash is about one copy on one day, so it is never stored on the file. `checks.location_id` refers to the
  `locations` row that says the copy is there.
- Two copies with one fingerprint and different full hashes mean damage, or very rarely a collision. Report it; never guess
  which copy is bad.
- **A quick match is never enough reason to erase anything.** It cannot see damage between the samples.
- When the tool renames a copy, the new location points to the old one (`renamed_from`), so a proven hash still counts.

## Which files

Video, audio and camera-card companion files (`xml`, `cpf`, `mif`, `hprj`, `mhl`, `txt`). Companions are ordinary supported
types with no special handling: they are scanned, compared, copied and renamed like footage and live where the source has
them. The type list is in `src/core/media.rs`. A scan records which version of the list it used, so an older scan is not
taken as proof that a new type is absent. Other files are only counted.

## The commands

| Command | Does | Writes to drives |
|---|---|---|
| `scan` | Reads drives, updates the catalog | no |
| `copies` | What do we have, and what is missing? | no |
| `plan` | What would make the target match? | no |
| `apply` | Carries out an approved plan | **yes, the only one** |
| `verify` | Reads copies in full and saves their hashes | no |

There is no `backup` command: backing up is `scan`, `copies`, `plan`, `apply`, in that order. Scanning and planning are
separate on purpose. Each command does one thing; do not make them smarter without asking.

### What to back up: settings

- **Folder pairs**, under a name: a source folder and the target folder that should match it. A few pairs are a partial backup;
  pairs for every SSD are one combined tree. Two pairs may share a target folder.
- **An ignore list** of source folders to skip. Unwanted folders (transcodes, proxies, other projects) and folders known to
  duplicate others go on the same list. There is no special rule for duplicates.
- **Extra target folders**, off by default: folders files may be moved out of, such as the backup's old layout. Whatever nothing
  wants in them is a leftover.

### `copies`

Reads only the catalog, so it answers for unplugged drives, and says when each was last fully scanned. Ignored files are
not gaps, but they are not hidden either: "ignored, not backed up anywhere" has its own line. That line is the check on
the ignore list. If two ignored folders only duplicate each other, their files show up there.

### `plan`

Reads only the settings and the catalog. It prints:

- each pair, and when both sides were last scanned
- files and bytes: already in place, move, move and rename, copy. Filename changes are always separate
- leftovers by folder, and conflicts

It writes every action to a file in `out/`. **With leftovers or conflicts the plan cannot be applied.** Left out on purpose: scanning,
time estimates (may come later), and coverage of ignored folders (`copies` has it).

### `apply`

Runs only the actions in the approved file. On a rerun it works out what is left of them. Anything new needs a new plan and a
new approval. Each file is checked again just before it is touched; one that changed is skipped and reported.

## Layers

1. **Actions:** copy, rename (which includes moving within a drive), verify. They know nothing about plans.
2. **Engine:** compares two trees, orders the actions, runs them. It knows nothing about backups. Pure parts are in
   `src/core/{tree,reconcile,steps,names}.rs`.
3. **Use case:** builds the wanted tree and sets policy. Backup is the first; its policy is to refuse leftovers.

Copying a tree, reorganising a disk and offloading a card differ only in the wanted tree. Moving to another disk is a copy
that leaves the original as a leftover. New use cases must reuse layers 1 and 2.

## Safety rules

- **Never change a source.** Only a plan's target is written to.
- **Never overwrite.** Renames are exclusive, and an occupied path is a conflict.
- **Never delete.** There is no delete action. The one exception is the tool's own unfinished partial file.
- **Renames in the target need a clear warning and approval.**
- **The drive's UUID is checked before every action,** and paths are opened from the drive's root, so an unplugged drive can
  never lead to writing on the Mac's own disk.

### Copying one file

1. Open the source and check its size and fingerprint against the plan. Refuse if anything else is
   at the target; if the same file is already there, record it as found and copy nothing.
2. Write to a partial file that `scan` never catalogs, hashing the source in the same single read.
3. Check that the source did not change, and that it agrees with any earlier full hash.
4. Flush with `F_FULLFSYNC`. Plain `fsync` can leave data in the drive's own memory.
5. Read the copy back **from the drive** and compare. macOS answers from memory otherwise, even with `F_NOCACHE`, unless the
   cached pages are dropped first (`src/io/uncached.rs`).
6. Rename into place exclusively, and flush again.
7. Only then record the location and both hashes, in one transaction.

A crash before step 6 leaves only a partial file. A crash before step 7 leaves a complete file that the next run recognises.

### Order and speed

Renames first, then copies. Chains run from the free end; a swap parks one file under a temporary name that `scan` still
sees. One copy at a time on a spinning disk, two on an SSD. Research found nothing cleverer worth having: with one spinning
disk receiving everything, that disk is the limit.

## Considered and rejected

| Idea | Why not |
|---|---|
| Full hash as the file's ID | Hours per drive, and a damaged copy would look like an unrelated file |
| Either hash as ID, both unique | The same file could appear twice, and damage could not be recorded |
| Full hash in `files` or `locations` | It belongs to one copy at one time, and is checked repeatedly |
| A rule that detects duplicates | An ignore list plus the line in `copies` does the same job |
| A "set aside" folder for leftovers | Invented; failing is simpler. Leftovers are for later |
| A `backup` command | Four small commands do it |
| ASC MHL export | It does not allow BLAKE3, and nobody needs it yet |
| fclones, rclone, git-annex | None handles renamed files, unplugged drives and a plain browsable backup together |
