# secondsticks

A catalog of everything shot on an independent fiction film: what each file is, where it is, and what is
known about it. `secondsticks-plan.md` is the design; this page is how to run what exists so far.

## Install

Needs macOS, [Homebrew](https://brew.sh), Rust 1.89 or newer, and ffmpeg 6 or newer.

```bash
brew install ffmpeg rustup
rustup toolchain install stable
export PATH="$(brew --prefix rustup)/bin:$PATH"   # Homebrew leaves cargo off the path
cargo install --path .                            # puts secondsticks in ~/.cargo/bin
```

## Start a film

```bash
mkdir ~/films/my-film && cd ~/films/my-film       # not on a footage drive
secondsticks init
```

Fill in `secondsticks.yaml`; every setting has a comment. `days` needs the two folder patterns. Then:

```bash
secondsticks scan "/Volumes/FOOTAGE"
secondsticks days
```

Run commands from the project folder or any folder inside it. **Back up `secondsticks.db`**: it holds
every answer given by hand, and only the rest can be rebuilt.

## Commands

None ever changes, moves or renames a media file. In the usual order; `$` costs money and sends something to Google.

| Command | What it does |
|---|---|
| `init` | Starts a film in an empty folder |
| `scan <folder>` | Records every video and audio file: contents, places, details, and the recorder's own scene and take. Links existing `_Proxy` files. Run it again after files are added, renamed, moved or deleted |
| `days` | Works out which devices ran each day and how far apart their clocks are |
| `proxy [path]` | Makes a small editing copy of every camera original that has none, in `proxies/` or the `--to` folder |
| `transcribe [path]` `$` | Writes out the speech in every file with sound. Sends a small copy of the sound, deleted from Google straight after |
| `slate find [path]` `$` | Finds where every slate is, by sound and by picture (`--by` for one). Sends transcripts and small pictures |
| `slate read [path]` `$` | Reads each slate found, and finds the moment it claps. Needs the originals or proxies connected |
| `describe [path]` `$` | A short description of each camera clip |
| `sync [path]` | Matches every clip with its sound files and lines them up, by comparing the sound. **It is being replaced (plan §5.14): it puts some lavs on the wrong take, so check them** |
| `pair <clip> <sound>` | Your own word on that: `--offset` seconds into the clip where the sound starts, or `--not`. `sync` never changes it |
| `takes [path]` | Every take, with its scene, number and sound, and what is in doubt and why |
| `export [path]` | Writes `out/dailies.xml` for Premiere, `out/metadata.csv` for Resolve and `out/manifest.json`. Takes in doubt go in a `_REVIEW` bin. `--path-prefix` is where the media is on the editing computer |
| `show <file>` | Prints everything known about one file. `--all` adds older answers; `--kind probe` shows all of ffprobe's output |
| `annotate <file> <kind> <json>` | Saves an answer of your own. Give every field; `null` means unknown. The newest answer counts, whoever gave it. `--as human` for what a person said |
| `undo [run]` | Lists recent runs, or takes one back. Copies the database to `backups/` first |

`<file>` is a path (now or earlier), the end of one, or the first characters of a file ID.

```bash
secondsticks annotate A028C004.MP4 slate_read \
  '{"scene": "69A", "take": 4, "roll": null, "closes_s": 9.41}' --start 5 --end 10 --as human
```

- Every run ends with all that is still unsettled in what it covers, not only what is new: missing files and
  variable frame rates from `scan`, unknown clocks and files without one clear day from `days`. Run a command
  again to see where it stands; finished work is skipped.
- `--json` prints the result in one shape for every command.
- `--dry-run` shows what a command would do and, for paid ones, about what it would cost, without sending anything.
- The paid commands take `--model`. They need `GEMINI_API_KEY`, in the environment or in a `.env` file in the project folder or one above
  it (`.env.example`). Use a paid key: on the free tier, Google may use what is sent.
- Exit codes: 0 worked, 1 some files failed, 2 could not run.
- `scan` stops, and marks nothing missing, if any folder cannot be read or a folder that had media is now
  empty. That is what an unplugged drive looks like.

Older projects are upgraded when opened. An earlier version of the program then refuses them.

`fixture` and `emit` belong to the earlier export code (`documentation/output-formats.md`).

## Developing

```bash
cargo test                                  # needs ffmpeg
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

The code is one folder for each process in `src/processes`, such as `locations` and `proxies`, and what they
share in `src/utils`. Each process keeps its own tests, and its `mod.rs` says what it does. AGENTS.md has the
rules, which `tests/structure.rs` checks.

Each process's `end_to_end.rs` runs the real program on small generated media. For real footage, the scripts
in `scripts/` keep a test space in `~/secondsticks-dev` (plan §6):

| Script | What it does |
|---|---|
| `dev-setup` | Copies ten shoot days and a few originals off the drives and checks every copy. Only reads from them |
| `dev-reset` | Throws away `run/` and rebuilds it from the checked copies |
| `dev-truth` | Reads the hand-made syncs from the Premiere projects and checks them by matching the sound. `--ten-days` works without the drives |
| `dev-score` | Compares a film's database with that answer key |
