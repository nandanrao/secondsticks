# secondsticks

A dailies tool for independent fiction films. It catalogs everything shot, learns about each file in
simple separate layers (details, speech, slates, descriptions), with **no timecode**. It is a set of
small commands that share one database per film, run by an agent with a person checking. The job ends at
a good catalog: every file labelled, grouped into takes, synced and checked against the script. A separate Premiere plugin will read an export of it (plan §11).

**Read `secondsticks-plan.md` before any work — it is the spec.** Section numbers below refer to it.
Part 1 (§1–7) is the current design, and §5 has the interface of every command. Part 2 (§8–11) is
later work that has not been redesigned: do not build from it without checking first.

## Hard Constraints

These are not style preferences. Violating one is a bug, regardless of what else the change
achieves.

- **Never rename, move, or modify a source file.** Premiere matches proxies to originals by
  filename; mutating originals breaks offload checksums. All output is sidecar. People may rename
  or move files outside the tool, and a rescan must recognise them.
- **In a plan's target, files may be moved and renamed**, including changing filenames to match the source, but
  only after a clear warning and the person's approval (plan §2.4). The tool never changes the source, never
  changes a file's contents, never overwrites and never deletes. Only `apply` changes a drive, only through
  `TargetDisk` in `io/disk.rs`, and it does only what is in a plan file. Never run it on a real drive to test it.
- **Generated output stays out of the media folders.** Media stays pristine; generated files can
  be deleted and rebuilt. The store cannot: it holds human decisions (plan §3).
- **The store is append-only.** One SQLite database per film. `files`, `locations`,
  `checks`, `drives`, `drive_details`, `drive_roles`, `scans`, `annotations` and `day_devices` only ever
  gain rows, except when undoing a run (plan §3.6).
- **Fully idempotent.** Re-runs skip completed work, and write no rows when nothing changed.
  One exception: every scan that ends adds one row to `scans`, to say when the drive was last seen.
- **The quick fingerprint is the identity.** A file's ID comes from its size and samples of its contents
  (plan §3.2). It does not prove a copy: a full BLAKE3 hash does, and is saved in `checks` as evidence
  about that one copy, never in `files`. It refers to the copy's row in `locations`. Never change the fingerprint recipe; it would change every ID. Filenames
  can change and can repeat across cards; use them only where an NLE requires it.
- **Confidence scores must be honest.** Their entire purpose is telling the editor which 15%
  to look at. Never inflate a score to make a run look clean.
- **Verify ffmpeg output duration against probed input duration.** ffmpeg can exit 0 having
  written truncated output on a damaged region; on a decode used for clap position this
  corrupts sync in a way that looks like a bad take rather than a bug. Fail on a discrepancy
  over one frame (§6.6).

## Tech Stack

- **Language**: Rust (stable, 1.80+) — single static binary, universal macOS via `lipo`
- **Build/test**: `cargo`; `clippy` for lint, `rustfmt` for format
- **Async/parallel**: `tokio` (API calls), `rayon` (ffmpeg + DSP)
- **CLI**: `clap` v4 derive · **XML**: `quick-xml` · **Errors**: `thiserror` + `anyhow`
- **DSP**: `biquad`; `rustfft` only if measurement demands it (§5.13)
- **Review server**: `axum` + `rust-embed` · **Fuzzy match**: `strsim`
- **External**: `ffmpeg` / `ffprobe` ≥ 6.0 — verify version at startup and fail loudly on
  older builds (flag semantics changed, `-vsync` → `-fps_mode`)
- **APIs**: Gemini only for now, behind a swappable model interface (plan §4)

Deliberately **not** used: `symphonia` (we parse BWF/WAV natively, §7), `dasp-rs` (links
system OpenBLAS, breaks static linking and cross-compilation).

## Commands

```bash
cargo build --release          # build
cargo run -- scan <folder>     # catalog a drive or folder; run inside a film's project folder
cargo test                     # run tests
cargo test image_ -- --ignored --test-threads 1   # `apply` on disk images; run after changing it
cargo test <name>              # single test
cargo clippy -- -D warnings    # lint
cargo fmt                      # format
```

**Order matters**: `cargo clippy -- -D warnings` and `cargo fmt --check` must pass before
committing. Run tests after every meaningful change.

## Project Structure

The layout is the functional-core/imperative-shell rule made physical: `core/` must not
depend on `io/`. Anything in `core/` takes plain values and returns plain values — no
network, no filesystem, no process spawn, no clock, no async.

