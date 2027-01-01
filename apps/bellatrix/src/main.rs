use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use glib::ControlFlow;
use gtk4 as gtk;
use gtk4::gdk;
use libadwaita as adw;
use adw::prelude::*;

use sirius_audio_client::Client;
use sirius_audio_protocol::library::{
    AddRootParams, ArtParams, ArtResult, CleanupParams, CleanupResult, Cover,
    DeleteTracksParams, DeleteTracksResult, DuplicatesResult, LibraryRootsResult, LikedParams,
    LikedResult, SetLikedParams, TagFields, UpdateTagsParams, UpdateTagsResult,
};
use sirius_audio_protocol::methods::{ScanParams, SearchParams, SearchResult, Track};
use sirius_audio_protocol::player::{
    PlayerCrossfadeParams, PlayerCrossfadeResult, PlayerDevicesParams, PlayerDevicesResult,
    PlayerPlayParams, PlayerSetDeviceParams, PlayerStateParams, PlayerStateResult,
    PlayerVolumeParams,
};
use sirius_audio_protocol::playlist::{
    PlaylistAddParams, PlaylistCreateParams, PlaylistCreateResult, PlaylistDeleteParams,
    PlaylistEntry, PlaylistExportParams, PlaylistExportResult, PlaylistGetParams,
    PlaylistGetResult, PlaylistListResult, PlaylistRemoveParams, PlaylistRenameParams,
    PlaylistReorderParams, PlaylistSummary,
};
use sirius_audio_protocol::queue::{
    QueueAddParams, QueueClearParams, QueueGetResult, QueueItem, QueueReorderParams,
    QueueReorderResult, QueueSetShuffleParams,
};
use sirius_audio_protocol::visualizer::{VisualizerSubscribeParams, VisualizerSubscribeResult};
use sirius_audio_protocol::{EmptyParams, Event};

mod browse;
use browse::{
    compare_tracks, filter_and_sort, range_ids, selected_visible, SearchField, SortKey,
};

const WINDOW_PERCENTAGES: [u32; 5] = [80, 90, 100, 110, 120];
const TABLE_ART_WIDTH: i32 = 40;
const TABLE_CHECKBOX_WIDTH: i32 = 24;
const TABLE_GENRE_CHARS: i32 = 15;
const TABLE_ARTIST_CHARS: i32 = 20;
const TABLE_ALBUM_CHARS: i32 = 24;
const TABLE_YEAR_CHARS: i32 = 8;
const TABLE_TIME_CHARS: i32 = 8;
const TABLE_LIKE_WIDTH: i32 = 28;

type MenuAction = (String, bool, Box<dyn Fn()>);

thread_local! {
    static CSS_PROVIDER: RefCell<Option<gtk::CssProvider>> =
        const { RefCell::new(None) };
    static THEME_OVERLAY_PROVIDER: RefCell<Option<gtk::CssProvider>> =
        const { RefCell::new(None) };
    static THEME_MATCHING_INSTALLED: Cell<bool> = const { Cell::new(false) };
}

struct BundledTheme {
    name: &'static str,
    light: Option<&'static str>,
    dark: &'static str,
}

const BUNDLED_THEMES: &[BundledTheme] = &[
    BundledTheme {
        name: "Sweet",
        light: Some(include_str!("../themes/libadwaita/Sweet/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar",
        light: Some(include_str!("../themes/libadwaita/Sweet-Ambar/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet-Ambar/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar-Blue",
        light: Some(include_str!("../themes/libadwaita/Sweet-Ambar-Blue/light.css")),
        dark: include_str!("../themes/libadwaita/Sweet-Ambar-Blue/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Ambar-Blue-Dark",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-Ambar-Blue-Dark/dark.css"),
    },
    BundledTheme {
        name: "Sweet-Dark",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-Dark/dark.css"),
    },
    BundledTheme {
        name: "Sweet-mars",
        light: None,
        dark: include_str!("../themes/libadwaita/Sweet-mars/dark.css"),
    },
    BundledTheme {
        name: "Space-dark",
        light: Some(include_str!("../themes/libadwaita/Space-dark/light.css")),
        dark: include_str!("../themes/libadwaita/Space-dark/dark.css"),
    },
];

fn theme_overlay_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        glib::user_data_dir().join("themes"),
        glib::home_dir().join(".themes"),
    ];
    dirs.extend(
        glib::system_data_dirs()
            .into_iter()
            .map(|directory| directory.join("themes")),
    );
    dirs
}

fn safe_theme_name(theme_name: &str) -> bool {
    !theme_name.is_empty()
        && theme_name != "."
        && theme_name != ".."
        && !theme_name.contains('/')
}

fn find_theme_directory_overlay_in(
    theme_dirs: &[PathBuf],
    theme_name: &str,
    dark: bool,
) -> Option<PathBuf> {
    if !safe_theme_name(theme_name) {
        return None;
    }
    let preferred = if dark { "dark.css" } else { "light.css" };
    let fallback = if dark { "light.css" } else { "dark.css" };
    for theme_root in theme_dirs {
        let overlay_dir = theme_root.join(theme_name).join("libadwaita");
        for filename in [preferred, fallback] {
            let path = overlay_dir.join(filename);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

fn bundled_theme(theme_name: &str, dark: bool) -> Option<&'static str> {
    let theme = BUNDLED_THEMES
        .iter()
        .find(|theme| theme.name == theme_name)?;
    if dark {
        Some(theme.dark)
    } else if let Some(light) = theme.light {
        Some(light)
    } else {
        Some(theme.dark)
    }
}

fn system_theme_overlay(theme_name: &str, dark: bool) -> Option<String> {
    if let Some(path) =
        find_theme_directory_overlay_in(&theme_overlay_dirs(), theme_name, dark)
    {
        if let Ok(css) = std::fs::read_to_string(path) {
            return Some(css);
        }
    }
    bundled_theme(theme_name, dark).map(str::to_string)
}

fn update_system_theme_overlay(settings: &gtk::gio::Settings) {
    let theme_name = settings.string("gtk-theme");
    let css = system_theme_overlay(&theme_name, adw::StyleManager::default().is_dark());
    let Some(display) = gtk::gdk::Display::default() else { return };
    THEME_OVERLAY_PROVIDER.with(|slot| {
        if let Some(previous) = slot.borrow_mut().take() {
            gtk::style_context_remove_provider_for_display(&display, &previous);
        }
        if let Some(css) = css {
            let provider = gtk::CssProvider::new();
            provider.load_from_string(&css);
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            *slot.borrow_mut() = Some(provider);
        }
    });
}

fn install_system_theme_matching() {
    if THEME_MATCHING_INSTALLED.with(|installed| installed.replace(true)) {
        return;
    }
    let settings = gtk::gio::Settings::new("org.gnome.desktop.interface");
    update_system_theme_overlay(&settings);
    let settings_theme = settings.clone();
    settings.connect_changed(Some("gtk-theme"), move |_, _| {
        update_system_theme_overlay(&settings_theme);
    });
    let settings_scheme = settings.clone();
    adw::StyleManager::default().connect_dark_notify(move |_| {
        update_system_theme_overlay(&settings_scheme);
    });
}

fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("flat");
    button.set_tooltip_text(Some(tooltip));
    button
}

fn icon_label_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::new();
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&gtk::Image::from_icon_name(icon));
    let label = gtk::Label::new(Some(label));
    label.set_xalign(0.0);
    content.append(&label);
    button.set_child(Some(&content));
    button
}

fn show_about(parent: &impl IsA<gtk::Window>, app_name: &str, app_icon: &str, comments: &str) {
    let about = adw::AboutWindow::builder()
        .application_name(app_name)
        .application_icon(app_icon)
        .version(env!("CARGO_PKG_VERSION"))
        .comments(comments)
        .website("https://github.com/jonathonp3/sirius-os-audio")
        .license_type(gtk::License::MitX11)
        .build();
    about.set_transient_for(Some(parent));
    about.set_modal(true);
    about.present();
}

fn dialog_window(
    parent: &impl IsA<gtk::Window>,
    title: &str,
    width: i32,
    height: i32,
    modal: bool,
) -> (adw::Window, gtk::Box) {
    let window = adw::Window::builder()
        .title(title)
        .transient_for(parent)
        .modal(modal)
        .default_width(width)
        .default_height(height)
        .build();
    window.set_destroy_with_parent(true);
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(title, "")));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&content));
    window.set_content(Some(&toolbar));
    (window, content)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Library,
    Queue,
    Playlist,
}

enum CoverEdit {
    Keep,
    Remove,
    Set(String),
}

#[derive(Clone)]
struct TrackClipboard {
    track_ids: Vec<i64>,
    cut: bool,
    source_playlist: Option<i64>,
    source_entry_ids: Vec<i64>,
}

struct State {
    client: Client,
    library: Vec<Track>,
    visible: Vec<Track>,
    view: View,
    playlists: Vec<PlaylistSummary>,
    queue: Vec<QueueItem>,
    current: Option<Track>,
    playing: bool,
    duration_ms: i64,
    position_ms: i64,
    volume: f64,
    selected: HashSet<i64>,
    selection_anchor: Option<i64>,
    selection_focus: Option<i64>,
    selection_order: Vec<i64>,
    selection_target: Option<i64>,
    suppress_target: bool,
    selected_playlist: Option<i64>,
    playlist_selected: HashSet<i64>,
    playlist_selection_anchor: Option<i64>,
    playlist_selection_focus: Option<i64>,
    playlist_selection_order: Vec<i64>,
    show_checkboxes: bool,
    playlist_name: String,
    playlist_entries: Vec<PlaylistEntry>,
    search: String,
    search_field: SearchField,
    sort: SortKey,
    sort_ascending: bool,
    playlist_sort: Option<(SortKey, bool)>,
    queue_sort: Option<(SortKey, bool)>,
    liked: HashSet<i64>,
    liked_only: bool,
    seeking: bool,
    seek_grace: u8,
    art_id: Option<String>,
    art_cache: HashMap<String, Option<PathBuf>>,
    device: String,
    shuffle: bool,
    clipboard: Option<TrackClipboard>,
}

struct Ui {
    window: adw::ApplicationWindow,
    stack: gtk::Stack,
    nav_library: gtk::Button,
    nav_queue: gtk::Button,
    checkbox_toggle: gtk::ToggleButton,
    sidebar_playlists: gtk::ListBox,
    new_playlist_entry: gtk::Entry,
    search_entry: gtk::SearchEntry,
    field_drop: gtk::DropDown,
    result_label: gtk::Label,
    selection_label: gtk::Label,
    playlist_drop: gtk::DropDown,
    add_selected: gtk::Button,
    library_list: gtk::ListBox,
    library_rows: RefCell<Vec<(gtk::ListBoxRow, i64)>>,
    library_table_header: gtk::Box,
    playlist_title: gtk::Label,
    playlist_count: gtk::Label,
    playlist_entries_list: gtk::ListBox,
    playlist_rows: RefCell<Vec<(gtk::ListBoxRow, i64)>>,
    playlist_table_header: gtk::Box,
    suppress_checks: RefCell<bool>,
    queue_list: gtk::ListBox,
    queue_count: gtk::Label,
    queue_table_header: gtk::Box,
    art: gtk::Picture,
    title: gtk::Label,
    artist: gtk::Label,
    album: gtk::Label,
    play_button: gtk::Button,
    progress: gtk::Scale,
    elapsed: gtk::Label,
    remaining: gtk::Label,
    volume: gtk::Scale,
    shuffle_button: gtk::ToggleButton,
    visualizer: gtk::DrawingArea,
    visualizer_bands: Rc<RefCell<Vec<f32>>>,
    status: gtk::Label,
}

