use std::collections::HashSet;
use std::io::Write;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::Duration;

use eframe::egui;
use egui::{Color32, CornerRadius, RichText, Vec2};
use sirius_audio_client::Client;
use sirius_audio_protocol::library::{
    ArtParams, ArtResult, CleanupResult, Cover, DeleteTracksParams, DeleteTracksResult,
    DuplicatesResult, LibraryRoot, LibraryRootsResult, RemoveRootParams, TagFailure, TagFields,
    UpdateTagsParams, UpdateTagsResult,
};
use sirius_audio_protocol::methods::{ScanParams, SearchParams, SearchResult, Track};
use sirius_audio_protocol::player::{
    AudioDevice, PlayerCrossfadeParams, PlayerCrossfadeResult, PlayerDevicesParams,
    PlayerDevicesResult, PlayerPlayParams, PlayerSetDeviceParams, PlayerSetDeviceResult,
    PlayerStateParams, PlayerStateResult, PlayerVolumeParams,
};
use sirius_audio_protocol::playlist::{
    PlaylistAddParams, PlaylistAddResult, PlaylistCreateParams, PlaylistCreateResult,
    PlaylistDeleteParams, PlaylistEntry, PlaylistExportParams, PlaylistExportResult,
    PlaylistGetParams, PlaylistGetResult, PlaylistListResult, PlaylistRemoveParams,
    PlaylistRemoveResult, PlaylistRenameParams, PlaylistReorderParams, PlaylistSummary,
};
use sirius_audio_protocol::queue::{
    QueueAddParams, QueueGetResult, QueueItem, QueueReorderParams, QueueSetShuffleParams,
};
use sirius_audio_protocol::visualizer::{VisualizerSubscribeParams, VisualizerSubscribeResult};
use sirius_audio_protocol::{EmptyParams, Event};
use sirius_audio_theme as theme;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Library,
    Queue,
    Playlist,
}

enum RowAction {
    Play(i64),
    Toggle(i64),
    Move(usize, i32),
    RemovePlaylistEntry(i64),
    MovePlaylist(usize, i32),
    EditTags(i64),
    AddToPlaylist(i64, i64),
    AddSelectedToPlaylist,
}

enum CoverEdit {
    Keep,
    Remove,
    Set(String),
}

struct TagEditor {
    open: bool,
    track_ids: Vec<i64>,
    title: String,
    artist: String,
    album: String,
    album_artist: String,
    track_no: String,
    disc_no: String,
    year: String,
    genre: String,
    dirty: [bool; 8],
    mixed: [bool; 8],
    cover: CoverEdit,
    error: Option<String>,
    failures: Vec<TagFailure>,
}

struct Bellatrix {
    client: Option<Client>,
    error: Option<String>,
    view: View,
    search: String,
    tracks: Vec<Track>,
    library_total: i64,
    library_loaded: bool,
    library_dirty: bool,
    library_query: String,
    queue: Vec<QueueItem>,
    current: Option<Track>,
    playing: bool,
    position_ms: i64,
    duration_ms: i64,
    seeking: bool,
    seek_value: i64,
    seek_grace: u8,
    volume: f64,
    palette: Vec<Color32>,
    art_path: Option<PathBuf>,
    art: Option<egui::TextureHandle>,
    art_id: Option<String>,
    bands: Vec<f32>,
    events: Option<Receiver<Event>>,
    status: String,
    selected: HashSet<i64>,
    editor: Option<TagEditor>,
    playlists: Vec<PlaylistSummary>,
    selected_playlist: Option<i64>,
    playlist_target: Option<i64>,
    playlist_entries: Vec<PlaylistEntry>,
    new_playlist: String,
    rename_playlist: Option<(i64, String)>,
    confirm_delete: Option<i64>,
    scanning: bool,
    scan_state: String,
    scan_files: i64,
    scan_added: i64,
    scan_errors: i64,
    settings_open: bool,
    devices: Vec<AudioDevice>,
    device: String,
    roots: Vec<LibraryRoot>,
    crossfade_ms: i64,
    shuffle: bool,
    duplicates: Option<DuplicatesResult>,
    delete_duplicate_files: bool,
    tray_available: bool,
    hidden_for_tray: bool,
    tray_show_pending: Arc<AtomicBool>,
    zoom: f32,
    theme_choice: String,
    last_window_size: (i32, i32),
    window_size_check: f64,
    confirm_reset: bool,
}

impl Bellatrix {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self {
            client: None,
            error: None,
            view: View::Library,
            search: String::new(),
            tracks: Vec::new(),
            library_total: 0,
            library_loaded: false,
            library_dirty: false,
            library_query: String::new(),
            queue: Vec::new(),
            current: None,
            playing: false,
            position_ms: 0,
            duration_ms: 0,
            seeking: false,
            seek_value: 0,
            seek_grace: 0,
            volume: 0.8,
            palette: Vec::new(),
            art_path: None,
            art: None,
            art_id: None,
            bands: Vec::new(),
            events: None,
            status: String::new(),
            selected: HashSet::new(),
            editor: None,
            playlists: Vec::new(),
            selected_playlist: None,
            playlist_target: None,
            playlist_entries: Vec::new(),
            new_playlist: String::new(),
            rename_playlist: None,
            confirm_delete: None,
            scanning: false,
            scan_state: String::new(),
            scan_files: 0,
            scan_added: 0,
            scan_errors: 0,
            settings_open: false,
            devices: Vec::new(),
            device: String::new(),
            roots: Vec::new(),
            crossfade_ms: 0,
            shuffle: false,
            duplicates: None,
            delete_duplicate_files: false,
            tray_available: false,
            hidden_for_tray: false,
            tray_show_pending: Arc::new(AtomicBool::new(false)),
            zoom: 1.0,
            theme_choice: sirius_audio_theme::current_name(),
            last_window_size: load_window_size().unwrap_or((1280, 820)),
            window_size_check: 0.0,
            confirm_reset: false,
        };
        let (tray_sender, tray_receiver) = std::sync::mpsc::channel();
        app.tray_available = sirius_audio_tray::spawn(
            "sirius-audio-bellatrix",
            "Bellatrix",
            "org.siriusos.Bellatrix",
            tray_sender.clone(),
        );
        acquire_instance(tray_sender);
        let tray_ctx = cc.egui_ctx.clone();
        let show_pending = app.tray_show_pending.clone();
        std::thread::spawn(move || {
            while let Ok(action) = tray_receiver.recv() {
                match action {
                    sirius_audio_tray::Action::Show => {
                        show_pending.store(true, Ordering::SeqCst);
                        tray_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                        tray_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        tray_ctx.request_repaint();
                    }
                    sirius_audio_tray::Action::Hide => {
                        tray_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                    sirius_audio_tray::Action::Quit => {
                        if let Ok(client) = Client::connect_default() {
                            let _: Result<serde_json::Value, _> =
                                client.call_value("system.shutdown", serde_json::json!({}));
                        }
                        std::process::exit(0);
                    }
                }
            }
        });
        app.configure_style(&cc.egui_ctx);
        match Client::connect_default() {
            Ok(client) => {
                app.events = Some(client.subscribe());
                app.client = Some(client);
                app.refresh();
                app.load_settings();
                app.subscribe_visualizer();
            }
            Err(error) => app.error = Some(format!("Cannot connect to the daemon: {error}")),
        }
        app
    }

