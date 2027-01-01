# Agent support

Sirius Audio includes an MCP (Model Context Protocol) stdio server in the
`sirius-audio` engine binary. Agents can inspect and control the live playback,
queue, library search, likes and playlists of a running daemon without opening
a UI, without reading the SQLite database, and without starting a second
player.

The MCP server is a bridge. The daemon owns playback, the output device, the
library database, the queue and the playlists. Every tool call is translated
into the daemon's existing JSON-RPC methods; the MCP server never opens the
database or audio files itself.

## Requirements

- A running Sirius Audio daemon. The MCP server never starts one.
- The agent, the MCP server and the daemon run as the same user, so the agent
  can reach the user's Unix socket.
- For playback and seek tools, the daemon needs a working audio output device.
  State, search, likes, queue and playlist tools still work without audio
  hardware; `play` and `play_playlist` return a tool error if playback cannot
  start.

Start the daemon from a source build:

```bash
./target/release/sirius-audio daemon
```

Start an isolated daemon for testing:

```bash
./target/release/sirius-audio daemon \
  --db /tmp/sirius-audio-test/library.db \
  --socket /tmp/sirius-audio-test/sirius-audio.sock
```

RPM packages install the engine as
`/usr/libexec/sirius-audio-rigel/sirius-audio` or
`/usr/libexec/sirius-audio-bellatrix/sirius-audio`; their launchers start the
shared daemon automatically when Rigel or Bellatrix starts. The engine has no
`sirius-audio` command on `PATH` in those packages, so use the full path.

If the daemon is not reachable, `tools/list` still works, but tool calls return
an `isError: true` result with the socket path and a reminder of how to start
the daemon.

## MCP server

Run the stdio server from a source build:

```bash
./target/release/sirius-audio mcp
```

or with an explicit socket:

```bash
./target/release/sirius-audio mcp --socket /run/user/1000/sirius-audio.sock
```

The socket is chosen in this order:

1. `--socket PATH`;
2. `SIRIUS_AUDIO_SOCKET`;
3. `$XDG_RUNTIME_DIR/sirius-audio.sock`;
4. `/tmp/sirius-audio.sock`.

For an RPM installation, use its engine path as the command:

```bash
/usr/libexec/sirius-audio-rigel/sirius-audio mcp
```

For an AppImage installation, the wrapper exposes the same server directly:

```bash
/path/to/Rigel-<version>.AppImage --mcp
/path/to/Bellatrix-<version>.AppImage --mcp
```

The AppImage wrapper starts the shared daemon if it is not already running,
then replaces itself with the engine's MCP server. The engine's MCP mode itself
still never starts a daemon.

Configure it as a stdio MCP server. The exact configuration file and field
names depend on the MCP host; a typical entry is:

```json
{
  "mcpServers": {
    "sirius-audio": {
      "command": "/absolute/path/to/sirius-audio",
      "args": ["mcp"]
    }
  }
}
```

Add `"mcp", "--socket", "/path/to/sirius-audio.sock"` to `args` to target a
specific daemon. The server identifies itself as `sirius-audio`. MCP mode is
headless: it opens no window, needs no display and does not start a daemon. It
reads newline-delimited JSON-RPC 2.0 from standard input and writes responses
to standard output.

### Protocol

The bridge follows the existing DSH/Sagitta/Columba MCP conventions:

- `initialize` echoes the requested `protocolVersion`, advertises
  `capabilities.tools`, and returns `serverInfo` for `sirius-audio` and the
  engine version.
- `tools/list` returns `{ "tools": [...] }`; no tool definition includes
  `outputSchema`.
- `tools/call` returns MCP text content, with `isError: true` and a readable
  message on failure.
- `server/discover` receives JSON-RPC error `-32601` ("Method not found"), so
  newer clients fall back to the classic handshake.
- `ping` returns `{}`; notifications receive no response; unknown methods
  receive `-32601`.

### Connection lifetime and transport state

The bridge validates tool arguments before it attempts a connection. Tool
listing, `initialize` and argument errors do not need a daemon. The first valid
tool call opens one daemon connection and keeps it for the lifetime of the MCP
process.

