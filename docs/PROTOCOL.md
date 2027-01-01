# Engine protocol

## Transport

- Unix domain socket: `$XDG_RUNTIME_DIR/sirius-audio.sock`.
- Newline-delimited JSON-RPC 2.0: one JSON object per line, UTF-8, no framing
  headers.
- Socket permissions `0600`, owned by the user.
- No TCP listener, no HTTP, no remote access.
- A client must call `system.hello` before any other method.

The daemon accepts multiple concurrent clients. Events are notifications with
no `id`; requests always receive a response with the matching `id`.

## Handshake

```json
{"jsonrpc":"2.0","id":1,"method":"system.hello","params":{"client":"rigel","version":"0.1.0"}}
```

```json
{"jsonrpc":"2.0","id":1,"result":{"engine":"sirius-audio","version":"0.1.0","protocol":1,"capabilities":["library","queue","playback","playlists","visualizer"]}}
```

If the client's protocol major differs, it must show an error instead of
guessing. Unknown methods return `-32601`.

## Methods

### system

| Method | Params | Result |
| --- | --- | --- |
| `system.hello` | `{client, version}` | `{engine, version, protocol, capabilities}` |
| `system.status` | `{}` | `{version, uptime_s, clients, scan}` |
| `system.shutdown` | `{force?}` | `{ok}` — stops the daemon when it is the last connected client, or when `force` is true |

A non-forced shutdown request is ignored while more than one client is
connected. This keeps the shared daemon alive when one app quits while another
is still using it.

### library

| Method | Params | Result |
| --- | --- | --- |
| `library.roots` | `{}` | `{roots:[{path, track_count}]}` |
| `library.add_root` | `{path}` | `{root}` |
| `library.remove_root` | `{path, purge?}` | `{ok}` |
| `library.scan` | `{path?, full?}` | `{scan_id}` |
| `library.scan_status` | `{scan_id?}` | `{state, files_seen, tracks_added, errors}` |
| `library.search` | `{query, limit?, offset?}` | `{tracks:[Track], total}` |
| `library.albums` | `{query?, limit?, offset?}` | `{albums:[Album], total}` |
| `library.artists` | `{query?, limit?, offset?}` | `{artists:[Artist], total}` |
| `library.track` | `{track_id}` | `{track:Track}` |
| `library.art` | `{track_id?, album_id?, size?}` | `{mime, bytes_base64}` or `{path}` |
| `library.update_tags` | `{track_ids, fields, cover?}` | `{updated:[id], failed:[{track_id,code,message}]}` |
| `library.liked` | `{}` | `{track_ids:[id]}` |
| `library.set_liked` | `{track_ids, liked}` | `{track_ids:[id]}` |

`Track` includes `id, path, title, artist, album, album_artist, track_no,
disc_no, duration_ms, format, sample_rate, channels, bitrate, missing, art_id`.
Paths are absolute and canonical.

### Likes

`library.liked` returns every liked track ID. `library.set_liked` applies
`liked: true` or `liked: false` to each ID in `track_ids`. Both methods return
the full current set of liked track IDs afterwards, ordered by `track_id`.

- Adding is idempotent: liking an already-liked track leaves its `liked_at`
  unchanged. Removing a track that is not liked is a no-op.
- IDs that do not exist are skipped rather than failing the request. Liking
  never creates a row for a missing track.
- Likes are stored per track and survive daemon restarts. Deleting a track
  removes its like.

### Tag editing

`library.update_tags` edits the tags and/or front cover of up to **50** tracks:

```json
{
  "track_ids": [7, 8],
  "fields": {
    "album": "Selected Ambient Works",
    "genre": "ambient",
    "year": null
  },
  "cover": {"action": "set", "path": "/home/me/covers/saw.jpg"}
}
```

Rules:

- **Omitted field = keep.** Explicit `null` = clear. Empty strings are rejected;
  clients send `null` to clear.
- `cover` is optional. `action` is `keep` (default), `set` (requires a JPEG/PNG
  path ≤ 20 MB) or `remove`.
- Editable fields: `title, artist, album, album_artist, track_no, disc_no,
  year, genre`. Unknown fields are rejected with `-32602`.
- Each track is independent. A failure for one does not roll back the others;
  the result lists `failed` entries.
- The original file is replaced only after a temp copy has been tagged,
  verified, flushed and fsynced. On failure the original is unchanged.
- Symlinks, non-regular files, missing files and read-only files are refused.
- WAV tag writing is unsupported in v1 (`unsupported_format`); it can still be
  read.
- A successful edit updates the track row and `art_hash`, then emits
  `library.changed {track_ids}` and `track.changed {track_id}`.
- The call is synchronous. Clients should run it off the UI thread and show a
  progress indicator; a 50-track request may take seconds.

Failure codes in `failed[].code`:

```text
not_found, unsupported_format, permission_denied, symlink,
invalid_tag, image_too_large, no_space, write_failed, verify_failed
```

### queue

| Method | Params | Result |
| --- | --- | --- |
| `queue.get` | `{}` | `{items:[QueueItem], position, shuffle, repeat}` |
| `queue.add` | `{track_ids:[...], position?}` | `{items:[...]}` |
| `queue.remove` | `{entry_ids:[...]}` | `{items:[...]}` |
| `queue.reorder` | `{entry_ids:[...]}` | `{items:[...]}` |
| `queue.clear` | `{}` | `{ok}` |
| `queue.set_shuffle` | `{enabled}` | `{shuffle}` |
| `queue.set_repeat` | `{mode:"off"|"all"|"one"}` | `{repeat}` |

