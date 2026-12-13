# First prompt: engine bootstrap

Do not start with the full engine and both apps. The first task creates the
workspace, shared protocol types, database migrations and a compiling CLI. That
is enough to prove the build and contracts, and it avoids a local agent
inventing structure across three crates.

Use a **single chat agent** for this step. The scaffold is sequential and
touches shared files (`Cargo.toml`, `Cargo.lock`, workspace layout), so
orchestrating parallel children here creates merge conflicts before there is
anything to integrate. Once this is merged, scan, queue, playlists and tag
writing can be separate branches.

## Prompt

```text
You are bootstrapping the Sirius OS Audio repository in the current workspace.

Read first: README.md, AGENTS.md, docs/SPEC.md, docs/PROTOCOL.md,
docs/SCHEMA.md, docs/DEVELOPMENT.md.

Task: Milestone 1A — create a compiling Rust workspace and the engine contract
skeleton. This is a scaffold step, not the full engine.

Build:

1. A Cargo workspace (edition 2021, resolver 2) with:
   - crates/protocol (package sirius-audio-protocol)
   - crates/engine (package sirius-audio-engine, lib + bin sirius-audio)

2. crates/protocol:
   - serde types for JSON-RPC request, response, error, and events;
   - types for system.hello, library.scan/scan_status/search/track,
     queue.get/add/remove/reorder, playlist.list/get/create/add/remove/export,
     player.state/volume;
   - round-trip tests for at least one request and one event.

3. crates/engine:
   - app paths from docs/SPEC.md (config, data, cache, runtime socket);
   - SQLite via rusqlite with the bundled feature;
   - migrations that create every table, index and view in docs/SCHEMA.md;
   - open + migrate, expose the current schema version, and test against a
     temporary database;
   - a NullSink audio-output trait plus a fake implementation; no real audio;
   - an error type shared by the engine and CLI.

4. crates/engine binary `sirius-audio`:
   - `sirius-audio --version`
   - `sirius-audio daemon --help`
   - `sirius-audio db migrate --path <file>` — create/migrate a DB and print
     the schema version.

5. Required checks:
   - cargo fmt --all -- --check
   - cargo clippy --workspace --all-targets -- -D warnings
   - cargo test --workspace
   - cargo build --release --locked -p sirius-audio

Do NOT implement yet:
scanning, playback, queue mutation logic, playlists, M3U8 export, tag reading
or writing, visualizer, GUI, or AppImages.

Use only these dependencies unless a check forces otherwise: serde,
serde_json, clap, rusqlite (bundled), anyhow, thiserror, tempfile (dev only).

If a contract in the docs is impossible or contradictory, stop and report the
exact conflict; do not invent a replacement. Keep the code small and the tests
real.

Commit your work on the current agent branch. Do not push; the runner publishes.
Report files created, commands run, test results and anything deferred.
```

## Run it through the runner

```bash
cd ~/sirius-os-audio
git status --short                    # must be clean
sirius-harness-modelctl start         # host 35B for Altair

cat > /tmp/sirius-audio-first-prompt.md <<'EOF'
# paste the prompt block above here
EOF

sirius-runner \
  --repo ~/sirius-os-audio \
  --task engine-bootstrap \
  --test "cargo test --workspace" \
  --push --pr \
  --pr-title "Bootstrap engine workspace and contracts" \
  -- altair \
       --registry ~/.config/altair/registry.json \
       --profile local-qwen4 --yes --temperature 0 --workspace . \
       run "$(cat /tmp/sirius-audio-first-prompt.md)" \
       --allow-write --allow-shell --max-steps 30
```

Drop `--push --pr` for a local-only run. A failed validation pushes nothing.

## What success looks like

- `cargo test --workspace` passes.
- The SQLite migration creates the documented tables, view and indexes.
- Protocol request/event round trips pass.
- `sirius-audio --version` and `sirius-audio db migrate --path …` work.
- No audio device, GUI crate, tag writer or AppImage is involved.

## Next prompts

1. Library scan + metadata read + search.
2. Queue state machine + playlists + M3U8 export.
3. Atomic tag editing and cover replacement.
4. Rigel GTK player.
5. Bellatrix egui library/queue/visualizer.
6. AppImage packaging.

After step 1, those areas are independent enough to run as separate
orchestrator children and merge with `merge_child`.
