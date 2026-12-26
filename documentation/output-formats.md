# Output formats — live import testing

Status: `secondsticks export` writes these files from the real catalog (plan §5.17). The XML has not yet been imported
into Premiere. The older `fixture` and `emit` commands below invent labels, to try the format on any folder.

## The workflow being tested

```
raw camera + audio in a folder
  -> secondsticks scan / fixture / emit        (read-only; all output in .secondsticks/)
  -> import dailies.xml into Premiere          (bins, sequences, scene/take metadata)
  -> Premiere creates proxies                  (attached to master clips)
  -> edit with proxies, audio already in sync
  -> toggle proxies off -> back on the raw originals
  -> colour, export
```

### Why the proxy step works

Premiere attaches proxies to **master clips**, not to timeline instances. Every `<file>`
in `dailies.xml` is defined once and referenced by id thereafter, and every clipitem
carries a `<masterclipid>` pointing at one master clip per source file. So attaching a
proxy once swaps that media in *every* take sequence that references it, and toggling
proxies off returns to the originals — the originals were never unlinked, so "relink back
to raw" is a toggle, not a conform.

This is also why the no-duplicate-media rule matters more than it first appears: if a file
were redefined at each use, Premiere would create several master clips for one source, and
a proxy attached to one of them would leave the others on originals. Mixed proxy/original
playback in one timeline is the failure mode.

### Why the VFR gate protects this workflow specifically

Premiere-generated proxies match the original's duration and frame rate. That equivalence
is what keeps a frame-based offset valid across the proxy toggle. Variable frame rate
breaks it — the proxy's frame timing diverges from the original's, and sync drifts as the
take plays. Plan §10 refuses VFR rather than compensating; that gate is what
makes steps 4–6 safe, not just an XML detail.

### Where the tool's job ends

At ingest. Everything after the edit — sending to Resolve for colour, conform, export — is
an ordinary Premiere round-trip that does not involve secondsticks.

## Running it

```bash
cargo run -- scan    <folder>                     # inventory + VFR gate, no cost
cargo run -- fixture <folder> --script scenes.txt  # invent labels -> manifest.json
cargo run -- emit    <folder> --path-prefix /Volumes/SHOOT/DAY_03 --master-clips
```

Everything lands in `<folder>/.secondsticks/`. Nothing outside it is touched, and deleting
that directory reverts the whole run.

`--path-prefix` matters because the machine generating the XML is usually not the machine
running Premiere. `pathurl` entries are absolute, so the prefix rewrites the media root to
wherever the drive mounts on the import machine. Without it, every clip imports offline.

| Flag | Question it answers |
|---|---|
| `--master-clips` | declare a project-panel item per source file carrying scene/take, independent of any sequence |
| `--audio-layout per-channel` (default) | one track per source channel, each pinned to a `<sourcetrack>` index |
| `--audio-layout per-file` | one track per segment, letting the NLE unpack channels itself |
| `--include-scratch` | whether declaring camera scratch audio on the `<file>` element changes import behavior |
| `--review-threshold` | how much material lands in `_REVIEW` |

## Before importing into Premiere

**Turn off Preferences → Media → "Write XMP ID to Files on Import".** With it on, Premiere
writes XMP identifiers *into* the camera originals on import. That mutates files this tool
goes to some length never to touch, and it breaks offload checksums. It is Premiere doing
it, not us, and no amount of care on our side prevents it.

Point proxy output somewhere outside the camera-original folder if you want the media
folder to stay pristine — Premiere's ingest presets decide where proxies land.

## Resolve: order of operations

Resolve does not take metadata from the XML the way Premiere does. Do it in this order:

1. Import the media into the Media Pool.
2. Right-click the pool → **Import Metadata from CSV**, pointing at `metadata.csv`. Rows
   match on **File Name**, so the media must already be in the pool.
3. Import `dailies.xml` for the timelines.

## What the fixture deliberately produces

The labels are fiction, but the *structure* is chosen to break importers. From any folder
with enough material, the fixture reserves:

- a **two-camera take** (two video tracks in one sequence)
- a take whose audio needs a **negative-offset source trim** — camera rolled first, so
  `start` would be negative; the emitter pins `start=0` and moves the source in-point
  instead, since a negative `start` is invalid
- one audio file **carved into consecutive segments across several takes** — the
  continuous-roll case from plan §8, where a naive file-to-file join would fail
- an **MOS clip** (video, no audio)
- a **wild track** (audio, no camera counterpart)
- a **low-confidence take** routed to the `_REVIEW` bin instead of its scene bin

Offsets cycle through both signs so the trim path is always exercised. Exceptions carry
Premiere colour labels: `Rose` for review, `Mango` for MOS and wild.

## Known structural limitation: per-file metadata cannot express per-segment truth

`metadata.csv` is keyed by **File Name** — that is how Resolve matches rows to media. XMP
sidecars are likewise one-per-file. But a sound recorder rolling continuously across eight
takes is *one file* carrying *eight* scene/take values.

So for continuously-rolled audio, the CSV and XMP paths are lossy by construction: they
carry one label per file, and the emitter writes the last take that used it. Only
`dailies.xml` carries per-take truth, because only it has segments with in/out points.

This is not a bug to fix in the emitter — it is a property of filename-keyed metadata. It
does mean **the XML is the real deliverable**, and CSV/XMP are conveniences that are fully
correct only when the sound department rolls per-take.

## Open questions for the live test

1. **Editing ergonomics — the big one.** Each take is a *sequence*, not a merged clip.
   Editing means dragging sequences into a master timeline (nesting) rather than loading a
   synced clip into the source monitor and marking in/out. The plan chose sequences on
   purpose: merged clips are a Premiere-internal concept and authoring them via XML is
   where round-trips get flaky. But it is a real change in feel. If it fights the edit,
   the fallback is to let Premiere's own Merge Clips do it using the metadata we supply.
2. **Do the metadata columns populate?** `<logginginfo>` should fill Scene / Shot / Take /
   Log Note. Check both the sequence clipitems and, with `--master-clips`, the project
   panel items.
3. **`--master-clips` on vs off.** Off is conservative. On should give a properly labelled
   project panel — but watch for duplicate media, the exact failure the plan warns about.
4. **Proxy attach + toggle.** Attach proxies to the video master clips, toggle on, and
   confirm every take sequence swaps together and sync still holds. Then toggle off.
5. **Bins.** Do `Scene 12A` / `_REVIEW` / `_WILD` survive, or does the importer flatten them?
6. **Audio layout.** Does `per-channel` produce independently soloable mono tracks, or does
   Premiere mis-map the `<sourcetrack>` indices? Compare against `per-file`.
7. **Negative-offset take.** Find the take where audio was trimmed rather than shifted and
   confirm it lines up like the others.
8. **The MOS sequence** has an `<audio>` element containing zero tracks. Does it import?
9. **The `_WILD` sequences** have an empty `<video>` element. Does an audio-only sequence
   import, or does it need a video format block?
10. **Frame quantization.** XML positions are integer frames; the exact sample offset lives
    only in `manifest.json`. Worst case at 23.976 is ~21 ms. Judge whether that is
    acceptable before building `--render-synced`.
11. **XMP sidecars.** Does Premiere/Bridge surface `xmpDM:scene` and `shotName` without
    being pointed at them?

Record answers here as they come in — that is what settles the format.
