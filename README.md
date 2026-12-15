# Sirius OS Audio

Two local music apps on one shared Rust engine.

| App | UI | Best for |
| --- | --- | --- |
| **Rigel** | GTK4 + libadwaita | The player: transport, now playing, queue, media keys |
| **Bellatrix** | Rust GUI (`egui`/`eframe`) | The library: browse, search, playlists, queue editing, visualizer |

**Status: pre-alpha.** The engine, daemon, shared client, Rigel GTK player
and Bellatrix egui workspace are implemented as first shells.

## Architecture

```text
Rigel (GTK4) ─────┐
Bellatrix (egui) ─┼── JSON-RPC over a Unix socket ── sirius-audio daemon
sirius-audio CLI ─┘
```

The engine is the only process that decodes audio, owns the output device,
holds the library database, and advances the queue. The apps are clients. That
means Rigel can play while Bellatrix edits the queue, and the CLI sees the same
state.

## Scope

Local files only. Scan, search, queue, play, playlists, export M3U8, spectrum
visualizer. Nothing else in v1:

No streaming, radio, podcasts, ripping, DSP, EQ, crossfade, plugins, sync,
remote control, or smart playlists. Tag editing covers the common text fields
and the front cover only.

## Docs

- [Product and engineering specification](docs/SPEC.md)
- [Engine protocol](docs/PROTOCOL.md)
- [UI and album art rules](docs/UI.md)
- [Custom themes](docs/THEMES.md)
- [Database schema](docs/SCHEMA.md)
- [Development, commit and push rules](docs/DEVELOPMENT.md)
- [AppImage packaging and release rules](docs/PACKAGING.md)
- [Agent rules](AGENTS.md)

## Planned layout

```text
crates/engine        sirius-audio daemon + library + CLI
crates/protocol      shared JSON-RPC types
crates/client        shared Rust JSON-RPC client
apps/rigel           GTK4 player
apps/bellatrix       egui library/queue/visualizer
assets/              icons, desktop files, metainfo
packaging/           AppImage scripts and metadata
docs/                this documentation
```

The first implementation milestone is the engine with a null audio sink, a
SQLite library, a queue, and the protocol. UI work starts after the contracts
are stable.