fn main() -> glib::ExitCode {
    if std::env::args().any(|arg| arg == "--version") {
        println!("bellatrix {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    let app = adw::Application::builder()
        .application_id("org.siriusos.Bellatrix")
        .build();
    app.connect_activate(activate);
    app.run()
}

fn activate(app: &adw::Application) {
    if let Some(window) = app
        .windows()
        .into_iter()
        .find(|window| window.title().is_some_and(|title| title.as_str() == "Bellatrix"))
    {
        window.present();
        return;
    }
    build_ui(app);
}

fn build_ui(app: &adw::Application) {
    let client = match Client::connect_default() {
        Ok(client) => client,
        Err(error) => {
            show_error(&format!(
                "Cannot connect to the Sirius Audio daemon.\n\n{error}"
            ));
            return;
        }
    };
    let library = load_library(&client).unwrap_or_default();
    let liked = load_liked(&client).unwrap_or_default();
    let mut initial = State {
        client: client.clone(),
        library,
        visible: Vec::new(),
        view: View::Library,
        playlists: Vec::new(),
        queue: Vec::new(),
        current: None,
        playing: false,
        duration_ms: 0,
        position_ms: 0,
        volume: 0.8,
        selected: HashSet::new(),
        selection_anchor: None,
        selection_focus: None,
        selection_order: Vec::new(),
        selection_target: None,
        suppress_target: false,
        selected_playlist: None,
        playlist_selected: HashSet::new(),
        playlist_selection_anchor: None,
        playlist_selection_focus: None,
        playlist_selection_order: Vec::new(),
        show_checkboxes: false,
        playlist_name: String::new(),
        playlist_entries: Vec::new(),
        search: String::new(),
        search_field: SearchField::All,
        sort: SortKey::Album,
        sort_ascending: true,
        playlist_sort: None,
        queue_sort: None,
        liked,
        liked_only: false,
        seeking: false,
        seek_grace: 0,
        art_id: None,
        art_cache: HashMap::new(),
        device: String::new(),
        shuffle: false,
        clipboard: None,
    };
    recompute_visible(&mut initial);
    let state = Rc::new(RefCell::new(initial));

    install_system_theme_matching();
    install_css();
    apply_theme_color_scheme();
    let (window_width, window_height) = load_window_size()
        .or_else(|| window_size_for_percent(100))
        .unwrap_or((1280, 820));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Bellatrix")
        .default_width(window_width)
        .default_height(window_height)
        .build();
    window.set_size_request(1060, 680);

    let (tray_sender, tray_receiver) = std::sync::mpsc::channel();
    let tray_ready =
        sirius_audio_tray::spawn("sirius-audio-bellatrix", "Bellatrix", "org.siriusos.Bellatrix", tray_sender);
    if tray_ready {
        let hide_window = window.clone();
        window.connect_close_request(move |_| {
            hide_window.set_visible(false);
            glib::Propagation::Stop
        });
    }
    let tray_window = window.clone();
    let tray_client = client.clone();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        while let Ok(action) = tray_receiver.try_recv() {
            match action {
                sirius_audio_tray::Action::Show => tray_window.present(),
                sirius_audio_tray::Action::Hide => tray_window.set_visible(false),
                sirius_audio_tray::Action::Quit => {
                    let _: Result<serde_json::Value, _> =
                        tray_client.call_value("system.shutdown", serde_json::json!({}));
                    std::process::exit(0);
                }
            }
        }
        ControlFlow::Continue
    });

    let header = adw::HeaderBar::new();
    let title = adw::WindowTitle::new("Bellatrix", "Sirius Audio library");
    header.set_title_widget(Some(&title));
    let refresh_button = icon_button("view-refresh-symbolic", "Refresh library");
    header.pack_end(&refresh_button);

    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 8);
    sidebar.add_css_class("sidebar");
    sidebar.set_size_request(250, -1);
    let nav_library = icon_label_button("folder-music-symbolic", "Library");
    nav_library.add_css_class("nav-button");
    let nav_queue = icon_label_button("view-list-symbolic", "Queue");
    nav_queue.add_css_class("nav-button");
    sidebar.append(&nav_library);
    sidebar.append(&nav_queue);
    let checkbox_toggle = gtk::ToggleButton::builder()
        .icon_name("checkbox-symbolic")
        .tooltip_text("Show checkboxes")
        .build();
    checkbox_toggle.add_css_class("flat");
    sidebar.append(&checkbox_toggle);

    let playlists_heading = gtk::Label::new(Some("Playlists"));
    playlists_heading.set_xalign(0.0);
    playlists_heading.add_css_class("section-title");
    sidebar.append(&playlists_heading);
    let new_playlist_entry = gtk::Entry::new();
    new_playlist_entry.set_placeholder_text(Some("New playlist"));
    let create_playlist_button = icon_button("list-add-symbolic", "Create playlist");
    let new_playlist_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    new_playlist_row.append(&new_playlist_entry);
    new_playlist_row.append(&create_playlist_button);
    sidebar.append(&new_playlist_row);
    let sidebar_playlists = gtk::ListBox::new();
    sidebar_playlists.set_selection_mode(gtk::SelectionMode::None);
    sidebar_playlists.add_css_class("playlist-list");
    let playlist_scroll = gtk::ScrolledWindow::new();
    playlist_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    playlist_scroll.set_vexpand(true);
    playlist_scroll.set_child(Some(&sidebar_playlists));
    sidebar.append(&playlist_scroll);
    let add_folder_button = icon_button("folder-new-symbolic", "Add music folder");
    let rescan_button = icon_button("view-refresh-symbolic", "Rescan library");
    let duplicates_button = icon_button("edit-find-symbolic", "Find duplicate tracks");
    let settings_button = icon_button("emblem-system-symbolic", "Settings");
    let sidebar_actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    sidebar_actions.append(&add_folder_button);
    sidebar_actions.append(&rescan_button);
    sidebar_actions.append(&duplicates_button);
    sidebar_actions.append(&settings_button);
    sidebar.append(&sidebar_actions);
    let spectrum_heading = gtk::Label::new(Some("Spectrum"));
    spectrum_heading.set_xalign(0.0);
    spectrum_heading.add_css_class("section-title");
    sidebar.append(&spectrum_heading);
    let visualizer = gtk::DrawingArea::new();
    visualizer.set_content_height(64);
    visualizer.set_hexpand(true);
    visualizer.add_css_class("visualizer");
    let visualizer_bands = Rc::new(RefCell::new(Vec::<f32>::new()));
    {
        let bands = visualizer_bands.clone();
        visualizer.set_draw_func(move |area, cr, width, height| {
            let bands = bands.borrow();
            if bands.is_empty() {
                return;
            }
            let accent = area.color();
            cr.set_source_rgba(
                accent.red() as f64,
                accent.green() as f64,
                accent.blue() as f64,
                0.95,
            );
            let count = bands.len();
            let heights = visualizer_heights(&bands, height as f64);
            let gap = 2.0;
            let bar_width =
                ((width as f64 - gap * (count.saturating_sub(1)) as f64) / count as f64).max(1.0);
            for (index, bar_height) in heights.iter().enumerate() {
                cr.rectangle(
                    index as f64 * (bar_width + gap),
                    height as f64 - 2.0 - *bar_height,
                    bar_width,
                    *bar_height,
                );
            }
            let _ = cr.fill();
        });
    }
    sidebar.append(&visualizer);
    let status = gtk::Label::new(Some("Connected to Sirius Audio"));
    status.set_xalign(0.0);
    status.set_wrap(true);
    status.add_css_class("status");
    sidebar.append(&status);

    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let library_page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    library_page.add_css_class("library-page");
    let search_entry = gtk::SearchEntry::new();
    search_entry.set_placeholder_text(Some("Search title, artist, album, year, genre"));
    search_entry.set_hexpand(true);
    let field_drop = gtk::DropDown::from_strings(&SearchField::LABELS);
    field_drop.set_tooltip_text(Some("Search field"));
    let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    search_row.append(&search_entry);
    search_row.append(&field_drop);
    library_page.append(&search_row);

    let result_label = gtk::Label::new(None);
    result_label.set_xalign(0.0);
    result_label.add_css_class("dim");
    let selection_label = gtk::Label::new(Some("0 selected of 0 visible"));
    selection_label.set_xalign(0.0);
    selection_label.set_hexpand(true);
    selection_label.add_css_class("dim");
    let play_all = icon_button("media-playback-start-symbolic", "Play all visible tracks");
    let select_all = icon_button("edit-select-all-symbolic", "Select visible tracks");
    let clear_selection = icon_button("edit-clear-all-symbolic", "Clear selection");
    let edit_tags = icon_button("document-edit-symbolic", "Edit tags");
    let selection_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    selection_row.append(&result_label);
    selection_row.append(&selection_label);
    selection_row.append(&play_all);
    selection_row.append(&select_all);
    selection_row.append(&clear_selection);
    selection_row.append(&edit_tags);
    library_page.append(&selection_row);

    let playlist_drop = gtk::DropDown::from_strings(&["No playlists"]);
    playlist_drop.set_tooltip_text(Some("Playlist to add selected tracks to"));
    playlist_drop.set_sensitive(false);
    let add_selected = gtk::Button::with_label("Add selected");
    add_selected.set_sensitive(false);
    let add_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let add_label = gtk::Label::new(Some("Add selected to"));
    add_label.add_css_class("dim");
    add_row.append(&add_label);
    add_row.append(&playlist_drop);
    add_row.append(&add_selected);
    library_page.append(&add_row);

    let library_table_header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    library_table_header.add_css_class("column-header");
    library_page.append(&library_table_header);
    let library_list = gtk::ListBox::new();
    library_list.set_selection_mode(gtk::SelectionMode::None);
    library_list.set_focusable(true);
    library_list.add_css_class("track-list");
    let library_scroll = gtk::ScrolledWindow::new();
    library_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    library_scroll.set_vexpand(true);
    library_scroll.set_child(Some(&library_list));
    library_page.append(&library_scroll);
    stack.add_named(&library_page, Some("library"));

    let playlist_page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    playlist_page.add_css_class("library-page");
    let playlist_title = gtk::Label::new(Some("No playlist selected"));
    playlist_title.set_xalign(0.0);
    playlist_title.add_css_class("page-title");
    let playlist_count = gtk::Label::new(None);
    playlist_count.set_xalign(0.0);
    playlist_count.add_css_class("dim");
    let play_playlist = icon_button("media-playback-start-symbolic", "Play all");
    let export_playlist = icon_button("document-send-symbolic", "Export playlist as M3U8");
    let rename_playlist = icon_button("document-edit-symbolic", "Rename playlist");
    let delete_playlist = icon_button("user-trash-symbolic", "Delete playlist");
    let select_all_playlist = icon_button("edit-select-all-symbolic", "Select all");
    let clear_selection_playlist = icon_button("edit-clear-all-symbolic", "Clear selection");
    delete_playlist.add_css_class("destructive-action");
    let playlist_actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    playlist_actions.append(&play_playlist);
    playlist_actions.append(&export_playlist);
    playlist_actions.append(&rename_playlist);
    playlist_actions.append(&delete_playlist);
    playlist_actions.append(&select_all_playlist);
    playlist_actions.append(&clear_selection_playlist);
    playlist_page.append(&playlist_title);
    playlist_page.append(&playlist_count);
    playlist_page.append(&playlist_actions);
    let playlist_table_header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    playlist_table_header.add_css_class("column-header");
    playlist_page.append(&playlist_table_header);
    let playlist_entries_list = gtk::ListBox::new();
    playlist_entries_list.set_selection_mode(gtk::SelectionMode::None);
    playlist_entries_list.add_css_class("track-list");
    let playlist_scroll = gtk::ScrolledWindow::new();
    playlist_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    playlist_scroll.set_vexpand(true);
    playlist_scroll.set_child(Some(&playlist_entries_list));
    playlist_page.append(&playlist_scroll);
    stack.add_named(&playlist_page, Some("playlist"));

    let queue_page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    queue_page.add_css_class("library-page");
    let queue_heading = gtk::Label::new(Some("Queue"));
    queue_heading.set_xalign(0.0);
    queue_heading.add_css_class("page-title");
    let queue_count = gtk::Label::new(None);
    queue_count.set_xalign(0.0);
    queue_count.add_css_class("dim");
    let clear_queue = icon_button("edit-clear-all-symbolic", "Clear queue");
    let queue_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    queue_header.append(&queue_heading);
    queue_header.append(&queue_count);
    queue_header.append(&clear_queue);
    queue_page.append(&queue_header);
    let queue_table_header = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    queue_table_header.add_css_class("column-header");
    queue_page.append(&queue_table_header);
    let queue_list = gtk::ListBox::new();
    queue_list.set_selection_mode(gtk::SelectionMode::None);
    queue_list.add_css_class("track-list");
    let queue_scroll = gtk::ScrolledWindow::new();
    queue_scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    queue_scroll.set_vexpand(true);
    queue_scroll.set_child(Some(&queue_list));
    queue_page.append(&queue_scroll);
    stack.add_named(&queue_page, Some("queue"));

    let art = gtk::Picture::new();
    art.set_size_request(80, 80);
    art.set_content_fit(gtk::ContentFit::Cover);
    art.set_can_shrink(true);
    art.add_css_class("album-art");
    let title = gtk::Label::new(Some("Nothing playing"));
    title.set_xalign(0.0);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.add_css_class("now-title");
    let artist = gtk::Label::new(Some("Choose a track from the library"));
    artist.set_xalign(0.0);
    artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
    artist.add_css_class("now-subtitle");
    let album = gtk::Label::new(None);
    album.set_xalign(0.0);
    album.set_ellipsize(gtk::pango::EllipsizeMode::End);
    album.add_css_class("now-album");
    let info = gtk::Box::new(gtk::Orientation::Vertical, 1);
    info.set_size_request(220, -1);
    info.append(&title);
    info.append(&artist);
    info.append(&album);

    let previous = gtk::Button::from_icon_name("media-skip-backward-symbolic");
    let play_button = gtk::Button::from_icon_name("media-playback-start-symbolic");
    play_button.set_valign(gtk::Align::Center);
    play_button.add_css_class("play-button");
    let next = gtk::Button::from_icon_name("media-skip-forward-symbolic");
    let shuffle_button = gtk::ToggleButton::builder()
        .icon_name("media-playlist-shuffle-symbolic")
        .tooltip_text("Shuffle playback")
        .build();
    let transport = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    transport.append(&previous);
    transport.append(&play_button);
    transport.append(&next);
    transport.append(&shuffle_button);
    previous.add_css_class("transport");
    next.add_css_class("transport");
    shuffle_button.add_css_class("transport");

    let progress = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    progress.set_draw_value(false);
    progress.set_hexpand(true);
    progress.set_sensitive(false);
    let elapsed = gtk::Label::new(Some("0:00"));
    elapsed.add_css_class("time");
    let remaining = gtk::Label::new(Some("0:00"));
    remaining.add_css_class("time");
    let progress_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    progress_row.set_hexpand(true);
    progress_row.append(&elapsed);
    progress_row.append(&progress);
    progress_row.append(&remaining);
    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
    volume.set_draw_value(false);
    volume.set_size_request(130, -1);
    volume.set_value(0.8);
    let volume_icon = gtk::Image::from_icon_name("audio-volume-medium-symbolic");
    let volume_row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    volume_row.append(&volume_icon);
    volume_row.append(&volume);

    let player_bar = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    player_bar.add_css_class("player-bar");
    player_bar.append(&art);
    player_bar.append(&info);
    player_bar.append(&transport);
    player_bar.append(&progress_row);
    player_bar.append(&volume_row);

    let main_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    main_row.set_hexpand(true);
    main_row.set_vexpand(true);
    main_row.append(&sidebar);
    main_row.append(&stack);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.append(&main_row);
    root.append(&player_bar);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&root));
    window.set_content(Some(&toolbar));

    let ui = Rc::new(Ui {
        window: window.clone(),
        stack,
        nav_library,
        nav_queue,
        checkbox_toggle,
        sidebar_playlists,
        new_playlist_entry,
        search_entry,
        field_drop,
        result_label,
        selection_label,
        playlist_drop,
        add_selected,
        library_list,
        library_rows: RefCell::new(Vec::new()),
        library_table_header,
        playlist_rows: RefCell::new(Vec::new()),
        playlist_table_header,
        suppress_checks: RefCell::new(false),
        playlist_title,
        playlist_count,
        playlist_entries_list,
        queue_list,
        queue_count,
        queue_table_header,
        art,
        title,
        artist,
        album,
        play_button: play_button.clone(),
        progress,
        elapsed,
        remaining,
        volume,
        shuffle_button: shuffle_button.clone(),
        visualizer,
        visualizer_bands,
        status,
    });

    wire_navigation(&ui, &state);
    wire_library(
        &ui,
        &state,
        &play_all,
        &select_all,
        &clear_selection,
        &edit_tags,
    );
    wire_checkbox_toggle(&ui, &state);
    wire_playlists(
        &ui,
        &state,
        &play_playlist,
        &export_playlist,
        &rename_playlist,
        &delete_playlist,
        &select_all_playlist,
        &clear_selection_playlist,
    );
    wire_queue(&ui, &state, &clear_queue);
    wire_player(&ui, &state, &previous, &next, &play_button, &shuffle_button);
    wire_sidebar(
        &ui,
        &state,
        &window,
        &refresh_button,
        &add_folder_button,
        &rescan_button,
        &create_playlist_button,
        &duplicates_button,
        &settings_button,
    );
    wire_events(
        &ui,
        &state,
        state.borrow().client.subscribe(),
    );

    refresh_playlists(&ui, &state);
    refresh_queue(&ui, &state);
    refresh_player(&ui, &state);
    render_library(&ui, &state);
    choose_view(&ui, &state, View::Library);
    let _ = state.borrow().client.call::<VisualizerSubscribeResult>(
        "visualizer.subscribe",
        &VisualizerSubscribeParams { bands: Some(48) },
    );
    window.present();
}

fn visualizer_heights(bands: &[f32], height: f64) -> Vec<f64> {
    let peak = bands
        .iter()
        .copied()
        .fold(0.0_f32, f32::max)
        .max(0.02) as f64;
    bands
        .iter()
        .map(|band| {
            let level = ((*band as f64) / peak).clamp(0.0, 1.0).sqrt();
            ((height - 4.0) * level).max(1.0)
        })
        .collect()
}

fn apply_theme_color_scheme() {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::Default);
}

fn install_css() {
    let css = r#"
    window, .background { background-color: @window_bg_color; color: @window_fg_color; }
    headerbar { background-color: @headerbar_bg_color; color: @headerbar_fg_color; border-bottom: 1px solid alpha(@window_fg_color, 0.15); box-shadow: none; }
    .sidebar { background-color: @sidebar_bg_color; color: @sidebar_fg_color; border-right: 1px solid alpha(@window_fg_color, 0.15); padding: 14px; }
    .library-page { padding: 18px; background-color: @view_bg_color; }
    .page-title { font-size: 22px; font-weight: 800; color: @window_fg_color; }
    .section-title { font-size: 11px; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; color: alpha(@window_fg_color, 0.65); }
    .dim { font-size: 11px; color: alpha(@window_fg_color, 0.65); }
    .status { font-size: 11px; color: alpha(@window_fg_color, 0.55); padding-top: 4px; }
    .nav-button { background: transparent; border: none; box-shadow: none; padding: 8px 10px; }
    .nav-button.active { background-color: alpha(@accent_bg_color, 0.24); }
    .playlist-list, .track-list { background: transparent; }
    .playlist-row { padding: 6px 8px; border-radius: 7px; }
    .playlist-button { padding: 0; background: transparent; }
    .playlist-row:hover, .track-row:hover { background-color: alpha(@accent_bg_color, 0.08); }
    .playlist-row.selected, .track-row.selected { background-color: alpha(@accent_bg_color, 0.25); }
    .track-row { padding: 7px 10px; border-radius: 8px; }
    .column-header { padding: 0 10px 4px 10px; color: alpha(@window_fg_color, 0.75); font-size: 11pt; font-weight: 600; }
    .column-header-button { background: transparent; border: none; box-shadow: none; padding: 0; min-height: 24px; }
    .column-header-button:hover { background-color: alpha(@accent_bg_color, 0.08); border-radius: 4px; }
    .column-header-label { font-size: 11pt; font-weight: 600; color: alpha(@window_fg_color, 0.75); }
    .column-header-button.sort-active .column-header-label { color: @accent_color; }
    .row-title { font-weight: 400; font-size: 11pt; color: @window_fg_color; }
    .row-meta { font-size: 11pt; color: @window_fg_color; }
    .row-time { font-size: 11pt; color: @window_fg_color; font-feature-settings: "tnum"; }
    .like-button { min-width: 24px; min-height: 24px; padding: 0; color: alpha(@window_fg_color, 0.45); }
    .like-button.liked { color: @accent_color; }
    .album-art { border-radius: 9px; background-color: @card_bg_color; }
    .row-art { border-radius: 5px; background-color: @card_bg_color; }
    .visualizer { background-color: @card_bg_color; color: @accent_bg_color; border-radius: 8px; }
    .player-bar { background-color: @headerbar_bg_color; border-top: 1px solid alpha(@window_fg_color, 0.15); padding: 2px 16px; }
    .now-title { font-weight: 700; font-size: 15px; color: @window_fg_color; }
    .now-subtitle { font-size: 12px; color: alpha(@window_fg_color, 0.7); }
    .now-album { font-size: 11px; color: alpha(@window_fg_color, 0.55); }
    .time { font-size: 11px; color: alpha(@window_fg_color, 0.7); font-feature-settings: "tnum"; }
    .transport { background: transparent; border: none; box-shadow: none; min-width: 38px; min-height: 38px; }
    .play-button { min-width: 46px; min-height: 46px; border-radius: 23px; background-color: @accent_bg_color; color: @accent_fg_color; }
    popover.sirius-menu { background: transparent; }
    popover.sirius-menu > contents { background-color: @popover_bg_color; color: @popover_fg_color; border: 1px solid alpha(@window_fg_color, 0.15); border-radius: 10px; box-shadow: 0 6px 20px alpha(#000000, 0.35); padding: 6px; }
    .context-menu { background-color: @popover_bg_color; color: @popover_fg_color; border-radius: 8px; padding: 0; }
    .context-menu button { color: @popover_fg_color; padding: 7px 10px; border-radius: 6px; }
    .context-menu button:hover { background-color: alpha(@accent_bg_color, 0.18); }
    .context-menu button:disabled { color: alpha(@window_fg_color, 0.45); }
    .context-menu separator { background-color: alpha(@window_fg_color, 0.15); margin: 5px 4px; }
    .picker-button { color: @window_fg_color; padding: 10px 12px; border-radius: 8px; }
    .picker-button:hover { background-color: alpha(@accent_bg_color, 0.18); }
    "#;
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css);
    if let Some(display) = gdk::Display::default() {
        CSS_PROVIDER.with(|slot| {
            if let Some(previous) = slot.borrow_mut().take() {
                gtk::style_context_remove_provider_for_display(&display, &previous);
            }
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
            );
            *slot.borrow_mut() = Some(provider);
        });
    }
}

fn bellatrix_window_config_path() -> PathBuf {
    if let Ok(config) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(config)
            .join("sirius-audio")
            .join("bellatrix-window.json");
    }
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
        .join(".config")
        .join("sirius-audio")
        .join("bellatrix-window.json")
}

