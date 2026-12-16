# First prompt: engine bootstrap

**This file is for you, the human.** Do not tell the agent to read
`docs/FIRST_PROMPT.md`; it will consume most of an 8k slot. Paste only the task
block into a fresh chat.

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

Before editing, run `pwd` and `head -5 README.md`. The README must say
"Sirius OS Audio". If it says "Sober Shader Manager" or anything else, stop and
report "wrong workspace" without creating or changing files.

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

## Short prompt for an 8k slot

If a fresh chat still reports `prompt exceeds the local budget`, use this
compact version. It is the same milestone with less prose.

```text
Before editing, run `pwd` and `head -5 README.md`. The README must say
"Sirius OS Audio". If it says "Sober Shader Manager" or anything else, stop and
report "wrong workspace" without creating or changing files.

Read README.md, AGENTS.md, docs/SPEC.md, docs/PROTOCOL.md, docs/SCHEMA.md,
docs/DEVELOPMENT.md.

Milestone 1A: bootstrap the Rust workspace only. No scan, playback, queue
logic, playlists, export, tag writing, GUI or AppImages.

Create:
1. Workspace: crates/protocol (sirius-audio-protocol), crates/engine
   (sirius-audio-engine, lib + bin sirius-audio).
2. Protocol: serde JSON-RPC request/response/error/event types; system.hello,
   library.scan/status/search/track, queue.get/add/remove/reorder,
   playlist.list/get/create/add/remove/export, player.state/volume; round-trip
   tests.
3. Engine: paths; rusqlite (bundled) migrations for every table/index/view in
   SCHEMA; open/migrate/schema version + temp-DB test; NullSink trait/fake;
   shared error.
4. CLI: --version, daemon --help, db migrate --path.
5. Checks: cargo fmt --check; cargo clippy --workspace --all-targets -- -D
   warnings; cargo test --workspace; cargo build --release --locked -p
   sirius-audio.
Dependencies only: serde, serde_json, clap, rusqlite(bundled), anyhow,
thiserror, tempfile(dev).
Stop and report doc conflicts; don't invent. Commit on the branch; don't push.
```

Start a new chat for this. Do not paste old logs or resume a previous session:
the budget is per request, and old history counts against it.

If the prompt is still just over the budget, add `--max-tokens 1024` to the
Altair flags. The prompt budget is `slot context - max_tokens - safety`, so
lowering the output reservation makes room for the prompt. Raising
`--context-limit` above the server's per-slot context does not help; on a
32768-token server with 3 slots each slot is about 10900 tokens. To get a
larger budget, run the host with `HARNESS_LLAMA_PARALLEL=2` (about 16k per
slot) and restart the model.

## A stale plan is not completed work

If a session reports an active plan with only `plan_created` in
`tasks.jsonl` and an empty `reports/` directory, nothing ran. Do not confirm it
as completed and do not ask for reports that do not exist. Start a **new
session** and abandon the old plan. The repo should still have no `Cargo.toml`
and no agent branch.

## If you insist on orchestrator mode

Bootstrap is a single-agent task. Orchestrator overhead plus the 8k slot makes it
worse, and the orchestrator cannot implement files itself. Use chat mode.

If you must use the orchestrator, do not paste the bare bootstrap prompt. Use
this wrapper:

```text
Create exactly one plan. Then spawn exactly one subagent with role reasoning
and max_turns 40, with this task:

"Bootstrap Sirius OS Audio in the current repo. Read README.md, AGENTS.md and
the docs/ contracts. Create only the Rust workspace: crates/protocol with serde
JSON-RPC types and tests; crates/engine with paths, rusqlite bundled migrations
for every table/index/view in docs/SCHEMA.md, open/migrate/schema-version tests,
a NullSink trait/fake and a shared error type; the sirius-audio CLI with
--version, daemon --help and db migrate --path. Run fmt, clippy -D warnings,
cargo test --workspace and cargo build --release --locked -p sirius-audio.
Do not implement scanning, playback, queue logic, playlists, export, tag
writing, GUI or AppImages. Commit on your child branch and report files,
commands and test results. Do not push. Do not read docs/FIRST_PROMPT.md."

Do not write files yourself. After the child returns, call merge_child with its
branch, then call run_tests, then report. Do not create a second plan. If the
child is blocked, call ask_user instead of guessing.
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
  --repo "$HOME/sirius-os-audio" \
  --require-file docs/SPEC.md \
  --require-file docs/PROTOCOL.md \
  --require-text "Sirius OS Audio" \
  --task engine-bootstrap \
  --test "cargo test --workspace" \
  --push --pr \
  --pr-title "Bootstrap engine workspace and contracts" \
  -- altair \
       --registry ~/.config/altair/registry.json \
       --profile local-qwen4 --yes --temperature 0 --workspace . \
       run "$(cat /tmp/sirius-audio-first-prompt.md)" \
       --max-tokens 1536 --allow-write --allow-shell --max-steps 30
```

Drop `--push --pr` for a local-only run. A failed validation pushes nothing.

The `--require-file` / `--require-text` flags are a hard preflight. If they
fail, the runner is pointed at the wrong checkout or app workspace; do not
remove them to make the run start.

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
5. Bellatrix GTK library/queue/playlists/visualizer.
6. AppImage packaging.

After step 1, those areas are independent enough to run as separate
orchestrator children and merge with `merge_child`.
