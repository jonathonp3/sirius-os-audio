# Agent rules

Read [docs/SPEC.md](docs/SPEC.md), [docs/PROTOCOL.md](docs/PROTOCOL.md),
[docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) and
[docs/PACKAGING.md](docs/PACKAGING.md) before changing code.

## Hard rules

1. **Build only what the spec says.** No streaming, DSP, sync, plugins or smart
   playlists. Tag editing is limited to the fields and rules in `docs/SPEC.md`.
   If a feature is not there, ask before adding it.

2. **Album art is a first-class layout element.** Follow `docs/UI.md`:
   minimum 240 px in Rigel's now playing, 220 px in Bellatrix, 160 px album
   tiles, cover-crop, no stretching, same-size generated fallback. Never ship a
   48 px now-playing image.

3. **The engine owns state and audio.** Apps are protocol clients. Do not
   duplicate library, queue or playback state in a UI, and do not open the
   audio device from an app.

4. **Do not build AppImages locally.** Packaging scripts are CI-only. Local
   `cargo build`, `cargo test`, `cargo fmt` and `cargo clippy` are fine.

5. **Do not copy anything into `~/.local/appimages/`.** Gearlever tracks the
   file, version, zsync data and desktop entry together. Replacing the file
   behind its back breaks updates.

6. **Never push `main`.** Work on an `agent/<task>` branch. The supported
   publisher is `sirius-runner --push --pr`, which validates first and opens a
   draft PR. A human merges.

7. **Never force-push, rewrite shared history, merge, tag, or delete branches.**

8. **Do not commit build output or secrets.** `target/`, AppImages, model
   files, logs, tokens and local paths do not belong in the repository.

9. **Tests are the gate.** A change is not done because it compiles. Run
   `cargo test --workspace`; audio tests use the null sink; GUI changes need a
   manual run outside the sandbox.

10. **Bump the app version for shippable changes.** Docs-only changes do not
   need a bump. Bump the app that changed, update its metainfo release entry,
   and regenerate `Cargo.lock`.

11. **Report unverified work as unverified.** The agent sandbox has no audio
    device and no display; passing compile checks do not prove playback or UI.

12. **Tag writes are atomic.** Copy to a temp file in the same directory, write
    tags, verify by reading back, fsync, then rename. Never edit an audio file
    in place, never rename/reorganize files, and test the failure path. The
    original must stay byte-for-byte unchanged when a write fails.

## Where code goes

- Shared protocol types: `crates/protocol`
- Library, queue, playback, playlists, FUSE/FFT: `crates/engine`
- GTK player only: `apps/rigel`
- egui library/queue/visualizer only: `apps/bellatrix`
- Packaging and metadata: `packaging/` and each app's `packaging/`

## Playlist rules

Playlists are persistent and engine-owned. Support create, rename, delete,
add tracks, remove tracks, reorder, and export to M3U8. Export preserves order,
uses relative paths by default, fails on missing files unless
`--skip-missing` is passed, and never overwrites unless `--force` is set. Do not
implement import, smart playlists or cloud sync.