```
src/
├── main.rs           # entry point
├── cli/              # SHELL — one file per command (§5)
├── core/             # PURE — no IO, no async, no ffmpeg, no network
│   ├── model.rs      # domain types: Device, Segment, Clip, Take, Manifest
│   ├── drive.rs      # drive identity and roles, and paths relative to a drive (§3.7)
│   ├── location.rs   # which location rows a scan should add (§3.3)
│   ├── hash.rs       # the quick fingerprint recipe (§3.2)
│   ├── run.rs        # the timestamp every row of a run shares (§3.6)
│   ├── media.rs      # which files are video, audio or companions, by name (§5.2)
│   ├── scan.rs       # what a scan must read, and counting what changed (§5.2)
│   ├── copies.rs     # which files are backed up (§5.15)
│   ├── tree.rs       # which file is where, as it is and as wanted, and the scope (§2.4)
│   ├── names.rs      # when two names are the same to a Mac disk (§2.4)
│   ├── reconcile.rs  # compare a tree with the wanted one (§2.4)
│   ├── steps.rs      # put a plan in a safe order, and check it against the drive (§2.4)
│   ├── plan_file.rs  # the file a person approves, and what of it is left to do (§5.17)
│   ├── schedule.rs   # which copies to start next (§2.4)
│   ├── partial.rs    # names of unfinished copies (§5.18)
│   ├── backup.rs     # the wanted tree of a backup (§5.17)
│   ├── ignore.rs     # the user's list of folders to leave out (§5.1)
│   ├── text.rs       # sizes, counts and times as people read them
│   ├── settings.rs   # secondsticks.yaml: shape, checks, template (§5.1)
│   ├── transient.rs  # clap detection over &[f32] — envelope, candidate scoring (§5.13)
│   ├── slate.rs      # grammar-constrained slate parsing, phonetic/homophone tables (§5.7)
│   ├── segment.rs    # continuous roll → take-regions (§8)
│   ├── clock.rs      # device clock offsets per shoot day, by voting (§5.3)
│   ├── evidence.rs   # matching evidence between files (§9, to be redesigned)
│   ├── align.rs      # Needleman–Wunsch monotonic DP, gaps both sides (§9.2, may not be needed)
│   └── sync.rs       # offset computation (§9.5) + frame quantization (§11.2)
├── io/               # SHELL — everything impure
│   ├── inventory.rs  # walk + classify (§5.2)
│   ├── riff.rs       # native BWF/bext/iXML/data chunk parser (§7)
│   ├── ffmpeg.rs     # probe, decode, frame extract — incl. truncation check
│   ├── store.rs      # SQLite store: every table (§3), defined in schema.sql and views.sql
│   ├── drives.rs     # plugged-in drives, and which one a path is on (§3.7)
│   ├── hash.rs       # reads files for the quick fingerprint and full hash (§3.2, §3.8)
│   ├── disk.rs       # drives held open; the only code that changes one (§5.18)
│   ├── actions.rs    # copy one file, or rename one (§5.18)
│   ├── details.rs    # dates and extended attributes of a copy (§5.18)
│   ├── runner.rs     # carries out steps and saves each one (§2.4)
│   ├── interrupt.rs  # Ctrl-C while a drive is being changed
│   ├── project.rs    # find or start a project folder; settings file (§5.1)
│   └── models/       # model interface + one adapter per provider; Gemini first (§4)
├── emit/             # xmeml, metadata.csv, xmp sidecars — pure render + thin write (§11)
│   └── xml.rs        # hand-rolled XML writer; see its module doc for why not quick-xml
├── fixture.rs        # TEMPORARY: fake labeler standing in for stages 1–5 so the
│                     # emitters can be import-tested now. Delete once §9 matching lands.
└── review/           # axum review server + embedded assets (§11.7)
tests/fixtures/       # synthetic + golden-manifest regression fixtures (§6.6)
documentation/        # feature-level docs (cross-component behavior)
planning/             # implementation plans and findings (temporary)
```

**Naming note**: the `clap` crate (CLI parsing) collides with the domain term *clap* (slate
strike). Domain code says `transient` / `slate_clap`; `clap` unqualified always means the CLI
crate.

### Design decisions already made — don't relitigate without cause

The plan settled these deliberately; re-deriving them wastes a session:

- **Sync comes from the clap first.** Matching the sound itself is a planned later addition for takes
  with no usable clap (plan §9.5).
