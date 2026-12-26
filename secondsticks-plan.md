# secondsticks — Implementation Plan

A pre-NLE dailies pipeline for no-budget independent fiction. Runs on a folder of camera
originals and separately-recorded audio, identifies scene/take for every file, groups them,
and computes sample-accurate sync — with **no timecode jam**.

**It never renames, moves, or modifies a single source file.**

> **The name.** "Second sticks" is what the 2nd AC calls when the first clap is fluffed and the
> slate has to be struck again. The tool is a second pass at the sticks — reading in post what
> was marked on set.
>
> **Architecture summary.** The pipeline is **audio-first**: the camera scratch track carries the
> verbal slate just as the recorder files do, so labeling requires no video decoding in the common
> case. Frame extraction and the vision model are a *triggered fallback* (Phase 2), not core
> pipeline. Matching is a multi-evidence, order-constrained alignment (Section 9), not a naive
> label-join. Implementation language is Rust.

---

## 1. Goals and Non-Goals

### Goals

1. Identify scene and take for every camera clip and every audio file, with no timecode.
2. Correctly group N camera clips with M audio files per take, where devices were started and
   stopped independently and **not every device recorded every take**.
3. Compute sample-accurate sync offsets from the clap transient.
4. Emit importable files so the editor opens Premiere or Resolve to already-organized,
   already-synced material.
5. Flag low-confidence results for human review rather than silently guessing.

### Non-Goals

- No waveform cross-correlation as a general sync fallback. If there's no clap and no slate, we
  flag it.
- Not a documentary/unslated logger. Fiction only.
- Not a Premiere plugin. CLI, runs before any NLE opens.
- Variable frame rate is detected and refused. Appendix B.

### Hard Constraints

| Constraint | Why |
|---|---|
| Never rename source files | Premiere matches proxies to originals **by filename**. |
| Never write into source files | Mutating originals breaks offload checksums. All output is sidecar. |
| All output in `.secondsticks/` | Media folder stays pristine; whole run is deletable. |
| Fully idempotent | Re-runs skip completed work, produce identical output. |
| Filename is the join key | Camera filenames are already unique and stable. |

---

## 2. Architecture

```
                    ┌──────────────────────────────┐
                    │ Stage 0: Inventory           │
                    │ classify, probe, BWF bext,   │
                    │ device grouping, VFR gate    │
                    └───────────────┬──────────────┘
                                    │
                    ┌───────────────▼──────────────┐
                    │ Stage 1: Audio normalization │
                    │ ALL sources — external audio │
                    │ AND camera scratch tracks    │
                    └───────────────┬──────────────┘
                                    │
                    ┌───────────────▼──────────────┐
                    │ Stage 2: Clap detection      │
                    │ per file, ranked candidates  │
                    └───────────────┬──────────────┘
                                    │
                    ┌───────────────▼──────────────┐
                    │ Stage 3: ASR (Groq Whisper)  │
                    │ full transcript + word times │
                    │ → verbal slate parse         │
                    └───────────────┬──────────────┘
                                    │
                    ┌───────────────▼──────────────┐
                    │ Stage 4: Segmentation        │
                    │ split continuous rolls into  │
                    │ take-regions                 │
                    └───────────────┬──────────────┘
                                    │
                    ┌───────────────▼──────────────┐
                    │ Stage 5: MATCHING (§9)       │
                    │ clock models → pairwise      │
                    │ evidence → monotonic DP →    │
                    │ MST global consistency       │
                    └───────────────┬──────────────┘
                                    │
                          ┌─────────▼─────────┐
                          │ confident?        │
                          └────┬─────────┬────┘
                          yes  │         │  no
                               │         │
                               │  ┌──────▼──────────────────┐
                               │  │ PHASE 2 FALLBACK (§10)  │
                               │  │ frame extract → VLM     │
                               │  │ reads physical slate    │
                               │  │ → re-enter Stage 5      │
                               │  └──────┬──────────────────┘
                               │         │
                    ┌──────────▼─────────▼─────────┐
                    │ Stage 6: Sync + Emit         │
                    │ manifest / xmeml / csv / xmp │
                    │ / review.html                │
                    └──────────────────────────────┘
```

**Central insight:** the camera scratch track is a *first-class witness* to the verbal slate. The
2nd AC announces loudly, close to camera, in a deliberately quiet room. In the common case the
video branch gets its label with zero frames decoded.

