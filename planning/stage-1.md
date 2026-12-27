# Stage 1: Test space, catalog, corrections

A brief for the agent building the first stage. Delete this file when the stage is finished.

**Read first:** `AGENTS.md`, then Part 1 of `secondsticks-plan.md` (§1–7). The plan is the spec. If it is unclear or
wrong, ask the user and update the plan; do not work around it.

**Goal:** scan ten real shoot days into a database, look at what is there, find problems, correct them, and undo mistakes.
No models, no cost.

## Before starting

- **Ask the user** before installing Rust (not on this Mac; `rustup` is there through Homebrew) and before the 113 GB copy.
- Both drives must be connected for the copy: `Bad Feminist 4` (originals, sound) and `BF Editing` (proxies, sound, projects).
  **Only ever read from them.** Never open their Premiere projects.
- Run the existing tests, `clippy` and `fmt` once. They have not been run since the plan changed, so note anything that
  already fails.

## Build, in this order

1. **Test space** (§6.1–6.3): `dev-setup`, `dev-reset` and `dev-truth`, as scripts in `scripts/`.
   - The first survey is in `~/secondsticks-dev/survey/`. `ground_truth.json` is the extracted answer key, `selection.json` an
     earlier and different copy list (use the days in §6.2 instead), and `ex.py` / `gt.py` show how the project files were read.
     They are rough work, for reference.
   - `probe.json` holds ffprobe results for the footage drive.
   - Day numbers repeat between the two rounds, so name the day folders with both: `R2 DAY 20/CAMERA/A027/…` and `R2 DAY 20/SOUND/…`.
2. **Database** (§3): the tables, views and indexes, foreign keys on, one writer at a time.
3. **`init`** (§5.1), including checking the settings file.
4. **`scan`** (§5.2). Replaces the existing `scan`; reuse its ffprobe and folder-walking code where it fits. Probing, linking existing
   proxies (§5.4) and `proxies_as_originals` (§6.4) are a later step over the cataloged files.
5. **`show`** (§5.10), **`annotate`** (§5.11), **`undo`** (§5.12).
6. **`check`** (§5.9), with only the checks listed under `scan`.
7. **`days`** (§5.3), and its checks.

Commit each step on its own, with its tests.

## Leave alone

- The export code: `src/emit/`, `src/fixture.rs`, `src/core/model.rs` and `documentation/output-formats.md`. Keep it compiling.
- `proxy`: it waits for a test in Premiere that needs the user (§6.7).
- Anything that calls a model, and all of Part 2.

## Finished when

On the test space, not only on generated files:

1. **Scanning the ten days works**, with every file either cataloged or reported.
2. **A second scan adds no rows**, except one in `scans`.
3. **Renaming, moving, copying and deleting** files in `run/` is recognised, and annotations stay attached.
4. **An interrupted scan** finishes correctly when run again.
5. **An unplugged or unreadable folder** never marks files as missing.
6. **`undo` after each command** leaves the database matching a copy made before it.
7. **`days` finds the offsets**, compared with the synced takes in the answer key. Say how each day did, including the ones with
   no clear answer.
8. `cargo test`, `cargo clippy -- -D warnings` and `cargo fmt --check` pass.
9. `README.md` says how to install, start a film and run each command.

Report to the user with real output from the ten days: counts, timings, what `check` found, and anything that did not work.

## Next stage

Making proxies, once the user has done the Premiere test, and then `transcribe` with both Gemini models (§4, §5.5, §6.5).
