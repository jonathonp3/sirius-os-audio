use serde::{Deserialize, Serialize};

/// playlist.list result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistListResult {
    pub playlists: Vec<Playlist>,
}

/// playlist.get request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistGetParams {
    pub playlist_id: i64,
}

/// playlist.get result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistGetResult {
    pub playlist: Playlist,
    pub tracks: Vec<PlaylistTrack>,
}

/// playlist.create request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistCreateParams {
    pub name: String,
}

/// playlist.create result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistCreateResult {
    pub playlist: Playlist,
}

/// playlist.add request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistAddParams {
    pub playlist_id: i64,
    pub track_ids: Vec<i64>,
}

/// playlist.add result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistAddResult {
    pub playlist: Playlist,
    pub tracks: Vec<PlaylistTrack>,
}

/// playlist.remove request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistRemoveParams {
    pub playlist_id: i64,
}

/// playlist.remove result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistRemoveResult {
    pub ok: bool,
}

/// playlist.export request params
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistExportParams {
    pub playlist_id: i64,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

/// playlist.export result
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistExportResult {
    pub path: String,
    pub count: i64,
}

/// Playlist type
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub created_at: i64,
    pub updated_at: i64,
}

/// PlaylistTrack type
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistTrack {
    pub entry_id: i64,
    pub position: i64,
    pub track_id: i64,
}
