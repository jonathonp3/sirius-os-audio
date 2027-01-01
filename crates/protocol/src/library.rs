use serde::{Deserialize, Serialize};

use crate::methods::Track;
use crate::OkResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryRoot {
    pub path: String,
    pub track_count: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryRootsParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryRootsResult {
    pub roots: Vec<LibraryRoot>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddRootParams {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddRootResult {
    pub root: LibraryRoot,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoveRootParams {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purge: Option<bool>,
}

pub type RemoveRootResult = OkResult;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AlbumsParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Album {
    pub album_artist: String,
    pub album: String,
    pub track_count: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumsResult {
    pub albums: Vec<Album>,
    pub total: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtistsParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artist {
    pub artist: String,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistsResult {
    pub artists: Vec<Artist>,
    pub total: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArtParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanupParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupResult {
    pub removed: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicatesResult {
    pub groups: Vec<Vec<Track>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteTracksParams {
    pub track_ids: Vec<i64>,
    #[serde(default)]
    pub delete_files: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteTracksResult {
    pub removed: i64,
    pub deleted_files: i64,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LikedParams {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LikedResult {
    pub track_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetLikedParams {
    pub track_ids: Vec<i64>,
    pub liked: bool,
}

pub type SetLikedResult = LikedResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes_base64: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub palette: Vec<String>,
}

fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TagFields {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub title: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub artist: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub album: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub album_artist: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub track_no: Option<Option<i64>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub disc_no: Option<Option<i64>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub year: Option<Option<i64>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "double_option"
    )]
    pub genre: Option<Option<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Cover {
    pub action: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateTagsParams {
    pub track_ids: Vec<i64>,
    pub fields: TagFields,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<Cover>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagFailure {
    pub track_id: i64,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateTagsResult {
    pub updated: Vec<i64>,
    pub failed: Vec<TagFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackParams {
    pub track_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackResult {
    pub track: Track,
}
