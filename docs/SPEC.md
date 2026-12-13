# Product and engineering specification

## Goal

Sirius OS Audio is a local music suite: one headless Rust engine and two small
clients. It plays local files, keeps a library, maintains a queue, manages
persistent playlists and shows a spectrum visualizer. It does not stream, sync,
rip, tag-edit or process audio beyond volume.

The two apps are deliberately split:

| App | UI | Responsibility |
| --- | --- | --- |
| **Rigel** | GTK4 + libadwaita | Player: transport, now playing, queue drawer, output device, MPRIS |
| **Bellatrix** | Rust GUI (`egui`/`eframe`) | Library: browse, search, playlists, queue editing, full visualizer |

Both are clients of the same engine, so opening both does not create two audio
players or two divergent queues.

### Why these names

Rigel and Bellatrix are both stars in Orion. Rigel is the bright, fast one
(player); Bellatrix is the warrior/organizer (library). They do not collide with
the existing Sirius OS names Vega, Lyra, Altair or Deneb.

## Architecture

```text
┌──────────────┐   ┌──────────────────┐   ┌──────────────┐
│ Rigel GTK4   │   │ Bellatrix egui   │   │ sirius-audio │
│ player       │   │ library/queue    │   │ CLI          │
└──────┬───────┘   └────────┬─────────┘   └──────┬───────┘
       │ JSON-RPC            │ JSON-RPC           │ JSON-RPC
       └──────────┬──────────┴────────────────────┘
                  ▼
        Unix socket: sirius-audio daemon
        ├─ library DB (SQLite)
        ├─ queue + playback state
        ├─ decode (symphonia)
        ├─ audio output (cpal)
        ├─ playlists + M3U8 export
        └─ FFT visualizer broadcast
```

- Socket: `$XDG_RUNTIME_DIR/sirius-audio.sock`, mode `0600`.
- One daemon per user. If it is not running, Rigel/Bellatrix start
  `sirius-audio daemon --detach`.
- The CLI is a client, not a separate implementation.
- The daemon is the only owner of the audio device.
- Rigel registers MPRIS; Bellatrix does not register a second player.

## MVP features

### Library

- Add one or more library roots.
- Scan recursively for supported files: FLAC, MP3, OGG/Opus, WAV, M4A/AAC.
- Read title, artist, album, album artist, track/disc number, duration, year,
  genre and embedded art.
- Store an absolute canonical path, size and mtime; detect missing files.
- Search by title, artist, album and path.
- List albums and artists; album art from embedded art or a folder image.
- Album art is first-class, not a list-row afterthought: see
  [UI.md](UI.md) for minimum sizes, aspect handling and fallbacks.
- Manual rescan and scan progress. No filesystem watcher in v1.

### Album art

Rhythmbox's failure mode is a small fixed thumbnail treated as decoration. In
this suite, art is a primary layout element with a minimum size, a maximum size
and a real fallback.

- Source priority: embedded front cover, then `cover.*`, `folder.*`, `front.*`
  or `album.*` in the track's folder.
- Square cover-crop; never stretch or distort. Do not upscale beyond the source
  resolution; center the native-size image on a neutral surface instead.
- Generated fallback when no art exists: deterministic color + album/artist
  initials, rendered at the same size as real art. No generic tiny icon.
- Loading placeholder occupies the same box, so the layout does not jump.
- Target sizes are defined in [UI.md](UI.md); the important minimums are:

  | Surface | Minimum | Target | Maximum |
  | --- | ---: | ---: | ---: |
  | Rigel now playing (desktop) | 240 px | 280 px | 320 px |
  | Rigel now playing (narrow) | 180 px | 200 px | 240 px |
  | Bellatrix now playing / album header | 220 px | 260 px | 300 px |
  | Bellatrix album grid tile | 160 px | 180 px | 200 px |
  | Table/list rows (thumbnails only) | 40 px | 44 px | 48 px |

- Art may occupy at most ~35% of the window width; it must never push transport
  controls off-screen.
- Render at `logical_size × scale_factor`; cache textures by art hash and size.

### Playback and queue

- Play, pause, toggle, stop, next, previous, seek, volume.
- Queue add, remove, reorder, clear; shuffle and repeat off/all/one.
- Output device selection.
- Persist the queue and last position across daemon restarts.
- Position updates at roughly 4 Hz; state changes immediately.
- Gapless and crossfade are not included.

### Playlists

Playlists are persistent named lists, independent of the ephemeral queue.

- Create, rename and delete a playlist.
- Add tracks, remove entries, reorder entries; duplicates are allowed.
- Read a playlist with ordered entries and resolved track metadata.
- Delete a playlist without deleting tracks or exported files.
- Export a playlist to M3U8.

Export contract:

- UTF-8, `#EXTM3U`, `#EXTINF:<seconds>,<Artist> - <Title>`.
- Order preserved; unknown duration is `-1`.
- Paths are relative to the export file by default; `--absolute` for machine
  paths.
- Missing files fail the export and are listed; `--skip-missing` exports the
  rest and reports omissions.
- Atomic write (temp + rename), permissions `0644`.
- Refuse to overwrite unless `--force` is set.
- Empty playlist exports a valid header and reports zero entries.

### Visualizer

- Engine taps decoded PCM before volume, computes FFT bands and broadcasts
  them to subscribed clients at 30–60 Hz.
- Bellatrix renders the spectrum; Rigel may show a compact meter.
- No music-video rendering, album-art animation or GPU-heavy shaders in v1.

### CLI

```text
sirius-audio scan [PATH]
sirius-audio search QUERY
sirius-audio play [TRACK_ID]
sirius-audio pause | toggle | stop | next | prev
sirius-audio seek SECONDS
sirius-audio volume PERCENT
sirius-audio status [--json]
sirius-audio devices
sirius-audio queue add|remove|reorder|clear|list
sirius-audio playlist list|create|rename|delete|add|remove|export
sirius-audio daemon [--detach]
```

## Non-goals for v1

No streaming services, internet radio, podcasts, ripping, CD lookup, tag
editing, lyrics, DSP, EQ, crossfade, gapless, plugins, remote control,
multi-room, mobile sync, cloud sync, smart playlists, auto-playlists, playlist
import, folder watching, or video playback.

## App UX

### Rigel (GTK4 player)

- Header: large now-playing art (240–320 px), title/artist, play/pause,
  previous/next, seek, volume.
- Queue drawer: reorder/remove, save queue as playlist, load playlist.
- Output-device picker.
- Compact visualizer meter.
- MPRIS/media keys; remembers window size.
- No library browser and no full playlist editor; those belong to Bellatrix.

### Bellatrix (egui)

- Left sidebar: Library, Albums, Artists, Playlists.
- Album grid with 160–200 px art tiles, then a table view:
  search/filter/sort; double-click to play; context menu to queue.
- Queue panel: reorder/remove; save as playlist.
- Playlist editor: create/rename/delete, drag tracks in, reorder, remove,
  export dialog.
- Now-playing side panel with 220–300 px art.
- Visualizer view; art is optional and never a full-window background.
- No MPRIS registration; no transport ownership beyond commands.

## Persistence

- Config: `~/.config/sirius-os-audio/config.toml`.
- Data: `~/.local/share/sirius-os-audio/library.db`.
- Cache: `~/.local/share/sirius-os-audio/art/`.
- Runtime socket: `$XDG_RUNTIME_DIR/sirius-audio.sock`.

## Acceptance criteria

The MVP is complete when all of these are true:

1. A clean profile can scan a folder and find tracks and album art.
2. Rigel can play a FLAC and an MP3, pause, seek, change volume and switch
   output devices.
3. Bellatrix can search the library and queue a track; Rigel reflects the
   change without restarting.
4. The queue survives a daemon restart and resumes at the saved position.
5. A playlist can be created, renamed, populated, reordered, exported to M3U8,
   and played back by another M3U8-capable player.
6. Exporting with a missing track fails and names the file; `--skip-missing`
   succeeds and reports it.
7. The visualizer moves while audio plays and stops when paused.
8. `cargo test --workspace` passes; the AppImages are built only by CI and
   published to `latest` with zsync and checksums.
9. At 1280×800 and 1920×1080, Rigel's now-playing art is at least 240 logical
   pixels (180 in the narrow layout) and Bellatrix's is at least 220; album
   tiles are at least 160; no art is stretched, and missing art produces a
   same-size generated fallback with no layout jump.

## Milestones

| # | Deliverable | Exit criterion |
| --- | --- | --- |
| 0 | Contracts | SPEC, PROTOCOL, SCHEMA, DEVELOPMENT, PACKAGING reviewed |
| 1 | Engine core + CLI | scan/search/queue/playlist commands work with a null sink; tests pass |
| 2 | Real playback | symphonia + cpal; position/seek/volume; manual audio test |
| 3 | Rigel | GTK transport, queue drawer, MPRIS, playlist load/save |
| 4 | Bellatrix | library table, queue editor, playlist CRUD + export, visualizer |
| 5 | Packaging | both AppImages built in CI, published to `latest`, verified from artifact |

## Constraints

- The local-agent sandbox has no audio device and no display. Engine tests must
  use the null sink; GUI work is compile-checked and manually accepted.
- Keep one child per crate/module in orchestrated runs. Do not ask one agent to
  build the engine and both apps in one pass.
- Prefer the protocol types crate over ad-hoc JSON.