The daemon currently keeps transport state (the player, output sink, volume and
position) per client connection, while queue entries, likes, playlists and
library rows live in the shared database. The bridge keeps its connection open
so a sequence of MCP calls acts on the same player: after `set_volume`, for
example, `get_state` returns the new volume. Rigel and Bellatrix open their own
connections, so live transport state is not shared between the MCP bridge and a
separate UI connection; queue, library, like and playlist changes are shared.
This is existing daemon behavior and this release does not change it.

Playback started through the MCP connection continues while that connection is
open, meaning while the MCP process runs. Exiting the MCP process closes the
connection and stops transport owned by it. Queue, library, like and playlist
changes remain in the database. Keep the MCP process running if an agent session
starts playback that should continue throughout the session.

The MCP connection counts as a normal daemon client in `system.status`. A
non-forced shutdown requested by a UI app is ignored while the MCP process is
connected, so quitting the UI does not stop the shared daemon during an agent
session. Stop the MCP process to release that client.

## Tools

All tools return JSON text. Successful calls omit `isError`; failures set
`isError: true` and contain a plain-text explanation.

| Tool | Arguments | Effect |
| --- | --- | --- |
| `get_state` | none | Read playback state (state, current track, `position_ms`, `duration_ms`, volume, device) and queue state (current queue position, queue length, shuffle, repeat). |
| `now_playing` | none | Alias for `get_state`. |
| `play` | optional `track_id` | Start or resume playback. Without `track_id`, resumes the current queue entry. With a library track id, starts that track and, if it is in the queue, makes its entry current. |
| `pause` | none | Pause playback if it is playing. |
| `stop` | none | Stop playback and reset the transport position. |
| `next` | none | Skip to the next queue entry. |
| `previous` | none | Skip to the previous queue entry. |
| `seek` | `position_ms` | Seek the current track. `position_ms` is milliseconds from the start; the daemon clamps to the track duration. |
| `set_volume` | `volume` | Set volume from `0.0` to `1.0`. `1.0` is full volume. |
| `set_repeat` | `mode` | Set repeat mode to `off`, `all` or `one`. |
| `set_shuffle` | `enabled` | Enable or disable shuffle. Stored queue order is unchanged. |
| `search_library` | `query`, optional `limit`, `offset` | Search title, artist, album and path, returning track ids and metadata plus the total match count. An empty query lists all tracks. |
| `list_liked` | none | Return all liked library track ids in ascending id order. |
| `set_liked` | `track_ids`, `liked` | Like or unlike tracks. Returns the full liked id set after the change. |
| `get_queue` | none | Return queue entries with stable entry ids, positions and track metadata, plus queue position, shuffle and repeat. |
| `add_to_queue` | `track_ids`, optional `position` | Append or insert library tracks. Does not start playback. Returns the queue items. |
| `remove_from_queue` | `entry_ids` | Remove queue entries by stable entry id. Returns the remaining items. |
| `clear_queue` | none | Remove every queue entry. Does not stop the currently playing track. |
| `list_playlists` | none | List playlists with id, name, track count and last-updated time. |
| `get_playlist` | `playlist_id` | Return one playlist and its entries with stable entry ids, positions, track ids and metadata. |
| `play_playlist` | `playlist_id` | Replace the current queue with the playlist's tracks and start the first track. |
| `add_to_playlist` | `playlist_id`, `track_ids`, optional `position` | Add library tracks to a playlist. Duplicates are allowed. Returns the updated playlist. |
| `remove_from_playlist` | `playlist_id`, `entry_ids` | Remove playlist entries by stable playlist entry id. Returns the updated playlist. |

There is no mute tool. The daemon has no separate mute state or RPC;
`set_volume` with `0.0` silences output.

## IDs, paths, and units

- **Track ids** are positive integers from the library database (`tracks.id`).
  They are returned as `id` in search results and as `track_id` on queue and
  playlist entries, and as `track.id` in playback snapshots. A track id is not a
  queue entry id, a playlist id or a playlist entry id. Treat ids as opaque;
  do not rely on them surviving a library reset or file removal.
