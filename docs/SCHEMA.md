# Database schema

SQLite at `~/.local/share/sirius-os-audio/library.db`.

Connections use:

```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
```

All timestamps are Unix seconds. All paths are absolute and canonical.

## Tables

```sql
CREATE TABLE schema_migrations (
    version    INTEGER PRIMARY KEY,
    applied_at INTEGER NOT NULL
);

CREATE TABLE library_roots (
    id         INTEGER PRIMARY KEY,
    path       TEXT NOT NULL UNIQUE,
    added_at   INTEGER NOT NULL
);

CREATE TABLE tracks (
    id           INTEGER PRIMARY KEY,
    path         TEXT NOT NULL UNIQUE,
    title        TEXT,
    artist       TEXT,
    album        TEXT,
    album_artist TEXT,
    track_no     INTEGER,
    disc_no      INTEGER,
    year         INTEGER,
    genre        TEXT,
    duration_ms  INTEGER,
    format       TEXT,
    sample_rate  INTEGER,
    channels     INTEGER,
    bitrate      INTEGER,
    size         INTEGER,
    mtime        INTEGER,
    art_hash     TEXT,
    missing      INTEGER NOT NULL DEFAULT 0,
    added_at     INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);

CREATE TABLE playlists (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL COLLATE NOCASE UNIQUE,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE playlist_entries (
    entry_id    INTEGER PRIMARY KEY,
    playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    track_id    INTEGER NOT NULL REFERENCES tracks(id),
    added_at    INTEGER NOT NULL,
    UNIQUE (playlist_id, position)
);

CREATE TABLE queue_items (
    entry_id INTEGER PRIMARY KEY,
    position INTEGER NOT NULL UNIQUE,
    track_id INTEGER NOT NULL REFERENCES tracks(id)
);

CREATE TABLE queue_state (
    id               INTEGER PRIMARY KEY CHECK (id = 1),
    current_entry_id INTEGER REFERENCES queue_items(entry_id),
    position_ms      INTEGER NOT NULL DEFAULT 0,
    volume           REAL NOT NULL DEFAULT 0.8,
    shuffle          INTEGER NOT NULL DEFAULT 0,
    repeat           TEXT NOT NULL DEFAULT 'off'
                     CHECK (repeat IN ('off','all','one')),
    output_device    TEXT
);

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE tag_edits (
    id            INTEGER PRIMARY KEY,
    track_id      INTEGER NOT NULL REFERENCES tracks(id),
    edited_at     INTEGER NOT NULL,
    fields_json   TEXT NOT NULL,
    previous_json TEXT,
    state         TEXT NOT NULL CHECK (state IN ('ok','failed')),
    error         TEXT
);

CREATE TABLE track_likes (
    track_id  INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    liked_at  INTEGER NOT NULL
);

CREATE INDEX tracks_artist_idx ON tracks(artist COLLATE NOCASE);
CREATE INDEX tracks_album_idx  ON tracks(album COLLATE NOCASE);
CREATE INDEX tracks_title_idx  ON tracks(title COLLATE NOCASE);
CREATE INDEX playlist_entries_playlist_idx ON playlist_entries(playlist_id, position);
CREATE INDEX queue_items_position_idx ON queue_items(position);
CREATE INDEX tag_edits_track_idx ON tag_edits(track_id, edited_at);
```

## Invariants

- A track path is unique. A rescan of the same path updates the row.
- `playlist_entries.position` is zero-based and contiguous per playlist after
  every mutation. Reorder runs in one transaction.
- Deleting a playlist cascades to entries only; tracks and exported files stay.
- Deleting a track that is still referenced by a playlist or queue is refused
  (or the track is marked missing). The engine must not orphan entries.
- `queue_state.current_entry_id` may be null when the queue is empty.
- `volume` is clamped to `0.0..=1.0`.
- `missing` is set by scans and cleared when a file reappears.
- A tag edit updates `tracks.updated_at` and `art_hash` only after the new file
  has been written, verified, fsynced and renamed into place. The original
  bytes are never modified in place.
- `tag_edits` is an audit log, not an undo store. It records the requested fields
  and the previous values as JSON; it does not keep a copy of the audio.
- `track_likes` holds one persistent like per track. `liked_at` is the Unix time
  the like was first added. Liking is idempotent and keeps the original
  `liked_at`; unknown track IDs are ignored. Deleting a track cascades to its
  like. The set of liked IDs is ordered by `track_id`.

## Derived views

Albums and artists are derived from `tracks` in v1; there are no separate
album/artist tables. The engine may add indexes later without changing the
protocol.

```sql
CREATE VIEW album_summary AS
SELECT COALESCE(album_artist, artist) AS album_artist,
       album,
       COUNT(*) AS track_count,
       MIN(art_hash) AS art_hash
FROM tracks
GROUP BY COALESCE(album_artist, artist), album;
```

## Playlist export is not a table

Export writes a file and returns its path/count. There is no `exports` table and
no copy of the external file in the database. Re-exporting overwrites only with
`--force`; deleting a playlist leaves the exported file untouched.

## Migrations

- One SQL file per version under `crates/engine/migrations/`.
- Applied in order in a transaction; insert into `schema_migrations`.
- Never edit an applied migration. Add a new one.
- The engine refuses to open a database newer than its supported schema and
  reports `schema_too_new` to clients.
- Migration 002 (`002_track_likes.sql`) adds `track_likes`; migration 001 remains
  the initial schema for both new and existing databases.
- Back up `library.db` before a destructive migration; never delete user data
  without an explicit reset command.

## Art cache

Embedded art is written by content hash to
`~/.local/share/sirius-os-audio/art/<hash>.<ext>`. `tracks.art_hash` points at
it. The cache is disposable and may be rebuilt from the files.