fn load_window_config() -> Option<serde_json::Value> {
    std::fs::read_to_string(bellatrix_window_config_path())
        .ok()
        .and_then(|content| serde_json::from_str(&content).ok())
}

fn save_window_percent(percent: u32) {
    let path = bellatrix_window_config_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let value = serde_json::json!({ "size_percent": percent, "window_scale": 2 });
    let _ = std::fs::write(path, serde_json::to_string_pretty(&value).unwrap_or_default());
}

fn load_window_percent() -> Option<u32> {
    let config = load_window_config()?;
    let value = config
        .get("size_percent")
        .and_then(serde_json::Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())?;
    let scaled = config
        .get("window_scale")
        .and_then(serde_json::Value::as_u64)
        == Some(2);
    if !scaled {
        let target = f64::from(value) * 5.0 / 3.0;
        return WINDOW_PERCENTAGES
            .iter()
            .copied()
            .min_by_key(|percent| ((f64::from(*percent) - target).abs() * 1000.0) as i64);
    }
    WINDOW_PERCENTAGES
        .iter()
        .copied()
        .min_by_key(|percent| ((f64::from(*percent) - f64::from(value)).abs() * 1000.0) as i64)
}

fn screen_size() -> Option<(i32, i32)> {
    let display = gdk::Display::default()?;
    let monitors = display.monitors();
    let monitor = monitors.item(0)?.downcast::<gdk::Monitor>().ok()?;
    let geometry = monitor.geometry();
    (geometry.width() > 0 && geometry.height() > 0)
        .then_some((geometry.width(), geometry.height()))
}

fn window_size_for_percent(percent: u32) -> Option<(i32, i32)> {
    let (screen_width, screen_height) = screen_size()?;
    let width = (f64::from(screen_width) * f64::from(percent) * 0.006).round() as i32;
    let height = (f64::from(screen_height) * f64::from(percent) * 0.006).round() as i32;
    Some((width.max(1060), height.max(680)))
}

fn nearest_window_percent(width: i32, height: i32) -> Option<u32> {
    let (screen_width, screen_height) = screen_size()?;
    if width <= 0 || height <= 0 || screen_width <= 0 || screen_height <= 0 {
        return None;
    }
    let target = (((f64::from(width) / f64::from(screen_width))
        + (f64::from(height) / f64::from(screen_height)))
        * 50.0)
        / 0.6;
    WINDOW_PERCENTAGES
        .iter()
        .copied()
        .min_by_key(|percent| ((f64::from(*percent) - target).abs() * 1000.0) as i64)
}

fn load_window_size() -> Option<(i32, i32)> {
    load_window_percent().and_then(window_size_for_percent)
}

fn row_checkbox(row: &gtk::ListBoxRow) -> Option<gtk::CheckButton> {
    let line = row.child()?.downcast::<gtk::Box>().ok()?;
    line.first_child()?.downcast::<gtk::CheckButton>().ok()
}

fn prepend_row_checkbox(row: &gtk::ListBoxRow, checkbox: &gtk::CheckButton) {
    if let Some(line) = row.child().and_then(|child| child.downcast::<gtk::Box>().ok()) {
        line.prepend(checkbox);
    }
}

fn wire_checkbox_toggle(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let u = ui.clone();
    let s = state.clone();
    ui.checkbox_toggle.connect_toggled(move |button| {
        let show = button.is_active();
        button.set_tooltip_text(Some(if show {
            "Hide checkboxes"
        } else {
            "Show checkboxes"
        }));
        s.borrow_mut().show_checkboxes = show;
        let view = s.borrow().view;
        match view {
            View::Library => render_library(&u, &s),
            View::Playlist => refresh_playlist_page(&u, &s),
            View::Queue => {}
        }
    });
}

fn show_error(message: &str) {
    let label = gtk::Label::new(Some(message));
    label.set_wrap(true);
    label.set_margin_top(48);
    label.set_margin_bottom(48);
    label.set_margin_start(48);
    label.set_margin_end(48);
    let window = adw::ApplicationWindow::builder()
        .title("Bellatrix")
        .default_width(620)
        .default_height(360)
        .build();
    window.set_content(Some(&label));
    window.present();
}

fn load_library(client: &Client) -> Result<Vec<Track>, String> {
    let mut tracks = Vec::new();
    let mut offset = 0;
    loop {
        let result = client
            .call::<SearchResult>(
                "library.search",
                &SearchParams {
                    query: String::new(),
                    limit: Some(500),
                    offset: Some(offset),
                },
            )
            .map_err(|error| error.to_string())?;
        let total = result.total;
        let received = result.tracks.len() as i64;
        tracks.extend(result.tracks);
        offset += 500;
        if received == 0 || offset >= total {
            break;
        }
    }
    Ok(tracks)
}

fn load_liked(client: &Client) -> Result<HashSet<i64>, String> {
    let result = client
        .call::<LikedResult>("library.liked", &LikedParams {})
        .map_err(|error| error.to_string())?;
    Ok(result.track_ids.into_iter().collect())
}

fn recompute_visible(state: &mut State) {
    state.visible = if state.liked_only {
        let liked: Vec<Track> = state
            .library
            .iter()
            .filter(|track| state.liked.contains(&track.id))
            .cloned()
            .collect();
        filter_and_sort(
            &liked,
            &state.search,
            state.search_field,
            state.sort,
            state.sort_ascending,
        )
    } else {
        filter_and_sort(
            &state.library,
            &state.search,
            state.search_field,
            state.sort,
            state.sort_ascending,
        )
    };
    let visible: HashSet<i64> = state.visible.iter().map(|track| track.id).collect();
    state.selected.retain(|id| visible.contains(id));
    if state
        .selection_anchor
        .is_some_and(|id| !visible.contains(&id))
    {
        state.selection_anchor = None;
    }
    if state
        .selection_focus
        .is_some_and(|id| !visible.contains(&id))
    {
        state.selection_focus = None;
    }
    state.selection_order = state.visible.iter().map(|track| track.id).collect();
}

fn table_spacer(width: i32) -> gtk::Box {
    let spacer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    spacer.set_size_request(width, -1);
    spacer
}

fn table_sort_label(key: SortKey) -> &'static str {
    match key {
        SortKey::Album => "Album",
        SortKey::Artist => "Artist",
        SortKey::Title => "Title",
        SortKey::Year => "Year",
        SortKey::Genre => "Genre",
        SortKey::Duration => "Time",
    }
}

fn view_sort_state(state: &State, view: View) -> Option<(SortKey, bool)> {
    match view {
        View::Library => Some((state.sort, state.sort_ascending)),
        View::Playlist => state.playlist_sort,
        View::Queue => state.queue_sort,
    }
}

fn next_sort_state(current: Option<(SortKey, bool)>, key: SortKey) -> (SortKey, bool) {
    match current {
        Some((current_key, ascending)) if current_key == key => (key, !ascending),
        _ => (key, true),
    }
}

fn playlist_matches_sort(entries: &[PlaylistEntry], sort: Option<(SortKey, bool)>) -> bool {
    let Some((key, ascending)) = sort else {
        return true;
    };
    let mut sorted = entries.to_vec();
    sorted.sort_by(|left, right| {
        let order = compare_tracks(&left.track, &right.track, key);
        if ascending {
            order
        } else {
            order.reverse()
        }
    });
    sorted
        .iter()
        .zip(entries)
        .all(|(left, right)| left.entry_id == right.entry_id)
}

fn queue_matches_sort(items: &[QueueItem], sort: Option<(SortKey, bool)>) -> bool {
    let Some((key, ascending)) = sort else {
        return true;
    };
    let mut sorted = items.to_vec();
    sorted.sort_by(|left, right| {
        let order = compare_tracks(&left.track, &right.track, key);
        if ascending {
            order
        } else {
            order.reverse()
        }
    });
    sorted
        .iter()
        .zip(items)
        .all(|(left, right)| left.entry_id == right.entry_id)
}

fn render_table_headers(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let show_checkboxes = state.borrow().show_checkboxes;
    populate_table_header(
        &ui.library_table_header,
        ui,
        state,
        View::Library,
        show_checkboxes,
    );
    populate_table_header(
        &ui.playlist_table_header,
        ui,
        state,
        View::Playlist,
        show_checkboxes,
    );
    populate_table_header(
        &ui.queue_table_header,
        ui,
        state,
        View::Queue,
        false,
    );
}

fn populate_table_header(
    header: &gtk::Box,
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    view: View,
    show_checkboxes: bool,
) {
    while let Some(child) = header.first_child() {
        header.remove(&child);
    }
    if show_checkboxes && view != View::Queue {
        header.append(&table_spacer(TABLE_CHECKBOX_WIDTH));
    }
    header.append(&table_spacer(TABLE_ART_WIDTH));
    let sort = view_sort_state(&state.borrow(), view);
    header.append(&table_header_button(
        ui,
        state,
        view,
        SortKey::Title,
        "Title",
        0,
        true,
        sort,
    ));
    for (key, label, width) in [
        (SortKey::Genre, "Genre", TABLE_GENRE_CHARS),
        (SortKey::Artist, "Artist", TABLE_ARTIST_CHARS),
        (SortKey::Album, "Album", TABLE_ALBUM_CHARS),
        (SortKey::Year, "Year", TABLE_YEAR_CHARS),
        (SortKey::Duration, "Time", TABLE_TIME_CHARS),
    ] {
        header.append(&table_header_button(
            ui,
            state,
            view,
            key,
            label,
            width,
            false,
            sort,
        ));
    }
    let like = gtk::Image::from_icon_name("starred-symbolic");
    like.set_size_request(TABLE_LIKE_WIDTH, -1);
    like.set_tooltip_text(Some("Liked Songs"));
    header.append(&like);
}

fn table_header_button(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    view: View,
    key: SortKey,
    text: &str,
    width: i32,
    expand: bool,
    sort: Option<(SortKey, bool)>,
) -> gtk::Button {
    let label_text = match sort {
        Some((active, ascending)) if active == key => {
            format!("{text} {}", if ascending { "▲" } else { "▼" })
        }
        _ => text.to_string(),
    };
    let label = gtk::Label::new(Some(&label_text));
    label.add_css_class("column-header-label");
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if expand {
        label.set_hexpand(true);
    } else {
        label.set_width_chars(width);
        label.set_max_width_chars(width);
    }
    let button = gtk::Button::new();
    button.add_css_class("column-header-button");
    if sort.is_some_and(|(active, _)| active == key) {
        button.add_css_class("sort-active");
    }
    button.set_child(Some(&label));
    button.set_hexpand(expand);
    button.set_halign(if expand {
        gtk::Align::Fill
    } else {
        gtk::Align::Start
    });
    button.set_tooltip_text(Some(&format!("Sort by {}", table_sort_label(key))));
    let u = ui.clone();
    let s = state.clone();
    button.connect_clicked(move |_| activate_table_sort(&u, &s, view, key));
    button
}

fn activate_table_sort(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, view: View, key: SortKey) {
    match view {
        View::Library => {
            {
                let mut st = state.borrow_mut();
                let (_, ascending) =
                    next_sort_state(Some((st.sort, st.sort_ascending)), key);
                st.sort = key;
                st.sort_ascending = ascending;
                recompute_visible(&mut st);
            }
            render_library(ui, state);
        }
        View::Playlist => sort_playlist_view(ui, state, key),
        View::Queue => sort_queue_view(ui, state, key),
    }
}

fn sort_playlist_view(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, key: SortKey) {
    let (playlist_id, entry_ids) = {
        let mut st = state.borrow_mut();
        let Some(playlist_id) = st.selected_playlist else {
            set_status(ui, "Select a playlist first");
            return;
        };
        let (_, ascending) = next_sort_state(st.playlist_sort, key);
        st.playlist_sort = Some((key, ascending));
        st.playlist_entries.sort_by(|left, right| {
            let order = compare_tracks(&left.track, &right.track, key);
            if ascending {
                order
            } else {
                order.reverse()
            }
        });
        let entry_ids: Vec<i64> = st
            .playlist_entries
            .iter()
            .map(|entry| entry.entry_id)
            .collect();
        (playlist_id, entry_ids)
    };
    if !entry_ids.is_empty() {
        let client = state.borrow().client.clone();
        if client
            .call::<serde_json::Value>(
                "playlist.reorder",
                &PlaylistReorderParams {
                    id: playlist_id,
                    entry_ids,
                },
            )
            .is_err()
        {
            state.borrow_mut().playlist_sort = None;
            set_status(ui, "Could not sort playlist");
        }
    }
    refresh_playlist_page(ui, state);
}

fn sort_queue_view(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, key: SortKey) {
    let entry_ids: Vec<i64> = {
        let mut st = state.borrow_mut();
        let (_, ascending) = next_sort_state(st.queue_sort, key);
        st.queue_sort = Some((key, ascending));
        st.queue.sort_by(|left, right| {
            let order = compare_tracks(&left.track, &right.track, key);
            if ascending {
                order
            } else {
                order.reverse()
            }
        });
        st.queue.iter().map(|item| item.entry_id).collect()
    };
    if !entry_ids.is_empty() {
        let client = state.borrow().client.clone();
        match client.call::<QueueReorderResult>(
            "queue.reorder",
            &QueueReorderParams { entry_ids },
        ) {
            Ok(result) => state.borrow_mut().queue = result.items,
            Err(_) => {
                state.borrow_mut().queue_sort = None;
                set_status(ui, "Could not sort queue");
            }
        }
    }
    refresh_queue(ui, state);
}

fn meta_label(text: &str, width: i32) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_width_chars(width);
    label.set_max_width_chars(width);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.add_css_class("row-meta");
    label
}

fn like_button(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_id: i64) -> gtk::Button {
    let liked = state.borrow().liked.contains(&track_id);
    let button = gtk::Button::from_icon_name(if liked {
        "starred-symbolic"
    } else {
        "non-starred-symbolic"
    });
    button.add_css_class("flat");
    button.add_css_class("like-button");
    if liked {
        button.add_css_class("liked");
    }
    button.set_size_request(TABLE_LIKE_WIDTH, -1);
    button.set_valign(gtk::Align::Center);
    button.set_tooltip_text(Some(if liked {
        "Remove from Liked Songs"
    } else {
        "Add to Liked Songs"
    }));
    let u = ui.clone();
    let s = state.clone();
    button.connect_clicked(move |_| {
        let liked = !s.borrow().liked.contains(&track_id);
        toggle_liked(&u, &s, track_id, liked);
    });
    button
}

fn toggle_liked(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track_id: i64,
    liked: bool,
) {
    let client = state.borrow().client.clone();
    match client.call::<LikedResult>(
        "library.set_liked",
        &SetLikedParams {
            track_ids: vec![track_id],
            liked,
        },
    ) {
        Ok(result) => {
            {
                let mut st = state.borrow_mut();
                st.liked = result.track_ids.into_iter().collect();
                if st.liked_only {
                    recompute_visible(&mut st);
                }
            }
            let view = state.borrow().view;
            match view {
                View::Library => render_library(ui, state),
                View::Playlist => refresh_playlist_page(ui, state),
                View::Queue => refresh_queue(ui, state),
            }
            refresh_sidebar_playlists(ui, state);
            set_status(
                ui,
                if liked {
                    "Added to Liked Songs"
                } else {
                    "Removed from Liked Songs"
                },
            );
        }
        Err(error) => set_status(ui, &format!("Could not update Liked Songs: {error}")),
    }
}

fn art_picture(art: Option<&std::path::Path>) -> gtk::Picture {
    let picture = gtk::Picture::new();
    picture.set_size_request(40, 40);
    picture.set_content_fit(gtk::ContentFit::Cover);
    picture.set_can_shrink(true);
    picture.add_css_class("row-art");
    if let Some(art) = art {
        picture.set_filename(Some(art));
    }
    picture
}

fn append_track_columns(
    line: &gtk::Box,
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track: &Track,
    art: Option<&std::path::Path>,
) {
    line.append(&art_picture(art));
    let title = gtk::Label::new(Some(track.title.as_deref().unwrap_or("Untitled")));
    title.set_xalign(0.0);
    title.set_hexpand(true);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    title.add_css_class("row-title");
    line.append(&title);
    line.append(&meta_label(
        track.genre.as_deref().unwrap_or("—"),
        TABLE_GENRE_CHARS,
    ));
    line.append(&meta_label(
        track.artist.as_deref().unwrap_or("Unknown artist"),
        TABLE_ARTIST_CHARS,
    ));
    line.append(&meta_label(
        track.album.as_deref().unwrap_or("Unknown album"),
        TABLE_ALBUM_CHARS,
    ));
    line.append(&meta_label(
        &track
            .year
            .map(|year| year.to_string())
            .unwrap_or_else(|| "—".into()),
        TABLE_YEAR_CHARS,
    ));
    let time = meta_label(&format_time(track.duration_ms), TABLE_TIME_CHARS);
    time.add_css_class("row-time");
    line.append(&time);
    line.append(&like_button(ui, state, track.id));
}

fn track_row(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track: &Track,
    art: Option<&std::path::Path>,
) -> gtk::ListBoxRow {
    let row = gtk::ListBoxRow::new();
    row.add_css_class("track-row");
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    append_track_columns(&line, ui, state, track, art);
    row.set_child(Some(&line));
    row
}