    fn configure_style(&self, ctx: &egui::Context) {
        let palette = theme::current();
        let mix = |from: Color32, to: Color32, amount: f32| -> Color32 {
            let blend =
                |a: u8, b: u8| (a as f32 * (1.0 - amount) + b as f32 * amount).round() as u8;
            Color32::from_rgb(
                blend(from.r(), to.r()),
                blend(from.g(), to.g()),
                blend(from.b(), to.b()),
            )
        };
        let panel = rgb(palette.panel_rgb());
        let base = rgb(palette.base_rgb());
        let border = rgb(palette.rgb_hex(&palette.border));
        let text = rgb(palette.text_rgb());
        let accent = rgb(palette.accent_rgb());
        let hover = mix(panel, text, 0.10);
        let pressed = mix(panel, text, 0.20);
        let field = mix(panel, base, 0.30);

        let mut visuals = if palette.is_light() {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        visuals.panel_fill = rgb(palette.bg_rgb());
        visuals.window_fill = rgb(palette.bg_rgb());
        visuals.extreme_bg_color = field;
        visuals.code_bg_color = base;
        visuals.faint_bg_color = panel;
        visuals.window_stroke = egui::Stroke::new(1.0_f32, border);
        visuals.window_corner_radius = egui::CornerRadius::same(4);
        visuals.menu_corner_radius = egui::CornerRadius::same(4);
        visuals.selection.bg_fill = accent;
        visuals.selection.stroke = egui::Stroke::new(1.0_f32, rgb(palette.accent_fg_rgb()));
        visuals.hyperlink_color = accent;
        visuals.error_fg_color = rgb(palette.danger_rgb());
        visuals.button_frame = true;
        visuals.collapsing_header_frame = false;
        visuals.striped = false;
        visuals.slider_trailing_fill = true;
        visuals.override_text_color = Some(text);

        let radius = egui::CornerRadius::same(4);
        visuals.widgets.noninteractive.bg_fill = panel;
        visuals.widgets.noninteractive.weak_bg_fill = panel;
        visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, border);
        visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, text);
        visuals.widgets.noninteractive.corner_radius = radius;
        visuals.widgets.inactive.bg_fill = panel;
        visuals.widgets.inactive.weak_bg_fill = panel;
        visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, border);
        visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, text);
        visuals.widgets.inactive.corner_radius = radius;
        visuals.widgets.hovered.bg_fill = hover;
        visuals.widgets.hovered.weak_bg_fill = hover;
        visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, accent);
        visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, text);
        visuals.widgets.hovered.corner_radius = radius;
        visuals.widgets.active.bg_fill = pressed;
        visuals.widgets.active.weak_bg_fill = pressed;
        visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, accent);
        visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, text);
        visuals.widgets.active.corner_radius = radius;
        visuals.widgets.open.bg_fill = hover;
        visuals.widgets.open.weak_bg_fill = hover;
        visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, accent);
        visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0_f32, text);
        visuals.widgets.open.corner_radius = radius;
        ctx.set_visuals(visuals);

        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 7.0);
        style.spacing.button_padding = Vec2::new(10.0, 6.0);
        style.spacing.interact_size = Vec2::new(40.0, 32.0);
        style.spacing.slider_width = 160.0;
        style.spacing.slider_rail_height = 4.0;
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(14.0));
        style
            .text_styles
            .insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        style
            .text_styles
            .insert(egui::TextStyle::Heading, egui::FontId::proportional(19.0));
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.0));
        ctx.set_style(style);
    }

    fn refresh(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let queue: Result<QueueGetResult, _> = client.call("queue.get", &EmptyParams {});
        if let Ok(queue) = queue {
            self.shuffle = queue.shuffle;
            self.queue = queue.items;
        }
        let player: Result<PlayerStateResult, _> =
            client.call("player.state", &PlayerStateParams {});
        if let Ok(player) = player {
            self.apply_player(player);
        }
        if !self.library_loaded || self.library_dirty || self.library_query != self.search {
            let mut tracks = Vec::new();
            let mut total = 0;
            let mut offset = 0;
            loop {
                let search: Result<SearchResult, _> = client.call(
                    "library.search",
                    &SearchParams {
                        query: self.search.clone(),
                        limit: Some(500),
                        offset: Some(offset),
                    },
                );
                let Ok(search) = search else { break };
                total = search.total;
                tracks.extend(search.tracks);
                offset += 500;
                if offset >= total || tracks.len() as i64 >= total {
                    break;
                }
            }
            self.tracks = tracks;
            self.library_total = total;
            self.library_loaded = true;
            self.library_dirty = false;
            self.library_query = self.search.clone();
        }
        if let Ok(result) = client.call::<LibraryRootsResult>("library.roots", &EmptyParams {}) {
            self.roots = result.roots;
        }
        if let Ok(playlists) = client.call::<PlaylistListResult>("playlist.list", &EmptyParams {}) {
            self.playlists = playlists.playlists;
            if self.playlist_target.is_none() {
                self.playlist_target = self
                    .selected_playlist
                    .or_else(|| self.playlists.first().map(|playlist| playlist.id));
            }
        }
        if let Some(id) = self.selected_playlist {
            if let Ok(playlist) =
                client.call::<PlaylistGetResult>("playlist.get", &PlaylistGetParams { id })
            {
                self.playlist_entries = playlist.entries;
            }
        }
    }

    fn select_playlist(&mut self, id: i64) {
        self.selected_playlist = Some(id);
        self.playlist_target = Some(id);
        self.view = View::Playlist;
        if let Some(client) = self.client.as_ref() {
            if let Ok(playlist) =
                client.call::<PlaylistGetResult>("playlist.get", &PlaylistGetParams { id })
            {
                self.playlist_entries = playlist.entries;
            }
        }
    }

    fn create_playlist(&mut self) {
        let name = self.new_playlist.trim().to_string();
        if name.is_empty() {
            self.status = "Enter a playlist name first".into();
            return;
        }
        let created = self.client.as_ref().map(|client| {
            client.call::<PlaylistCreateResult>("playlist.create", &PlaylistCreateParams { name })
        });
        let Some(created) = created else { return };
        match created {
            Ok(created) => {
                self.new_playlist.clear();
                self.selected_playlist = Some(created.id);
                self.playlist_target = Some(created.id);
                self.refresh();
                if let Some(client) = self.client.as_ref() {
                    if let Ok(playlist) = client.call::<PlaylistGetResult>(
                        "playlist.get",
                        &PlaylistGetParams { id: created.id },
                    ) {
                        self.playlist_entries = playlist.entries;
                    }
                }
                self.status = format!("Created {}", created.name);
            }
            Err(error) => self.status = format!("Create failed: {error}"),
        }
    }

    fn add_track_to_playlist(&mut self, track_id: i64, playlist_id: i64) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let result: Result<PlaylistAddResult, _> = client.call(
            "playlist.add",
            &PlaylistAddParams {
                id: playlist_id,
                track_ids: vec![track_id],
                position: None,
            },
        );
        match result {
            Ok(result) => {
                self.status = "Added track to playlist".into();
                if self.selected_playlist == Some(playlist_id) {
                    self.playlist_entries = result.entries;
                }
                self.refresh();
            }
            Err(error) => self.status = format!("Add failed: {error}"),
        }
    }

    fn add_selected_to_playlist(&mut self) {
        let Some(id) = self.playlist_target.or(self.selected_playlist) else {
            self.status = "Choose a playlist target first".into();
            return;
        };
        let Some(client) = self.client.as_ref() else {
            return;
        };
        if self.selected.is_empty() {
            self.status = "Select library tracks first".into();
            return;
        }
        let track_ids: Vec<i64> = self.selected.iter().copied().collect();
        let result: Result<PlaylistAddResult, _> = client.call(
            "playlist.add",
            &PlaylistAddParams {
                id,
                track_ids,
                position: None,
            },
        );
        match result {
            Ok(result) => {
                self.playlist_entries = result.entries;
                self.selected.clear();
                self.refresh();
            }
            Err(error) => self.status = format!("Add failed: {error}"),
        }
    }

    fn remove_playlist_entry(&mut self, entry_id: i64) {
        let (Some(id), Some(client)) = (self.selected_playlist, self.client.as_ref()) else {
            return;
        };
        let result: Result<PlaylistRemoveResult, _> = client.call(
            "playlist.remove",
            &PlaylistRemoveParams {
                id,
                entry_ids: vec![entry_id],
            },
        );
        if let Ok(result) = result {
            self.playlist_entries = result.entries;
            self.refresh();
        }
    }

    fn move_playlist_entry(&mut self, index: usize, delta: i32) {
        let Some(id) = self.selected_playlist else {
            return;
        };
        let target = index as i32 + delta;
        if target < 0 || target as usize >= self.playlist_entries.len() {
            return;
        }
        let mut entry_ids: Vec<i64> = self
            .playlist_entries
            .iter()
            .map(|entry| entry.entry_id)
            .collect();
        entry_ids.swap(index, target as usize);
        if let Some(client) = self.client.as_ref() {
            let result: Result<serde_json::Value, _> =
                client.call("playlist.reorder", &PlaylistReorderParams { id, entry_ids });
            if result.is_ok() {
                self.refresh();
            }
        }
    }

    fn export_selected_playlist(&mut self) {
        let Some(id) = self.selected_playlist else {
            return;
        };
        let Some(path) = rfd::FileDialog::new()
            .set_title("Export playlist")
            .add_filter("M3U8", &["m3u8"])
            .set_file_name("playlist.m3u8")
            .save_file()
        else {
            return;
        };
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let result: Result<PlaylistExportResult, _> = client.call(
            "playlist.export",
            &PlaylistExportParams {
                id,
                path: path.to_string_lossy().to_string(),
                format: Some("m3u8".into()),
                relative: Some(true),
                force: Some(true),
                missing: Some("fail".into()),
            },
        );
        match result {
            Ok(result) => self.status = format!("Exported {} tracks", result.count),
            Err(error) => self.status = format!("Export failed: {error}"),
        }
    }

    fn playlist_windows(&mut self, ctx: &egui::Context) {
        let mut rename_to = None;
        if let Some((id, name)) = &mut self.rename_playlist {
            let mut open = true;
            let mut apply = false;
            egui::Window::new("Rename playlist")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.add(egui::TextEdit::singleline(name).desired_width(280.0));
                    if ui.button("Rename").clicked() {
                        apply = true;
                    }
                });
            if apply {
                rename_to = Some((*id, name.trim().to_string()));
            }
            if !open {
                self.rename_playlist = None;
            }
        }
        if let Some((id, name)) = rename_to {
            if !name.is_empty() {
                if let Some(client) = self.client.as_ref() {
                    let _: Result<serde_json::Value, _> =
                        client.call("playlist.rename", &PlaylistRenameParams { id, name });
                }
                self.rename_playlist = None;
                self.refresh();
            }
        }
        let mut delete = false;
        if let Some(id) = self.confirm_delete {
            let mut open = true;
            egui::Window::new("Delete playlist")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label("Delete this playlist? The tracks themselves are kept.");
                    ui.horizontal(|ui| {
                        if ui.button("Delete").clicked() {
                            delete = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.confirm_delete = None;
                        }
                    });
                });
            if !open {
                self.confirm_delete = None;
            }
            let _ = id;
        }
        if delete {
            if let (Some(id), Some(client)) = (self.confirm_delete, self.client.as_ref()) {
                let _: Result<serde_json::Value, _> =
                    client.call("playlist.delete", &PlaylistDeleteParams { id });
            }
            self.confirm_delete = None;
            self.selected_playlist = None;
            self.playlist_entries.clear();
            self.view = View::Library;
            self.refresh();
        }
    }

    fn load_settings(&mut self) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        if let Ok(result) =
            client.call::<PlayerDevicesResult>("player.devices", &PlayerDevicesParams {})
        {
            self.devices = result.devices;
        }
        if let Ok(result) =
            client.call::<PlayerCrossfadeResult>("player.crossfade", &PlayerCrossfadeParams {})
        {
            self.crossfade_ms = result.crossfade_ms;
        }
        if let Ok(state) = client.call::<PlayerStateResult>("player.state", &PlayerStateParams {}) {
            self.device = state.device.unwrap_or_default();
        }
        if let Ok(result) = client.call::<LibraryRootsResult>("library.roots", &EmptyParams {}) {
            self.roots = result.roots;
        }
    }

    fn add_folder(&mut self) {
        let Some(paths) = rfd::FileDialog::new()
            .set_title("Add music folders")
            .pick_folders()
        else {
            return;
        };
        for path in paths {
            self.scan_path(path.to_string_lossy().to_string());
        }
    }

    fn scan_path(&mut self, path: String) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.scanning = true;
        self.scan_state = "running".into();
        self.scan_files = 0;
        self.scan_added = 0;
        self.scan_errors = 0;
        std::thread::spawn(move || {
            let _: Result<serde_json::Value, _> = client.call(
                "library.scan",
                &ScanParams {
                    path: Some(path),
                    full: None,
                },
            );
        });
    }

    fn open_settings(&mut self) {
        self.load_settings();
        self.settings_open = true;
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        if !self.settings_open {
            return;
        }
        let mut open = true;
        let mut device_changed = None;
        let mut rescan = None;
        let mut remove_root = None;
        let mut cleanup = false;
        let mut find_duplicates = false;
        let mut reset_now = false;
        let mut crossfade = self.crossfade_ms;
        egui::Window::new("Settings")
            .open(&mut open)
            .resizable(false)
            .default_width(430.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new("OUTPUT DEVICE")
                        .size(11.0)
                        .strong()
                        .color(rgb(theme::current().muted_rgb())),
                );
                egui::ComboBox::from_id_salt("output-device")
                    .selected_text(if self.device.is_empty() {
                        "Default".to_string()
                    } else {
                        self.device.clone()
                    })
                    .show_ui(ui, |ui| {
                        for device in &self.devices {
                            if ui
                                .selectable_label(self.device == device.id, &device.name)
                                .clicked()
                            {
                                device_changed = Some(device.id.clone());
                            }
                        }
                    });
                ui.label(
                    RichText::new("Output device is persisted by the daemon.")
                        .size(11.0)
                        .color(rgb(theme::current().muted_dim_rgb())),
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new("CROSSFADE")
                        .size(11.0)
                        .strong()
                        .color(rgb(theme::current().muted_rgb())),
                );
                ui.add(egui::Slider::new(&mut crossfade, 0..=12_000).suffix(" ms"));
                if crossfade != self.crossfade_ms {
                    self.crossfade_ms = crossfade;
                    if let Some(client) = self.client.as_ref() {
                        let _: Result<serde_json::Value, _> = client.call_value(
                            "player.set_crossfade",
                            serde_json::json!({ "crossfade_ms": crossfade }),
                        );
                    }
                }
                ui.label(
                    RichText::new("0 ms is gapless. 1–12 seconds overlaps adjacent tracks.")
                        .size(11.0)
                        .color(rgb(theme::current().muted_dim_rgb())),
                );
                ui.add_space(12.0);
                ui.label(
                    RichText::new("LIBRARY ROOTS")
                        .size(11.0)
                        .strong()
                        .color(rgb(theme::current().muted_rgb())),
                );
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for root in self.roots.clone() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&root.path)
                                        .size(12.0)
                                        .color(rgb(theme::current().text_rgb())),
                                );
                                if ui.small_button("Rescan").clicked() {
                                    rescan = Some(root.path.clone());
                                }
                                if ui.small_button("Remove").clicked() {
                                    remove_root = Some(root.path.clone());
                                }
                            });
                        }
                    });
                if self.roots.is_empty() {
                    ui.label(
                        RichText::new("No library roots")
                            .size(12.0)
                            .color(rgb(theme::current().muted_dim_rgb())),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button("Remove missing tracks").clicked() {
                        cleanup = true;
                    }
                    if ui.button("Find duplicates").clicked() {
                        find_duplicates = true;
                    }
                    if ui.button("Reset library now").clicked() {
                        reset_now = true;
                    }
                });
            });
        self.settings_open = open;
        if let Some(id) = device_changed {
            self.device = id.clone();
            if let Some(client) = self.client.as_ref() {
                let _: Result<PlayerSetDeviceResult, _> =
                    client.call("player.set_device", &PlayerSetDeviceParams { id });
            }
        }
        if let Some(path) = rescan {
            self.scan_path(path);
        }
        if let Some(path) = remove_root {
            if let Some(client) = self.client.as_ref() {
                let _: Result<serde_json::Value, _> = client.call(
                    "library.remove_root",
                    &RemoveRootParams {
                        path,
                        purge: Some(true),
                    },
                );
            }
            self.load_settings();
            self.library_dirty = true;
            self.refresh();
        }
        if cleanup {
            if let Some(client) = self.client.as_ref() {
                let result: Result<CleanupResult, _> =
                    client.call("library.remove_missing", &EmptyParams {});
                if let Ok(result) = result {
                    self.status = format!("Removed {} missing track(s)", result.removed);
                }
            }
            self.library_dirty = true;
            self.refresh();
        }
        if reset_now {
            self.reset_library_now();
        }
        if find_duplicates {
            if let Some(client) = self.client.as_ref() {
                match client.call::<DuplicatesResult>("library.duplicates", &EmptyParams {}) {
                    Ok(result) => {
                        self.status = format!("{} duplicate group(s)", result.groups.len());
                        self.duplicates = Some(result);
                    }
                    Err(error) => self.status = format!("Duplicate scan failed: {error}"),
                }
            }
        }
    }

    fn reset_library_now(&mut self) {
        let result = self
            .client
            .as_ref()
            .map(|client| client.call::<CleanupResult>("library.reset", &EmptyParams {}));
        match result {
            Some(Ok(result)) => {
                self.status = format!("Removed {} track(s) from library", result.removed)
            }
            Some(Err(error)) => {
                self.status = format!("Reset failed: {error}");
                return;
            }
            None => return,
        }
        self.tracks.clear();
        self.library_total = 0;
        self.library_loaded = false;
        self.selected.clear();
        self.selected_playlist = None;
        self.playlist_target = None;
        self.playlist_entries.clear();
        self.playlists.clear();
        self.roots.clear();
        self.duplicates = None;
        self.library_dirty = true;
        self.refresh();
        self.load_settings();
        self.confirm_reset = false;
    }

    fn reset_window(&mut self, ctx: &egui::Context) {
        if !self.confirm_reset {
            return;
        }
        let mut open = true;
        let mut reset = false;
        egui::Window::new("Reset library")
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(
                        "Remove all library roots, tracks, queue entries and playlist entries?",
                    )
                    .size(14.0),
                );
                ui.label(
                    RichText::new("Audio files on disk are not deleted.")
                        .size(12.0)
                        .color(rgb(theme::current().muted_rgb())),
                );
                ui.horizontal(|ui| {
                    if ui.button("Reset library").clicked() {
                        reset = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.confirm_reset = false;
                    }
                });
            });
        if !open {
            self.confirm_reset = false;
            return;
        }
        if reset {
            let result = self
                .client
                .as_ref()
                .map(|client| client.call::<CleanupResult>("library.reset", &EmptyParams {}));
            match result {
                Some(Ok(result)) => {
                    self.status = format!("Removed {} track(s) from library", result.removed);
                }
                Some(Err(error)) => {
                    self.status = format!("Reset failed: {error}");
                    self.confirm_reset = false;
                    return;
                }
                None => return,
            }
            self.tracks.clear();
            self.library_total = 0;
            self.library_loaded = false;
            self.selected.clear();
            self.selected_playlist = None;
            self.playlist_target = None;
            self.playlist_entries.clear();
            self.playlists.clear();
            self.roots.clear();
            self.duplicates = None;
            self.library_dirty = true;
            self.refresh();
            self.load_settings();
            self.confirm_reset = false;
        }
    }

    fn duplicates_window(&mut self, ctx: &egui::Context) {
        let Some(result) = self.duplicates.clone() else {
            return;
        };
        let mut open = true;
        let mut delete_all = false;
        let mut delete_track: Option<(i64, bool)> = None;
        let mut delete_files = self.delete_duplicate_files;
        egui::Window::new("Duplicate tracks")
            .open(&mut open)
            .resizable(true)
            .default_width(820.0)
            .show(ctx, |ui| {
                ui.label(RichText::new("Right-click a row to delete it. Keep the first track in each group; remove the rest.").size(14.0).color(rgb(theme::current().muted_rgb())));
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    for group in &result.groups {
                        if let Some(first) = group.first() {
                            ui.separator();
                            ui.label(RichText::new(format!(
                                "{} — {}",
                                first.title.as_deref().unwrap_or("Untitled"),
                                first.artist.as_deref().unwrap_or("Unknown artist")
                            )).size(15.0).strong());
                            ui.label(RichText::new(format!(
                                "{} · track {} · disc {} · {}",
                                first.album.as_deref().unwrap_or("Unknown album"),
                                first.track_no.unwrap_or(0),
                                first.disc_no.unwrap_or(0),
                                format_time(first.duration_ms)
                            )).size(12.0).color(rgb(theme::current().muted_rgb())));
                            for (index, track) in group.iter().enumerate() {
                                let response = ui.add(
                                    egui::Label::new(
                                        RichText::new(format!(
                                            "{} {}  {}",
                                            if index == 0 { "[keep]" } else { "[duplicate]" },
                                            track.path,
                                            track.title.as_deref().unwrap_or("Untitled")
                                        ))
                                        .size(13.0)
                                        .color(if index == 0 { rgb(theme::current().text_rgb()) } else { rgb(theme::current().danger_rgb()) }),
                                    )
                                    .sense(egui::Sense::click()),
                                );
                                response.context_menu(|ui| {
                                    if ui.button("Delete from app").clicked() {
                                        delete_track = Some((track.id, false));
                                        ui.close_menu();
                                    }
                                    if ui.button("Delete from app and disk").clicked() {
                                        delete_track = Some((track.id, true));
                                        ui.close_menu();
                                    }
                                });
                            }
                        }
                    }
                });
                ui.add_space(10.0);
                ui.checkbox(&mut delete_files, "Also delete duplicate files from disk");
                if delete_files {
                    ui.label(RichText::new("Files removed from disk cannot be restored by the app.").size(13.0).color(rgb(theme::current().danger_rgb())));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Remove duplicates (keep first)").clicked() { delete_all = true; }
                    if ui.button("Close").clicked() { self.duplicates = None; }
                });
            });
        if !open {
            self.duplicates = None;
            return;
        }
        self.delete_duplicate_files = delete_files;
        if let Some((track_id, delete_file)) = delete_track {
            if let Some(client) = self.client.as_ref() {
                let result: Result<DeleteTracksResult, _> = client.call(
                    "library.delete_tracks",
                    &DeleteTracksParams {
                        track_ids: vec![track_id],
                        delete_files: delete_file,
                    },
                );
                if let Ok(result) = result {
                    self.status = format!(
                        "Removed {} track(s), {} file(s)",
                        result.removed, result.deleted_files
                    );
                }
            }
            self.library_dirty = true;
            self.refresh();
            if let Some(client) = self.client.as_ref() {
                if let Ok(result) =
                    client.call::<DuplicatesResult>("library.duplicates", &EmptyParams {})
                {
                    self.duplicates = Some(result);
                }
            }
            return;
        }
        if delete_all {
            let ids: Vec<i64> = result
                .groups
                .iter()
                .flat_map(|group| group.iter().skip(1).map(|track| track.id))
                .collect();
            if let Some(client) = self.client.as_ref() {
                let result: Result<DeleteTracksResult, _> = client.call(
                    "library.delete_tracks",
                    &DeleteTracksParams {
                        track_ids: ids,
                        delete_files,
                    },
                );
                if let Ok(result) = result {
                    self.status = format!(
                        "Removed {} track(s), {} file(s)",
                        result.removed, result.deleted_files
                    );
                }
            }
            self.duplicates = None;
            self.library_dirty = true;
            self.refresh();
        }
    }

    fn subscribe_visualizer(&mut self) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let _: Result<VisualizerSubscribeResult, _> = client.call(
            "visualizer.subscribe",
            &VisualizerSubscribeParams { bands: Some(64) },
        );
    }

    fn apply_player(&mut self, player: PlayerStateResult) {
        self.playing = player.state == "playing";
        if self.seeking {
            if self.seek_grace > 0 {
                self.seek_grace -= 1;
            }
            if self.seek_grace == 0 {
                self.seeking = false;
            }
        } else {
            self.position_ms = player.position_ms;
        }
        self.duration_ms = player.duration_ms;
        self.volume = player.volume;
        let changed = self.current.as_ref().map(|track| track.id)
            != player.track.as_ref().map(|track| track.id);
        if let Some(track) = player.track {
            self.current = Some(track);
        }
        if changed || (self.art.is_none() && self.current.is_some()) {
            self.load_art();
        }
    }

    fn load_art(&mut self) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let Some(track) = self.current.clone() else {
            return;
        };
        if self.art_id == track.art_id {
            return;
        }
        self.art_id = track.art_id.clone();
        self.art = None;
        self.art_path = None;
        let result: Result<ArtResult, _> = client.call(
            "library.art",
            &ArtParams {
                track_id: Some(track.id),
                album_id: None,
                size: None,
            },
        );
        let Ok(art) = result else { return };
        self.palette = art
            .palette
            .iter()
            .filter_map(|hex| parse_hex(hex))
            .collect();
        if let Some(path) = art.path {
            self.art_path = Some(PathBuf::from(path));
        }
    }

    fn ensure_texture(&mut self, ctx: &egui::Context) {
        if self.art.is_some() {
            return;
        }
        let Some(path) = &self.art_path else { return };
        let Ok(image) = image::open(path) else { return };
        let rgba = image.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        self.art = Some(ctx.load_texture("cover", pixels, egui::TextureOptions::LINEAR));
    }

    fn play(&mut self, track_id: i64) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let _: Result<serde_json::Value, _> = client.call(
            "queue.add",
            &QueueAddParams {
                track_ids: vec![track_id],
                position: None,
            },
        );
        let _: Result<serde_json::Value, _> = client.call(
            "player.play",
            &PlayerPlayParams {
                track_id: Some(track_id),
            },
        );
        self.refresh();
    }

    fn transport(&mut self, method: &str) {
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let _: Result<serde_json::Value, _> = client.call_value(method, serde_json::json!({}));
        self.refresh();
    }

    fn drain_events(&mut self) {
        let mut events = Vec::new();
        if let Some(receiver) = &self.events {
            while let Ok(event) = receiver.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event.method.as_str() {
                "player.position" => {
                    if let Some(position) = event
                        .params
                        .get("position_ms")
                        .and_then(serde_json::Value::as_i64)
                    {
                        if !self.seeking {
                            self.position_ms = position;
                        }
                    }
                }
                "player.state" => {
                    if let Ok(player) =
                        serde_json::from_value::<PlayerStateResult>(event.params.clone())
                    {
                        self.apply_player(player);
                    }
                }
                "visualizer.bands" => {
                    if let Some(values) = event
                        .params
                        .get("bands")
                        .and_then(serde_json::Value::as_array)
                    {
                        self.bands = values
                            .iter()
                            .filter_map(serde_json::Value::as_f64)
                            .map(|value| value as f32)
                            .collect();
                    }
                }
                "scan" => {
                    self.scan_state = event
                        .params
                        .get("state")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("running")
                        .to_string();
                    self.scan_files = event
                        .params
                        .get("files_seen")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0);
                    self.scan_added = event
                        .params
                        .get("tracks_added")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0);
                    self.scan_errors = event
                        .params
                        .get("errors")
                        .and_then(serde_json::Value::as_i64)
                        .unwrap_or(0);
                    if self.scan_state == "complete" {
                        self.scanning = false;
                        self.library_dirty = true;
                        self.refresh();
                    }
                }
                _ => {}
            }
        }
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.label(RichText::new("Bellatrix").size(21.0).strong());
        ui.label(
            RichText::new(format!(
                "{} tracks · {} folders",
                self.library_total,
                self.roots.len()
            ))
            .size(12.0)
            .color(rgb(theme::current().muted_rgb())),
        );
        ui.add_space(18.0);
        if ui
            .selectable_label(self.view == View::Library, "  Library")
            .clicked()
        {
            self.view = View::Library;
        }
        if ui
            .selectable_label(self.view == View::Queue, "  Queue")
            .clicked()
        {
            self.view = View::Queue;
        }
        ui.add_space(18.0);
        ui.separator();
        ui.add_space(8.0);
        ui.label(
            RichText::new("PLAYLISTS")
                .size(11.0)
                .strong()
                .color(rgb(theme::current().muted_rgb())),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("New playlist name")
                .size(14.0)
                .color(rgb(theme::current().muted_rgb())),
        );
        let name_response = ui.add(
            egui::TextEdit::singleline(&mut self.new_playlist)
                .hint_text("New playlist")
                .font(egui::FontId::proportional(15.0))
                .desired_width(180.0),
        );
        let enter =
            name_response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if enter || ui.button("Create playlist").clicked() {
            self.create_playlist();
        }
        ui.add_space(4.0);
        let playlists = self.playlists.clone();
        for playlist in playlists {
            let selected =
                self.view == View::Playlist && self.selected_playlist == Some(playlist.id);
            if ui
                .selectable_label(
                    selected,
                    format!("  {} ({})", playlist.name, playlist.count),
                )
                .clicked()
            {
                self.select_playlist(playlist.id);
            }
        }
        ui.add_space(14.0);
        if ui.button("Add music folder").clicked() {
            self.add_folder();
        }
        if ui.button("Settings").clicked() {
            self.open_settings();
        }
        if self.scanning {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(format!("Scanning… {} files", self.scan_files))
                        .size(11.0)
                        .color(rgb(theme::current().muted_rgb())),
                );
            });
            if self.scan_added > 0 || self.scan_errors > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} added · {} errors",
                        self.scan_added, self.scan_errors
                    ))
                    .size(11.0)
                    .color(rgb(theme::current().muted_dim_rgb())),
                );
            }
        }
        if !self.status.is_empty() {
            ui.add_space(12.0);
            ui.label(
                RichText::new(&self.status)
                    .size(11.0)
                    .color(rgb(theme::current().muted_dim_rgb())),
            );
        }
    }

    fn center_panel(&mut self, ui: &mut egui::Ui) {
        if self.view == View::Playlist {
            self.playlist_center(ui);
            return;
        }
        let (title, subtitle) = if self.view == View::Library {
            (
                "Library",
                format!("{} of {} tracks", self.tracks.len(), self.library_total),
            )
        } else {
            ("Queue", format!("{} tracks", self.queue.len()))
        };
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.heading(title);
            ui.label(
                RichText::new(subtitle)
                    .size(13.0)
                    .color(rgb(theme::current().muted_rgb())),
            );
            if self.view == View::Library {
                ui.add_space(8.0);
                if ui.button("Select all").clicked() {
                    self.select_all_library();
                }
                if ui.button("Clear selection").clicked() {
                    self.clear_library_selection();
                }
                if ui
                    .button(format!("Edit tags ({})", self.selected.len()))
                    .clicked()
                {
                    self.open_editor();
                }
            }
        });
        if self.view == View::Library {
            let mut add_selected = false;
            let mut target = self.playlist_target;
            let playlists = self.playlists.clone();
            ui.horizontal(|ui| {
                let search_response = ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search title, artist, album…")
                        .desired_width(320.0),
                );
                let search_enter = search_response.lost_focus()
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if search_enter || ui.button("Search").clicked() {
                    self.library_dirty = true;
                    self.refresh();
                }
                if !playlists.is_empty() {
                    let selected_name = target
                        .and_then(|id| playlists.iter().find(|playlist| playlist.id == id))
                        .map(|playlist| playlist.name.clone())
                        .unwrap_or_else(|| "Choose playlist".into());
                    egui::ComboBox::from_id_salt("library-playlist-target")
                        .selected_text(selected_name)
                        .show_ui(ui, |ui| {
                            for playlist in &playlists {
                                if ui
                                    .selectable_label(target == Some(playlist.id), &playlist.name)
                                    .clicked()
                                {
                                    target = Some(playlist.id);
                                }
                            }
                        });
                    if ui.button("Add selected").clicked() {
                        add_selected = true;
                    }
                }
            });
            self.playlist_target = target;
            if add_selected {
                self.add_selected_to_playlist();
            }
        }
        ui.separator();
        let mut action = None;
        if self.view == View::Library {
            let tracks = &self.tracks;
            let library_playlists = self.playlists.clone();
            let library_target = self.playlist_target.or(self.selected_playlist);
            let target_name = library_target
                .and_then(|id| self.playlists.iter().find(|playlist| playlist.id == id))
                .map(|playlist| playlist.name.clone());
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, 46.0, tracks.len(), |ui, row_range| {
                    for index in row_range {
                        let track = &tracks[index];
                        let selected = self.selected.contains(&track.id)
                            || self
                                .current
                                .as_ref()
                                .is_some_and(|current| current.id == track.id);
                        let response = ui.add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "{}\n{} · {}",
                                    track.title.as_deref().unwrap_or("Untitled"),
                                    track.artist.as_deref().unwrap_or("Unknown artist"),
                                    track.album.as_deref().unwrap_or("Unknown album")
                                ))
                                .size(14.0)
                                .color(rgb(theme::current().text_rgb())),
                            )
                            .fill(if selected {
                                selection_fill()
                            } else {
                                Color32::TRANSPARENT
                            })
                            .min_size(Vec2::new(ui.available_width(), 42.0)),
                        );
                        response.context_menu(|ui| {
                            if ui.button("Play").clicked() {
                                action = Some(RowAction::Play(track.id));
                                ui.close_menu();
                            }
                            if ui.button("Edit tags").clicked() {
                                action = Some(RowAction::EditTags(track.id));
                                ui.close_menu();
                            }
                            if let (Some(target), Some(name)) =
                                (library_target, target_name.clone())
                            {
                                if ui.button(format!("Add to {name}")).clicked() {
                                    action = Some(RowAction::AddToPlaylist(track.id, target));
                                    ui.close_menu();
                                }
                                if self.selected.len() > 1
                                    && ui
                                        .button(format!("Add {} selected", self.selected.len()))
                                        .clicked()
                                {
                                    action = Some(RowAction::AddSelectedToPlaylist);
                                    ui.close_menu();
                                }
                            }
                            ui.menu_button("Add to playlist", |ui| {
                                if library_playlists.is_empty() {
                                    ui.label("No playlists");
                                }
                                for playlist in &library_playlists {
                                    if ui.button(&playlist.name).clicked() {
                                        action =
                                            Some(RowAction::AddToPlaylist(track.id, playlist.id));
                                        ui.close_menu();
                                    }
                                }
                            });
                        });
                        if response.double_clicked() {
                            action = Some(RowAction::Play(track.id));
                        } else if response.clicked() {
                            action = Some(RowAction::Toggle(track.id));
                        }
                    }
                });
        } else {
            let items = &self.queue;
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show_rows(ui, 46.0, items.len(), |ui, row_range| {
                    for index in row_range {
                        let item = &items[index];
                        let selected = self
                            .current
                            .as_ref()
                            .is_some_and(|current| current.id == item.track.id);
                        ui.horizontal(|ui| {
                            if ui.small_button("↑").clicked() {
                                action = Some(RowAction::Move(index, -1));
                            }
                            if ui.small_button("↓").clicked() {
                                action = Some(RowAction::Move(index, 1));
                            }
                            let response = ui.add(
                                egui::Button::new(
                                    RichText::new(format!(
                                        "{}\n{} · {}",
                                        item.track.title.as_deref().unwrap_or("Untitled"),
                                        item.track.artist.as_deref().unwrap_or("Unknown artist"),
                                        item.track.album.as_deref().unwrap_or("Unknown album")
                                    ))
                                    .size(14.0)
                                    .color(rgb(theme::current().text_rgb())),
                                )
                                .fill(if selected {
                                    selection_fill()
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .min_size(Vec2::new(ui.available_width(), 42.0)),
                            );
                            if response.clicked() {
                                action = Some(RowAction::Play(item.track.id));
                            }
                        });
                    }
                });
        }
        match action {
            Some(RowAction::Play(track_id)) => self.play(track_id),
            Some(RowAction::Toggle(track_id)) => {
                if self.selected.contains(&track_id) {
                    self.selected.remove(&track_id);
                } else {
                    self.selected.insert(track_id);
                }
            }
            Some(RowAction::Move(index, delta)) => self.move_queue(index, delta),
            Some(RowAction::RemovePlaylistEntry(entry)) => self.remove_playlist_entry(entry),
            Some(RowAction::MovePlaylist(index, delta)) => self.move_playlist_entry(index, delta),
            Some(RowAction::EditTags(track_id)) => {
                if !self.selected.contains(&track_id) {
                    self.selected.clear();
                    self.selected.insert(track_id);
                }
                self.open_editor();
            }
            Some(RowAction::AddToPlaylist(track_id, playlist_id)) => {
                self.add_track_to_playlist(track_id, playlist_id);
            }
            Some(RowAction::AddSelectedToPlaylist) => {
                self.add_selected_to_playlist();
            }
            None => {}
        }
    }

    fn move_queue(&mut self, index: usize, delta: i32) {
        let target = index as i32 + delta;
        if target < 0 || target as usize >= self.queue.len() {
            return;
        }
        let mut ids: Vec<i64> = self.queue.iter().map(|item| item.entry_id).collect();
        ids.swap(index, target as usize);
        let Some(client) = self.client.as_ref() else {
            return;
        };
        let _: Result<serde_json::Value, _> =
            client.call("queue.reorder", &QueueReorderParams { entry_ids: ids });
        self.refresh();
    }

    fn select_all_library(&mut self) {
        self.selected = self.tracks.iter().map(|track| track.id).collect();
    }

    fn clear_library_selection(&mut self) {
        self.selected.clear();
    }

    fn sort_playlist(&mut self, by_album: bool) {
        let Some(id) = self.selected_playlist else {
            return;
        };
        let mut entries = self.playlist_entries.clone();
        entries.sort_by(|left, right| {
            let left = &left.track;
            let right = &right.track;
            if by_album {
                left.album
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(&right.album.as_deref().unwrap_or("").to_lowercase())
                    .then_with(|| left.disc_no.cmp(&right.disc_no))
                    .then_with(|| left.track_no.cmp(&right.track_no))
            } else {
                left.artist
                    .as_deref()
                    .unwrap_or("")
                    .to_lowercase()
                    .cmp(&right.artist.as_deref().unwrap_or("").to_lowercase())
                    .then_with(|| {
                        left.album
                            .as_deref()
                            .unwrap_or("")
                            .to_lowercase()
                            .cmp(&right.album.as_deref().unwrap_or("").to_lowercase())
                    })
                    .then_with(|| left.track_no.cmp(&right.track_no))
            }
        });
        let entry_ids: Vec<i64> = entries.iter().map(|entry| entry.entry_id).collect();
        if let Some(client) = self.client.as_ref() {
            let result: Result<serde_json::Value, _> =
                client.call("playlist.reorder", &PlaylistReorderParams { id, entry_ids });
            if result.is_ok() {
                self.refresh();
            }
        }
    }

    fn open_editor(&mut self) {
        if self.selected.is_empty() {
            return;
        }
        let ids: Vec<i64> = self.selected.iter().copied().collect();
        let selected: Vec<Track> = self
            .tracks
            .iter()
            .filter(|track| self.selected.contains(&track.id))
            .cloned()
            .collect();
        let Some(first) = selected.first() else {
            return;
        };
        let text = |get: &dyn Fn(&Track) -> Option<String>| mixed_text(&selected, get);
        let number = |get: &dyn Fn(&Track) -> Option<i64>| mixed_number(&selected, get);
        let (title, mixed_title) = text(&|track| track.title.clone());
        let (artist, mixed_artist) = text(&|track| track.artist.clone());
        let (album, mixed_album) = text(&|track| track.album.clone());
        let (album_artist, mixed_album_artist) = text(&|track| track.album_artist.clone());
        let (track_no, mixed_track_no) = number(&|track| track.track_no);
        let (disc_no, mixed_disc_no) = number(&|track| track.disc_no);
        let (year, mixed_year) = number(&|track| track.year);
        let (genre, mixed_genre) = text(&|track| track.genre.clone());
        let _ = first;
        self.editor = Some(TagEditor {
            open: true,
            track_ids: ids,
            title,
            artist,
            album,
            album_artist,
            track_no,
            disc_no,
            year,
            genre,
            dirty: [false; 8],
            mixed: [
                mixed_title,
                mixed_artist,
                mixed_album,
                mixed_album_artist,
                mixed_track_no,
                mixed_disc_no,
                mixed_year,
                mixed_genre,
            ],
            cover: CoverEdit::Keep,
            error: None,
            failures: Vec::new(),
        });
    }

    fn tag_window(&mut self, ctx: &egui::Context) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let mut apply = false;
        let mut close = false;
        let mut open = editor.open;
        egui::Window::new("Edit tags")
            .open(&mut open)
            .resizable(true)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("{} track(s)", editor.track_ids.len()))
                        .size(12.0)
                        .color(rgb(theme::current().muted_rgb())),
                );
                ui.label(
                    RichText::new("Mixed fields are left blank; edit a field to set it for every selected track. Clear removes the value.")
                        .size(11.0)
                        .color(rgb(theme::current().muted_dim_rgb())),
                );
                ui.add_space(8.0);
                egui::Grid::new("tag-fields")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        field(ui, "Title", &mut editor.title, &mut editor.dirty[0], editor.mixed[0]);
                        field(ui, "Artist", &mut editor.artist, &mut editor.dirty[1], editor.mixed[1]);
                        field(ui, "Album", &mut editor.album, &mut editor.dirty[2], editor.mixed[2]);
                        field(ui, "Album artist", &mut editor.album_artist, &mut editor.dirty[3], editor.mixed[3]);
                        field(ui, "Track no", &mut editor.track_no, &mut editor.dirty[4], editor.mixed[4]);
                        field(ui, "Disc no", &mut editor.disc_no, &mut editor.dirty[5], editor.mixed[5]);
                        field(ui, "Year", &mut editor.year, &mut editor.dirty[6], editor.mixed[6]);
                        field(ui, "Genre", &mut editor.genre, &mut editor.dirty[7], editor.mixed[7]);
                    });
                ui.add_space(8.0);
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Front cover").size(13.0).color(rgb(theme::current().muted_rgb())));
                    if ui.button("Choose…").clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("Images", &["jpg", "jpeg", "png"]).pick_file() {
                            editor.cover = CoverEdit::Set(path.to_string_lossy().to_string());
                        }
                    }
                    if ui.button("Remove").clicked() { editor.cover = CoverEdit::Remove; }
                    if ui.button("Keep").clicked() { editor.cover = CoverEdit::Keep; }
                    match &editor.cover {
                        CoverEdit::Keep => ui.label(RichText::new("unchanged").size(11.0).color(rgb(theme::current().muted_dim_rgb()))),
                        CoverEdit::Remove => ui.label(RichText::new("will remove").size(11.0).color(rgb(theme::current().danger_rgb()))),
                        CoverEdit::Set(path) => ui.label(RichText::new(path.rsplit('/').next().unwrap_or(path)).size(11.0).color(rgb(theme::current().accent_rgb()))),
                    };
                });
                if let Some(error) = &editor.error {
                    ui.colored_label(rgb(theme::current().danger_rgb()), error);
                }
                for failure in &editor.failures {
                    ui.colored_label(
                        rgb(theme::current().danger_rgb()),
                        format!("#{} {}: {}", failure.track_id, failure.code, failure.message),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() { apply = true; }
                    if ui.button("Cancel").clicked() { close = true; }
                });
            });
        editor.open = open;
        if close || !editor.open {
            self.editor = None;
            return;
        }
        if apply {
            self.apply_editor();
        }
    }

    fn apply_editor(&mut self) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        if !editor.dirty.iter().any(|value| *value) && matches!(editor.cover, CoverEdit::Keep) {
            editor.error = Some("No fields changed".into());
            self.editor = Some(editor);
            return;
        }
        let parse = |value: &str, dirty: bool| -> Result<Option<Option<i64>>, String> {
            if !dirty {
                return Ok(None);
            }
            if value.trim().is_empty() {
                return Ok(Some(None));
            }
            value
                .trim()
                .parse::<i64>()
                .map(|value| Some(Some(value)))
                .map_err(|_| "numbers only".to_string())
        };
        let (Ok(track_no), Ok(disc_no), Ok(year)) = (
            parse(&editor.track_no, editor.dirty[4]),
            parse(&editor.disc_no, editor.dirty[5]),
            parse(&editor.year, editor.dirty[6]),
        ) else {
            editor.error = Some("Track, disc and year must be numbers".into());
            self.editor = Some(editor);
            return;
        };
        let text = |value: &str, dirty: bool| {
            if dirty {
                Some(if value.trim().is_empty() {
                    None
                } else {
                    Some(value.trim().to_string())
                })
            } else {
                None
            }
        };
        let cover = match &editor.cover {
            CoverEdit::Keep => None,
            CoverEdit::Remove => Some(Cover {
                action: "remove".into(),
                path: None,
            }),
            CoverEdit::Set(path) => Some(Cover {
                action: "set".into(),
                path: Some(path.clone()),
            }),
        };
        let params = UpdateTagsParams {
            track_ids: editor.track_ids.clone(),
            fields: TagFields {
                title: text(&editor.title, editor.dirty[0]),
                artist: text(&editor.artist, editor.dirty[1]),
                album: text(&editor.album, editor.dirty[2]),
                album_artist: text(&editor.album_artist, editor.dirty[3]),
                track_no,
                disc_no,
                year,
                genre: text(&editor.genre, editor.dirty[7]),
            },
            cover,
        };
        let Some(client) = self.client.as_ref() else {
            return;
        };
        match client.call::<UpdateTagsResult>("library.update_tags", &params) {
            Ok(result) if result.failed.is_empty() => {
                self.status = format!("Updated {} track(s)", result.updated.len());
                self.selected.clear();
                self.library_dirty = true;
                self.refresh();
            }
            Ok(result) => {
                self.status = format!(
                    "{} updated, {} failed",
                    result.updated.len(),
                    result.failed.len()
                );
                editor.failures = result.failed;
                editor.error = Some("Some tracks failed; details below".into());
                self.editor = Some(editor);
                self.refresh();
            }
            Err(error) => {
                editor.error = Some(format!("Tag edit failed: {error}"));
                self.editor = Some(editor);
            }
        }
    }

    fn playlist_center(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selected_playlist else {
            ui.add_space(24.0);
            ui.label(
                RichText::new("Create or select a playlist")
                    .size(17.0)
                    .color(rgb(theme::current().muted_rgb())),
            );
            return;
        };
        let name = self
            .playlists
            .iter()
            .find(|playlist| playlist.id == id)
            .map(|playlist| playlist.name.clone())
            .unwrap_or_else(|| "Playlist".into());
        ui.add_space(12.0);
        let mut rename = false;
        let mut delete = false;
        let mut export = false;
        let mut add = false;
        let mut sort_album = false;
        let mut sort_artist = false;
        ui.horizontal(|ui| {
            ui.heading(&name);
            ui.label(
                RichText::new(format!("{} entries", self.playlist_entries.len()))
                    .size(13.0)
                    .color(rgb(theme::current().muted_rgb())),
            );
            if ui.button("Rename").clicked() {
                rename = true;
            }
            if ui.button("Delete").clicked() {
                delete = true;
            }
            if ui.button("Export M3U8").clicked() {
                export = true;
            }
            if ui.button("Add selected").clicked() {
                add = true;
            }
            if ui.button("Sort by album").clicked() {
                sort_album = true;
            }
            if ui.button("Sort by artist").clicked() {
                sort_artist = true;
            }
        });
        if rename {
            self.rename_playlist = Some((id, name));
        }
        if delete {
            self.confirm_delete = Some(id);
        }
        if export {
            self.export_selected_playlist();
        }
        if add {
            self.add_selected_to_playlist();
        }
        if sort_album {
            self.sort_playlist(true);
        }
        if sort_artist {
            self.sort_playlist(false);
        }
        ui.separator();
        let entries = &self.playlist_entries;
        let mut action = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, 46.0, entries.len(), |ui, row_range| {
                for index in row_range {
                    let entry = &entries[index];
                    let selected = self
                        .current
                        .as_ref()
                        .is_some_and(|current| current.id == entry.track.id);
                    ui.horizontal(|ui| {
                        if ui.small_button("↑").clicked() {
                            action = Some(RowAction::MovePlaylist(index, -1));
                        }
                        if ui.small_button("↓").clicked() {
                            action = Some(RowAction::MovePlaylist(index, 1));
                        }
                        if ui.small_button("Remove").clicked() {
                            action = Some(RowAction::RemovePlaylistEntry(entry.entry_id));
                        }
                        let response = ui.add(
                            egui::Button::new(
                                RichText::new(format!(
                                    "{}\n{} · {}",
                                    entry.track.title.as_deref().unwrap_or("Untitled"),
                                    entry.track.artist.as_deref().unwrap_or("Unknown artist"),
                                    entry.track.album.as_deref().unwrap_or("Unknown album")
                                ))
                                .size(14.0)
                                .color(rgb(theme::current().text_rgb())),
                            )
                            .fill(if selected {
                                selection_fill()
                            } else {
                                Color32::TRANSPARENT
                            })
                            .min_size(Vec2::new(ui.available_width(), 42.0)),
                        );
                        if response.clicked() {
                            action = Some(RowAction::Play(entry.track.id));
                        }
                    });
                }
            });
        match action {
            Some(RowAction::Play(track_id)) => self.play(track_id),
            Some(RowAction::RemovePlaylistEntry(entry)) => self.remove_playlist_entry(entry),
            Some(RowAction::MovePlaylist(index, delta)) => self.move_playlist_entry(index, delta),
            _ => {}
        }
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let art_size = 280.0;
                ui.vertical_centered(|ui| {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::splat(art_size), egui::Sense::hover());
                    let fallback = self
                        .palette
                        .first()
                        .copied()
                        .unwrap_or(rgb(theme::current().panel_rgb()));
                    ui.painter()
                        .rect_filled(rect, CornerRadius::same(12), fallback);
                    if let Some(texture) = &self.art {
                        ui.put(
                            rect,
                            egui::Image::new(texture).fit_to_exact_size(Vec2::splat(art_size)),
                        );
                    }
                });
                ui.add_space(14.0);
                ui.vertical_centered(|ui| {
                    if let Some(track) = &self.current {
                        ui.label(
                            RichText::new(track.title.as_deref().unwrap_or("Untitled"))
                                .size(21.0)
                                .strong(),
                        );
                        ui.label(
                            RichText::new(track.artist.as_deref().unwrap_or("Unknown artist"))
                                .size(14.0)
                                .color(Color32::from_rgb(170, 176, 188)),
                        );
                        ui.label(
                            RichText::new(track.album.as_deref().unwrap_or("Unknown album"))
                                .size(12.0)
                                .color(rgb(theme::current().muted_rgb())),
                        );
                    } else {
                        ui.label(RichText::new("Nothing playing").size(19.0).strong());
                        ui.label(
                            RichText::new("Choose a track from the library")
                                .size(13.0)
                                .color(Color32::from_rgb(140, 146, 156)),
                        );
                    }
                });
                ui.add_space(10.0);
                let duration = self.duration_ms.max(1);
                let mut position = if self.seeking {
                    self.seek_value
                } else {
                    self.position_ms
                };
                let slider = ui.add(
                    egui::Slider::new(&mut position, 0..=duration)
                        .show_value(false)
                        .clamping(egui::SliderClamping::Always),
                );
                if slider.dragged() {
                    self.seeking = true;
                    self.seek_grace = 2;
                    self.seek_value = position;
                    self.position_ms = position;
                }
                if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                    self.seeking = true;
                    self.seek_value = position;
                    self.seek_grace = 4;
                    self.position_ms = position;
                    if let Some(client) = self.client.as_ref() {
                        let _: Result<serde_json::Value, _> = client.call_value(
                            "player.seek",
                            serde_json::json!({ "position_ms": position }),
                        );
                    }
                }
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format_time(self.position_ms))
                            .size(11.0)
                            .color(rgb(theme::current().muted_rgb())),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format_time(self.duration_ms))
                                .size(11.0)
                                .color(rgb(theme::current().muted_rgb())),
                        );
                    });
                });
                ui.add_space(6.0);
                let mut theme_change = None;
                ui.horizontal(|ui| {
                    let total = 310.0;
                    ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
                    if ui
                        .add(
                            egui::Button::new(RichText::new("⏮").size(20.0))
                                .min_size(Vec2::new(44.0, 44.0)),
                        )
                        .clicked()
                    {
                        self.transport("player.previous");
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(if self.playing { "⏸" } else { "▶" }).size(23.0),
                            )
                            .min_size(Vec2::new(54.0, 54.0)),
                        )
                        .clicked()
                    {
                        self.transport(if self.playing {
                            "player.pause"
                        } else {
                            "player.play"
                        });
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("⏭").size(20.0))
                                .min_size(Vec2::new(44.0, 44.0)),
                        )
                        .clicked()
                    {
                        self.transport("player.next");
                    }
                    if ui
                        .selectable_label(self.shuffle, "🔀")
                        .on_hover_text("Shuffle playback order")
                        .clicked()
                    {
                        self.shuffle = !self.shuffle;
                        if let Some(client) = self.client.as_ref() {
                            let _: Result<serde_json::Value, _> = client.call(
                                "queue.set_shuffle",
                                &QueueSetShuffleParams {
                                    enabled: self.shuffle,
                                },
                            );
                        }
                    }
                    let current = self.theme_choice.clone();
                    let label = match current.as_str() {
                        "photocraft" => "PhotoCraft",
                        "ant" => "Ant",
                        "light" => "Light",
                        "dark" => "Dark",
                        "ant-light" => "Ant Light",
                        "sweet" => "Sweet",
                        _ => "Custom",
                    };
                    egui::ComboBox::from_id_salt("player-theme")
                        .selected_text(format!("Theme: {label}"))
                        .width(110.0)
                        .show_ui(ui, |ui| {
                            for choice in [
                                "photocraft",
                                "ant",
                                "light",
                                "dark",
                                "ant-light",
                                "sweet",
                                "custom",
                            ] {
                                if ui
                                    .selectable_label(
                                        self.theme_choice == choice,
                                        match choice {
                                            "photocraft" => "PhotoCraft",
                                            "ant" => "Ant",
                                            "light" => "Light",
                                            "dark" => "Dark",
                                            "ant-light" => "Ant Light",
                                            "sweet" => "Sweet",
                                            _ => "Custom",
                                        },
                                    )
                                    .clicked()
                                {
                                    theme_change = Some(choice.to_string());
                                }
                            }
                        });
                });
                if let Some(choice) = theme_change {
                    if sirius_audio_theme::set_theme(&choice) {
                        if choice != "custom" {
                            let _ = sirius_audio_theme::save_builtin(&choice);
                        }
                        self.theme_choice = choice;
                        self.configure_style(ui.ctx());
                    } else {
                        self.status = "Could not load theme".into();
                    }
                }
                let mut volume = self.volume;
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - 160.0) / 2.0).max(0.0));
                    if ui
                        .add_sized(
                            Vec2::new(160.0, 18.0),
                            egui::Slider::new(&mut volume, 0.0..=1.0).show_value(false),
                        )
                        .changed()
                    {
                        self.volume = volume;
                        if let Some(client) = self.client.as_ref() {
                            let _: Result<serde_json::Value, _> =
                                client.call("player.volume", &PlayerVolumeParams { volume });
                        }
                    }
                });
                ui.add_space(10.0);
                ui.separator();
                ui.label(
                    RichText::new("SPECTRUM")
                        .size(11.0)
                        .strong()
                        .color(rgb(theme::current().muted_rgb())),
                );
                let (rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 110.0),
                    egui::Sense::hover(),
                );
                self.paint_bands(ui, rect);
            });
    }

    fn paint_bands(&self, ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            CornerRadius::same(8),
            rgb(theme::current().base_rgb()),
        );
        if self.bands.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Play a track to see the spectrum",
                egui::FontId::proportional(10.0),
                rgb(theme::current().muted_dim_rgb()),
            );
            return;
        }
        let count = self.bands.len().max(1);
        let peak = self.bands.iter().copied().fold(0.0_f32, f32::max).max(0.02);
        let gap = 2.0;
        let width = (rect.width() - gap * (count as f32 + 1.0)) / count as f32;
        let accent = self
            .palette
            .get(1)
            .copied()
            .unwrap_or(rgb(theme::current().accent_rgb()));
        for (index, value) in self.bands.iter().enumerate() {
            let height = (rect.height() - 8.0) * (value / peak).clamp(0.0, 1.0).sqrt();
            let x = rect.left() + gap + index as f32 * (width + gap);
            let bar = egui::Rect::from_min_max(
                egui::pos2(x, rect.bottom() - 4.0 - height),
                egui::pos2(x + width, rect.bottom() - 4.0),
            );
            painter.rect_filled(bar, CornerRadius::same(2), accent);
        }
    }
}

