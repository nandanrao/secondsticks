# secondsticks

A dailies tool for independent fiction films. It catalogs everything shot, learns about each file in
simple separate layers (details, speech, slates, descriptions), with **no timecode**. It is a set of
small commands that share one database per film, run by an agent with a person checking. The job ends at
a good catalog: every file labelled, grouped into takes, synced and checked against the script. A separate Premiere plugin will read an export of it (plan §11).

**Read `secondsticks-plan.md` before any work — it is the spec.** Section numbers below refer to it.
Part 1 (§1–7) is the current design, and §5 has the interface of every command, all built. Part 2 (§8–11) is
later work that has not been redesigned: do not build from it without checking first.

## Hard Constraints

These are not style preferences. Violating one is a bug, regardless of what else the change
achieves.

- **Never rename, move, or modify a source file.** Premiere matches proxies to originals by
  filename; mutating originals breaks offload checksums. All output is sidecar. People may rename
  or move files outside the tool, and a rescan must recognise them. (Organising files into
  folders is left for later, plan §10.)
- **Generated output stays out of the media folders.** Media stays pristine; generated files can
  be deleted and rebuilt. The store cannot: it holds human decisions (plan §3).
- **The store is append-only.** One SQLite database per film. `files`, `locations`,
  `annotations`, `day_devices` and `pairs` only ever gain rows, except when undoing a run (plan §3.6).
- **Fully idempotent.** Re-runs skip completed work, and write no rows when nothing changed.
- **The fingerprint is the identity.** A file's ID is the BLAKE3 hash of its contents. Filenames
  can change and can repeat across cards; use them only where an NLE requires it.
- **Count what was wrongly added, not only what was missed,** whenever matching is scored.
- **Confidence scores must be honest.** Their entire purpose is telling the editor which 15%
  to look at. Never inflate a score to make a run look clean.
- **Verify ffmpeg output duration against probed input duration.** ffmpeg can exit 0 having
  written truncated output on a damaged region; on a decode used for clap position this
  corrupts sync in a way that looks like a bad take rather than a bug. Fail on a discrepancy
  over one frame (§6.6).

## Tech Stack

- **Language**: Rust (stable, 1.89+) — single static binary, universal macOS via `lipo`
- **Build/test**: `cargo`; `clippy` for lint, `rustfmt` for format
- **Async/parallel**: `tokio` (API calls), `rayon` (ffmpeg + DSP)
- **CLI**: `clap` v4 derive · **XML**: `quick-xml` · **Errors**: `thiserror` + `anyhow`
- **DSP**: `biquad` for the clap detector (§5.13); `realfft` for matching sound (§5.14)
- **Review server**: `axum` + `rust-embed` · **Fuzzy match**: `strsim`
- **External**: `ffmpeg` / `ffprobe` ≥ 6.0 — verify version at startup and fail loudly on
  older builds (flag semantics changed, `-vsync` → `-fps_mode`)
- **APIs**: Gemini only for now, behind a swappable model interface (plan §4)

Deliberately **not** used: `symphonia` (we parse BWF/WAV natively, §7), `dasp-rs` (links
system OpenBLAS, breaks static linking and cross-compilation).

## Commands

```bash
cargo build --release          # build
cargo run -- scan <folder>     # catalog a folder; run inside a film project (README)
cargo test                     # run tests
cargo test <name>              # single test
cargo clippy --all-targets -- -D warnings    # lint
cargo fmt                      # format
```

**Order matters**: `cargo clippy -- -D warnings` and `cargo fmt --check` must pass before
committing. Run tests after every meaningful change.

## Project Structure

Organised by process. Everything only one process uses, including its database code and its tests, is in
that process's folder. What several use is in `utils/`.

```
src/
├── main.rs               # arguments, which command to run, exit codes
├── utils/                # used by every process; never uses one
│   ├── database/         # opens the database, adds rows, undoes runs (§3). Holds the schema
│   ├── annotations/      # every kind of annotation, its shape, which rows are current (§3.4)
│   ├── settings/         # finds the project folder; secondsticks.yaml; folder patterns (§5.1, §5.3)
│   ├── facts.rs          # ffprobe's output → probe and scene_take (§5.2)
│   ├── models/           # asking Gemini: prices, retries, the shape of an answer (§4)
│   ├── pictures/         # frames and contact sheets (§5.13)
│   ├── ffprobe.rs, fingerprint.rs, now.rs, sound.rs
│   └── report.rs         # what every command prints (§2.2)
└── processes/
    ├── locations/        # where every file is and was: moved, copied, missing (§3.3)
    ├── proxies/          # linking proxies, and proxies standing in for originals (§5.4, §6.4)
    ├── catalog/          # each file with its current answers; finding the file a person means
    ├── scan/  days/  proxy/  transcribe/  slate_find/  slate_read/  describe/  # the commands (§5)
    ├── sync/  pair/  takes/  show/  annotate/  init/  undo/                    # more of them
    └── export/           # takes → files for Premiere and Resolve (§5.17, §11)
tests/
├── commands.rs           # runs every process's end_to_end.rs, and tests that cover several
├── film/                 # the generated film those tests use (§6.6)
└── structure.rs          # checks the rules below
scripts/                  # dev-setup, dev-reset, dev-truth, dev-score: the test space (§6)
documentation/            # feature-level docs (cross-component behavior)
planning/                 # implementation plans and findings (temporary)
```

Inside a process folder:

- **`command.rs`**, **`io.rs`** and **`io/`** may touch the world: disk, database, other programs, clock.
- **Every other file is pure**: plain values in, plain values out. It starts with a `#![deny(clippy::disallowed_…)]`
  line, which makes clippy refuse the calls listed in `clippy.toml`.
- **`mod.rs`** says what the process does. Read it first. If it holds code, that code is pure.
- **`end_to_end.rs`** runs the real program. Unit tests stay at the bottom of the file they test.

`tests/structure.rs` and clippy enforce these rules:

- Pure files have the line, and use no IO file. This catches accidents; it cannot catch IO hidden inside
  another crate.
- `utils` never uses a process. A process uses only the ones listed for it in `tests/structure.rs`, all in
  one direction.
- Something used by one process lives there. It moves to `utils` when a second one needs it, not before.
- SQL is in the `io.rs` of the process that owns the table. The store gives it only a read-only query and
  `insert`, which stamps the run. Undo stays in `utils/database/runs.rs`, because it covers every table.
- A new table goes in the `Table` list in `utils/database/mod.rs`; a test fails until it does. A new kind of
  dependence between runs goes in `runs_depending_on`; nothing checks that.

**Naming note**: the `clap` crate (CLI parsing) collides with the domain term *clap* (slate
strike). Domain code says `transient` / `slate_clap`; `clap` unqualified always means the CLI
crate.

### Design decisions already made — don't relitigate without cause

The plan settled these deliberately; re-deriving them wastes a session:

- **Sync lays out the whole day first** (plan §5.14, agreed 27 December 2026, not built yet). Clocks and slates place
  each device as a whole, in the order it recorded. Sound then lines up each recording inside its window. It never
  changes the order, and files are never matched pair by pair. The code in `sync/` still does the older matching.
- **A lav's file date is its clock:** the moment the recording stopped. Never lose it.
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