- **Queue entry ids** are `entry_id` values from `get_queue`. They are stable
  for the lifetime of the queue entry, so duplicate copies of one track have
  distinct entry ids. Use them with `remove_from_queue`. Queue entry `position`
  values are zero-based queue indices; the top-level queue `position` is the
  zero-based index of the current entry.
- **Playlist ids** are ids from `list_playlists` and are used as `playlist_id`.
  **Playlist entry ids** are `entry_id` values from `get_playlist`; they are
  distinct from track ids and from queue entry ids. Remove playlist entries with
  those ids.
- **Insertion positions** (the optional `position` on `add_to_queue` and
  `add_to_playlist`) are zero-based. Omit the argument to append; the daemon
  clamps values beyond the end.
- **Track paths** appear in results as absolute canonical filesystem paths.
  No tool accepts a path, path fragment, URL or URI as input. Libraries are
  local files only.
- **Time values** named `*_ms` are milliseconds. `search_library` duration
  fields and `get_state` `position_ms`/`duration_ms` follow that convention.
- **Volume** is a fraction from `0.0` to `1.0`, not a percentage.
- `search_library` `limit` is 1–500 (default 50); `offset` is zero or greater
  (default 0). `total` is the number of matches before the limit and offset.
- Track-id and entry-id arrays accept 1–500 positive integers per call.
- Repeat modes are exactly `off`, `all` and `one`.

## Playback, queue, and streaming behavior

- Sirius Audio plays local library files through the daemon. There is no
  streaming, radio, podcast, URL or remote-source support, and the MCP tools do
  not add any.
- The MCP server does not decode audio. `play`, `next` and `previous` ask the
  daemon to use its existing playback engine and output device.
- `add_to_queue` updates queue rows only; it does not start playback.
  `play` with no `track_id` resumes the current queue entry and errors when
  there is nothing queued. `play` with a `track_id` starts that track and does
  not add a new queue entry.
- `next` and `previous` move by queue entries. They error when the queue is
  empty. Shuffle changes the order in which playback selects entries; it does
  not reorder the stored queue.
- `clear_queue` empties queue rows but does not stop the current track. The
  currently playing track, volume, repeat and shuffle are unchanged; the
  queue's current-entry marker is cleared.
- `seek` clamps to the current track's duration; `set_volume` clamps to the
  inclusive range `0.0` to `1.0`. Arguments outside the documented ranges are
  rejected by the MCP bridge before the daemon is called.
- `play_playlist` is composed from existing RPCs. It reads the playlist, clears
  the queue, adds the playlist tracks, then starts the first track. It therefore
  **replaces the current queue**. There is no atomic playlist-play RPC: if the
  clear or add fails, the queue may be partly changed, and if playback cannot
  start after the queue was loaded, the tool reports that context in the error
  while the queue remains replaced. The playlist itself is not modified.
- Playback failures from the daemon (missing file, no output device, decode
  failure) are returned as tool errors; they do not crash the MCP server.

## Safety and scope

- The MCP server is a local stdio process. It has no TCP listener, opens no
  network connection and performs no authentication beyond the daemon socket's
  user-only permissions.
- It does not start, restart or shut down the daemon. It does not open SQLite,
  write files, scan the library or edit tags.
- It exposes no library-root changes, scans, tag edits, track or playlist
  deletion, playlist rename/export, queue reorder, output-device or crossfade
  settings, visualizer subscriptions, `system.shutdown`, or raw RPC passthrough.
- Mutating tools are limited to transport controls, volume, repeat/shuffle,
  likes, queue add/remove/clear, playlist track add/remove and
  `play_playlist`. Destructive queue replacement is explicit in the
  `play_playlist` description and this document.
- Errors are readable tool results with `isError: true`. Protocol-level errors
  (invalid JSON, unknown MCP methods) use JSON-RPC errors instead.

See [PROTOCOL.md](PROTOCOL.md) for the underlying daemon methods, events and
error codes.