impl eframe::App for Bellatrix {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.tray_show_pending.swap(false, Ordering::SeqCst) {
            self.hidden_for_tray = false;
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.hidden_for_tray {
            self.hidden_for_tray = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        ctx.set_zoom_factor(self.zoom);
        let time = ctx.input(|input| input.time);
        if time - self.window_size_check > 1.0 {
            self.window_size_check = time;
            let info = ctx.input(|input| input.viewport().clone());
            if !info.maximized.unwrap_or(false) && !info.minimized.unwrap_or(false) {
                if let Some(rect) = info.inner_rect {
                    let size = (rect.width() as i32, rect.height() as i32);
                    if size.0 >= 900 && size.1 >= 600 && size != self.last_window_size {
                        self.last_window_size = size;
                        save_window_size(size.0, size.1);
                    }
                }
            }
        }
        ctx.request_repaint_after(Duration::from_millis(50));
        self.ensure_texture(ctx);
        self.drain_events();
        self.tag_window(ctx);
        self.settings_window(ctx);
        self.playlist_windows(ctx);
        self.duplicates_window(ctx);
        self.reset_window(ctx);
        if let Some(error) = &self.error {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| ui.label(RichText::new(error).size(17.0)));
            });
            return;
        }
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Bellatrix").size(15.0).strong());
                ui.separator();
                ui.label(
                    RichText::new(if self.playing { "Playing" } else { "Stopped" })
                        .size(12.0)
                        .color(Color32::from_rgb(140, 146, 156)),
                );
                if let Some(track) = &self.current {
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{} — {}",
                            track.title.as_deref().unwrap_or("Untitled"),
                            track.artist.as_deref().unwrap_or("Unknown artist")
                        ))
                        .size(13.0)
                        .color(rgb(theme::current().text_rgb())),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut zoom = self.zoom;
                    egui::ComboBox::from_id_salt("ui-zoom")
                        .selected_text(format!("{}%", (zoom * 100.0).round() as i32))
                        .show_ui(ui, |ui| {
                            for value in [0.8, 0.9, 1.0, 1.1, 1.25, 1.5] {
                                if ui
                                    .selectable_value(
                                        &mut zoom,
                                        value,
                                        format!("{}%", (value * 100.0).round() as i32),
                                    )
                                    .clicked()
                                {
                                    self.zoom = zoom;
                                    ui.ctx().set_zoom_factor(zoom);
                                }
                            }
                        });
                    ui.label(
                        RichText::new("Size")
                            .size(12.0)
                            .color(rgb(theme::current().muted_rgb())),
                    );
                });
            });
        });
        egui::SidePanel::left("navigation")
            .resizable(true)
            .default_width(230.0)
            .show(ctx, |ui| self.left_panel(ui));
        egui::SidePanel::right("now-playing")
            .resizable(true)
            .default_width(360.0)
            .show(ctx, |ui| self.right_panel(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.center_panel(ui));
    }
}

