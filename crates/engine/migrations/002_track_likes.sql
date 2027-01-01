-- Migration 002: Persistent per-track likes per docs/SCHEMA.md

CREATE TABLE track_likes (
    track_id  INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
    liked_at  INTEGER NOT NULL
);