---

## 3. Environment

Rust (stable, 1.80+). Single static binary, cross-compiled to `aarch64-apple-darwin` and
`x86_64-apple-darwin`, `lipo`'d into a universal binary.

```toml
[dependencies]
tokio        = { version = "1", features = ["full"] }
reqwest      = { version = "0.12", features = ["json", "multipart", "stream"] }
serde        = { version = "1", features = ["derive"] }
serde_json   = "1"
clap         = { version = "4", features = ["derive"] }
quick-xml    = { version = "0.36", features = ["serialize"] }
thiserror    = "2"
anyhow       = "1"
rayon        = "1"
rustfft      = "6"          # Phase 1b only — see §6.2
biquad       = "0.5"
rust-embed   = "8"
axum         = "0.7"        # review server
tracing      = "0.1"
strsim       = "0.11"       # fuzzy scene-list matching
```

Deliberately **not** used:

- `symphonia` — we parse BWF/WAV natively (§5.2) and shell to ffmpeg for everything else.
- `dasp-rs` — the closest librosa analogue, but it links system OpenBLAS, which breaks static
  linking and cross-compilation. Fine for prototyping, do not ship.

**External:** `ffmpeg` / `ffprobe` ≥ 6.0. Verify version at startup and fail loudly on older
builds — flag semantics changed (`-vsync` → `-fps_mode`) and a stale Homebrew 4.x will behave
subtly differently rather than erroring.

**Distribution:** Homebrew tap (`brew install nandan/tap/secondsticks`). This sidesteps macOS
Gatekeeper quarantine entirely and costs nothing. Developer ID signing + notarization only if
you later want direct download.

### API keys

- `GROQ_API_KEY` — `whisper-large-v3-turbo`
- `FIREWORKS_API_KEY` — `qwen3-vl-8b-instruct` (Phase 2 only)
- `DEEPINFRA_API_KEY` — optional ASR failover

---

## 4. Output Layout

```
DAY_03/
├── A001C0023_250714_R1AB.mov        ← untouched
├── AUDIO/
│   ├── ZOOM0041_Tr1.wav             ← untouched
│   └── RODE_0087.wav                ← untouched
└── .secondsticks/
    ├── manifest.json                ← SOURCE OF TRUTH
    ├── cache/                       ← per-stage, keyed on (path, size, mtime_ns)
    ├── work/                        ← temp FLAC/JPEG
    ├── out/
    │   ├── dailies.xml              ← FCP7 XML (xmeml)
    │   ├── metadata.csv             ← Resolve metadata import
    │   ├── sidecars/*.xmp
    │   └── review.html
    └── logs/
```

---

## 5. Stage 0 — Inventory

### 5.1 Classify

Walk the folder. Classify by `ffprobe` stream inspection, not extension alone:

- **camera clip** — has a video stream
- **external audio** — audio only
- **camera proxy** — see 5.5
- **ignore** — sidecars, `.THM`, `.CPF`, `.DS_Store`

### 5.2 Parse BWF `bext` natively — do this first

Production sound is overwhelmingly Broadcast Wave: RIFF plus PCM. Write a RIFF chunk walker
(~80 lines). It gives you three things:

**(a) Pre-existing scene/take metadata.** Some recorders write scene and take into `iXML`
directly from the sound report. If present, **the labeling problem is already solved for that
file.** Check before spending a cent on ASR.

**(b) Device identity.** `bext.Originator` and `OriginatorReference` carry recorder model and
serial. This is the basis of device grouping (§5.4).

**(c) Free-running clock.** `bext.OriginationDate`, `OriginationTime`, and critically
**`TimeReference`** — samples since midnight on the device's *own* clock. Most recorders write
this even with no external jam. If the crew's devices had roughly correct clocks that morning,
this brackets every file to within seconds or minutes across devices — enough to cut match
candidates from 300 to about 3, for free.

**(d) PCM samples.** The `data` chunk is right there. Read it directly for clap analysis at
native sample rate — no ffmpeg round-trip, no two-stage coarse/refine dance. 24-bit is the only
fiddly part (3-byte samples, sign-extend to i32; ~10 lines).

Non-WAV audio (some recorders write FLAC natively) falls back to ffmpeg decode.

