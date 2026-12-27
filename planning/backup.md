# Backing up Bad Feminist: state and next steps

Handover, written 2026-12-27. Read `AGENTS.md`, then `documentation/backup.md` (the design), then this. Delete this file when the
backup is done.

## The goal

Every camera original, sound file and camera-card file of the film on the backup drive, organised to match the SSDs.
Later, full hashes of everything. The same tools should then serve card offloads and reorganising.

**How the user wants to work:** subagents (Opus) write the code; the main agent reviews their work against the design, keeps
its own context small and talks the design through. Keep things simple. The user pushes back on anything too clever.

## Never without the user's approval

- `apply` on a real drive. Show the plan first. The first real one should be small, such as one sound folder.
- Deleting or moving anything on any drive by hand.
- Pushing to GitHub.

## Code

| Branch | State |
|---|---|
| `plan-catalog` (main checkout) | Reviewed: store, `scan`, `drives`, `copies`, the planning half of the engine |
| `verify-command` 603f60e | Reviewed: `verify`. Already merged into `backup-command` |
| `backup-command` | In progress, in `.claude/worktrees/agent-a9a1c833146a798da`. Reviewed only up to c7f7c45 |

An Opus subagent is finishing `backup-command`: the copy and rename actions, the runner, `plan` and `apply`. Its last
instructions are the design in `documentation/backup.md`; they replaced an earlier `backup` command, so check that nothing
of that is left. If it is gone, start a new one from the branch.

**The real catalog is database version 2.** Only builds from `backup-command` at 3a7cc27 or later open it. Do not use the older binary in
`target/release` of the main checkout.

Rust is not on PATH: `PATH="$(brew --prefix rustup)/bin:$PATH"`.

### Reviewing `backup-command`

`apply` is the first code that writes to a drive with irreplaceable footage. Read it line by line. Check:

- every call that writes, renames or removes, and that each can only touch a plan's target
- the copy procedure against the design, step by step, especially reading back from the drive
- that disk image tests were really run: kill at each stage, full disk, target pulled out, damaged read-back, swaps
- sources hashed before and after the tests
- `cargo test`, `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`

Then merge into `plan-catalog`.

## The catalog

`~/Documents/BAD_FEMINIST/` (`secondsticks.db`, `secondsticks.yaml`; a copy from before the version 2 update is in `backups/`).
All five drives were fully scanned on 2026-12-27, companion files included. No full hashes yet.

| Drive | Role | Format | Files | Size | State |
|---|---|---|---|---|---|
| BF_1 | main | APFS | 1,749 | 1.92 TB | Rolls missing from the backup. Full: 112 MB free |
| BADFEM 2 | main | APFS | 3,173 | 1.99 TB | Rolls missing from the backup. Full: 250 MB free |
| BAD FEMINIST 3 | main | HFS+ | 2,545 | 1.88 TB | All footage and sound matched |
| Bad Feminist 4 | main | HFS+ | 818 | 703 GB | All footage and sound matched. Unplugged |
| Bad Feminist Backup | backup | HFS+, spinning | 5,220 | 5.18 TB | 822 GB free |

"Matched" is by quick fingerprint only.

### Missing from the backup

**These five camera rolls exist on one drive only. They come first.** 84 clips, 404 GB:

| Roll | Only on |
|---|---|
| Day 4 A006, Day 5 A007, Day 5 A008 | BF_1, `…/01_VIDEO/01_RAW/` |
| Day 13 A024, A025 | BADFEM 2, `…/01_VIDEO/01_RAW/` |

Sound, about 10 GB in all:

- first round, Days 3 and 4 (6.5 GB): on both BF_1 and BADFEM 2
- first round, Day 13 `04-26-26` (1.3 GB): BADFEM 2 only
- second round, Days 2, 3 and 4, `RODE` folders (2.1 GB): BADFEM 2 only
- a few files in `TRASH` and `UNDO` folders

### Scope, decided by the user

Leave out transcodes, Premiere proxies, "video presentation", Wither Not (`NYFA_EDITING_1_AVID`), project files, and anything
for teaching.

### How the folders line up

- The backup's `01_OLD` is the first round of shooting and `02_NEW` the second. **Day numbers repeat between rounds.**
- SSDs sort by type, then day (`01_VIDEO/01_RAW/DAY 8/A016`). The backup sorts by day, then type (`01_OLD/DAY 8/VIDEO/A016/CLIPS001`).
- On BADFEM 2, `01_RAW` and `02_AUDIO/OLD` are the first round; `04_RAW_2ND ROUND` and `02_AUDIO/NEW` the second.
- About 100 first-round clips have a roll number one lower on the backup (A015C219 there, A016C219 on BF_1).
- Folder names can end in a space: `MEDIA IN ` on BAD FEMINIST 3.

### Duplicates on the SSDs, about 265 GB

| Folder | Size | Also in |
|---|---|---|
| BF_1 `DAY 10_INCOMPLETE_BF2` | 112 GB | BADFEM 2 Day 10 |
| BF_1 `DAY 7/failA013` | 67 GB | BF_1 `DAY 7/A013` |
| BF_1 `DAY 6/A011` | 34 GB | BF_1 `DAY 7/A014` |
| Repeated sound: `MixPre`, `TRASH`, `BADFEMINIST_AUDIO` | about 52 GB | the day folders |

Nearly all of BF_1's `02_AUDIO` is also on BADFEM 2, and the reverse. **Ignoring both would lose files.** The proposal is to ignore only the first
two folders. Before ignoring `failA013`, run `verify` on it and on `A013`, to be sure the copy we keep is the good one.

### Files only on the backup

75 companion files, about 1 MB. All are checksum lists (`.mhl`, `md5sums.txt`), apparently written by DaVinci Resolve when the backup
copies were made. No footage is only on the backup. In a full mirror they are leftovers, so the plan will refuse until this is decided.

### Checksum lists

The `.mhl` files hold MD5 sums. All media they name has a file of the same size in the catalog, except 24 clips named `A002C052`
to `A002C075` `…_STINE.MXF`. The user decided to ignore those: probably someone else's clips left on the card. Comparing the MD5 sums is a
possible later addition to `verify`.

## Decisions still open

1. **Layout.** Run `plan` for both and show the user the two results.
   - **A, recommended:** mirror each SSD in its own folder (`BAD FEMINIST BACKUP/BF_1/…`), with the old `01_MEDIA IN` as an extra target
     folder so files are moved out of it. One or two pairs per SSD. Replacing an SSD is then copying one folder. About 180 GB
     free afterwards, or about 360 GB if the first two duplicate folders are ignored.
   - **B:** keep the backup's day folders, with a pair or two per shoot day. Fewer moves, about 400 GB free.
2. **The 75 checksum lists.** The user wants to see them in the plan first.
3. **A011 or A014:** do those five clips belong to Day 6 or Day 7? Ask someone from the shoot.
4. **`Rats_DV Cam Footage`** on BF_1 (380 MB): is it part of the film? Asked, not answered.

## Next steps

1. Review and merge `backup-command`.
2. Write the pairs for both layouts and the ignore list into `secondsticks.yaml`, and show them to the user.
3. `plan` both, and compare them with the user.
4. With approval, `apply` something small and check the result together.
5. **Copy the five rolls,** then the missing sound. If the layout takes long to settle, do this first as a partial backup.
6. Apply the full layout. Scan again and check with `copies`.
7. `verify` the SSDs, then the backup overnight (10 hours or more).
8. Tell the user again: one backup disk is thin protection, and a second one kept elsewhere would help most.

Later: a `duplicates` report, comparing MD5 lists, time estimates, and what to do with leftovers.
