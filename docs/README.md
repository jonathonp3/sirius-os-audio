# Sirius OS Audio documentation

Start with the specification, then the protocol and schema before writing code.

| Doc | Purpose |
| --- | --- |
| [SPEC.md](SPEC.md) | Product scope, two apps, features, playlist rules, acceptance criteria |
| [PROTOCOL.md](PROTOCOL.md) | JSON-RPC methods, events, errors, playlist export contract |
| [AGENT.md](AGENT.md) | MCP stdio server, agent tools, ids/units, playback and safety behavior |
| [UI.md](UI.md) | Album-art sizes, responsive layout, fallbacks, acceptance checks |
| [SCHEMA.md](SCHEMA.md) | SQLite tables, invariants, migrations |
| [PACKAGING.md](PACKAGING.md) | COPR and AppImage build and release rules |
| [gearlever-releases.md](gearlever-releases.md) | Gearlever release contract, updates, and troubleshooting for Rigel and Bellatrix |
| [FIRST_PROMPT.md](FIRST_PROMPT.md) | The first agent task and runner command |

## Fixed decisions

- Repo: `sirius-os-audio`.
- Engine: headless `sirius-audio` daemon + CLI, JSON-RPC over a Unix socket.
- **Rigel**: GTK4 + libadwaita player.
- **Bellatrix**: GTK4 + libadwaita library, queue, playlist editor and visualizer.
- Playlists: create, rename, delete, add/remove/reorder tracks, export M3U8.
- Distribution: COPR RPM and AppImage, built in CI, published to `latest`.

## What to build first

Engine core with a null sink: scan, SQLite, queue, playlists, M3U8 export,
protocol and CLI. Then Rigel, then Bellatrix. Do not start with UI.