### 5.3 Probe

```bash
ffprobe -v quiet -print_format json -show_format -show_streams <file>
```

Cache on `(absolute_path, size, mtime_ns)`. Never re-probe unchanged files.

### 5.4 Device grouping and sequencing

Partition all audio files into **devices**. Signals, in priority order:

1. `bext.Originator` / `OriginatorReference` (authoritative when present)
2. Filename pattern — `ZOOM0041_Tr1.wav`, `240714_001.WAV`, `RODE_0087.wav`
3. Technical signature — sample rate, bit depth, channel count
4. Containing directory

Then **sort each device's files temporally**:

1. `bext.OriginationDate` + `OriginationTime` (preferred)
2. Filename numeric sequence
3. Filesystem mtime (last resort — unreliable after card copies)

**Verify monotonicity explicitly.** The core assumption is that each device's files are in
temporal order and that this order is consistent across devices. It usually holds, but breaks
if a card was reformatted mid-day or a clock rolled past midnight. Check that all three sort
methods agree; where they disagree, flag the device and downgrade the reliability weight of its
ordering in §9.5 rather than trusting it blindly.

### 5.5 Camera proxy discovery (Phase 2 only)

Only relevant if the visual fallback fires. Detect generically:

1. Index video files by basename stem, stripping proxy suffixes (`S01`, `_proxy`, `_PRX`).
2. Where stems collide, verify identical duration (±1 frame) and frame rate.
3. Lowest resolution = proxy, highest = original.
4. Also sweep `PRIVATE/M4ROOT/SUB/`, `SUB/`, `PRIVATE/PANASONIC/`, `Proxy/`.

### 5.6 VFR gate

Compare `r_frame_rate` to `avg_frame_rate` on every camera clip. Differ by >0.1% → variable
frame rate → **abort with a list of offending files**. VFR breaks both proxy↔original frame
equivalence and frame-based XML offsets, producing creeping drift that looks like bad sync
rather than a bug. Do not attempt compensation.

### 5.7 Scene list

`--script scenes.txt`, newline-delimited valid scene identifiers:

```
1
2A
2B
12
12A
47
```

Used to constrain ASR parsing (§7.3) and the VLM prompt (§10.3). **This is the single
highest-leverage accuracy input in the pipeline.** Without it, warn loudly.

---

## 6. Stages 1–2 — Audio Normalization and Clap Detection

### 6.1 Normalization

Two distinct products per source:

| Product | Purpose | How |
|---|---|---|
| **Native-rate samples** | clap detection, sync offsets | native RIFF parse (§5.2), or ffmpeg for non-WAV |
| **16 kHz mono FLAC** | ASR upload | `ffmpeg -ac 1 -ar 16000 -c:a flac` |

Use ffmpeg's `swresample` for the downsample — you want a proper polyphase filter, not naive
decimation.

**Camera scratch tracks get the same treatment:**

```bash
ffmpeg -i A001C0023.mov -vn -ac 1 -ar 16000 -c:a flac work/scratch/A001C0023.flac
```

`-vn` skips video decode entirely. Fast even on large 4K files. If a clip has no audio stream,
mark `scratch_audio: false` → routes directly to Phase 2.

FLAC at 16k mono is ~1 MB/min versus ~17 MB/min for 24-bit/48k stereo. This matters: hosted
transcription endpoints cap uploads near 100 MB, which is only ~6 minutes of raw production
audio. Chunk anything over 80 MB into 20-minute segments with 10 s overlap; offset word
timestamps by chunk start and dedupe the overlap.

### 6.2 Clap detection

A clapperboard strike is broadband, has an attack under ~1 ms, a high crest factor, sits in
relative quiet, and decays fast.

**v1 is pure time domain — no FFT, no DSP dependency, ~80 lines:**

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

**Add `rustfft` only if measurement demands it.** The case for spectral flux and spectral
flatness is discriminating a slate clap from *other* sharp transients — a door slam, a dropped
C-stand, an in-scene hand clap. You don't yet know whether that's your failure mode. Measure
first.

**Process in 10-second blocks with 1-second overlap.** A two-hour roll at native rate is
gigabytes; don't load it. The overlap must exceed the longest analysis window (the 500 ms
pre-silence check) so candidates straddling a boundary aren't lost.