fn render_library(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    clear_list(&ui.library_list);
    ui.library_rows.borrow_mut().clear();
    let tracks = state.borrow().visible.clone();
    if tracks.is_empty() {
        let row = gtk::ListBoxRow::new();
        let label = gtk::Label::new(Some(if state.borrow().liked_only {
            "No liked songs yet — click a star in the Library to add one"
        } else {
            "No tracks match the current search"
        }));
        label.add_css_class("dim");
        label.set_margin_top(18);
        label.set_margin_bottom(18);
        row.set_child(Some(&label));
        ui.library_list.append(&row);
    }
    for track in tracks {
        let art = track_art(state, &track);
        let row = track_row(ui, state, &track, art.as_deref());
        let track_id = track.id;
        if state.borrow().show_checkboxes {
            let checkbox = gtk::CheckButton::new();
            checkbox.set_tooltip_text(Some("Select track"));
            checkbox.set_size_request(TABLE_CHECKBOX_WIDTH, -1);
            prepend_row_checkbox(&row, &checkbox);
            let check_state = state.clone();
            let check_ui = ui.clone();
            checkbox.connect_toggled(move |check| {
                if *check_ui.suppress_checks.borrow() {
                    return;
                }
                {
                    let mut st = check_state.borrow_mut();
                    if check.is_active() {
                        st.selected.insert(track_id);
                    } else {
                        st.selected.remove(&track_id);
                    }
                    st.selection_anchor = Some(track_id);
                    st.selection_focus = Some(track_id);
                }
                update_selection_ui(&check_ui, &check_state);
            });
        }
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        let s = state.clone();
        let u = ui.clone();
        click.connect_released(move |gesture, n_press, _, _| {
            if n_press != 1 {
                return;
            }
            let modifiers = gesture.current_event_state();
            let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
            let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
            if shift {
                let mut st = s.borrow_mut();
                let order = st.selection_order.clone();
                let anchor = st.selection_anchor.unwrap_or(track_id);
                let ids = range_ids(&order, anchor, track_id);
                if !ids.is_empty() {
                    st.selected = ids.into_iter().collect();
                    st.selection_anchor = Some(anchor);
                    st.selection_focus = Some(track_id);
                } else {
                    st.selected.insert(track_id);
                    st.selection_anchor = Some(track_id);
                    st.selection_focus = Some(track_id);
                }
                drop(st);
                update_selection_ui(&u, &s);
                u.library_list.grab_focus();
            } else if ctrl {
                let mut st = s.borrow_mut();
                if !st.selected.remove(&track_id) {
                    st.selected.insert(track_id);
                }
                st.selection_anchor = Some(track_id);
                st.selection_focus = Some(track_id);
                drop(st);
                update_selection_ui(&u, &s);
                u.library_list.grab_focus();
            } else {
                {
                    let mut st = s.borrow_mut();
                    st.selected.clear();
                    st.selected.insert(track_id);
                    st.selection_anchor = Some(track_id);
                    st.selection_focus = Some(track_id);
                }
                update_selection_ui(&u, &s);
                play_track(&u, &s, track_id);
                u.library_list.grab_focus();
            }
        });
        row.add_controller(click);
        let secondary = gtk::GestureClick::new();
        secondary.set_button(gdk::BUTTON_SECONDARY);
        let s = state.clone();
        let u = ui.clone();
        let row_anchor = row.clone();
        secondary.connect_pressed(move |_, _, x, y| {
            show_library_context_menu(&u, &s, &row_anchor, x, y, track_id);
        });
        row.add_controller(secondary);
        ui.library_list.append(&row);
        ui.library_rows.borrow_mut().push((row, track.id));
    }
    let order: Vec<i64> = state.borrow().visible.iter().map(|track| track.id).collect();
    state.borrow_mut().selection_order = order;
    ui.result_label
        .set_text(&if state.borrow().liked_only {
            format!(
                "{} of {} liked tracks",
                state.borrow().visible.len(),
                state.borrow().liked.len()
            )
        } else {
            format!(
                "{} of {} tracks",
                state.borrow().visible.len(),
                state.borrow().library.len()
            )
        });
    update_selection_ui(ui, state);
    render_table_headers(ui, state);
}

fn update_selection_ui(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let (selected, visible, target) = {
        let st = state.borrow();
        (st.selected.clone(), st.visible.len(), st.selection_target)
    };
    ui.suppress_checks.replace(true);
    for (row, id) in ui.library_rows.borrow().iter() {
        if selected.contains(id) {
            row.add_css_class("selected");
        } else {
            row.remove_css_class("selected");
        }
        if let Some(checkbox) = row_checkbox(row) {
            checkbox.set_active(selected.contains(id));
        }
    }
    ui.suppress_checks.replace(false);
    ui.selection_label
        .set_text(&format!("{} selected of {} visible", selected.len(), visible));
    ui.add_selected
        .set_sensitive(target.is_some() && !selected.is_empty());
}

fn update_playlist_selection_ui(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let selected = state.borrow().playlist_selected.clone();
    ui.suppress_checks.replace(true);
    for (row, entry_id) in ui.playlist_rows.borrow().iter() {
        if selected.contains(entry_id) {
            row.add_css_class("selected");
        } else {
            row.remove_css_class("selected");
        }
        if let Some(checkbox) = row_checkbox(row) {
            checkbox.set_active(selected.contains(entry_id));
        }
    }
    ui.suppress_checks.replace(false);
}

fn clear_list(list: &gtk::ListBox) {
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
}

fn refresh_library(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    match load_library(&client) {
        Ok(library) => {
            let liked = load_liked(&client).unwrap_or_else(|_| state.borrow().liked.clone());
            let mut st = state.borrow_mut();
            st.library = library;
            st.liked = liked;
            recompute_visible(&mut st);
            drop(st);
            render_library(ui, state);
            refresh_sidebar_playlists(ui, state);
        }
        Err(error) => set_status(ui, &format!("Could not load library: {error}")),
    }
}

fn refresh_sidebar_playlists(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    clear_list(&ui.sidebar_playlists);
    let playlists = state.borrow().playlists.clone();
    let selected = state.borrow().selected_playlist;
    let view = state.borrow().view;
    let liked_only = state.borrow().liked_only;
    let liked_count = state.borrow().liked.len();
    let liked_row = gtk::ListBoxRow::new();
    liked_row.add_css_class("playlist-row");
    if view == View::Library && liked_only {
        liked_row.add_css_class("selected");
    }
    let liked_content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let liked_icon = gtk::Image::from_icon_name("starred-symbolic");
    liked_content.append(&liked_icon);
    let liked_label = gtk::Label::new(Some(&format!("Liked Songs ({liked_count})")));
    liked_label.set_xalign(0.0);
    liked_content.append(&liked_label);
    let liked_button = gtk::Button::new();
    liked_button.add_css_class("flat");
    liked_button.add_css_class("playlist-button");
    liked_button.set_child(Some(&liked_content));
    liked_row.set_child(Some(&liked_button));
    let s = state.clone();
    let u = ui.clone();
    liked_button.connect_clicked(move |_| {
        {
            let mut st = s.borrow_mut();
            st.liked_only = true;
            st.selected_playlist = None;
            st.playlist_sort = None;
            recompute_visible(&mut st);
        }
        choose_view(&u, &s, View::Library);
        render_library(&u, &s);
    });
    ui.sidebar_playlists.append(&liked_row);
    for playlist in playlists {
        let row = gtk::ListBoxRow::new();
        row.add_css_class("playlist-row");
        if view == View::Playlist && selected == Some(playlist.id) {
            row.add_css_class("selected");
        }
        let label = gtk::Label::new(Some(&format!("{} ({})", playlist.name, playlist.count)));
        label.set_xalign(0.0);
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("playlist-button");
        button.set_child(Some(&label));
        row.set_child(Some(&button));
        let s = state.clone();
        let u = ui.clone();
        let id = playlist.id;
        button.connect_clicked(move |_| {
            {
                let mut st = s.borrow_mut();
                st.liked_only = false;
                st.selected_playlist = Some(id);
                st.playlist_sort = None;
            }
            choose_view(&u, &s, View::Playlist);
        });
        let secondary = gtk::GestureClick::new();
        secondary.set_button(gdk::BUTTON_SECONDARY);
        let s = state.clone();
        let u = ui.clone();
        let row_anchor = row.clone();
        let id = playlist.id;
        let name = playlist.name.clone();
        secondary.connect_pressed(move |_, _, x, y| {
            show_sidebar_paste_menu(&u, &s, &row_anchor, x, y, id, &name);
        });
        row.add_controller(secondary);
        ui.sidebar_playlists.append(&row);
    }
}

fn refresh_playlists(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    let Ok(result) = client.call::<PlaylistListResult>("playlist.list", &EmptyParams {}) else {
        return;
    };
    let (names, selected_index, sensitive) = {
        let mut st = state.borrow_mut();
        st.playlists = result.playlists;
        if st
            .selection_target
            .is_some_and(|id| !st.playlists.iter().any(|playlist| playlist.id == id))
        {
            st.selection_target = None;
        }
        if st.selection_target.is_none() {
            st.selection_target = st.playlists.first().map(|playlist| playlist.id);
        }
        if st
            .selected_playlist
            .is_some_and(|id| !st.playlists.iter().any(|playlist| playlist.id == id))
        {
            st.selected_playlist = None;
            st.playlist_sort = None;
        }
        let names: Vec<String> = st
            .playlists
            .iter()
            .map(|playlist| playlist.name.clone())
            .collect();
        let selected_index = st
            .selection_target
            .and_then(|id| st.playlists.iter().position(|playlist| playlist.id == id))
            .unwrap_or(0) as u32;
        st.suppress_target = true;
        (names, selected_index, !st.playlists.is_empty())
    };
    let label_refs: Vec<&str> = if names.is_empty() {
        vec!["No playlists"]
    } else {
        names.iter().map(String::as_str).collect()
    };
    let model = gtk::StringList::new(&label_refs);
    ui.playlist_drop.set_model(Some(&model));
    ui.playlist_drop.set_selected(selected_index);
    ui.playlist_drop.set_sensitive(sensitive);
    state.borrow_mut().suppress_target = false;
    refresh_sidebar_playlists(ui, state);
    if state.borrow().view == View::Playlist {
        refresh_playlist_page(ui, state);
    }
    update_selection_ui(ui, state);
}

fn refresh_playlist_page(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let id = state.borrow().selected_playlist;
    let Some(id) = id else {
        ui.playlist_title.set_text("No playlist selected");
        ui.playlist_count.set_text("");
        clear_list(&ui.playlist_entries_list);
        ui.playlist_rows.borrow_mut().clear();
        {
            let mut st = state.borrow_mut();
            st.playlist_entries.clear();
            st.playlist_selected.clear();
            st.playlist_selection_anchor = None;
            st.playlist_selection_focus = None;
            st.playlist_selection_order.clear();
        }
        render_table_headers(ui, state);
        return;
    };
    let client = state.borrow().client.clone();
    match client.call::<PlaylistGetResult>("playlist.get", &PlaylistGetParams { id }) {
        Ok(playlist) => {
            let count = playlist.entries.len();
            let entry_ids: Vec<i64> = playlist
                .entries
                .iter()
                .map(|entry| entry.entry_id)
                .collect();
            {
                let mut st = state.borrow_mut();
                st.playlist_name = playlist.name.clone();
                st.playlist_entries = playlist.entries.clone();
                st.playlist_selected
                    .retain(|entry_id| entry_ids.contains(entry_id));
                if st
                    .playlist_selection_anchor
                    .is_some_and(|entry_id| !entry_ids.contains(&entry_id))
                {
                    st.playlist_selection_anchor = None;
                }
                if st
                    .playlist_selection_focus
                    .is_some_and(|entry_id| !entry_ids.contains(&entry_id))
                {
                    st.playlist_selection_focus = None;
                }
                st.playlist_selection_order = entry_ids;
            }
            if !playlist_matches_sort(&playlist.entries, state.borrow().playlist_sort) {
                state.borrow_mut().playlist_sort = None;
            }
            ui.playlist_title.set_text(&playlist.name);
            ui.playlist_count
                .set_text(&format!("{count} track{}", if count == 1 { "" } else { "s" }));
            clear_list(&ui.playlist_entries_list);
            ui.playlist_rows.borrow_mut().clear();
            for entry in &playlist.entries {
                let row = playlist_row(ui, state, entry);
                ui.playlist_entries_list.append(&row);
                ui.playlist_rows
                    .borrow_mut()
                    .push((row, entry.entry_id));
            }
            update_playlist_selection_ui(ui, state);
            render_table_headers(ui, state);
        }
        Err(error) => set_status(ui, &format!("Could not load playlist: {error}")),
    }
}

fn playlist_row(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    entry: &PlaylistEntry,
) -> gtk::ListBoxRow {
    let art = track_art(state, &entry.track);
    let row = track_row(ui, state, &entry.track, art.as_deref());
    let entry_id = entry.entry_id;
    let track_id = entry.track.id;
    if state.borrow().show_checkboxes {
        let checkbox = gtk::CheckButton::new();
        checkbox.set_tooltip_text(Some("Select track"));
        checkbox.set_size_request(TABLE_CHECKBOX_WIDTH, -1);
        prepend_row_checkbox(&row, &checkbox);
        let check_state = state.clone();
        let check_ui = ui.clone();
        checkbox.connect_toggled(move |check| {
            if *check_ui.suppress_checks.borrow() {
                return;
            }
            {
                let mut st = check_state.borrow_mut();
                if check.is_active() {
                    st.playlist_selected.insert(entry_id);
                } else {
                    st.playlist_selected.remove(&entry_id);
                }
                st.playlist_selection_anchor = Some(entry_id);
                st.playlist_selection_focus = Some(entry_id);
            }
            update_playlist_selection_ui(&check_ui, &check_state);
        });
    }
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_PRIMARY);
    let s = state.clone();
    let u = ui.clone();
    click.connect_released(move |gesture, n_press, _, _| {
        if n_press != 1 {
            return;
        }
        let modifiers = gesture.current_event_state();
        let ctrl = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        if shift {
            let mut st = s.borrow_mut();
            let order = st.playlist_selection_order.clone();
            let anchor = st.playlist_selection_anchor.unwrap_or(entry_id);
            let ids = range_ids(&order, anchor, entry_id);
            if !ids.is_empty() {
                st.playlist_selected = ids.into_iter().collect();
                st.playlist_selection_anchor = Some(anchor);
                st.playlist_selection_focus = Some(entry_id);
            }
            drop(st);
        } else if ctrl {
            let mut st = s.borrow_mut();
            if !st.playlist_selected.remove(&entry_id) {
                st.playlist_selected.insert(entry_id);
            }
            st.playlist_selection_anchor = Some(entry_id);
            st.playlist_selection_focus = Some(entry_id);
            drop(st);
        } else {
            {
                let mut st = s.borrow_mut();
                st.playlist_selected.clear();
                st.playlist_selected.insert(entry_id);
                st.playlist_selection_anchor = Some(entry_id);
                st.playlist_selection_focus = Some(entry_id);
            }
            play_track(&u, &s, track_id);
        }
        update_playlist_selection_ui(&u, &s);
        u.playlist_entries_list.grab_focus();
    });
    row.add_controller(click);
    attach_playlist_drag_reorder(ui, state, &row, entry_id);
    let secondary = gtk::GestureClick::new();
    secondary.set_button(gdk::BUTTON_SECONDARY);
    let s = state.clone();
    let u = ui.clone();
    let row_anchor = row.clone();
    let playlist_id = state.borrow().selected_playlist.unwrap_or(0);
    secondary.connect_pressed(move |_, _, x, y| {
        show_playlist_context_menu(
            &u,
            &s,
            &row_anchor,
            x,
            y,
            playlist_id,
            entry_id,
        );
    });
    row.add_controller(secondary);
    row
}

fn refresh_queue(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    let Ok(queue) = client.call::<QueueGetResult>("queue.get", &EmptyParams {}) else {
        return;
    };
    state.borrow_mut().shuffle = queue.shuffle;
    ui.shuffle_button.set_active(queue.shuffle);
    state.borrow_mut().queue = queue.items.clone();
    if !queue_matches_sort(&queue.items, state.borrow().queue_sort) {
        state.borrow_mut().queue_sort = None;
    }
    clear_list(&ui.queue_list);
    for item in queue.items {
        let art = track_art(state, &item.track);
        let row = track_row(ui, state, &item.track, art.as_deref());
        let s = state.clone();
        let u = ui.clone();
        let id = item.track.id;
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.connect_released(move |_, _, _, _| play_track(&u, &s, id));
        row.add_controller(click);
        ui.queue_list.append(&row);
    }
    ui.queue_count
        .set_text(&format!("{} tracks", state.borrow().queue.len()));
    render_table_headers(ui, state);
}

fn refresh_player(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    let Ok(player) = client.call::<PlayerStateResult>("player.state", &PlayerStateParams {})
    else {
        return;
    };
    apply_player_state(ui, state, player);
}

fn apply_player_state(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, player: PlayerStateResult) {
    let changed = {
        let mut st = state.borrow_mut();
        st.playing = player.state == "playing";
        st.duration_ms = player.duration_ms;
        st.device = player.device.clone().unwrap_or_default();
        let changed = st.current.as_ref().map(|track| track.id)
            != player.track.as_ref().map(|track| track.id);
        st.current = player.track.clone();
        if (st.volume - player.volume).abs() > 0.001 {
            st.volume = player.volume;
        }
        if (st.position_ms - player.position_ms).abs() > 0 {
            st.position_ms = player.position_ms;
        }
        changed
    };
    ui.play_button.set_icon_name(if player.state == "playing" {
        "media-playback-pause-symbolic"
    } else {
        "media-playback-start-symbolic"
    });
    if let Some(track) = &player.track {
        ui.title
            .set_text(track.title.as_deref().unwrap_or("Untitled"));
        ui.artist
            .set_text(track.artist.as_deref().unwrap_or("Unknown artist"));
        ui.album.set_text(&format!(
            "{} · {}",
            track.album.as_deref().unwrap_or("Unknown album"),
            track.genre.as_deref().unwrap_or("Unknown genre")
        ));
    } else {
        ui.title.set_text("Nothing playing");
        ui.artist.set_text("Choose a track from the library");
        ui.album.set_text("");
    }
    if (ui.volume.value() - player.volume).abs() > 0.001 {
        ui.volume.set_value(player.volume);
    }
    update_position(ui, player.position_ms, player.duration_ms);
    if changed {
        load_art(ui, state, player.track.as_ref());
    }
}

