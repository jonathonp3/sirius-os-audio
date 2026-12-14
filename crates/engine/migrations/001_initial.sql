-- Migration 001: Initial schema per docs/SCHEMA.md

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

CREATE INDEX tracks_artist_idx ON tracks(artist COLLATE NOCASE);
CREATE INDEX tracks_album_idx  ON tracks(album COLLATE NOCASE);
CREATE INDEX tracks_title_idx  ON tracks(title COLLATE NOCASE);
CREATE INDEX playlist_entries_playlist_idx ON playlist_entries(playlist_id, position);
CREATE INDEX queue_items_position_idx ON queue_items(position);
CREATE INDEX tag_edits_track_idx ON tag_edits(track_id, edited_at);

CREATE VIEW album_summary AS
SELECT COALESCE(album_artist, artist) AS album_artist,
       album,
       COUNT(*) AS track_count,
       MIN(art_hash) AS art_hash
FROM tracks
GROUP BY COALESCE(album_artist, artist), album;