fn acquire_instance(sender: std::sync::mpsc::Sender<sirius_audio_tray::Action>) {
    let path = if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        PathBuf::from(runtime).join("bellatrix.instance")
    } else {
        std::env::temp_dir().join("bellatrix.instance")
    };
    if let Ok(mut stream) = UnixStream::connect(&path) {
        let _ = stream.write_all(b"show");
        std::process::exit(0);
    }
    let _ = std::fs::remove_file(&path);
    if let Ok(listener) = UnixListener::bind(&path) {
        std::thread::spawn(move || {
            for _ in listener.incoming() {
                let _ = sender.send(sirius_audio_tray::Action::Show);
            }
        });
    }
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String, dirty: &mut bool, mixed: bool) {
    ui.label(
        RichText::new(label)
            .size(13.0)
            .color(rgb(theme::current().text_rgb())),
    );
    ui.horizontal(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(value)
                .hint_text(if mixed { "Mixed" } else { "" })
                .desired_width(260.0),
        );
        if response.changed() {
            *dirty = true;
        }
        if ui.small_button("Clear").clicked() {
            value.clear();
            *dirty = true;
        }
    });
    ui.end_row();
}

fn mixed_text(tracks: &[Track], get: &dyn Fn(&Track) -> Option<String>) -> (String, bool) {
    let values: Vec<Option<String>> = tracks.iter().map(get).collect();
    let mixed = values.iter().skip(1).any(|value| value != &values[0]);
    if mixed {
        (String::new(), true)
    } else {
        (
            values
                .first()
                .and_then(|value| value.clone())
                .unwrap_or_default(),
            false,
        )
    }
}