fn update_position(ui: &Rc<Ui>, position_ms: i64, duration_ms: i64) {
    let duration = duration_ms.max(1);
    ui.progress.set_sensitive(duration_ms > 0);
    ui.progress.set_range(0.0, duration as f64);
    ui.progress.set_value(position_ms as f64);
    ui.elapsed.set_text(&format_time(position_ms));
    ui.remaining.set_text(&format_time((duration_ms - position_ms).max(0)));
}

fn track_art(state: &Rc<RefCell<State>>, track: &Track) -> Option<PathBuf> {
    let art_id = track.art_id.clone()?;
    if let Some(cached) = state.borrow().art_cache.get(&art_id) {
        return cached.clone();
    }
    let client = state.borrow().client.clone();
    let path = client
        .call::<ArtResult>(
            "library.art",
            &ArtParams {
                track_id: Some(track.id),
                album_id: None,
                size: None,
            },
        )
        .ok()
        .and_then(|art| art.path)
        .map(PathBuf::from);
    state.borrow_mut().art_cache.insert(art_id, path.clone());
    path
}

fn load_art(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track: Option<&Track>) {
    let Some(track) = track else {
        state.borrow_mut().art_id = None;
        ui.art.set_filename(None::<&std::path::Path>);
        return;
    };
    state.borrow_mut().art_id = track.art_id.clone();
    let texture = track_art(state, track)
        .and_then(|path| {
            gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(&path, 80, 80, true)
                .ok()
                .map(|pixbuf| gtk::gdk::Texture::for_pixbuf(&pixbuf))
        });
    ui.art.set_paintable(texture.as_ref());
}

fn play_track(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_id: i64) {
    let client = state.borrow().client.clone();
    let _: Result<serde_json::Value, _> = client.call(
        "queue.add",
        &QueueAddParams {
            track_ids: vec![track_id],
            position: None,
        },
    );
    let result = client.call::<serde_json::Value>(
        "player.play",
        &PlayerPlayParams {
            track_id: Some(track_id),
        },
    );
    if let Err(error) = result {
        set_status(ui, &format!("Playback failed: {error}"));
    }
    refresh_player(ui, state);
    refresh_queue(ui, state);
}

fn play_tracks(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_ids: Vec<i64>) {
    let Some(first) = track_ids.first().copied() else {
        return;
    };
    let client = state.borrow().client.clone();
    let _: Result<serde_json::Value, _> = client.call("queue.clear", &QueueClearParams {});
    let _: Result<serde_json::Value, _> = client.call(
        "queue.add",
        &QueueAddParams {
            track_ids,
            position: None,
        },
    );
    let _: Result<serde_json::Value, _> = client.call(
        "player.play",
        &PlayerPlayParams {
            track_id: Some(first),
        },
    );
    refresh_player(ui, state);
    refresh_queue(ui, state);
}

fn move_playlist_entry_to(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    source_entry_id: i64,
    target_entry_id: i64,
) {
    if source_entry_id == target_entry_id {
        return;
    }
    let Some(playlist_id) = state.borrow().selected_playlist else {
        return;
    };
    let entries = state.borrow().playlist_entries.clone();
    let mut entry_ids: Vec<i64> = entries.iter().map(|entry| entry.entry_id).collect();
    let Some(source_index) = entry_ids.iter().position(|id| *id == source_entry_id) else {
        return;
    };
    let Some(target_index) = entry_ids.iter().position(|id| *id == target_entry_id) else {
        return;
    };
    let source = entry_ids.remove(source_index);
    let insert_index = target_index.min(entry_ids.len());
    entry_ids.insert(insert_index, source);
    let client = state.borrow().client.clone();
    let result = client.call::<serde_json::Value>(
        "playlist.reorder",
        &PlaylistReorderParams {
            id: playlist_id,
            entry_ids,
        },
    );
    if result.is_ok() {
        refresh_playlist_page(ui, state);
        refresh_playlists(ui, state);
    } else {
        set_status(ui, "Could not reorder playlist");
    }
}

fn attach_playlist_drag_reorder(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    row: &gtk::ListBoxRow,
    entry_id: i64,
) {
    let source = gtk::DragSource::new();
    source.set_actions(gdk::DragAction::MOVE);
    let marker = format!("bellatrix-playlist-entry:{entry_id}");
    source.connect_prepare(move |_, _, _| {
        let value = glib::Value::from(marker.clone());
        Some(gdk::ContentProvider::for_value(&value))
    });
    row.add_controller(source);

    let target = gtk::DropTarget::new(glib::Type::STRING, gdk::DragAction::MOVE);
    let u = ui.clone();
    let s = state.clone();
    target.connect_drop(move |_, value, _, _| {
        let Ok(text) = value.get::<String>() else {
            return false;
        };
        let Some(source_entry_id) = text
            .strip_prefix("bellatrix-playlist-entry:")
            .and_then(|value| value.parse::<i64>().ok())
        else {
            return false;
        };
        if source_entry_id == entry_id {
            return true;
        }
        move_playlist_entry_to(&u, &s, source_entry_id, entry_id);
        true
    });
    row.add_controller(target);
}

fn export_playlist_file(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let Some(id) = state.borrow().selected_playlist else {
        set_status(ui, "Select a playlist first");
        return;
    };
    let name = state.borrow().playlist_name.clone();
    let chooser = gtk::FileDialog::new();
    chooser.set_title("Export playlist");
    chooser.set_modal(true);
    chooser.set_initial_name(Some(&format!(
        "{}.m3u8",
        name.replace('/', "-").trim()
    )));
    let u = ui.clone();
    let s = state.clone();
    let parent = ui.window.clone();
    chooser.save(
        Some(&parent),
        gtk::gio::Cancellable::NONE,
        move |result| {
            let Ok(file) = result else {
                return;
            };
            let Some(path) = file.path() else {
                return;
            };
            let client = s.borrow().client.clone();
            let result = client.call::<PlaylistExportResult>(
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
                Ok(result) => set_status(
                    &u,
                    &format!("Exported {} track(s) to {}", result.count, result.path),
                ),
                Err(error) => set_status(&u, &format!("Export failed: {error}")),
            }
        },
    );
}

fn remove_missing_tracks(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    match client.call::<CleanupResult>("library.remove_missing", &CleanupParams {}) {
        Ok(result) => {
            set_status(ui, &format!("Removed {} missing track(s)", result.removed));
            refresh_library(ui, state);
            refresh_playlists(ui, state);
            refresh_queue(ui, state);
            refresh_playlist_page(ui, state);
        }
        Err(error) => set_status(ui, &format!("Could not remove missing tracks: {error}")),
    }
}

fn reset_library_dialog(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    parent: &impl IsA<gtk::Window>,
) {
    let dialog = adw::MessageDialog::new(
        Some(parent),
        Some("Reset library"),
        Some("Reset the library, queue and playlist entries? Audio files on disk are not deleted."),
    );
    dialog.set_modal(true);
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("reset", "Reset library");
    dialog.set_response_appearance("reset", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("reset"));
    dialog.set_close_response("cancel");
    let u = ui.clone();
    let s = state.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "reset" {
            return;
        }
        let client = s.borrow().client.clone();
        if client
            .call::<CleanupResult>("library.reset", &EmptyParams {})
            .is_ok()
        {
            {
                let mut st = s.borrow_mut();
                st.selected.clear();
                st.selection_anchor = None;
                st.selection_focus = None;
                st.selected_playlist = None;
                st.playlist_sort = None;
            }
            refresh_library(&u, &s);
            refresh_playlists(&u, &s);
            refresh_queue(&u, &s);
            refresh_playlist_page(&u, &s);
            choose_view(&u, &s, View::Library);
            set_status(&u, "Library reset");
        } else {
            set_status(&u, "Could not reset library");
        }
    });
    dialog.present();
}

fn add_folder(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, parent: &adw::ApplicationWindow) {
    let dialog = gtk::FileDialog::new();
    dialog.set_title("Add music folders");
    dialog.set_modal(true);
    let u = ui.clone();
    let s = state.clone();
    let parent = parent.clone();
    dialog.select_multiple_folders(
        Some(&parent),
        gtk::gio::Cancellable::NONE,
        move |result| {
            let Ok(model) = result else {
                return;
            };
            let client = s.borrow().client.clone();
            let mut folders = 0;
            for index in 0..model.n_items() {
                let Some(file) = model
                    .item(index)
                    .and_then(|item| item.downcast::<gtk::gio::File>().ok())
                else {
                    continue;
                };
                let Some(path) = file.path() else {
                    continue;
                };
                let path = path.to_string_lossy().to_string();
                let _: Result<serde_json::Value, _> =
                    client.call("library.add_root", &AddRootParams { path: path.clone() });
                let _: Result<serde_json::Value, _> = client.call(
                    "library.scan",
                    &ScanParams {
                        path: Some(path),
                        full: None,
                    },
                );
                folders += 1;
            }
            set_status(&u, &format!("Scanning {folders} folder(s)"));
        },
    );
}

fn rescan_library(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    let result = client.call::<LibraryRootsResult>("library.roots", &EmptyParams {});
    let Ok(roots) = result else {
        set_status(ui, "Could not read music folders");
        return;
    };
    if roots.roots.is_empty() {
        set_status(ui, "Add a music folder first");
        return;
    }
    let count = roots.roots.len();
    for root in roots.roots {
        let _: Result<serde_json::Value, _> = client.call(
            "library.scan",
            &ScanParams {
                path: Some(root.path),
                full: None,
            },
        );
    }
    set_status(ui, &format!("Rescanning {count} folder(s)"));
}

fn open_settings(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let (window, content) = dialog_window(&ui.window, "Bellatrix settings", 480, 600, true);
    content.set_spacing(12);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);

    let appearance = gtk::Label::new(Some("APPEARANCE"));
    appearance.set_xalign(0.0);
    appearance.add_css_class("section-title");
    content.append(&appearance);
    let theme_note = gtk::Label::new(Some(
        "Bellatrix follows the system GTK theme and color scheme, including bundled Sweet and Space-dark overlays.",
    ));
    theme_note.set_xalign(0.0);
    theme_note.set_wrap(true);
    theme_note.add_css_class("dim");
    content.append(&theme_note);
    let window_appearance = gtk::Label::new(Some("WINDOW SIZE"));
    window_appearance.set_xalign(0.0);
    window_appearance.add_css_class("section-title");
    content.append(&window_appearance);
    let percent_names = ["80%", "90%", "100%", "110%", "120%"];
    let percent_drop = gtk::DropDown::from_strings(&percent_names);
    let initial_percent = load_window_percent()
        .or_else(|| nearest_window_percent(ui.window.width(), ui.window.height()))
        .unwrap_or(100);
    let initial_index = WINDOW_PERCENTAGES
        .iter()
        .position(|percent| *percent == initial_percent)
        .unwrap_or(2);
    percent_drop.set_selected(initial_index as u32);
    let percent_parent = ui.window.clone();
    let percent_status = ui.status.clone();
    percent_drop.connect_selected_notify(move |drop| {
        let percent = WINDOW_PERCENTAGES
            .get(drop.selected() as usize)
            .copied()
            .unwrap_or(100);
        save_window_percent(percent);
        if let Some((width, height)) = window_size_for_percent(percent) {
            percent_parent.set_default_size(width, height);
            percent_status.set_text(&format!(
                "Window size set to {width}×{height} ({percent}% of screen)"
            ));
        } else {
            percent_status.set_text("Could not determine screen size");
        }
    });
    content.append(&percent_drop);
    let window_note = gtk::Label::new(Some(
        "Sizes Bellatrix as a percentage of the primary monitor and remembers it for the next launch.",
    ));
    window_note.set_xalign(0.0);
    window_note.set_wrap(true);
    window_note.add_css_class("dim");
    content.append(&window_note);
    let device_heading = gtk::Label::new(Some("OUTPUT DEVICE"));
    device_heading.set_xalign(0.0);
    device_heading.add_css_class("section-title");
    content.append(&device_heading);
    let client = state.borrow().client.clone();
    let devices = client
        .call::<PlayerDevicesResult>("player.devices", &PlayerDevicesParams {})
        .map(|result| result.devices)
        .unwrap_or_default();
    let device_names: Vec<String> = if devices.is_empty() {
        vec!["No output devices".into()]
    } else {
        devices.iter().map(|device| device.name.clone()).collect()
    };
    let device_model: Vec<&str> = device_names.iter().map(String::as_str).collect();
    let device_drop = gtk::DropDown::from_strings(&device_model);
    let device_ids: Vec<String> = devices.iter().map(|device| device.id.clone()).collect();
    let current_device = state.borrow().device.clone();
    let selected_device = devices
        .iter()
        .position(|device| device.id == current_device || device.name == current_device)
        .unwrap_or(0) as u32;
    device_drop.set_selected(selected_device);
    device_drop.set_sensitive(!devices.is_empty());
    if !devices.is_empty() {
        let s = state.clone();
        device_drop.connect_selected_notify(move |drop| {
            if let Some(id) = device_ids.get(drop.selected() as usize) {
                let client = s.borrow().client.clone();
                let _: Result<serde_json::Value, _> = client.call(
                    "player.set_device",
                    &PlayerSetDeviceParams { id: id.clone() },
                );
                s.borrow_mut().device = id.clone();
            }
        });
    }
    let device_note = gtk::Label::new(Some("The selected output device is persisted by the daemon."));
    device_note.set_xalign(0.0);
    device_note.set_wrap(true);
    device_note.add_css_class("dim");
    content.append(&device_drop);
    content.append(&device_note);

    let crossfade_heading = gtk::Label::new(Some("CROSSFADE"));
    crossfade_heading.set_xalign(0.0);
    crossfade_heading.add_css_class("section-title");
    content.append(&crossfade_heading);
    let crossfade = client
        .call::<PlayerCrossfadeResult>("player.crossfade", &PlayerCrossfadeParams {})
        .map(|result| result.crossfade_ms)
        .unwrap_or(0);
    let crossfade_scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 12_000.0, 100.0);
    crossfade_scale.set_draw_value(false);
    crossfade_scale.set_hexpand(true);
    crossfade_scale.set_value(crossfade as f64);
    let crossfade_label = gtk::Label::new(Some(&format!(
        "{crossfade} ms · 0 ms is gapless"
    )));
    crossfade_label.set_xalign(0.0);
    crossfade_label.add_css_class("dim");
    {
        let s = state.clone();
        let label = crossfade_label.clone();
        crossfade_scale.connect_value_changed(move |scale| {
            let ms = scale.value().round() as i64;
            label.set_text(&format!("{ms} ms · 0 ms is gapless"));
            let client = s.borrow().client.clone();
            let _: Result<serde_json::Value, _> = client.call_value(
                "player.set_crossfade",
                serde_json::json!({ "crossfade_ms": ms }),
            );
        });
    }
    content.append(&crossfade_scale);
    content.append(&crossfade_label);

    let library_heading = gtk::Label::new(Some("LIBRARY"));
    library_heading.set_xalign(0.0);
    library_heading.add_css_class("section-title");
    content.append(&library_heading);
    let remove_missing = gtk::Button::with_label("Remove missing tracks");
    let reset_library = gtk::Button::with_label("Reset library");
    reset_library.add_css_class("destructive-action");
    content.append(&remove_missing);
    content.append(&reset_library);
    {
        let u = ui.clone();
        let s = state.clone();
        remove_missing.connect_clicked(move |_| remove_missing_tracks(&u, &s));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let parent = window.clone();
        reset_library.connect_clicked(move |_| reset_library_dialog(&u, &s, &parent));
    }

    let about_title = gtk::Label::new(Some("ABOUT"));
    about_title.set_xalign(0.0);
    about_title.add_css_class("section-title");
    content.append(&about_title);
    let about_button = gtk::Button::with_label("About Bellatrix");
    let about_parent = window.clone();
    about_button.connect_clicked(move |_| {
        show_about(
            &about_parent,
            "Bellatrix",
            "org.siriusos.Bellatrix",
            "Sirius OS music library manager",
        );
    });
    content.append(&about_button);

    window.present();
}

fn open_tag_editor(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let ids = {
        let st = state.borrow();
        selected_visible(&st.visible, &st.selected)
    };
    if ids.is_empty() {
        set_status(ui, "Select tracks before editing tags");
        return;
    }
    open_tag_editor_for_ids(ui, state, ids);
}