**Prototype the detector in Python first.** Tuning a detector is a *visual* activity — you need
to plot the envelope, the candidate peaks, and the ground truth together and look at why a
detection failed. librosa + matplotlib is far better at that loop than anything in Rust. Mark
up 50 takes from real footage by hand, iterate until soft sticks and second sticks behave, then
port the settled algorithm. Porting a validated detector is mechanical; discovering the right
features without plotting is not.

### 6.3 Shooting conventions

**Second sticks.** Slate clapped twice. Return all candidates ranked; select the last
high-confidence clap before sustained speech (first point where voiced energy persists >1.5 s).

**Tail slate.** Clapped at the end, board inverted. If nothing in the first 30 s, search the
last 30 s. Set `tail_slate: true` — Phase 2's prompt must expect inverted lettering.

**Soft sticks.** Sticks closed silently by hand to avoid startling an actor. **No transient
exists.** Detection failure is correct behavior here; routes to Phase 2.

**MOS.** No sound. Video branch only, no offset.

### 6.4 Output

```json
{
  "claps": [
    {"sample": 1234567, "seconds": 25.7201, "confidence": 0.94, "rank": 1},
    {"sample": 1198000, "seconds": 24.9583, "confidence": 0.61, "rank": 2}
  ],
  "selected": 0,
  "method": "transient"
}
```

`method: "none"` if nothing clears the confidence floor.

---

## 7. Stage 3 — ASR (Groq Whisper)

### 7.1 Transcribe everything, on every device, including camera scratch

Cost is $0.04/hr. A full 20-hour shoot is under a dollar. **Do not build a head-only
optimization** — it saves nothing and costs complexity.

Transcribing in full yields a searchable dialogue transcript of the entire production as a
byproduct, and — more importantly for §9 — **word-level timestamps across every device**, which
is the backbone of content matching.

### 7.2 Request

```
POST https://api.groq.com/openai/v1/audio/transcriptions
  model=whisper-large-v3-turbo
  file=<flac>
  response_format=verbose_json
  timestamp_granularities[]=word
  temperature=0
  prompt="Film set slate announcements. Scene numbers with letter suffixes and take numbers.
          Examples: scene twelve apple take three; scene 47 take 1; scene 2 baker take 12."
```

The `prompt` biases decoding toward slate vocabulary — measurably fewer mishears on exactly
the tokens that matter.

Concurrency 8–16. Note the **10-second minimum billing per request** — another argument for
whole files over snippets. Free tier allows 2,000 requests/day. Fall back to DeepInfra
`openai/whisper-large-v3` on repeated 429/5xx.

### 7.3 Constrained slate parsing

Never trust free-form output. Parse against a grammar:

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

Constraining to a closed set turns transcription into classification. Unconstrained Whisper
hallucinates plausible scene numbers *confidently*, and a confident wrong label is worse than
no label.

### 7.4 Per-file output

```json
{
  "scene": "12A", "take": 3,
  "source": "asr",
  "raw_text": "scene twelve apple take three",
  "slate_word_start": 24.10, "slate_word_end": 25.40,
  "confidence": 0.88,
  "in_scene_list": true,
  "word_onsets": [24.10, 24.38, 24.71, ...],
  "transcript": "...full dialogue..."
}
```

---

## 8. Stage 4 — Segmenting Continuous Rolls