fn mixed_number(tracks: &[Track], get: &dyn Fn(&Track) -> Option<i64>) -> (String, bool) {
    let values: Vec<Option<i64>> = tracks.iter().map(get).collect();
    let mixed = values.iter().skip(1).any(|value| value != &values[0]);
    if mixed {
        (String::new(), true)
    } else {
        (
            values
                .first()
                .and_then(|value| *value)
                .map(|value| value.to_string())
                .unwrap_or_default(),
            false,
        )
    }
}

fn selection_fill() -> Color32 {
    rgb(theme::current().accent_light_rgb())
}

fn rgb(value: (u8, u8, u8)) -> Color32 {
    Color32::from_rgb(value.0, value.1, value.2)
}

fn parse_hex(value: &str) -> Option<Color32> {
    let value = value.strip_prefix('#')?;
    if value.len() != 6 {
        return None;
    }
    Some(Color32::from_rgb(
        u8::from_str_radix(&value[0..2], 16).ok()?,
        u8::from_str_radix(&value[2..4], 16).ok()?,
        u8::from_str_radix(&value[4..6], 16).ok()?,
    ))
}

fn format_time(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn window_config_path() -> PathBuf {
    if let Ok(config) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(config).join("sirius-audio/bellatrix-window.json");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config/sirius-audio/bellatrix-window.json");
    }
    PathBuf::from("bellatrix-window.json")
}

fn load_window_size() -> Option<(i32, i32)> {
    let content = std::fs::read_to_string(window_config_path()).ok()?;
    let value: serde_json::Value = serde_json::from_str(&content).ok()?;
    let width = value.get("width").and_then(serde_json::Value::as_i64)? as i32;
    let height = value.get("height").and_then(serde_json::Value::as_i64)? as i32;
    if width >= 900 && height >= 600 {
        Some((width, height))
    } else {
        None
    }
}

fn save_window_size(width: i32, height: i32) {
    let path = window_config_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let value = serde_json::json!({ "width": width, "height": height });
    let _ = std::fs::write(
        path,
        serde_json::to_string_pretty(&value).unwrap_or_default(),
    );
}

fn main() -> eframe::Result<()> {
    if std::env::args().any(|arg| arg == "--version") {
        println!("bellatrix {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let (width, height) = load_window_size().unwrap_or((1280, 820));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([width as f32, height as f32])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Bellatrix",
        options,
        Box::new(|cc| Ok(Box::new(Bellatrix::new(cc)))),
    )
}