fn open_tag_editor_for_ids(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, ids: Vec<i64>) {
    if ids.is_empty() {
        return;
    }
    let id_set: HashSet<i64> = ids.iter().copied().collect();
    let tracks: Vec<Track> = {
        let st = state.borrow();
        st.library
            .iter()
            .filter(|track| id_set.contains(&track.id))
            .cloned()
            .collect()
    };
    if tracks.is_empty() {
        return;
    }

    let (title, mixed_title) = mixed_text(&tracks, |track| track.title.clone());
    let (artist, mixed_artist) = mixed_text(&tracks, |track| track.artist.clone());
    let (album, mixed_album) = mixed_text(&tracks, |track| track.album.clone());
    let (album_artist, mixed_album_artist) =
        mixed_text(&tracks, |track| track.album_artist.clone());
    let (track_no, mixed_track_no) = mixed_number(&tracks, |track| track.track_no);
    let (disc_no, mixed_disc_no) = mixed_number(&tracks, |track| track.disc_no);
    let (year, mixed_year) = mixed_number(&tracks, |track| track.year);
    let (genre, mixed_genre) = mixed_text(&tracks, |track| track.genre.clone());
    let values = [
        title, artist, album, album_artist, track_no, disc_no, year, genre,
    ];
    let mixed = [
        mixed_title,
        mixed_artist,
        mixed_album,
        mixed_album_artist,
        mixed_track_no,
        mixed_disc_no,
        mixed_year,
        mixed_genre,
    ];
    let names = [
        "Title",
        "Artist",
        "Album",
        "Album artist",
        "Track no",
        "Disc no",
        "Year",
        "Genre",
    ];

    let (dialog, content) = dialog_window(&ui.window, "Edit tags", 560, 640, true);
    content.set_spacing(10);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);
    let count = gtk::Label::new(Some(&format!("{} track(s) selected", ids.len())));
    count.set_xalign(0.0);
    count.add_css_class("dim");
    let note = gtk::Label::new(Some(
        "Mixed fields are left blank and unchanged. Edit a field to set it for every selected track; clear a non-mixed field to remove its value.",
    ));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.add_css_class("dim");
    content.append(&count);
    content.append(&note);

    let grid = gtk::Grid::new();
    grid.set_column_spacing(12);
    grid.set_row_spacing(8);
    grid.set_hexpand(true);
    let mut entries = Vec::new();
    for (index, name) in names.iter().enumerate() {
        let label = gtk::Label::new(Some(name));
        label.set_xalign(0.0);
        grid.attach(&label, 0, index as i32, 1, 1);
        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        if mixed[index] {
            entry.set_placeholder_text(Some("Mixed — unchanged"));
        } else {
            entry.set_text(&values[index]);
        }
        grid.attach(&entry, 1, index as i32, 1, 1);
        entries.push(entry);
    }
    content.append(&grid);

    let dirty = Rc::new(RefCell::new([false; 8]));
    for (index, entry) in entries.iter().enumerate() {
        let dirty = dirty.clone();
        entry.connect_changed(move |_| dirty.borrow_mut()[index] = true);
    }

    let cover = Rc::new(RefCell::new(CoverEdit::Keep));
    let cover_status = gtk::Label::new(Some("unchanged"));
    cover_status.add_css_class("dim");
    let cover_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let cover_label = gtk::Label::new(Some("Front cover"));
    cover_label.add_css_class("dim");
    cover_row.append(&cover_label);
    let choose_cover = gtk::Button::with_label("Choose…");
    let remove_cover = gtk::Button::with_label("Remove");
    let keep_cover = gtk::Button::with_label("Keep");
    cover_row.append(&choose_cover);
    cover_row.append(&remove_cover);
    cover_row.append(&keep_cover);
    cover_row.append(&cover_status);
    content.append(&cover_row);
    {
        let c = cover.clone();
        let status = cover_status.clone();
        let parent = dialog.clone();
        choose_cover.connect_clicked(move |_| {
            let chooser = gtk::FileDialog::new();
            chooser.set_title("Choose front cover");
            chooser.set_modal(true);
            let c = c.clone();
            let status = status.clone();
            let parent = parent.clone();
            chooser.open(
                Some(&parent),
                gtk::gio::Cancellable::NONE,
                move |result| {
                    let Ok(file) = result else {
                        return;
                    };
                    if let Some(path) = file.path() {
                        *c.borrow_mut() =
                            CoverEdit::Set(path.to_string_lossy().to_string());
                        status.set_text(
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .as_ref(),
                        );
                    }
                },
            );
        });
    }
    {
        let c = cover.clone();
        let status = cover_status.clone();
        remove_cover.connect_clicked(move |_| {
            *c.borrow_mut() = CoverEdit::Remove;
            status.set_text("will remove");
        });
    }
    {
        let c = cover.clone();
        let status = cover_status.clone();
        keep_cover.connect_clicked(move |_| {
            *c.borrow_mut() = CoverEdit::Keep;
            status.set_text("unchanged");
        });
    }

    let error = gtk::Label::new(None);
    error.set_xalign(0.0);
    error.set_wrap(true);
    error.add_css_class("error");
    content.append(&error);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label("Cancel");
    let apply = gtk::Button::with_label("Apply");
    apply.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&apply);
    content.append(&buttons);
    dialog.set_default_widget(Some(&apply));
    let d = dialog.clone();
    cancel.connect_clicked(move |_| d.close());

    let entries_apply = entries;
    let u = ui.clone();
    let s = state.clone();
    let dirty_apply = dirty.clone();
    let cover_apply = cover.clone();
    let d = dialog.clone();
    apply.connect_clicked(move |_| {
        let dirty = *dirty_apply.borrow();
        let cover_value = match &*cover_apply.borrow() {
            CoverEdit::Keep => CoverEdit::Keep,
            CoverEdit::Remove => CoverEdit::Remove,
            CoverEdit::Set(path) => CoverEdit::Set(path.clone()),
        };
        if !dirty.iter().any(|value| *value) && matches!(cover_value, CoverEdit::Keep) {
            error.set_text("No fields changed");
            return;
        }
        let text = |index: usize| -> Option<Option<String>> {
            if !dirty[index] {
                return None;
            }
            let value = entries_apply[index].text();
            let value = value.trim();
            Some(if value.is_empty() {
                None
            } else {
                Some(value.to_string())
            })
        };
        let parse = |value: &str, dirty: bool| -> Result<Option<Option<i64>>, ()> {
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
                .map_err(|_| ())
        };
        let (Ok(track_no), Ok(disc_no), Ok(year)) = (
            parse(&entries_apply[4].text(), dirty[4]),
            parse(&entries_apply[5].text(), dirty[5]),
            parse(&entries_apply[6].text(), dirty[6]),
        ) else {
            error.set_text("Track, disc and year must be numbers");
            return;
        };
        let cover = match cover_value {
            CoverEdit::Keep => None,
            CoverEdit::Remove => Some(Cover {
                action: "remove".into(),
                path: None,
            }),
            CoverEdit::Set(path) => Some(Cover {
                action: "set".into(),
                path: Some(path),
            }),
        };
        let params = UpdateTagsParams {
            track_ids: ids.clone(),
            fields: TagFields {
                title: text(0),
                artist: text(1),
                album: text(2),
                album_artist: text(3),
                track_no,
                disc_no,
                year,
                genre: text(7),
            },
            cover,
        };
        let client = s.borrow().client.clone();
        match client.call::<UpdateTagsResult>("library.update_tags", &params) {
            Ok(result) if result.failed.is_empty() => {
                {
                    let mut st = s.borrow_mut();
                    st.selected.clear();
                    st.selection_anchor = None;
                    st.selection_focus = None;
                    st.art_cache.clear();
                    st.art_id = None;
                }
                d.close();
                refresh_library(&u, &s);
                refresh_playlist_page(&u, &s);
                if let Some(track) = s.borrow().current.clone() {
                    load_art(&u, &s, Some(&track));
                }
                set_status(&u, &format!("Updated {} track(s)", result.updated.len()));
            }
            Ok(result) => {
                let detail = result
                    .failed
                    .first()
                    .map(|failure| {
                        format!("#{} {}: {}", failure.track_id, failure.code, failure.message)
                    })
                    .unwrap_or_default();
                error.set_text(&format!(
                    "{} updated, {} failed. {}",
                    result.updated.len(),
                    result.failed.len(),
                    detail
                ));
            }
            Err(call_error) => error.set_text(&format!("Tag edit failed: {call_error}")),
        }
    });
    dialog.present();
}

fn open_duplicates(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    let result = match client.call::<DuplicatesResult>("library.duplicates", &EmptyParams {}) {
        Ok(result) => result,
        Err(error) => {
            set_status(ui, &format!("Could not check duplicates: {error}"));
            return;
        }
    };
    let (window, content) = dialog_window(&ui.window, "Duplicate tracks", 820, 620, true);
    content.set_spacing(10);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    let intro = gtk::Label::new(Some(
        "Keep the first track in each group; remove the duplicates. Deleting from the app does not remove files unless the option below is enabled.",
    ));
    intro.set_xalign(0.0);
    intro.set_wrap(true);
    intro.add_css_class("dim");
    content.append(&intro);
    let delete_files = gtk::CheckButton::with_label("Also delete duplicate files from disk");
    content.append(&delete_files);
    let warning = gtk::Label::new(Some(
        "Files removed from disk cannot be restored by the app.",
    ));
    warning.set_xalign(0.0);
    warning.add_css_class("dim");
    content.append(&warning);

    let groups = result.groups.clone();
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    list.add_css_class("track-list");
    if groups.is_empty() {
        let label = gtk::Label::new(Some("No duplicate tracks found."));
        label.add_css_class("dim");
        label.set_margin_top(24);
        label.set_margin_bottom(24);
        list.append(&label);
    }
    for group in &groups {
        let Some(first) = group.first() else {
            continue;
        };
        let heading = gtk::Label::new(Some(&format!(
            "{} — {}",
            first.title.as_deref().unwrap_or("Untitled"),
            first.artist.as_deref().unwrap_or("Unknown artist")
        )));
        heading.set_xalign(0.0);
        heading.set_margin_top(10);
        heading.add_css_class("row-title");
        let meta = gtk::Label::new(Some(&format!(
            "{} · {} tracks · {}",
            first.album.as_deref().unwrap_or("Unknown album"),
            group.len(),
            format_time(first.duration_ms)
        )));
        meta.set_xalign(0.0);
        meta.add_css_class("dim");
        list.append(&heading);
        list.append(&meta);
        for (index, track) in group.iter().enumerate() {
            let row = gtk::ListBoxRow::new();
            row.add_css_class("track-row");
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let marker = gtk::Label::new(Some(if index == 0 { "keep" } else { "duplicate" }));
            marker.set_width_chars(9);
            marker.set_xalign(0.0);
            marker.add_css_class(if index == 0 { "dim" } else { "error" });
            let path = gtk::Label::new(Some(&track.path));
            path.set_xalign(0.0);
            path.set_hexpand(true);
            path.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
            line.append(&marker);
            line.append(&path);
            if index > 0 {
                let delete = gtk::Button::with_label("Delete");
                delete.add_css_class("destructive-action");
                let u = ui.clone();
                let s = state.clone();
                let files = delete_files.clone();
                let d = window.clone();
                let track_id = track.id;
                delete.connect_clicked(move |_| {
                    let client = s.borrow().client.clone();
                    let result = client.call::<DeleteTracksResult>(
                        "library.delete_tracks",
                        &DeleteTracksParams {
                            track_ids: vec![track_id],
                            delete_files: files.is_active(),
                        },
                    );
                    match result {
                        Ok(result) => {
                            d.close();
                            refresh_library(&u, &s);
                            refresh_playlists(&u, &s);
                            refresh_queue(&u, &s);
                            refresh_playlist_page(&u, &s);
                            set_status(
                                &u,
                                &format!(
                                    "Removed {} track(s), {} file(s)",
                                    result.removed, result.deleted_files
                                ),
                            );
                            open_duplicates(&u, &s);
                        }
                        Err(error) => set_status(&u, &format!("Could not delete track: {error}")),
                    }
                });
                line.append(&delete);
            }
            row.set_child(Some(&line));
            list.append(&row);
        }
    }
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_child(Some(&list));
    content.append(&scroll);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let remove_all = gtk::Button::with_label("Remove duplicates (keep first)");
    remove_all.add_css_class("destructive-action");
    buttons.append(&remove_all);
    content.append(&buttons);

    let u = ui.clone();
    let s = state.clone();
    let files = delete_files.clone();
    let d = window.clone();
    remove_all.connect_clicked(move |_| {
        let ids: Vec<i64> = groups
            .iter()
            .flat_map(|group| group.iter().skip(1).map(|track| track.id))
            .collect();
        if ids.is_empty() {
            set_status(&u, "No duplicates to remove");
            return;
        }
        let client = s.borrow().client.clone();
        let result = client.call::<DeleteTracksResult>(
            "library.delete_tracks",
            &DeleteTracksParams {
                track_ids: ids,
                delete_files: files.is_active(),
            },
        );
        match result {
            Ok(result) => {
                d.close();
                refresh_library(&u, &s);
                refresh_playlists(&u, &s);
                refresh_queue(&u, &s);
                refresh_playlist_page(&u, &s);
                set_status(
                    &u,
                    &format!(
                        "Removed {} track(s), {} file(s)",
                        result.removed, result.deleted_files
                    ),
                );
                open_duplicates(&u, &s);
            }
            Err(error) => set_status(&u, &format!("Could not remove duplicates: {error}")),
        }
    });
    window.present();
}

fn rename_playlist_dialog(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let Some(id) = state.borrow().selected_playlist else {
        set_status(ui, "Select a playlist first");
        return;
    };
    let current = state.borrow().playlist_name.clone();
    let dialog = adw::MessageDialog::new(
        Some(&ui.window),
        Some("Rename playlist"),
        Some("Enter a new name for this playlist."),
    );
    dialog.set_modal(true);
    let entry = gtk::Entry::new();
    entry.set_text(&current);
    entry.set_activates_default(true);
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("rename", "Rename");
    dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("rename"));
    dialog.set_close_response("cancel");
    dialog.set_response_enabled("rename", !current.trim().is_empty());
    let changed_dialog = dialog.clone();
    let changed_entry = entry.clone();
    entry.connect_changed(move |_| {
        changed_dialog.set_response_enabled(
            "rename",
            !changed_entry.text().trim().is_empty(),
        );
    });
    let u = ui.clone();
    let s = state.clone();
    let e = entry.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "rename" {
            return;
        }
        let name = e.text().trim().to_string();
        if name.is_empty() {
            set_status(&u, "Enter a playlist name");
            return;
        }
        let client = s.borrow().client.clone();
        if client
            .call::<PlaylistCreateResult>(
                "playlist.rename",
                &PlaylistRenameParams { id, name },
            )
            .is_ok()
        {
            refresh_playlists(&u, &s);
            refresh_playlist_page(&u, &s);
            set_status(&u, "Playlist renamed");
        } else {
            set_status(&u, "Could not rename playlist");
        }
    });
    dialog.present();
}

fn delete_playlist_dialog(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let Some(id) = state.borrow().selected_playlist else {
        set_status(ui, "Select a playlist first");
        return;
    };
    let name = state.borrow().playlist_name.clone();
    let dialog = adw::MessageDialog::new(
        Some(&ui.window),
        Some("Delete playlist"),
        Some(&format!("Delete playlist \"{name}\"?")),
    );
    dialog.set_modal(true);
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("delete", "Delete");
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let u = ui.clone();
    let s = state.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "delete" {
            return;
        }
        let client = s.borrow().client.clone();
        if client
            .call::<serde_json::Value>(
                "playlist.delete",
                &PlaylistDeleteParams { id },
            )
            .is_ok()
        {
            {
                let mut st = s.borrow_mut();
                st.selected_playlist = None;
                st.playlist_sort = None;
            }
            choose_view(&u, &s, View::Library);
            refresh_playlists(&u, &s);
            set_status(&u, "Playlist deleted");
        } else {
            set_status(&u, "Could not delete playlist");
        }
    });
    dialog.present();
}

fn add_selected_to_playlist(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, playlist_id: i64) {
    let track_ids = {
        let st = state.borrow();
        selected_visible(&st.visible, &st.selected)
    };
    if track_ids.is_empty() {
        set_status(ui, "Select tracks from the visible results first");
        return;
    }
    let client = state.borrow().client.clone();
    let result = client.call::<serde_json::Value>(
        "playlist.add",
        &PlaylistAddParams {
            id: playlist_id,
            track_ids: track_ids.clone(),
            position: None,
        },
    );
    if result.is_ok() {
        state.borrow_mut().selected.clear();
        state.borrow_mut().selection_anchor = None;
        state.borrow_mut().selection_focus = None;
        update_selection_ui(ui, state);
        refresh_playlists(ui, state);
        refresh_playlist_page(ui, state);
        set_status(
            ui,
            &format!("Added {} track(s) to the playlist", track_ids.len()),
        );
    } else {
        set_status(ui, "Could not add selected tracks");
    }
}