**The unit of matching is `take ↔ (file, time_range)`, not `take ↔ file.**

Devices differ in rolling discipline. The Zoom may stop and start per take while a Rode lav
rolls continuously across eight takes. A naive file-to-file join cannot express this.

For each audio file, produce **segments**:

1. Seed boundaries at every detected clap (§6.2).
2. Refine using sustained silence (>3 s below the file's noise floor + 6 dB).
3. Cross-check against verbal slate positions from §7 — a segment should contain at most one
   slate announcement.
4. A file with exactly one clap and no long internal silence is a single segment spanning the
   whole file (the per-take case).

Emit segments as first-class objects with `(file, start_sample, end_sample)`. Everything
downstream operates on segments.

---

## 9. Stage 5 — Matching

This is the core of the tool. Prior art is real but solves a *harder* problem: the literature
(SyncSink/Panako, Six & Leman 2015; Google's minimum-spanning-tree approach) aligns unordered
user-generated video from strangers' phones. We have three structural advantages they don't:
**slates, per-device monotonic ordering, and a known scene list.** Use their machinery,
constrained heavily by ours.

### 9.1 Bootstrap clock models

1. Collect **anchor matches**: takes where two or more independent devices produced the same
   parsed slate label with high confidence.
2. For each device, robustly fit `t_true = a·t_device + b` against the anchors, where
   `t_device` comes from `bext.TimeReference` / `OriginationTime`. Use Theil–Sen or RANSAC —
   ordinary least squares will be wrecked by a single bad anchor.
3. `b` is the device's clock offset; `a` captures drift.
4. Apply to every un-anchored segment to produce a predicted true-time window.

**Confident matches teach you the clock; the clock then resolves the ambiguous ones.** This
typically narrows candidates from hundreds to a handful before any content comparison runs.

Devices lacking usable `bext` timestamps get no clock model — they rely on ordering and content
alone. Note this in their confidence.

### 9.2 Pairwise evidence channels

For each candidate segment pair, compute independent scores. Combine with weights tuned against
the golden manifest (§13).

**(a) Slate label agreement** — strongest signal. Both parsed the same `(scene, take)`.

**(b) Onset-envelope correlation** — compute a coarse energy envelope (~50 Hz frames, i.e. 20 ms),
normalize, cross-correlate. This is what PluralEyes-class tools actually use rather than raw
waveform, and it is robust across wildly different microphones because it encodes *when* sound
happens rather than what it sounds like. Peak sharpness (peak-to-average ratio of the
correlation function) is the confidence measure.

**(c) Word-onset timing fingerprint** — the strongest tool for this specific problem, and
essentially free since ASR already ran. Take the word onset sequence from each segment, find the
constant offset maximizing alignment, score by fraction of words matching within ~150 ms.

Why it works where other methods fail:
- Robust to microphone character, because it operates on *semantic events*, not signal shape. A
  chest lav and a boom disagree about spectrum but agree about when words start.
- **Discriminates between takes of the same lines.** Text similarity cannot — take 3 and take 7
  of a scene contain identical words. But delivery timing differs between takes. The
  inter-onset interval sequence is effectively a performance fingerprint.

Caveat: Whisper word timestamps derive from cross-attention and are imprecise (±50–100 ms), so
keep tolerance generous and require enough words (≥20) before trusting the score.

**(d) Transcript text similarity** — identifies *scene*, not take. Useful for narrowing, never
for final take assignment.

**(e) Duration similarity** and **(f) clock-model bracket proximity** — cheap priors.

### 9.3 Monotonic sequence alignment

For each device, align its segment sequence against the camera's clip sequence using
Needleman–Wunsch-style dynamic programming, with gaps allowed on **both** sides:

- gap in device sequence = device was off for that take
- gap in camera sequence = device recorded something the camera didn't (wild track, room tone)

Substitution cost = inverse of the combined pairwise score from §9.2.

**This is a global error-correcting code.** If one clip's slate reading says take 7 where it
should say take 1, every neighbor disagrees and the ordering constraint out-votes it. A single
DP pass will fix more errors than any amount of per-file threshold tuning.

Weight each device's ordering reliability by the monotonicity check from §5.4.

### 9.4 Global consistency

Some device pairs never overlap directly (device C rolled only on scenes 1–4, device A only on
5–9, both overlapped B). Build a graph: nodes = segments, edges = pairwise offsets with
confidence weights. Solve with a **minimum spanning tree** over the confidence-weighted graph
to propagate a globally consistent solution — this is the approach Google's multi-signal
synchronization work found dramatically faster than belief propagation at equivalent accuracy.

Optionally validate with 3-clique consistency: for any triangle A–B–C, offsets should satisfy
`offset(A,B) + offset(B,C) ≈ offset(A,C)`. Violations indicate a bad edge.

### 9.5 Confidence and escalation

| Situation | Action | Confidence |
|---|---|---|
| ≥2 devices agree on label, ordering consistent | accept | 0.95+ |
| 1 device labeled, ordering + clock consistent | accept, mark `single_source` | 0.75 |
| Labels conflict, ordering resolves | accept ordering, flag | 0.60 |
| Labels conflict, ordering ambiguous | **escalate to Phase 2** | — |
| No label anywhere on a camera clip | **escalate to Phase 2** | — |
| Phase 2 also fails | flag for human review | — |

Additional sanity checks: take numbers within a scene should be roughly sequential in recording
order; duplicate `(scene, take)` across camera clips flags both; the verbal slate should fall
within ~5 s before the detected clap.

The whole purpose of the confidence score is telling the editor **which 15% to look at**, so it
must be honest. Never inflate.

---

## 10. Phase 2 — Visual Fallback

Fires only on segments escalated by §9.5. Expected trigger rate 5–15%, but **measure it on your
own footage** — it depends entirely on crew slate discipline.

Cases that require it: silent slates, MOS with a visible board, noisy exteriors where wind
buries the announcement on *every* device simultaneously (the failure mode redundancy doesn't
protect against), and verbal/written mismatch where the AC says one number and writes another.

### 10.1 Frame source

Prefer a camera-generated proxy (§5.5); otherwise the original. Either is fine — you only ever
decode ~30 seconds, never a whole file. `-ss` before `-i` for fast seek.

Frame equivalence between proxy and original holds because both are CFR with identical duration
and frame rate, verified in §5.5–5.6.

### 10.2 Clap-anchored extraction

When a clap was found in the scratch track at time `T`, the slate is held still and legible in
the second *before* the sticks close. During the swing it is motion-blurred; after, it's pulled
from frame.

```bash
ffmpeg -ss <T-1.5> -i <source> -t 1.3 -vf "scale=1280:-2" -q:v 3 \
  work/frames/<stem>/%03d.jpg
