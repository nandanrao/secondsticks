# secondsticks

A catalog of everything shot on an independent film: what each file is, and which drives it is on. The design is in
`secondsticks-plan.md`.

Only one command, `apply`, writes to a drive, and only to one you marked as a backup. Everything else only **reads** from them. What it learns
goes in a project folder on your Mac.

## Install

You need macOS and Rust 1.80 or newer.

```bash
cargo install --path .
```

This puts `secondsticks` in `~/.cargo/bin`, which must be on your `PATH`. To build without installing, use
`cargo build --release` and run `target/release/secondsticks`.

## Start a film

Make a folder for the film on the Mac, not on a footage drive, and run every command from inside it.

```bash
mkdir ~/Documents/MY_FILM && cd ~/Documents/MY_FILM
secondsticks init
```

This makes `secondsticks.db`, which holds everything known, and `secondsticks.yaml`, the settings. **Back up the database.**

## Scan the drives

Plug drives in as they fit, in any order, and scan each one:

```bash
secondsticks scan "/Volumes/BF_1"
```

- It catalogs video, audio and their companion files (XML, CPF, MIF, HPRJ, MHL and TXT, such as checksum lists), and counts the
  other files it left out by extension. **Look through that list:** a camera format it does not know would be there.
- `--dry-run` shows what it would read, without saving.
- It can be stopped at any time. Run it again and it carries on.
- Scan the whole drive at least once. A scan of one folder is fine for an update.
- Scan again after changing anything on a drive. Files that have not changed are not read again.

Then say what each drive is for:

```bash
secondsticks drives                              # every drive seen so far
secondsticks drives role "BF_1" main
secondsticks drives role "Bad Feminist Backup" backup
```

Use `retired` for a drive that is lost, erased or no longer used, so that its files stop counting as copies. If two drives have the
same name, give the UUID that `drives` shows.

## See what is backed up

The drives do not need to be plugged in.

```bash
secondsticks copies           # totals
secondsticks copies --gaps    # folders with files that are on main drives only
```

| It says | It means |
|---|---|
| on main and backup, full hashes match | both copies were read in full and are the same |
| on main and backup, quick fingerprints match | a copy is there, with the same size and samples, but was not read in full |
| on main and backup, but FULL HASHES DISAGREE | one copy may be damaged; look at it before deleting anything |
| on main only: NOT BACKED UP | every backup drive was completely scanned and it is not there |
| ignored, not backed up anywhere | every folder it is in is on your `ignore` list. **Check that you meant that** |
| on main, not found on a backup so far | the same, but a backup drive has not been completely scanned |
| unclear: on a drive with no role | set the drive's role first |

- Two copies on one drive count as one.
- Files are counted by contents, not by place. A small XML that several folders share counts as backed up if the backup has it once.
- After an update that adds file types, drives have to be scanned again. `drives` says so, and it is quick.
- The answer is as old as the last scan of each drive, shown at the top. **Read the warnings at the end.**
- "Full hashes match" needs `verify`, below, on both drives.

## Back up

Say in `secondsticks.yaml` which folder goes where, and what to leave out:

```yaml
backups:
  film:
    copy:
      - {from: "BF_1:SHOOT", to: "Bad Feminist Backup:BF_1"}
      - {from: "BF_2:SHOOT", to: "Bad Feminist Backup:BF_2"}
ignore: ["BF_1:SHOOT/Transcodes", "**/Proxies"]
```

Then scan, plan and apply:

```bash
secondsticks scan "/Volumes/BF_1"                # and every other drive in the backup
secondsticks plan film                           # shows what would happen, and writes a plan file
secondsticks apply out/plan-film-1a2b3c4d5e6f.json
```

- `plan` works with the drives unplugged and changes nothing. **Read what it says**, above all how many filenames on the backup would
  change. Several backups can have a name each, to compare them.
- `apply` does what is in that file and nothing else. It shows the totals and waits for you to type `yes`.
- **Nothing is ever deleted or overwritten, and the source is never changed.** Files on the backup that nothing wants are
  *leftovers*. With any of those the plan cannot be applied: move them away yourself, or put them on the `ignore` list.
- To let it move files out of an old folder of the backup, add `also_move_from: ["Bad Feminist Backup:OLD"]` to the backup.
- Every copy is read back from the drive and compared, so it takes twice as long as copying alone.
- **Ctrl-C is safe**, and so is pulling out a drive. Run the same command again and it carries on. Drives that are not plugged in
  wait for the next time.
- If a copy **did not read back as it was written**, the drive, its cable or its case may be failing. Look into that first.

## Prove that the copies are whole

`scan` reads only a small part of each file. `verify` reads all of it, so it finds damage that `scan` cannot. It takes hours: about
an hour or more for a 2 TB SSD, and 10 or more for a large spinning disk.

```bash
secondsticks verify --dry-run                    # how much there is to read, and about how long
secondsticks verify                              # every connected drive, all at the same time
secondsticks verify "BF_1"                       # one drive
secondsticks verify "/Volumes/BF_1/DAY 1"        # one folder
```

- Scan first: it reads the files in the catalog, and does not look for new ones.
- **Ctrl-C is safe.** Run it again and it carries on with the files it has not read yet.
- It keeps the Mac awake. Leave a laptop's lid open.
- It cannot run at the same time as `scan`.
- `--redo` reads files again that were already checked, from the beginning.
- **FULL HASHES DISAGREE** means that two copies of a file are not the same, or that one copy changed between two reads. It does not
  say which is good. Look at them before deleting anything.

## Undo

```bash
secondsticks undo             # list what each run saved
secondsticks undo <run>       # take one back
```

It cannot take back a run that copied or renamed files on a drive. It changes only the database, and keeps a copy of it in `backups/` first.

## For scripts

Every command above takes `--json`. The exit code is 0 if all went well, 1 if some files could not be read or full hashes
disagree, and 2 if the command could not run. `apply` needs `--yes` when nobody is at the terminal: use it only after a person has approved
that plan.

## Working on the code

```bash
cargo test
cargo clippy -- -D warnings
cargo fmt
```

See `AGENTS.md` for the rules and the layout of the code.