fn show_context_menu(
    parent: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
    groups: Vec<Vec<MenuAction>>,
) {
    let popover = gtk::Popover::new();
    popover.set_parent(parent);
    popover.set_has_arrow(false);
    popover.add_css_class("sirius-menu");
    let rect = gdk::Rectangle::new(x.round() as i32, y.round() as i32, 1, 1);
    popover.set_pointing_to(Some(&rect));
    let menu = gtk::Box::new(gtk::Orientation::Vertical, 0);
    menu.add_css_class("context-menu");
    menu.set_size_request(220, -1);
    for (index, group) in groups.into_iter().enumerate() {
        if index > 0 {
            menu.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        for (label, enabled, action) in group {
            let button = gtk::Button::new();
            let label = gtk::Label::new(Some(&label));
            label.set_xalign(0.0);
            label.set_hexpand(true);
            button.set_child(Some(&label));
            button.set_halign(gtk::Align::Fill);
            button.add_css_class("flat");
            button.set_sensitive(enabled);
            let close = popover.clone();
            button.connect_clicked(move |_| {
                close.popdown();
                action();
            });
            menu.append(&button);
        }
    }
    popover.set_child(Some(&menu));
    popover.popup();
}

fn library_context_ids(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track_id: i64,
) -> Vec<i64> {
    let already_selected = state.borrow().selected.contains(&track_id);
    if !already_selected {
        {
            let mut st = state.borrow_mut();
            st.selected.clear();
            st.selected.insert(track_id);
            st.selection_anchor = Some(track_id);
            st.selection_focus = Some(track_id);
        }
        update_selection_ui(ui, state);
    }
    let st = state.borrow();
    selected_visible(&st.visible, &st.selected)
}

fn copy_track_selection(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track_ids: Vec<i64>,
    cut: bool,
    source_playlist: Option<i64>,
    source_entry_ids: Vec<i64>,
) {
    if track_ids.is_empty() {
        return;
    }
    let count = track_ids.len();
    state.borrow_mut().clipboard = Some(TrackClipboard {
        track_ids,
        cut,
        source_playlist,
        source_entry_ids,
    });
    set_status(
        ui,
        &if cut {
            format!("Cut {count} track(s). Right-click a playlist to paste.")
        } else {
            format!("Copied {count} track(s). Right-click a playlist to paste.")
        },
    );
}

fn paste_clipboard_into_playlist(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    playlist_id: i64,
) {
    let Some(clipboard) = state.borrow().clipboard.clone() else {
        set_status(ui, "Nothing to paste. Right-click a track and choose Cut or Copy.");
        return;
    };
    let client = state.borrow().client.clone();
    let count = clipboard.track_ids.len();
    let playlist_name = state
        .borrow()
        .playlists
        .iter()
        .find(|playlist| playlist.id == playlist_id)
        .map(|playlist| playlist.name.clone())
        .unwrap_or_else(|| "playlist".to_string());
    let result = client.call::<serde_json::Value>(
        "playlist.add",
        &PlaylistAddParams {
            id: playlist_id,
            track_ids: clipboard.track_ids.clone(),
            position: None,
        },
    );
    if result.is_err() {
        set_status(ui, "Could not paste tracks into the playlist");
        return;
    }
    if clipboard.cut {
        if let Some(source_playlist) = clipboard.source_playlist {
            if !clipboard.source_entry_ids.is_empty() {
                let _: Result<serde_json::Value, _> = client.call(
                    "playlist.remove",
                    &PlaylistRemoveParams {
                        id: source_playlist,
                        entry_ids: clipboard.source_entry_ids.clone(),
                    },
                );
            }
        }
        state.borrow_mut().clipboard = None;
    }
    refresh_playlists(ui, state);
    refresh_playlist_page(ui, state);
    set_status(
        ui,
        &format!("Pasted {count} track(s) into {playlist_name}"),
    );
}

fn remove_library_tracks(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_ids: Vec<i64>) {
    if track_ids.is_empty() {
        return;
    }
    let client = state.borrow().client.clone();
    match client.call::<DeleteTracksResult>(
        "library.delete_tracks",
        &DeleteTracksParams {
            track_ids,
            delete_files: false,
        },
    ) {
        Ok(result) => {
            refresh_library(ui, state);
            refresh_playlists(ui, state);
            refresh_queue(ui, state);
            refresh_playlist_page(ui, state);
            set_status(
                ui,
                &format!("Removed {} track(s) from the library", result.removed),
            );
        }
        Err(error) => set_status(ui, &format!("Could not remove tracks: {error}")),
    }
}

fn remove_playlist_entries(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    playlist_id: i64,
    entry_ids: Vec<i64>,
) {
    if entry_ids.is_empty() {
        return;
    }
    let client = state.borrow().client.clone();
    let result = client.call::<serde_json::Value>(
        "playlist.remove",
        &PlaylistRemoveParams {
            id: playlist_id,
            entry_ids,
        },
    );
    if result.is_ok() {
        refresh_playlist_page(ui, state);
        refresh_playlists(ui, state);
        set_status(ui, "Removed track(s) from the playlist");
    } else {
        set_status(ui, "Could not remove tracks from the playlist");
    }
}

fn add_tracks_to_queue(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_ids: Vec<i64>) {
    if track_ids.is_empty() {
        return;
    }
    let client = state.borrow().client.clone();
    let result = client.call::<serde_json::Value>(
        "queue.add",
        &QueueAddParams {
            track_ids,
            position: None,
        },
    );
    if result.is_ok() {
        refresh_queue(ui, state);
        set_status(ui, "Added track(s) to the queue");
    } else {
        set_status(ui, "Could not add tracks to the queue");
    }
}

fn add_tracks_to_playlist(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track_ids: Vec<i64>,
    playlist_id: i64,
) {
    if track_ids.is_empty() {
        return;
    }
    let client = state.borrow().client.clone();
    let count = track_ids.len();
    let result = client.call::<serde_json::Value>(
        "playlist.add",
        &PlaylistAddParams {
            id: playlist_id,
            track_ids,
            position: None,
        },
    );
    if result.is_ok() {
        refresh_playlists(ui, state);
        refresh_playlist_page(ui, state);
        set_status(ui, &format!("Added {count} track(s) to the playlist"));
    } else {
        set_status(ui, "Could not add tracks to the playlist");
    }
}

fn show_add_to_playlist_picker(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track_ids: Vec<i64>,
) {
    let (window, content) = dialog_window(&ui.window, "Add to Playlist", 360, 420, true);
    content.set_spacing(8);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    let subtitle = gtk::Label::new(Some(&format!(
        "Choose a playlist for {} selected track(s)",
        track_ids.len()
    )));
    subtitle.set_xalign(0.0);
    subtitle.add_css_class("dim");
    content.append(&subtitle);
    let playlists = state.borrow().playlists.clone();
    let list = gtk::Box::new(gtk::Orientation::Vertical, 4);
    if playlists.is_empty() {
        let empty = gtk::Label::new(Some("No playlists yet. Create one first."));
        empty.set_xalign(0.0);
        empty.add_css_class("dim");
        list.append(&empty);
    }
    for playlist in playlists {
        let button = gtk::Button::with_label(&format!("{} ({})", playlist.name, playlist.count));
        button.set_halign(gtk::Align::Fill);
        button.add_css_class("flat");
        button.add_css_class("picker-button");
        let u = ui.clone();
        let s = state.clone();
        let ids = track_ids.clone();
        let w = window.clone();
        button.connect_clicked(move |_| {
            add_tracks_to_playlist(&u, &s, ids.clone(), playlist.id);
            w.close();
        });
        list.append(&button);
    }
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&list));
    content.append(&scroll);
    window.present();
}

fn browse_library(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    field: SearchField,
    value: &str,
) {
    let value = value.trim();
    if value.is_empty() {
        set_status(ui, "Nothing to browse for this track");
        return;
    }
    {
        let mut st = state.borrow_mut();
        st.search_field = field;
        st.search = value.to_string();
        recompute_visible(&mut st);
    }
    let index = match field {
        SearchField::All => 0,
        SearchField::Album => 1,
        SearchField::Year => 2,
        SearchField::Genre => 3,
        SearchField::Title => 4,
        SearchField::Artist => 5,
    };
    ui.field_drop.set_selected(index);
    ui.search_entry.set_text(value);
    choose_view(ui, state, View::Library);
    render_library(ui, state);
    set_status(ui, &format!("Browsing {value}"));
}

fn browse_menu_actions(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track: Option<&Track>,
) -> Vec<MenuAction> {
    let genre = track.and_then(|track| track.genre.clone());
    let artist = track.and_then(|track| track.artist.clone());
    let album = track.and_then(|track| track.album.clone());
    [
        ("Browse this Genre", SearchField::Genre, genre),
        ("Browse the Artist", SearchField::Artist, artist),
        ("Browse this Album", SearchField::Album, album),
    ]
    .into_iter()
    .map(|(label, field, value)| {
        let enabled = value
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let value = value.unwrap_or_default();
        let u = ui.clone();
        let s = state.clone();
        (
            label.to_string(),
            enabled,
            Box::new(move || browse_library(&u, &s, field, &value)) as Box<dyn Fn()>,
        )
    })
    .collect()
}

