//! Pure library browsing logic for the GTK Bellatrix UI.

use std::cmp::Ordering;
use std::collections::HashSet;

use sirius_audio_protocol::methods::Track;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchField {
    All,
    Album,
    Year,
    Genre,
    Title,
    Artist,
}

impl SearchField {
    pub const LABELS: [&'static str; 6] =
        ["All fields", "Album", "Year", "Genre", "Title", "Artist"];

    pub fn from_index(index: u32) -> Self {
        match index {
            1 => Self::Album,
            2 => Self::Year,
            3 => Self::Genre,
            4 => Self::Title,
            5 => Self::Artist,
            _ => Self::All,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Album,
    Artist,
    Title,
    Year,
    Genre,
    Duration,
}

impl SortKey {
    pub const LABELS: [&'static str; 6] = ["Album", "Artist", "Title", "Year", "Genre", "Duration"];

    pub fn from_index(index: u32) -> Self {
        match index {
            1 => Self::Artist,
            2 => Self::Title,
            3 => Self::Year,
            4 => Self::Genre,
            5 => Self::Duration,
            _ => Self::Album,
        }
    }
}

/// Filter and sort the library for the current search controls.
pub fn filter_and_sort(
    library: &[Track],
    query: &str,
    field: SearchField,
    sort: SortKey,
    ascending: bool,
) -> Vec<Track> {
    let query = query.trim().to_lowercase();
    let mut tracks: Vec<Track> = library
        .iter()
        .filter(|track| matches(track, &query, field))
        .cloned()
        .collect();
    tracks.sort_by(|left, right| {
        let order = compare(left, right, sort);
        if ascending {
            order
        } else {
            order.reverse()
        }
    });
    tracks
}

fn matches(track: &Track, query: &str, field: SearchField) -> bool {
    if query.is_empty() {
        return true;
    }
    let contains = |value: Option<&str>| value.unwrap_or_default().to_lowercase().contains(query);
    match field {
        SearchField::Album => contains(track.album.as_deref()),
        SearchField::Year => track
            .year
            .map(|year| year.to_string().contains(query))
            .unwrap_or(false),
        SearchField::Genre => contains(track.genre.as_deref()),
        SearchField::Title => contains(track.title.as_deref()),
        SearchField::Artist => contains(track.artist.as_deref()),
        SearchField::All => {
            contains(track.title.as_deref())
                || contains(track.artist.as_deref())
                || contains(track.album.as_deref())
                || contains(track.album_artist.as_deref())
                || contains(track.genre.as_deref())
                || track
                    .year
                    .map(|year| year.to_string().contains(query))
                    .unwrap_or(false)
        }
    }
}

fn compare(left: &Track, right: &Track, sort: SortKey) -> Ordering {
    match sort {
        SortKey::Album => text(left.album.as_deref(), right.album.as_deref())
            .then_with(|| left.disc_no.unwrap_or(0).cmp(&right.disc_no.unwrap_or(0)))
            .then_with(|| left.track_no.unwrap_or(0).cmp(&right.track_no.unwrap_or(0)))
            .then_with(|| text(left.title.as_deref(), right.title.as_deref())),
        SortKey::Artist => text(left.artist.as_deref(), right.artist.as_deref())
            .then_with(|| text(left.album.as_deref(), right.album.as_deref()))
            .then_with(|| left.disc_no.unwrap_or(0).cmp(&right.disc_no.unwrap_or(0)))
            .then_with(|| left.track_no.unwrap_or(0).cmp(&right.track_no.unwrap_or(0)))
            .then_with(|| text(left.title.as_deref(), right.title.as_deref())),
        SortKey::Title => text(left.title.as_deref(), right.title.as_deref()),
        SortKey::Year => left
            .year
            .unwrap_or(i64::MAX)
            .cmp(&right.year.unwrap_or(i64::MAX))
            .then_with(|| text(left.album.as_deref(), right.album.as_deref()))
            .then_with(|| left.track_no.unwrap_or(0).cmp(&right.track_no.unwrap_or(0))),
        SortKey::Genre => text(left.genre.as_deref(), right.genre.as_deref())
            .then_with(|| text(left.artist.as_deref(), right.artist.as_deref()))
            .then_with(|| text(left.album.as_deref(), right.album.as_deref())),
        SortKey::Duration => left
            .duration_ms
            .cmp(&right.duration_ms)
            .then_with(|| text(left.title.as_deref(), right.title.as_deref())),
    }
}

fn text(left: Option<&str>, right: Option<&str>) -> Ordering {
    left.unwrap_or_default()
        .to_lowercase()
        .cmp(&right.unwrap_or_default().to_lowercase())
}

/// Keep only selected IDs that are currently visible, in visible order.
pub fn selected_visible(visible: &[Track], selected: &HashSet<i64>) -> Vec<i64> {
    visible
        .iter()
        .map(|track| track.id)
        .filter(|id| selected.contains(id))
        .collect()
}

/// IDs in a contiguous selection range between anchor and focus, in visible order.
pub fn range_ids(order: &[i64], anchor: i64, focus: i64) -> Vec<i64> {
    let Some(anchor_index) = order.iter().position(|id| *id == anchor) else {
        return Vec::new();
    };
    let Some(focus_index) = order.iter().position(|id| *id == focus) else {
        return Vec::new();
    };
    let (start, end) = if anchor_index <= focus_index {
        (anchor_index, focus_index)
    } else {
        (focus_index, anchor_index)
    };
    order[start..=end].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, title: &str, album: &str, year: i64, genre: &str) -> Track {
        Track {
            id,
            path: format!("/music/{id}.flac"),
            title: Some(title.into()),
            artist: Some("Artist".into()),
            album: Some(album.into()),
            album_artist: Some("Artist".into()),
            track_no: Some(id),
            disc_no: Some(1),
            year: Some(year),
            genre: Some(genre.into()),
            duration_ms: 180_000,
            format: "flac".into(),
            sample_rate: 44_100,
            channels: 2,
            bitrate: 900,
            missing: false,
            art_id: None,
        }
    }

    #[test]
    fn searches_all_fields_and_named_fields() {
        let library = vec![
            track(1, "One", "Club Classics", 1998, "Trance"),
            track(2, "Two", "Other", 2004, "House"),
        ];
        assert_eq!(
            filter_and_sort(&library, "trance", SearchField::All, SortKey::Album, true).len(),
            1
        );
        assert_eq!(
            filter_and_sort(&library, "trance", SearchField::Genre, SortKey::Album, true).len(),
            1
        );
        assert_eq!(
            filter_and_sort(&library, "1998", SearchField::Year, SortKey::Album, true).len(),
            1
        );
        assert_eq!(
            filter_and_sort(
                &library,
                "classics",
                SearchField::Album,
                SortKey::Album,
                true
            )
            .len(),
            1
        );
        assert_eq!(
            filter_and_sort(&library, "2004", SearchField::Genre, SortKey::Album, true).len(),
            0
        );
    }

    #[test]
    fn sorts_by_album_then_track() {
        let library = vec![
            track(1, "Z", "Beta", 1998, "Trance"),
            track(2, "A", "Alpha", 2004, "House"),
            track(3, "B", "Alpha", 2004, "House"),
        ];
        let sorted = filter_and_sort(&library, "", SearchField::All, SortKey::Album, true);
        assert_eq!(
            sorted.iter().map(|track| track.id).collect::<Vec<_>>(),
            vec![2, 3, 1]
        );
    }

    #[test]
    fn selection_is_visible_only_and_ordered() {
        let visible = vec![
            track(1, "A", "X", 2000, "House"),
            track(2, "B", "X", 2000, "House"),
        ];
        let selected = HashSet::from([2, 99]);
        assert_eq!(selected_visible(&visible, &selected), vec![2]);
    }

    #[test]
    fn shift_range_stays_within_visible_order() {
        let order = vec![10, 20, 30, 40];
        assert_eq!(range_ids(&order, 3, 20), Vec::<i64>::new());
        assert_eq!(range_ids(&order, 20, 40), vec![20, 30, 40]);
        assert_eq!(range_ids(&order, 40, 30), vec![30, 40]);
    }
}
