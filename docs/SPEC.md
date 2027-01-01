# Product and engineering specification

## Goal

Sirius OS Audio is a local music suite: one headless Rust engine and two small
clients. It plays local files, keeps a library, maintains a queue, manages
persistent playlists, edits tags and a front cover, and shows a spectrum
visualizer. It does not stream, sync, rip or process audio beyond volume.

The two apps are deliberately split:

| App | UI | Responsibility |
| --- | --- | --- |
| **Rigel** | GTK4 + libadwaita | Player: transport, now playing, queue drawer, output device, MPRIS |
| **Bellatrix** | GTK4 + libadwaita | Library: search/sort, multi-select, tags, playlists, queue and visualizer |

Both are clients of the same engine, so opening both does not create two audio
players or two divergent queues.

### Why these names

Rigel and Bellatrix are both stars in Orion. Rigel is the bright, fast one
(player); Bellatrix is the warrior/organizer (library). They do not collide with
the existing Sirius OS names Vega, Lyra, Altair or Deneb.

## Architecture

```text
┌──────────────┐   ┌──────────────────┐   ┌──────────────┐
│ Rigel GTK4   │   │ Bellatrix GTK4   │   │ sirius-audio │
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
- A normal `system.shutdown` request is ignored while more than one client is
  connected; the last connected client can stop the daemon. `force: true`
  bypasses the guard for explicit daemon shutdown.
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
- Edit common tags and the front cover; see below.
- Manual rescan and scan progress. No filesystem watcher in v1.

### Tag editing

Tag editing is a library feature, not a separate utility. It must never risk the
audio file: the original is replaced only after the new file is written,
verified and flushed.

Editable fields:

```text
title, artist, album, album_artist, track_no, disc_no, year, genre
front cover: keep, replace, remove
```

Scope and rules:

- Supported write formats: FLAC, MP3 (ID3v2.4), OGG/Opus (Vorbis comments),
  M4A/MP4. WAV remains read-only for tags in v1.
- Edit up to 50 selected tracks in one request. Each track succeeds or fails
  independently; the result lists failures per track.
- Fields omitted from a request keep their value. An explicit `null` clears a
  field. The UI must distinguish "mixed" from "empty" and require an explicit
  change; it must never silently flatten mixed values.
- Validation: no control characters, title/artist/album ≤ 1024 characters,
  track/disc 0–9999, year 0–9999, genre ≤ 256 characters. Empty text becomes
  `null`, not `""`.
- Cover: JPEG or PNG, ≤ 20 MB, embedded as front cover. Do not upscale or
  recompress silently. Replacing art updates the art cache and `art_hash`.
- Atomic write: copy to a temp file in the same directory, write tags to the
  temp, read them back to verify, fsync, then rename over the original. Preserve
  permissions. On any failure, delete the temp and leave the original byte-for-
  byte unchanged.
- Refuse symlinks, non-regular files, missing files and read-only files. Check
  free space before copying.
- Serialize edits per track. A track that is currently playing may be edited:
  playback continues from the open descriptor, and the DB/queue metadata refresh
  after the rename.
- No automatic file rename, folder reorganization, online metadata lookup, tag
  presets, lyrics editing or undo in v1. Record the previous tag values in the
  edit journal for audit; do not keep a copy of the audio.
- After a successful edit, update the DB row (`updated_at`, `art_hash`) and emit
  `library.changed` / `track.changed`.

### Album art

Rhythmbox's failure mode is a small fixed thumbnail treated as decoration. In
this suite, art is a primary layout element with a minimum size, a maximum size
and a real fallback.

- Source priority: embedded front cover, then `cover.*`, `folder.*`, `front.*`
  or `album.*` in the track's folder.
- Square cover-crop; never stretch or distort. Normalize the display image to
  the fixed now-playing square; keep the original source in the cache.
- Neutral art-sized placeholder when no art exists; no generic tiny icon and
  no layout jump.
- Loading placeholder occupies the same box, so the layout does not jump.
- Target sizes are defined in [UI.md](UI.md); the important minimums are:

  | Surface | Minimum | Target | Maximum |
  | --- | ---: | ---: | ---: |
  | Rigel now playing | 280 px | 280 px | 280 px |
  | Bellatrix compact player-bar cover | 64 px | 80 px | 80 px |
  | Bellatrix table/list rows (thumbnails only) | 40 px | 40 px | 48 px |

- Rigel's now-playing art is fixed at 280 px; source resolution and window size
  do not change the cover slot.
- Render at `logical_size × scale_factor`; cache textures by art hash and size.

### Playback and queue

- Play, pause, toggle, stop, next, previous, seek, volume.
- Queue add, remove, reorder, clear; shuffle and repeat off/all/one.
- Output device selection.
- Persist the queue and last position across daemon restarts.
- Position updates at roughly 4 Hz; state changes immediately.
- Gapless scheduling and optional crossfade are supported.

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
sirius-audio tag show TRACK_ID
sirius-audio tag set TRACK_ID [--title T] [--artist A] [--album B] [--clear FIELD] [--cover PATH|--remove-cover]
sirius-audio daemon [--detach]
```