fn show_library_context_menu(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    row: &gtk::ListBoxRow,
    x: f64,
    y: f64,
    track_id: i64,
) {
    let ids = library_context_ids(ui, state, track_id);
    if ids.is_empty() {
        return;
    }
    let browse_track = state
        .borrow()
        .library
        .iter()
        .find(|track| track.id == track_id)
        .cloned();
    let can_add_playlist = !state.borrow().playlists.is_empty();
    let mut groups: Vec<Vec<MenuAction>> = Vec::new();
    let mut playback: Vec<MenuAction> = Vec::new();
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = ids.clone();
        playback.push((
            "Add to Queue".into(),
            true,
            Box::new(move || add_tracks_to_queue(&u, &s, ids.clone())),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = ids.clone();
        playback.push((
            "Add to Playlist".into(),
            can_add_playlist,
            Box::new(move || show_add_to_playlist_picker(&u, &s, ids.clone())),
        ));
    }
    groups.push(playback);
    groups.push(browse_menu_actions(ui, state, browse_track.as_ref()));
    let mut clipboard: Vec<MenuAction> = Vec::new();
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = ids.clone();
        clipboard.push((
            "Cut".into(),
            true,
            Box::new(move || copy_track_selection(&u, &s, ids.clone(), true, None, Vec::new())),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = ids.clone();
        clipboard.push((
            "Copy".into(),
            true,
            Box::new(move || copy_track_selection(&u, &s, ids.clone(), false, None, Vec::new())),
        ));
    }
    groups.push(clipboard);
    let mut manage: Vec<MenuAction> = Vec::new();
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = ids.clone();
        manage.push((
            "Remove from library".into(),
            true,
            Box::new(move || remove_library_tracks(&u, &s, ids.clone())),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        manage.push((
            "Properties".into(),
            true,
            Box::new(move || open_tag_editor_for_ids(&u, &s, ids.clone())),
        ));
    }
    groups.push(manage);
    show_context_menu(row, x, y, groups);
}

fn selected_playlist_entries(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    entry_id: i64,
) -> Vec<PlaylistEntry> {
    let already_selected = state.borrow().playlist_selected.contains(&entry_id);
    if !already_selected {
        {
            let mut st = state.borrow_mut();
            st.playlist_selected.clear();
            st.playlist_selected.insert(entry_id);
            st.playlist_selection_anchor = Some(entry_id);
            st.playlist_selection_focus = Some(entry_id);
        }
        update_playlist_selection_ui(ui, state);
    }
    let st = state.borrow();
    st.playlist_entries
        .iter()
        .filter(|entry| st.playlist_selected.contains(&entry.entry_id))
        .cloned()
        .collect()
}

fn show_playlist_context_menu(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    row: &gtk::ListBoxRow,
    x: f64,
    y: f64,
    playlist_id: i64,
    entry_id: i64,
) {
    let entries = selected_playlist_entries(ui, state, entry_id);
    if entries.is_empty() {
        return;
    }
    let track_ids: Vec<i64> = entries.iter().map(|entry| entry.track.id).collect();
    let entry_ids: Vec<i64> = entries.iter().map(|entry| entry.entry_id).collect();
    let browse_track = state
        .borrow()
        .playlist_entries
        .iter()
        .find(|entry| entry.entry_id == entry_id)
        .map(|entry| entry.track.clone());
    let can_paste = state.borrow().clipboard.is_some();
    let can_add_playlist = !state.borrow().playlists.is_empty();
    let mut groups: Vec<Vec<MenuAction>> = Vec::new();
    let mut playback: Vec<MenuAction> = Vec::new();
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = track_ids.clone();
        playback.push((
            "Add to Queue".into(),
            true,
            Box::new(move || add_tracks_to_queue(&u, &s, ids.clone())),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = track_ids.clone();
        playback.push((
            "Add to Playlist".into(),
            can_add_playlist,
            Box::new(move || show_add_to_playlist_picker(&u, &s, ids.clone())),
        ));
    }
    groups.push(playback);
    groups.push(browse_menu_actions(ui, state, browse_track.as_ref()));
    let mut clipboard: Vec<MenuAction> = Vec::new();
    {
        let u = ui.clone();
        let s = state.clone();
        let track_ids = track_ids.clone();
        let entry_ids = entry_ids.clone();
        clipboard.push((
            "Cut".into(),
            true,
            Box::new(move || {
                copy_track_selection(
                    &u,
                    &s,
                    track_ids.clone(),
                    true,
                    Some(playlist_id),
                    entry_ids.clone(),
                )
            }),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let track_ids = track_ids.clone();
        let entry_ids = entry_ids.clone();
        clipboard.push((
            "Copy".into(),
            true,
            Box::new(move || {
                copy_track_selection(
                    &u,
                    &s,
                    track_ids.clone(),
                    false,
                    Some(playlist_id),
                    entry_ids.clone(),
                )
            }),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        clipboard.push((
            "Paste into this playlist".into(),
            can_paste,
            Box::new(move || paste_clipboard_into_playlist(&u, &s, playlist_id)),
        ));
    }
    groups.push(clipboard);
    let mut manage: Vec<MenuAction> = Vec::new();
    {
        let u = ui.clone();
        let s = state.clone();
        let entry_ids = entry_ids.clone();
        manage.push((
            "Remove".into(),
            true,
            Box::new(move || remove_playlist_entries(&u, &s, playlist_id, entry_ids.clone())),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let track_ids = track_ids.clone();
        manage.push((
            "Properties".into(),
            true,
            Box::new(move || open_tag_editor_for_ids(&u, &s, track_ids.clone())),
        ));
    }
    groups.push(manage);
    show_context_menu(row, x, y, groups);
}

fn show_sidebar_paste_menu(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    row: &gtk::ListBoxRow,
    x: f64,
    y: f64,
    playlist_id: i64,
    playlist_name: &str,
) {
    let can_paste = state.borrow().clipboard.is_some();
    let u = ui.clone();
    let s = state.clone();
    show_context_menu(
        row,
        x,
        y,
        vec![vec![(
            format!("Paste into {playlist_name}"),
            can_paste,
            Box::new(move || paste_clipboard_into_playlist(&u, &s, playlist_id)),
        )]],
    );
}

fn choose_view(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, view: View) {
    state.borrow_mut().view = view;
    ui.stack.set_visible_child_name(match view {
        View::Library => "library",
        View::Queue => "queue",
        View::Playlist => "playlist",
    });
    if view == View::Library && !state.borrow().liked_only {
        ui.nav_library.add_css_class("active");
    } else {
        ui.nav_library.remove_css_class("active");
    }
    if view == View::Queue {
        ui.nav_queue.add_css_class("active");
    } else {
        ui.nav_queue.remove_css_class("active");
    }
    if view == View::Playlist {
        refresh_playlist_page(ui, state);
    }
    refresh_sidebar_playlists(ui, state);
}

fn set_status(ui: &Rc<Ui>, text: &str) {
    ui.status.set_text(text);
}

fn format_time(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn mixed_text(
    tracks: &[Track],
    get: impl Fn(&Track) -> Option<String>,
) -> (String, bool) {
    let values: HashSet<Option<String>> = tracks.iter().map(|track| get(track)).collect();
    if values.len() <= 1 {
        (
            values.into_iter().next().flatten().unwrap_or_default(),
            false,
        )
    } else {
        (String::new(), true)
    }
}

fn mixed_number(tracks: &[Track], get: impl Fn(&Track) -> Option<i64>) -> (String, bool) {
    let values: HashSet<Option<i64>> = tracks.iter().map(|track| get(track)).collect();
    if values.len() <= 1 {
        (
            values
                .into_iter()
                .next()
                .flatten()
                .map(|value| value.to_string())
                .unwrap_or_default(),
            false,
        )
    } else {
        (String::new(), true)
    }
}

fn wire_navigation(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let u = ui.clone();
    let s = state.clone();
    ui.nav_library
        .connect_clicked(move |_| {
            {
                let mut st = s.borrow_mut();
                st.liked_only = false;
                recompute_visible(&mut st);
            }
            choose_view(&u, &s, View::Library);
            render_library(&u, &s);
        });
    let u = ui.clone();
    let s = state.clone();
    ui.nav_queue.connect_clicked(move |_| {
        refresh_queue(&u, &s);
        choose_view(&u, &s, View::Queue);
    });
    let u = ui.clone();
    let s = state.clone();
    ui.playlist_drop.connect_selected_notify(move |drop| {
        if s.borrow().suppress_target {
            return;
        }
        let index = drop.selected() as usize;
        let id = s
            .borrow()
            .playlists
            .get(index)
            .map(|playlist| playlist.id);
        s.borrow_mut().selection_target = id;
        update_selection_ui(&u, &s);
    });
}

fn attach_selection_keyboard(
    list: &gtk::ListBox,
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    view: View,
) {
    let u = ui.clone();
    let s = state.clone();
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed(move |controller, key, _, _| {
        let modifiers = controller.current_event_state();
        let control = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        if control {
            match key {
                gdk::Key::a | gdk::Key::A => {
                    {
                        let mut st = s.borrow_mut();
                        match view {
                            View::Library => {
                                st.selected = st.selection_order.iter().copied().collect();
                                st.selection_anchor = st.selection_order.first().copied();
                                st.selection_focus = st.selection_order.last().copied();
                            }
                            View::Playlist => {
                                st.playlist_selected =
                                    st.playlist_selection_order.iter().copied().collect();
                                st.playlist_selection_anchor =
                                    st.playlist_selection_order.first().copied();
                                st.playlist_selection_focus =
                                    st.playlist_selection_order.last().copied();
                            }
                            View::Queue => {}
                        }
                    }
                    if view == View::Library {
                        update_selection_ui(&u, &s);
                    } else if view == View::Playlist {
                        update_playlist_selection_ui(&u, &s);
                    }
                    return glib::Propagation::Stop;
                }
                gdk::Key::c | gdk::Key::C | gdk::Key::x | gdk::Key::X => {
                    let cut = matches!(key, gdk::Key::x | gdk::Key::X);
                    let (track_ids, source_playlist, entry_ids) = {
                        let st = s.borrow();
                        match view {
                            View::Library => {
                                (selected_visible(&st.visible, &st.selected), None, Vec::new())
                            }
                            View::Playlist => {
                                let entries: Vec<&PlaylistEntry> = st
                                    .playlist_entries
                                    .iter()
                                    .filter(|entry| st.playlist_selected.contains(&entry.entry_id))
                                    .collect();
                                (
                                    entries.iter().map(|entry| entry.track.id).collect(),
                                    st.selected_playlist,
                                    entries.iter().map(|entry| entry.entry_id).collect(),
                                )
                            }
                            View::Queue => (Vec::new(), None, Vec::new()),
                        }
                    };
                    copy_track_selection(
                        &u,
                        &s,
                        track_ids,
                        cut,
                        source_playlist,
                        entry_ids,
                    );
                    return glib::Propagation::Stop;
                }
                gdk::Key::v | gdk::Key::V => {
                    let target = {
                        let st = s.borrow();
                        if view == View::Playlist {
                            st.selected_playlist
                        } else if view == View::Library {
                            st.selection_target
                        } else {
                            None
                        }
                    };
                    if let Some(playlist_id) = target {
                        paste_clipboard_into_playlist(&u, &s, playlist_id);
                    } else {
                        set_status(&u, "Select a playlist before pasting");
                    }
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        let delta = match key {
            gdk::Key::Up => -1,
            gdk::Key::Down => 1,
            _ => return glib::Propagation::Proceed,
        };
        let (order, anchor, focus) = {
            let st = s.borrow();
            match view {
                View::Library => (
                    st.selection_order.clone(),
                    st.selection_anchor,
                    st.selection_focus,
                ),
                View::Playlist => (
                    st.playlist_selection_order.clone(),
                    st.playlist_selection_anchor,
                    st.playlist_selection_focus,
                ),
                View::Queue => return glib::Propagation::Proceed,
            }
        };
        if order.is_empty() {
            return glib::Propagation::Stop;
        }
        let focus = focus.unwrap_or_else(|| {
            if delta < 0 {
                *order.last().unwrap_or(&order[0])
            } else {
                order[0]
            }
        });
        let Some(focus_index) = order.iter().position(|id| *id == focus) else {
            return glib::Propagation::Stop;
        };
        let next = focus_index as i32 + delta;
        if next < 0 || next as usize >= order.len() {
            return glib::Propagation::Stop;
        }
        let next_id = order[next as usize];
        let extend = shift || control;
        {
            let mut st = s.borrow_mut();
            match view {
                View::Library => {
                    if extend {
                        let anchor = anchor.unwrap_or(next_id);
                        st.selected = range_ids(&order, anchor, next_id).into_iter().collect();
                        st.selection_anchor = Some(anchor);
                    } else {
                        st.selected.clear();
                        st.selected.insert(next_id);
                        st.selection_anchor = Some(next_id);
                    }
                    st.selection_focus = Some(next_id);
                }
                View::Playlist => {
                    if extend {
                        let anchor = anchor.unwrap_or(next_id);
                        st.playlist_selected =
                            range_ids(&order, anchor, next_id).into_iter().collect();
                        st.playlist_selection_anchor = Some(anchor);
                    } else {
                        st.playlist_selected.clear();
                        st.playlist_selected.insert(next_id);
                        st.playlist_selection_anchor = Some(next_id);
                    }
                    st.playlist_selection_focus = Some(next_id);
                }
                View::Queue => {}
            }
        }
        if view == View::Library {
            update_selection_ui(&u, &s);
            if let Some((row, _)) = u
                .library_rows
                .borrow()
                .iter()
                .find(|(_, id)| *id == next_id)
            {
                row.grab_focus();
            }
        } else if view == View::Playlist {
            update_playlist_selection_ui(&u, &s);
            if let Some((row, _)) = u
                .playlist_rows
                .borrow()
                .iter()
                .find(|(_, id)| *id == next_id)
            {
                row.grab_focus();
            }
        }
        glib::Propagation::Stop
    });
    list.add_controller(controller);
}

fn wire_library(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    play_all: &gtk::Button,
    select_all: &gtk::Button,
    clear_selection: &gtk::Button,
    edit_tags: &gtk::Button,
) {
    let u = ui.clone();
    let s = state.clone();
    ui.search_entry.connect_search_changed(move |entry| {
        {
            let mut st = s.borrow_mut();
            st.search = entry.text().to_string();
            recompute_visible(&mut st);
        }
        render_library(&u, &s);
    });
    let u = ui.clone();
    let s = state.clone();
    ui.field_drop.connect_selected_notify(move |drop| {
        {
            let mut st = s.borrow_mut();
            st.search_field = SearchField::from_index(drop.selected());
            recompute_visible(&mut st);
        }
        render_library(&u, &s);
    });
    let u = ui.clone();
    let s = state.clone();
    play_all.connect_clicked(move |_| {
        let ids: Vec<i64> = s.borrow().visible.iter().map(|track| track.id).collect();
        if ids.is_empty() {
            set_status(&u, "No tracks to play");
            return;
        }
        play_tracks(&u, &s, ids);
    });
    let u = ui.clone();
    let s = state.clone();
    select_all.connect_clicked(move |_| {
        {
            let mut st = s.borrow_mut();
            st.selected = st.selection_order.iter().copied().collect();
            st.selection_anchor = st.selection_order.first().copied();
            st.selection_focus = st.selection_order.last().copied();
        }
        update_selection_ui(&u, &s);
        u.library_list.grab_focus();
    });
    let u = ui.clone();
    let s = state.clone();
    clear_selection.connect_clicked(move |_| {
        {
            let mut st = s.borrow_mut();
            st.selected.clear();
            st.selection_anchor = None;
            st.selection_focus = None;
        }
        update_selection_ui(&u, &s);
        u.library_list.grab_focus();
    });
    let u = ui.clone();
    let s = state.clone();
    edit_tags.connect_clicked(move |_| open_tag_editor(&u, &s));
    attach_selection_keyboard(&ui.library_list, ui, state, View::Library);
}

fn wire_playlists(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    play_playlist: &gtk::Button,
    export_playlist: &gtk::Button,
    rename_playlist: &gtk::Button,
    delete_playlist: &gtk::Button,
    select_all_playlist: &gtk::Button,
    clear_selection_playlist: &gtk::Button,
) {
    attach_selection_keyboard(&ui.playlist_entries_list, ui, state, View::Playlist);
    let u = ui.clone();
    let s = state.clone();
    select_all_playlist.connect_clicked(move |_| {
        {
            let mut st = s.borrow_mut();
            st.playlist_selected =
                st.playlist_selection_order.iter().copied().collect();
            st.playlist_selection_anchor =
                st.playlist_selection_order.first().copied();
            st.playlist_selection_focus =
                st.playlist_selection_order.last().copied();
        }
        update_playlist_selection_ui(&u, &s);
        u.playlist_entries_list.grab_focus();
    });
    let u = ui.clone();
    let s = state.clone();
    clear_selection_playlist.connect_clicked(move |_| {
        {
            let mut st = s.borrow_mut();
            st.playlist_selected.clear();
            st.playlist_selection_anchor = None;
            st.playlist_selection_focus = None;
        }
        update_playlist_selection_ui(&u, &s);
        u.playlist_entries_list.grab_focus();
    });
    let u = ui.clone();
    let s = state.clone();
    ui.new_playlist_entry.connect_activate(move |entry| {
        create_playlist(&u, &s, entry);
    });
    let u = ui.clone();
    let s = state.clone();
    play_playlist.connect_clicked(move |_| {
        let ids: Vec<i64> = s
            .borrow()
            .playlist_entries
            .iter()
            .map(|entry| entry.track.id)
            .collect();
        if ids.is_empty() {
            set_status(&u, "Playlist is empty");
        } else {
            play_tracks(&u, &s, ids);
        }
    });
    let u = ui.clone();
    let s = state.clone();
    export_playlist.connect_clicked(move |_| export_playlist_file(&u, &s));
    let u = ui.clone();
    let s = state.clone();
    rename_playlist.connect_clicked(move |_| rename_playlist_dialog(&u, &s));
    let u = ui.clone();
    let s = state.clone();
    delete_playlist.connect_clicked(move |_| delete_playlist_dialog(&u, &s));
    let u = ui.clone();
    let s = state.clone();
    ui.add_selected.connect_clicked(move |_| {
        let target = s.borrow().selection_target;
        if let Some(target) = target {
            add_selected_to_playlist(&u, &s, target);
        } else {
            set_status(&u, "Create a playlist first");
        }
    });
}

fn create_playlist(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, entry: &gtk::Entry) {
    let name = entry.text().trim().to_string();
    if name.is_empty() {
        set_status(ui, "Enter a playlist name");
        return;
    }
    let client = state.borrow().client.clone();
    match client.call::<PlaylistCreateResult>(
        "playlist.create",
        &PlaylistCreateParams { name },
    ) {
        Ok(created) => {
            entry.set_text("");
            state.borrow_mut().selection_target = Some(created.id);
            refresh_playlists(ui, state);
            set_status(ui, &format!("Created playlist {}", created.name));
        }
        Err(error) => set_status(ui, &format!("Could not create playlist: {error}")),
    }
}

fn wire_queue(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, clear_queue: &gtk::Button) {
    let u = ui.clone();
    let s = state.clone();
    clear_queue.connect_clicked(move |_| {
        let client = s.borrow().client.clone();
        let _: Result<serde_json::Value, _> = client.call("queue.clear", &QueueClearParams {});
        refresh_queue(&u, &s);
    });
}

fn wire_sidebar(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    window: &adw::ApplicationWindow,
    refresh_button: &gtk::Button,
    add_folder_button: &gtk::Button,
    rescan_button: &gtk::Button,
    create_playlist_button: &gtk::Button,
    duplicates_button: &gtk::Button,
    settings_button: &gtk::Button,
) {
    let u = ui.clone();
    let s = state.clone();
    refresh_button.connect_clicked(move |_| {
        refresh_library(&u, &s);
        refresh_playlists(&u, &s);
        refresh_queue(&u, &s);
        refresh_player(&u, &s);
    });
    let u = ui.clone();
    let s = state.clone();
    create_playlist_button.connect_clicked(move |_| {
        let entry = u.new_playlist_entry.clone();
        create_playlist(&u, &s, &entry);
    });
    let u = ui.clone();
    let s = state.clone();
    let parent = window.clone();
    add_folder_button.connect_clicked(move |_| add_folder(&u, &s, &parent));
    let u = ui.clone();
    let s = state.clone();
    rescan_button.connect_clicked(move |_| rescan_library(&u, &s));
    let u = ui.clone();
    let s = state.clone();
    duplicates_button.connect_clicked(move |_| open_duplicates(&u, &s));
    let u = ui.clone();
    let s = state.clone();
    settings_button.connect_clicked(move |_| open_settings(&u, &s));
}

fn wire_player(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    previous: &gtk::Button,
    next: &gtk::Button,
    play_button: &gtk::Button,
    shuffle_button: &gtk::ToggleButton,
) {
    let u = ui.clone();
    let s = state.clone();
    play_button.connect_clicked(move |_| {
        let client = s.borrow().client.clone();
        let playing = s.borrow().playing;
        let result: Result<serde_json::Value, _> = if playing {
            client.call("player.pause", &EmptyParams {})
        } else {
            client.call("player.play", &PlayerPlayParams { track_id: None })
        };
        if let Err(error) = result {
            set_status(&u, &format!("Playback failed: {error}"));
        }
        refresh_player(&u, &s);
    });
    let u = ui.clone();
    let s = state.clone();
    previous.connect_clicked(move |_| {
        let client = s.borrow().client.clone();
        let _: Result<serde_json::Value, _> = client.call("player.previous", &EmptyParams {});
        refresh_player(&u, &s);
    });
    let u = ui.clone();
    let s = state.clone();
    next.connect_clicked(move |_| {
        let client = s.borrow().client.clone();
        let _: Result<serde_json::Value, _> = client.call("player.next", &EmptyParams {});
        refresh_player(&u, &s);
    });
    let s = state.clone();
    shuffle_button.connect_toggled(move |button| {
        let enabled = button.is_active();
        if s.borrow().shuffle == enabled {
            return;
        }
        s.borrow_mut().shuffle = enabled;
        let client = s.borrow().client.clone();
        let _: Result<serde_json::Value, _> = client.call(
            "queue.set_shuffle",
            &QueueSetShuffleParams { enabled },
        );
    });
    let u = ui.clone();
    let s = state.clone();
    ui.volume.connect_value_changed(move |scale| {
        let client = s.borrow().client.clone();
        let _: Result<serde_json::Value, _> = client.call(
            "player.volume",
            &PlayerVolumeParams {
                volume: scale.value(),
            },
        );
        let _ = &u;
    });
    let u = ui.clone();
    let s = state.clone();
    ui.progress.connect_change_value(move |_, _, value| {
        let duration = s.borrow().duration_ms;
        if duration > 0 {
            {
                let mut st = s.borrow_mut();
                st.seeking = true;
                st.seek_grace = 5;
            }
            let client = s.borrow().client.clone();
            let _: Result<serde_json::Value, _> = client.call_value(
                "player.seek",
                serde_json::json!({ "position_ms": value as i64 }),
            );
        }
        let _ = &u;
        glib::Propagation::Proceed
    });
}

fn wire_events(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, events: Receiver<Event>) {
    let ui = ui.clone();
    let state = state.clone();
    glib::timeout_add_local(Duration::from_millis(80), move || {
        let mut pending = Vec::new();
        while let Ok(event) = events.try_recv() {
            pending.push(event);
        }
        for event in pending {
            match event.method.as_str() {
                "player.position" => {
                    let duration = state.borrow().duration_ms;
                    if let Some(position) = event
                        .params
                        .get("position_ms")
                        .and_then(serde_json::Value::as_i64)
                    {
                        let mut st = state.borrow_mut();
                        if st.seeking {
                            if st.seek_grace > 0 {
                                st.seek_grace -= 1;
                            }
                            if st.seek_grace == 0 {
                                st.seeking = false;
                            }
                        }
                        let seeking = st.seeking;
                        st.position_ms = position;
                        drop(st);
                        if !seeking {
                            update_position(&ui, position, duration);
                        }
                    }
                }
                "player.state" => refresh_player(&ui, &state),
                "playlist.changed" => {
                    refresh_playlists(&ui, &state);
                }
                "queue.changed" => refresh_queue(&ui, &state),
                "visualizer.bands" => {
                    if let Some(values) = event
                        .params
                        .get("bands")
                        .and_then(serde_json::Value::as_array)
                    {
                        *ui.visualizer_bands.borrow_mut() = values
                            .iter()
                            .filter_map(serde_json::Value::as_f64)
                            .map(|value| value as f32)
                            .collect();
                        ui.visualizer.queue_draw();
                    }
                }
                "scan" => {
                    let scan_state = event
                        .params
                        .get("state")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("scanning");
                    set_status(&ui, &format!("Library {scan_state}"));
                    if scan_state == "complete" || scan_state == "failed" {
                        refresh_library(&ui, &state);
                        refresh_playlists(&ui, &state);
                    }
                }
                _ => {}
            }
        }
        if !state.borrow().client.is_connected() {
            set_status(&ui, "Daemon connection lost");
        }
        ControlFlow::Continue
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visualizer_peak_normalizes_quiet_bands() {
        let heights = visualizer_heights(&[0.4, 0.1, 0.0], 64.0);
        assert_eq!(heights.len(), 3);
        assert!((heights[0] - 60.0).abs() < 0.01);
        assert!((heights[1] - 30.0).abs() < 0.01);
        assert_eq!(heights[2], 1.0);
    }
}

#[cfg(test)]
mod theme_overlay_tests {
    use super::{bundled_theme, find_theme_directory_overlay_in};
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "bellatrix-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn bundled_overlays_cover_supported_themes() {
        for theme in [
            "Sweet",
            "Sweet-Ambar",
            "Sweet-Ambar-Blue",
            "Sweet-Ambar-Blue-Dark",
            "Sweet-Dark",
            "Sweet-mars",
            "Space-dark",
        ] {
            assert!(bundled_theme(theme, true).is_some(), "{theme} dark");
        }
        assert!(bundled_theme("Sweet", false).is_some());
        assert!(bundled_theme("Space-dark", false).is_some());
        assert!(bundled_theme("Not-A-Theme", true).is_none());
    }

    #[test]
    fn theme_directory_overlay_prefers_requested_mode() {
        let root = temp_dir("overlays");
        let overlay_dir = root.join("themes/Sweet-Test/libadwaita");
        std::fs::create_dir_all(&overlay_dir).unwrap();
        let dark = overlay_dir.join("dark.css");
        let light = overlay_dir.join("light.css");
        std::fs::write(&dark, "/* dark */").unwrap();
        std::fs::write(&light, "/* light */").unwrap();
        let theme_dirs = vec![root.join("themes")];

        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", true),
            Some(dark.clone())
        );
        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", false),
            Some(light)
        );
        std::fs::remove_file(overlay_dir.join("light.css")).unwrap();
        assert_eq!(
            find_theme_directory_overlay_in(&theme_dirs, "Sweet-Test", false),
            Some(dark)
        );
        assert!(find_theme_directory_overlay_in(&theme_dirs, "../Sweet-Test", false).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }
}