```

Select 5 frames, ranked by sharpness (variance of the Laplacian). **Frame selection is the hard
part of slate OCR, and the clap detector solves it for free.**

**No-clap path** (soft sticks, MOS) — two-stage:

- **A, cheap detection:** first 30 s at 1 fps, 640 px, `-q:v 8`. Send all ~30 frames in **one**
  VLM call asking only *which contain a slate*. Detection is easy at low quality.
- **B, expensive reading:** re-extract hits at native rate and full resolution, then run 10.3.

If the head yields nothing, repeat on the last 30 s for a tail slate.

### 10.3 VLM prompt

`accounts/fireworks/models/qwen3-vl-8b-instruct`. 8B is sufficient — slate lettering is large,
high-contrast block text. Send 5 frames in one request, base64, 1280 px long edge.

```
You are reading a film production clapperboard (slate) from frames of a single take.

Valid scene identifiers for this production are:
1, 2A, 2B, 12, 12A, 47, ...

Return ONLY a JSON object, no prose, no markdown fences:
{
  "scene": "<one of the valid identifiers, or null>",
  "take": <integer or null>,
  "roll": "<string or null>",
  "slate_visible": <bool>,
  "inverted": <bool>,
  "legible": <bool>,
  "confidence": <float 0-1>
}

Notes:
- The slate may be upside down (a tail slate). Read it anyway and set "inverted": true.
- If no slate is visible in any frame, set "slate_visible": false and all fields null.
- Do not guess a scene identifier absent from the valid list. Return null instead.
```

`temperature: 0`, `response_format: {"type":"json_object"}`. Concurrency 10–20.

### 10.4 Re-enter matching

VLM output is another evidence channel. Feed it back into §9.2 as a high-weight label source and
re-run §9.3–9.5 for the affected region. Do not treat it as final truth — a VLM reading that
contradicts a strong monotonic ordering should still lose.

---

## 11. Stage 6 — Sync and Emit

### 11.1 Offset computation

For each camera clip / audio segment pair in a matched take:

```
offset_seconds = clap_position_in_camera_file − clap_position_in_audio_segment
```

Both are **within-file** positions at native sample rate. No cross-correlation. Exact.

Positive offset = recorder rolled first (the usual case).

Where no clap exists on one side (soft sticks), fall back to the §9.2(b) envelope correlation
offset and mark `sync_method: "envelope"` with reduced confidence.

### 11.2 Frame quantization

FCP7 XML positions are integer frames. Rounding costs up to half a frame — 21 ms at 24 fps.
Acceptable for most work, marginal for tight lip sync.

- `dailies.xml` carries frame-rounded positions; log the rounding error per clip.
- `manifest.json` carries the exact sample offset.
- `--render-synced` writes pre-slipped audio copies into `.secondsticks/out/synced_audio/` — **new
  files**, originals untouched.

Always report quantization error; never hide it.

### 11.3 `manifest.json` (source of truth)

```json
{
  "version": "2.0",
  "generated": "2026-07-25T14:03:00Z",
  "root": "/Volumes/SHOOT/DAY_03",
  "devices": [
    {
      "id": "zoom-F6-0041",
      "originator": "ZOOM F6",
      "files": ["ZOOM0041_Tr1.wav", "ZOOM0042_Tr1.wav"],
      "clock_model": {"a": 1.0000023, "b": -412.88, "anchors": 27, "residual_ms": 340},
      "monotonic": true
    }
  ],
  "segments": [
    {
      "id": "seg-0031",
      "file": "ZOOM0041_Tr1.wav",
      "device": "zoom-F6-0041",
      "start_sample": 0, "end_sample": 5760000,
      "scene": "12A", "take": 3,
      "clap": {"sample": 987654, "seconds": 20.5761, "confidence": 0.91},
      "asr": {"scene": "12A", "take": 3, "confidence": 0.88},
      "word_onsets": [24.10, 24.38, "..."],
      "confidence": 0.95
    }
  ],
  "clips": [
    {
      "filename": "A001C0023_250714_R1AB.mov",
      "duration": 132.416, "fps": "24000/1001",
      "scene": "12A", "take": 3,
      "clap": {"sample": 1234567, "seconds": 25.7191, "confidence": 0.94},
      "asr_scratch": {"scene": "12A", "take": 3, "confidence": 0.90},
      "vlm": null,
      "phase2_triggered": false,
      "confidence": 0.96
    }
  ],
  "takes": [
    {
      "scene": "12A", "take": 3,
      "camera": ["A001C0023_250714_R1AB.mov"],
      "segments": ["seg-0031", "seg-0032"],
      "offsets": {"seg-0031": 5.1430, "seg-0032": 5.1430},
      "offsets_frames": {"seg-0031": 123},
      "quantization_error_ms": 8.2,
      "sync_method": "clap",
      "evidence": ["asr:zoom", "asr:scratch", "ordering"],
      "confidence": 0.96
    }
  ],
  "unmatched": {"wild": [], "mos": [], "unidentified": []}
}
```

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
- If a computed `start` is **negative** (camera rolled first), set `start=0` and trim the source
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
every `needs_review` item show: the best slate frame if Phase 2 ran, every device's ASR reading
side by side with disagreements highlighted, the transcript snippet, the proposed label
(editable), and the ordering context (neighboring takes) so the human can see why the DP
disagreed.

Corrections write back to `manifest.json`. Re-run `secondsticks emit` to regenerate the XML.
**Human correction is a metadata edit, never a timeline edit** — the whole payoff of keeping the
manifest as source of truth.

---

## 12. Performance and Cost

**Audio-only is dramatically cheaper than v1**, because frame extraction — previously the
dominant cost — now runs on ~10% of clips instead of all of them.

| Stage | Driver | Strategy |
|---|---|---|
| Probe + bext parse | process spawn, I/O | batch; cache on (path, size, mtime) |
| Audio normalize | I/O | `-vn` skips video decode; rayon across cores |
| Clap detect | CPU | native-rate samples, streamed in blocks; rayon |
| ASR upload | network | 16k mono FLAC ≈ 1 MB/min, ~17× smaller than raw |
| ASR inference | API | 8–16 concurrent; ~200× real time |
| Matching | CPU | DP + MST, negligible |
| Phase 2 | CPU + API | only escalated clips |

**Per 100 takes** (2 min average, 3 audio devices + scratch, ~10% Phase 2):

- ASR: ~13 hrs audio × $0.04/hr = **$0.53**
- VLM: ~10 clips × 5 frames ≈ **$0.02**
- **Total: ~$0.55.** A full feature runs $3–5.

**Wall clock: 8–12 minutes per 100 takes**, down from 15–30 in v1.

Two independent concurrency limits: a rayon pool sized to CPU count for ffmpeg and DSP, and a
separate tokio semaphore for API calls. They must not contend.

**Cache every stage** to `.secondsticks/cache/<stage>/<key>.json`. Re-running after a crash or a
single correction must not re-transcribe the other 299 files.

### Operating cadence

Run **nightly, per shoot day** (40–60 takes, under 10 minutes) rather than once at wrap. The
value isn't throughput — it's discovering on day three that the 2nd AC mumbles take numbers or
the exterior wind is burying every slate, while twelve shoot days remain to fix the convention.

---

## 13. CLI

```
secondsticks scan   <folder>                      # inventory + VFR gate; no API calls, no cost
secondsticks run    <folder> --script scenes.txt  # full pipeline
secondsticks review <folder>                      # localhost review server
secondsticks emit   <folder> --format xmeml,csv,xmp
```

Twelve characters is a lot to type nightly. Install a `sticks` symlink alongside the primary
binary (the Homebrew formula should create both), and keep `secondsticks` as the canonical name
for the package, repo, and docs.

```
--script PATH          Valid scene list (strongly recommended)
--no-phase2            Audio only; flag rather than escalate
--phase2-threshold F   Confidence below which visual fallback fires (default 0.7)
--fps-override RATE
--render-synced        Pre-slipped audio copies for sub-frame accuracy
--emit-xmp
--keep-work
--concurrency N        API concurrency (default 12)
--dry-run              Report planned work and estimated cost; make no calls
--force-stage STAGE
```

`--dry-run` must print estimated cost before spending anything.

---

## 14. Testing

1. **Synthetic fixtures.** Video with a known-position synthetic clap plus an audio file with the
   same clap at a different offset. Assert recovered offset matches ground truth to within one
   sample.
2. **Matching fixtures.** Construct multi-device scenarios: device off for takes 3–5; one device
   rolling continuously across eight takes while another goes per-take; a wild track with no
   camera counterpart; duplicate take numbers. Assert correct grouping and gap placement.
3. **Convention fixtures.** Second sticks, tail slate, soft sticks, MOS.
4. **Ordering repair.** Inject a wrong label mid-sequence; assert the monotonic DP corrects it.
5. **Golden manifest.** One real shoot day, hand-verified, checked in as the regression target.
   This is also where §9.2 evidence weights get tuned.
6. **Idempotency.** Run twice; assert byte-identical manifest and zero API calls on run two.
7. **Emitter validation.** Round-trip `dailies.xml` through both Premiere and Resolve; confirm
   bins, naming, and sync within one frame.
8. **Failure injection.** Corrupt audio, zero-length files, missing scene list, API 429 storms,
   VFR files, WAVs with no `bext`. All must fail loudly and specifically.

### The ffmpeg truncation trap

ffmpeg can **exit 0 having written truncated output** when it hits a damaged region mid-file. On
a decode used for clap position, silent truncation shifts the timeline and corrupts sync in a way
that looks like a bad take rather than a bug. **Always verify output duration against probed input
duration and fail on a discrepancy exceeding one frame.**

---

## Appendix A — Why not waveform cross-correlation

Existing tools (Syncaila, the late PluralEyes, Resolve's built-in) brute-force correlate
waveforms across the whole shoot day. That approach degrades badly when the reference is a
body-worn lav rather than a boom, confuses itself on repeated takes of identical dialogue
(Syncaila's own docs recommend splitting projects to mitigate this), and yields frame-accurate
rather than sample-accurate results.

Deriving the label first and the offset from a single sharp transient replaces a search problem
with a join. More accurate and far cheaper.

Prior art worth reading: **SyncSink / Panako** (Six & Leman, "Synchronizing Multimodal Recordings
Using Audio-To-Audio Alignment", 2015 — GPL, so read it, don't vendor it), Wang's 2003 landmark
fingerprinting paper, and Google's minimum-spanning-tree approach to multi-signal
synchronization. All solve a harder version of this problem: unordered captures with no slates,
no ordering, no scene list.

## Appendix B — Variable frame rate

VFR breaks proxy↔original frame equivalence and frame-based XML offsets, producing creeping
drift. Detection is implemented (§5.6) and aborts the run. Remediation if ever needed:
`ffmpeg -fps_mode cfr -r <rate>` before ingest, treating the transcode as the new original.
Deliberately out of scope.

## Appendix C — Camera RAW

ffmpeg cannot decode Blackmagic BRAW or RED R3D. Mitigations, in order: (1) audio-first means
Phase 2 rarely fires, so this affects only a small subset; (2) use camera-generated proxies
found in §5.5; (3) failing both, the BRAW SDK or REDline CLI would be required. Detect and
report clearly. Out of scope for v1.