- **Transcribe whole files, every device, including camera scratch.** No head-only
  optimization — cost is a few dollars per 100 takes, and full transcripts are what §9.1 word-timing
  matching runs on.
- **Variable frame rate is detected and refused** (§10), not compensated for.
- **Target xmeml, not FCPXML** — Premiere cannot import `.fcpxml` directly.
- **Don't author Premiere "merged clips" via XML** — one sequence per take, bins by scene.

## Development Philosophy

### Clarify Before You Code
- Ask questions when requirements are unclear or broad.
- Document the plan before implementation.
- Get user confirmation on approach and priorities.
- Pivot quickly when the user clarifies different needs.

### Incremental Progress
- Small, focused changes that can be tested immediately.
- Add complexity gradually — a little bit at a time.
- Test after each meaningful change.
- Maintain a working state throughout development.
- Complete one component fully before moving to the next — avoid partial implementations.
- Follow existing patterns and naming conventions when extending systems.

### Functional Core, Imperative Shell
- **All business logic must be pure functions** — deterministic, no side effects, easy to test.
- **Push IO and side effects to the edges** — network calls, database access, file reads, and
  clock/random access happen in a thin outer layer that calls into the pure core.
- **Separate "decide" from "do"** — compute what should happen (pure), then execute it (impure).
- **Prefer data transformations over mutation** — map/filter/reduce over loops that mutate.
- **Make illegal states unrepresentable** — model data with types so invalid combinations
  can't be constructed, instead of validating defensively everywhere.
- **Pass dependencies in, don't reach out for them** — no globals or hidden singletons in the core.
- **Design for testability** — if a function is hard to test, it's doing too much or mixing concerns.
  The core should be testable with plain values and no mocks; mocks are a smell that logic
  leaked into the shell.

### Error Handling
- **Fail fast and loud** — better than silent failures or fallback values that hide bugs.
- **Provide specific error messages** about what's missing and why.
- **Use consistent error handling patterns** across the codebase.
- **Surface actionable information** to help users resolve issues.
- **Never swallow an exception** to make a test or a run go green.

### Quality Gates
- Lint passes with zero warnings — zero-warning builds are the baseline.
- All tests pass after changes.
- Clear git commits that tell the story.
- Working software over perfect architecture.
- Understand before fixing — investigate root causes rather than patching symptoms.

## Code Style

- Type hints / explicit types on all public function signatures.
- Structured data as typed records (dataclasses, structs, interfaces) — not loose dicts/maps.
- Small functions with one job and a name that says what it does.
- No comments unless explaining a non-obvious *why*. Let the code explain *what*.
- No dead code, no commented-out code — delete it; version control remembers.

## Documentation

| Location | Purpose | Contains |
|----------|---------|----------|
| **`README.md`** | Describe the PARTS | Setup, structure, dependencies — read before working in this project |
| **`documentation/<feature>.md`** | Describe the FEATURES | Cross-component behavior, data flows, business rules |
| **`planning/`** | Plans for WORK | Implementation plans and findings (temporary, cleaned up after) |

### Documentation-First Protocol

**Before any work**, check `documentation/` and `README.md` for docs relevant to the area.
Read them before reading code — treat them as ground truth for known behavior.

**After exploration that surfaces undocumented behavior**, do a separate documentation update
step — don't mix it into the exploration or the implementation. Cross-component behavior goes
in `documentation/<feature>.md`; project structure and setup go in `README.md`.

When dispatching subagents, pass the relevant docs as context in the prompt.

## Secrets

- `.env` holds `GEMINI_API_KEY` (a paid key, plan §4.2) — **never commit it**, never hardcode keys in source.
- Keep `.env.example` current as the template.
- Anything that spends money must be gated: `--dry-run` prints estimated cost and makes no
  calls, and `scan` never calls an API at all.

## Emergency Procedures

### If the Build Breaks
1. Revert to the last working state.
2. Verify the system works.
3. Analyze the root cause.
4. Fix properly — address the cause, not the symptoms.

### If Requirements Change Mid-Work
1. Stop current work and assess the impact.
2. Clarify the new requirements with the user.
3. Update the plan based on the new direction.
4. Get agreement before proceeding.

### If Complexity Gets Out of Hand
1. Step back and reassess the real problem.
2. Simplify the approach to focus on core needs.
3. Break it down into smaller, manageable pieces.

**Philosophy**: Build the right thing, the right way, one step at a time.