## Non-goals for v1

No streaming services, internet radio, podcasts, ripping, CD lookup, lyrics,
DSP, EQ, plugins, remote control, multi-room, mobile sync,
cloud sync, smart playlists, auto-playlists, playlist import, folder watching,
or video playback.

Tag editing explicitly excludes automatic file renaming/reorganization, online
metadata lookup, tag presets, lyrics editing, undo and audio-file backups in v1.

## App UX

### Rigel (GTK4 player)

- Header: fixed 280 px now-playing art, title/artist, play/pause,
  previous/next, seek, volume, Library/Playlists navigation and a Liked Songs
  shortcut.
- Track table: Title, Genre, Artist, Album and Time columns; every header
  toggles sorting when clicked; Album sorts by album, disc and track number.
  Sorting Up next reorders the real queue; library sort state is separate.
  Rows use the GNOME system font at 11pt normal weight and fill the available
  width. A persistent Like star column toggles per-track likes.
- Liked Songs is a smart playlist in the Playlists view and header shortcut;
  toggling a star updates it immediately. The smart view can be sorted and
  played like a playlist.
- Queue drawer: reorder/remove, save queue as playlist, load playlist.
- Output-device picker.
- MPRIS/media keys; remembers window size.
- Tags are read-only here; tag and cover editing belong to Bellatrix.
- Full library management and full playlist editing belong to Bellatrix.

### Bellatrix (GTK4 library)

- Left sidebar: Library, Queue, Playlists, Add folder, Rescan, Duplicates,
  Settings and a compact spectrum visualizer. A pinned Liked Songs smart view
  sits with the playlists.
- Library, Playlist and Queue tables have Title, Genre, Artist, Album, Year and
  Time columns, a 40px album-art thumbnail and a Like star. Clicking a metadata
  header sorts that view; clicking it again reverses the order. Library sorting
  is view-only, while Playlist and Queue sorting reorders the stored order.
  Rows use the GNOME system font at 11pt normal weight.
- Search field selector: all fields, title, artist, album, year or genre.
- Selection follows only the visible sorted result set. Ctrl-click toggles
  rows; Shift-click and Shift-arrow select ranges; Select visible and Clear
  operate on the filtered set.
- Add selected visible tracks to a playlist without changing the shared media
  database or its schema.
- Play all visible tracks; persistent per-track Like toggles update the pinned
  Liked Songs smart view and its sidebar count.
- Queue view with clear and the shared sortable table; sorting the queue
  reorders the stored queue. Compact bottom player bar with 80px cover,
  previous, play/pause, next, shuffle, seek and volume.
- Playlist editor: create, rename, delete, add selected tracks, play all,
  sort from headers, reorder, remove and export M3U8.
- Tag editor: multi-track text/number fields, mixed-value handling and front
  cover keep/replace/remove.
- Duplicate detection window with per-row delete, keep-first cleanup and
  optional file deletion.
- Settings: output device, crossfade, remove missing tracks and reset
  library.
- No MPRIS registration; playback, device, queue and playlist state stay in
  the daemon.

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
9. At 1280×800, 1920×1080, and the 520×520 minimum, Rigel's now-playing art is
   exactly 280 logical pixels and source-resolution changes do not change the
   layout. Bellatrix's compact player-bar art is 80 logical pixels in the
   original 85px bar and its row thumbnails are 40 logical pixels. No art is
   stretched, and missing art leaves row/bar sizes stable.
10. Editing a FLAC's title/artist and front cover is visible in another player,
    the audio stream is unchanged, and the DB reflects the new values.
11. A forced write failure (read-only file, invalid image, full disk) leaves the
    original file byte-for-byte unchanged and reports the failure per track.
12. Editing multiple tracks with mixed tags keeps untouched fields and clears
    only explicitly cleared fields.
13. Bellatrix searches by year or genre, sorts the results, and adds only the
    selected visible rows to a playlist.

## Milestones

| # | Deliverable | Exit criterion |
| --- | --- | --- |
| 0 | Contracts | SPEC, PROTOCOL, SCHEMA, DEVELOPMENT, PACKAGING reviewed |
| 1 | Engine core + CLI | scan/search/queue/playlist/tag commands work with a null sink; tests pass |
| 2 | Real playback | symphonia + cpal; position/seek/volume; manual audio test |
| 3 | Rigel | GTK transport, queue drawer, MPRIS, playlist load/save |
| 4 | Bellatrix | library table, tag editor, queue editor, playlist CRUD + export, visualizer |
| 5 | Packaging | both AppImages built in CI, published to `latest`, verified from artifact |

## Constraints

- The local-agent sandbox has no audio device and no display. Engine tests must
  use the null sink; GUI work is compile-checked and manually accepted.
- Keep one child per crate/module in orchestrated runs. Do not ask one agent to
  build the engine and both apps in one pass.
- Prefer the protocol types crate over ad-hoc JSON.