`QueueItem` is `{entry_id, position, track_id, track}`. `entry_id` is stable for
the lifetime of the queue entry, so duplicate tracks remain distinguishable.

### player

| Method | Params | Result |
| --- | --- | --- |
| `player.play` | `{track_id?}` | `{state, track?}` |
| `player.pause` | `{}` | `{state}` |
| `player.toggle` | `{}` | `{state}` |
| `player.stop` | `{}` | `{state}` |
| `player.next` | `{}` | `{state, track?}` |
| `player.previous` | `{}` | `{state, track?}` |
| `player.seek` | `{position_ms}` | `{position_ms}` |
| `player.volume` | `{volume:0.0..1.0}` | `{volume}` |
| `player.state` | `{}` | `{state, track?, position_ms, duration_ms, volume, device}` |
| `player.devices` | `{}` | `{devices:[{id, name, default}]}` |
| `player.set_device` | `{id}` | `{device}` |

`state` is `idle`, `playing`, `paused` or `stopped`.

### playlists

| Method | Params | Result |
| --- | --- | --- |
| `playlist.list` | `{}` | `{playlists:[{id,name,count,updated_at}]}` |
| `playlist.get` | `{id}` | `{id,name,entries:[{entry_id,position,track_id,track}]}` |
| `playlist.create` | `{name}` | `{id,name}` |
| `playlist.create_from_queue` | `{name}` | `{id,name,entries:[...]}` |
| `playlist.rename` | `{id,name}` | `{id,name}` |
| `playlist.delete` | `{id}` | `{ok}` |
| `playlist.add` | `{id,track_ids:[...],position?}` | `{entries:[...]}` |
| `playlist.remove` | `{id,entry_ids:[...]}` | `{entries:[...]}` |
| `playlist.reorder` | `{id,entry_ids:[...]}` | `{entries:[...]}` |
| `playlist.export` | `{id,path,format?,relative?,force?,missing?}` | `{path,count,missing:[...]}` |
| `playlist.export_queue` | `{path,format?,relative?,force?,missing?}` | `{path,count,missing:[...]}` |

Playlist rules:

- Names are unique (case-insensitive) and trimmed. Empty names are rejected.
- Duplicates are allowed; entries are addressed by `entry_id`.
- `reorder` must contain exactly the current entry IDs; otherwise
  `-32602`.
- `delete` deletes only the playlist and its entries.

`playlist.export` defaults:

```json
{"format":"m3u8","relative":true,"force":false,"missing":"fail"}
```

`format` is `m3u8` in v1. `missing` is `fail` or `skip`. `path` is required and
is resolved by the daemon; `~` is expanded, the parent must exist. Export is
atomic. On `missing:"fail"` the error data includes the missing paths.

### visualizer

| Method | Params | Result |
| --- | --- | --- |
| `visualizer.subscribe` | `{bands?}` | `{subscription_id,bands}` |
| `visualizer.unsubscribe` | `{subscription_id}` | `{ok}` |

Events are sent only while subscribed and only while playing. `bands` is an
array of normalized floats, default 64.

## Events

```json
{"jsonrpc":"2.0","method":"player.state","params":{"state":"playing","track":{"id":7,"title":"..."},"position_ms":0,"volume":0.8}}
{"jsonrpc":"2.0","method":"player.position","params":{"position_ms":12345,"duration_ms":240000}}
{"jsonrpc":"2.0","method":"library.changed","params":{"track_ids":[7,8]}}
{"jsonrpc":"2.0","method":"track.changed","params":{"track_id":7}}
{"jsonrpc":"2.0","method":"queue.changed","params":{"revision":12}}
{"jsonrpc":"2.0","method":"library.scan","params":{"scan_id":3,"state":"running","files_seen":100,"tracks_added":80}}
{"jsonrpc":"2.0","method":"playlist.changed","params":{"id":4,"revision":2}}
{"jsonrpc":"2.0","method":"visualizer.bands","params":{"subscription_id":1,"bands":[0.0,0.12,...]}}
```

`revision` is monotonic per object. Clients may coalesce repaints but must not
reorder events. `player.position` is best-effort and may be dropped if the
socket is slow; state changes are not dropped.

## Errors

Standard JSON-RPC codes:

| Code | Meaning |
| --- | --- |
| `-32700` | Parse error |
| `-32600` | Invalid request |
| `-32601` | Method not found |
| `-32602` | Invalid params |
| `-32603` | Internal error |

Application errors use `-32000` and an `error.data.code`:

```text
not_found, invalid_name, duplicate_name, unsupported_format,
missing_files, export_exists, io_error, unsupported_protocol,
no_output_device, decode_error
```

Example:

```json
{"jsonrpc":"2.0","id":9,"error":{"code":-32000,"message":"missing files","data":{"code":"missing_files","paths":["/music/gone.flac"]}}}
```

## Compatibility

- Additive methods and event fields are allowed within protocol major 1.
- Removing or renaming a method/field requires a protocol major bump.
- Clients must ignore unknown event fields and unknown events.
- The protocol types live in `crates/protocol`; both apps and the engine use
  them. Do not hand-roll JSON in a UI.

## Concurrency

- Requests may arrive concurrently; mutations are serialized in the engine.
- A slow client must not block playback; events are queued per client with a
  bounded buffer and dropped oldest-first.
- `queue.*` and `playlist.*` mutations return the new state so clients can
  reconcile without an extra round trip.
