# Development, commit and push rules

## Layout

```text
crates/engine       library, queue, playback, playlists, daemon, CLI
crates/protocol     shared JSON-RPC request/response/event types
apps/rigel          GTK4 player
apps/bellatrix      GTK4 library/queue/playlists/visualizer
packaging/          per-app AppImage scripts and metadata
docs/               contracts and operational notes
```

Rules that follow from the architecture:

- The engine owns audio, queue, library and playlist state.
- Apps talk through `crates/protocol`; no ad-hoc JSON and no direct SQLite
  access from a UI.
- Shared behaviour goes in the engine, not copied into both apps.
- App-only concerns (GTK widgets, library/playlist panels, MPRIS) stay in the app.

## Toolchain

- Stable Rust; the workspace pins toolchain behaviour through `Cargo.lock`.
- Rigel system deps: `libgtk-4-dev`, `libadwaita-1-dev`, `pkg-config`.
- Audio deps: ALSA headers (`libasound2-dev`) and a working PipeWire/PulseAudio
  session at runtime.
- Build/test with `--locked` in CI; locally regenerate the lockfile when a
  `Cargo.toml` version or dependency changes.

## Before every push

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p sirius-audio-engine
```

Run the GUI build too when touching an app:

```bash
cargo build --release --locked -p rigel
cargo build --release --locked -p bellatrix
```

Do not push with a failing test, a stale `Cargo.lock`, or warnings introduced by
the change. Fix the cause; do not route around CI.

## Testing

- Engine: unit tests for scanning, metadata, queue state machine, playlist
  mutations and M3U8 output.
- Playback: a `NullSink` implementation of the audio-output trait. Tests must
  never require a real sound card.
- Protocol: round-trip serialization tests for every request, response and
  event; unknown fields must be ignored.
- Fixtures: small generated WAV files with known tags, plus small FLAC, MP3,
  M4A and ALAC fixtures only if the repository can keep them tiny and licensed.
  Do not commit a music library.
- GUI: compile checks in CI; manual acceptance outside the sandbox. The agent
  sandbox has no display and no audio device, so an agent cannot claim playback
  or UI verification.
- M3U8: test relative paths, absolute paths, missing files, skip-missing,
  overwrite refusal, empty playlists and non-ASCII filenames.
- Album art: follow [UI.md](UI.md). Manual checks at 1280×800 and 1920×1080:
  now-playing minimums, album-tile minimums, no stretching, same-size fallback,
  no layout jump and sharpness at 2× scale.
- Tag editing: round-trip text tags and front cover for each supported format;
  mixed multi-edit keeps untouched fields; explicit clear; symlink/read-only/
  missing file refusals; forced write failure leaves the original byte-for-byte
  unchanged; audio stream checksum is unchanged after a successful edit; temp
  files are cleaned up.

## Commits

- One logical change per commit. Do not mix a refactor, a feature and a version
  bump into one commit unless they are inseparable.
- Imperative subject, scoped when useful:

  ```text
  engine: add M3U8 playlist export
  rigel: show output device picker
  docs: pin playlist export rules
  ```

- The body explains why and names the test command used. Example:

  ```text
  engine: add M3U8 playlist export

  Preserves order and writes relative paths by default. Missing files fail
  unless --skip-missing is set.

  Tested: cargo test -p sirius-audio-engine
  ```

- Never commit `target/`, AppImages, zsync files, logs, local databases, model
  files, credentials or machine-specific paths.
- Do not commit generated bindings or lockfiles copied from another machine.

## Branches and pull requests

- `main` is the release branch. Do not push to it directly.
- Work on `agent/<task>` (runner) or a human `feature/<task>` branch.
- Push only your branch, then open a **draft** pull request.
- Never force-push, amend published history, delete shared branches, merge,
  mark ready, tag or release. A human does those.
- Rebase on `main` before opening the PR; resolve conflicts locally.
- Keep PRs small. If a PR touches the engine and both apps, it needs a clear
  reason and separate commits.

The supported agent publisher is:

```bash
sirius-runner ... --push --pr
```

It validates first, pushes only the agent branch, and opens a draft PR. Direct
`git push` from an agent is not allowed.

### Bootstrap exception

The initial documentation commit may go to `main` because there is no code yet.
After that, all changes use branches and PRs.

## Versioning

- Versions live in each app's `Cargo.toml` (`apps/rigel/Cargo.toml`,
  `apps/bellatrix/Cargo.toml`). The engine/protocol crates version with the
  workspace.
- Bump the app version for every shippable change: UI, engine, packaging,
  metadata. Docs-only changes do not need a bump.
- Update the matching `<release version="...">` entry in the app's metainfo.
- Regenerate `Cargo.lock` after a version bump and commit it.
- Never reuse a version. Gearlever treats an identical version as up to date
  even when the bytes changed.

## Definition of done

- The behaviour is in the SPEC and, if it crosses the engine boundary, in
  PROTOCOL.
- Tests cover the new path and the failure path.
- `cargo fmt`, `clippy -D warnings`, `cargo test --workspace` and the app
  builds pass.
- No artifacts or secrets are committed.
- The version and metainfo are updated when shipping.
- Agents report which parts were not manually verified (audio, display,
  MPRIS, packaging).

## Local-agent workflow

1. Read the SPEC and PROTOCOL; do not invent features.
2. Work on one crate or module per child. Contract tests first.
3. Use the runner with a real `--test` command and `HARNESS_BASH_SANDBOX=1`.
4. Keep child reports short; the engine journal is the recovery source.
5. Publish with `--push --pr`; review the draft; never merge automatically.
6. For UI work, run the app outside the sandbox after the agent finishes.

## AppImage builds are not a development step

Do not run packaging scripts locally, and do not copy builds into
`~/.local/appimages/`. See [PACKAGING.md](PACKAGING.md).
