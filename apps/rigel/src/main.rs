use gtk4 as gtk;
use gtk4::gdk;
use gtk4::gio::prelude::ListModelExt;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use glib::ControlFlow;
use libadwaita as adw;
mod mpris;
use libadwaita::prelude::*;

use sirius_audio_client::Client;
use sirius_audio_protocol::library::{
    AddRootParams, ArtParams, ArtResult, DeleteTracksParams, DeleteTracksResult,
    LibraryRootsResult, LikedParams, LikedResult, RemoveRootParams, SetLikedParams, TagFields,
    UpdateTagsParams, UpdateTagsResult,
};
use sirius_audio_protocol::methods::{SearchParams, SearchResult, Track};
use sirius_audio_protocol::player::{
    PlayerPlayParams, PlayerPlayResult, PlayerStateParams, PlayerStateResult, PlayerToggleResult,
    PlayerVolumeParams, PlayerVolumeResult,
};
use sirius_audio_protocol::playlist::{
    PlaylistAddParams, PlaylistCreateFromQueueParams, PlaylistCreateParams,
    PlaylistCreateResult, PlaylistEntry, PlaylistExportQueueParams, PlaylistExportResult,
    PlaylistGetParams, PlaylistGetResult, PlaylistListResult, PlaylistRemoveParams,
    PlaylistSummary,
};
use sirius_audio_protocol::queue::{
    QueueAddParams, QueueAddResult, QueueClearParams, QueueGetResult, QueueItem,
    QueueRemoveParams, QueueReorderParams, QueueReorderResult, QueueSetShuffleParams,
};
use sirius_audio_protocol::{EmptyParams, Event};

const WINDOW_PERCENTAGES: [u32; 5] = [80, 90, 100, 110, 120];
const NOW_PLAYING_ART_SIZE: i32 = 280;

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

type MenuAction = (String, bool, Box<dyn Fn()>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowView {
    Library,
    Playlist,
    Queue,
    Liked,
}

#[derive(Clone)]
struct TrackClipboard {
    track_ids: Vec<i64>,
    cut: bool,
    source_playlist: Option<i64>,
    source_queue: bool,
    source_entry_ids: Vec<i64>,
}

struct State {
    client: Client,
    current: Option<Track>,
    queue: Vec<QueueItem>,
    library: Vec<Track>,
    selected: HashSet<i64>,
    selection_row_view: Option<RowView>,
    selection_order: Vec<i64>,
    selection_target: Option<i64>,
    playlists: Vec<PlaylistSummary>,
    show_library: bool,
    show_playlists: bool,
    show_liked: bool,
    liked: HashSet<i64>,
    playlist_name: Option<String>,
    playlist_id: Option<i64>,
    playlist_entries: Vec<PlaylistEntry>,
    search_query: String,
    clipboard: Option<TrackClipboard>,
    playing: bool,
    duration_ms: i64,
    seeking: bool,
    seek_grace: u8,
    art_id: Option<String>,
}

struct Ui {
    window: adw::ApplicationWindow,
    art: gtk::Image,
    title: gtk::Label,
    artist: gtk::Label,
    album: gtk::Label,
    elapsed: gtk::Label,
    remaining: gtk::Label,
    progress: gtk::Scale,
    play_button: gtk::Button,
    playlist_list: gtk::ListBox,
    track_view: gtk::ColumnView,
    track_selection: gtk::MultiSelection,
    track_sort_model: gtk::SortListModel,
    track_store: gtk::gio::ListStore,
    view_stack: gtk::Stack,
    track_model_updating: Cell<bool>,
    track_sort_view: Cell<Option<RowView>>,
    library_sort: RefCell<Option<(gtk::ColumnViewColumn, gtk::SortType)>>,
    list_header: gtk::Label,
    status: gtk::Label,
    volume: gtk::Scale,
    queue_count: gtk::Label,
    queue_actions: gtk::Box,
    queue_save: gtk::Button,
    queue_clear: gtk::Button,
    queue_export: gtk::Button,
    selection_label: gtk::Label,
    playlist_drop: gtk::DropDown,
    search_entry: gtk::SearchEntry,
}

fn main() -> glib::ExitCode {
    if std::env::args().any(|arg| arg == "--version") {
        println!("rigel {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    let app = adw::Application::builder()
        .application_id("org.siriusos.Rigel")
        .build();
    app.connect_activate(activate);
    app.run()
}

fn activate(app: &adw::Application) {
    if let Some(window) = app
        .windows()
        .into_iter()
        .find(|window| window.title().is_some_and(|title| title.as_str() == "Rigel"))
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
    let liked = load_liked(&client).unwrap_or_default();
    mpris::spawn(client.clone());
    let (tray_sender, tray_receiver) = std::sync::mpsc::channel();
    sirius_audio_tray::spawn(
        "sirius-audio-rigel",
        "Rigel",
        "org.siriusos.Rigel",
        tray_sender,
    );
    let state = Rc::new(RefCell::new(State {
        client: client.clone(),
        current: None,
        queue: Vec::new(),
        library: Vec::new(),
        selected: HashSet::new(),
        selection_row_view: None,
        selection_order: Vec::new(),
        selection_target: None,
        playlists: Vec::new(),
        show_library: false,
        show_playlists: false,
        show_liked: false,
        liked,
        playlist_name: None,
        playlist_id: None,
        playlist_entries: Vec::new(),
        search_query: String::new(),
        clipboard: None,
        playing: false,
        duration_ms: 0,
        seeking: false,
        seek_grace: 0,
        art_id: None,
    }));

    let (window_width, window_height) = load_window_size()
        .or_else(|| window_size_for_percent(100))
        .unwrap_or((1080, 760));
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Rigel")
        .default_width(window_width)
        .default_height(window_height)
        .resizable(true)
        .build();
    window.set_size_request(520, 520);
    let escape = gtk::EventControllerKey::new();
    let escape_window = window.clone();
    escape.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            escape_window.unmaximize();
            escape_window.set_fullscreened(false);
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.add_controller(escape);
    let hide_on_close = window.clone();
    window.connect_close_request(move |_| {
        hide_on_close.set_visible(false);
        glib::Propagation::Stop
    });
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

    install_system_theme_matching();
    install_css();
    apply_theme_color_scheme();
    let art = gtk::Image::new();
    art.set_pixel_size(NOW_PLAYING_ART_SIZE);
    art.set_halign(gtk::Align::Center);
    art.set_valign(gtk::Align::Center);
    art.set_hexpand(false);
    art.set_vexpand(false);
    art.add_css_class("album-art");
    let art_frame = gtk::AspectFrame::new(0.5, 0.5, 1.0, false);
    art_frame.set_size_request(NOW_PLAYING_ART_SIZE, NOW_PLAYING_ART_SIZE);
    art_frame.set_halign(gtk::Align::Center);
    art_frame.set_hexpand(false);
    art_frame.set_vexpand(false);
    art_frame.set_child(Some(&art));

    let title = gtk::Label::new(None);
    title.add_css_class("track-title");
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.set_max_width_chars(20);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let artist = gtk::Label::new(None);
    artist.add_css_class("track-artist");
    artist.set_xalign(0.0);
    artist.set_max_width_chars(28);
    artist.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let album = gtk::Label::new(None);
    album.add_css_class("track-album");
    album.set_xalign(0.0);
    album.set_max_width_chars(28);
    album.set_ellipsize(gtk::pango::EllipsizeMode::End);

    let elapsed = gtk::Label::new(Some("0:00"));
    elapsed.add_css_class("time");
    let remaining = gtk::Label::new(Some("0:00"));
    remaining.add_css_class("time");
    remaining.set_xalign(1.0);
    let progress = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
    progress.set_draw_value(false);
    progress.set_hexpand(true);
    progress.set_sensitive(false);

    let prev = gtk::Button::from_icon_name("media-skip-backward-symbolic");
    prev.add_css_class("transport");
    let play_button = gtk::Button::from_icon_name("media-playback-start-symbolic");
    play_button.add_css_class("play-button");
    let next = gtk::Button::from_icon_name("media-skip-forward-symbolic");
    next.add_css_class("transport");
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    controls.set_halign(gtk::Align::Center);
    controls.append(&prev);
    controls.append(&play_button);
    controls.append(&next);
    let shuffle_button = gtk::ToggleButton::builder()
        .icon_name("media-playlist-shuffle-symbolic")
        .tooltip_text("Shuffle playback")
        .build();
    shuffle_button.add_css_class("transport");
    controls.append(&shuffle_button);

    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
    volume.set_value(0.8);
    volume.set_draw_value(false);
    volume.set_size_request(110, -1);
    let volume_icon = gtk::Image::from_icon_name("audio-volume-medium-symbolic");
    let volume_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    volume_row.set_halign(gtk::Align::Center);
    volume_row.append(&volume_icon);
    volume_row.append(&volume);

    let now_panel = gtk::Box::new(gtk::Orientation::Vertical, 8);
    now_panel.add_css_class("now-panel");
    now_panel.set_valign(gtk::Align::Start);
    now_panel.append(&art_frame);
    now_panel.append(&title);
    now_panel.append(&artist);
    now_panel.append(&album);

    let progress_row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    progress_row.set_hexpand(true);
    progress_row.append(&elapsed);
    progress_row.append(&progress);
    progress_row.append(&remaining);

    let dock = gtk::Box::new(gtk::Orientation::Horizontal, 16);
    dock.add_css_class("dock");
    dock.append(&progress_row);
    dock.append(&controls);
    dock.append(&volume_row);

    let queue_count = gtk::Label::new(None);
    queue_count.add_css_class("dim");
    let list_header = gtk::Label::new(Some("Up next"));
    list_header.add_css_class("section-title");
    list_header.set_xalign(0.0);
    let queue_save = gtk::Button::from_icon_name("document-save-symbolic");
    queue_save.add_css_class("flat");
    queue_save.set_tooltip_text(Some("Save the current queue as a playlist"));
    queue_save.set_sensitive(false);
    let queue_clear = gtk::Button::from_icon_name("edit-clear-all-symbolic");
    queue_clear.add_css_class("flat");
    queue_clear.set_tooltip_text(Some("Clear the queue and stop playback"));
    queue_clear.set_sensitive(false);
    let queue_export = gtk::Button::with_label("Export playlist…");
    queue_export.set_sensitive(false);
    let queue_library = gtk::Button::with_label("Open in Library");
    let queue_export_content = gtk::Box::new(gtk::Orientation::Vertical, 4);
    queue_export_content.set_margin_top(6);
    queue_export_content.set_margin_bottom(6);
    queue_export_content.set_margin_start(6);
    queue_export_content.set_margin_end(6);
    queue_export_content.append(&queue_export);
    queue_export_content.append(&queue_library);
    let queue_export_popover = gtk::Popover::new();
    queue_export_popover.set_child(Some(&queue_export_content));
    let queue_menu = gtk::MenuButton::new();
    queue_menu.set_icon_name("open-menu-symbolic");
    queue_menu.set_tooltip_text(Some("More queue actions"));
    queue_menu.set_popover(Some(&queue_export_popover));
    let queue_actions = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    queue_actions.set_visible(false);
    queue_actions.append(&queue_save);
    queue_actions.append(&queue_clear);
    queue_actions.append(&queue_menu);
    let queue_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    queue_header.append(&list_header);
    queue_header.append(&queue_count);
    queue_header.append(&queue_actions);
    queue_header.set_hexpand(true);
    let search_entry = gtk::SearchEntry::new();
    search_entry.set_placeholder_text(Some("Search library"));
    search_entry.set_width_chars(14);
    queue_header.append(&search_entry);

    let playlist_list = gtk::ListBox::new();
    playlist_list.set_selection_mode(gtk::SelectionMode::None);
    playlist_list.set_focusable(true);
    playlist_list.add_css_class("track-list");
    let playlist_scroller = gtk::ScrolledWindow::new();
    playlist_scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    playlist_scroller.set_vexpand(true);
    playlist_scroller.set_child(Some(&playlist_list));

    let track_store = gtk::gio::ListStore::new::<glib::BoxedAnyObject>();
    let track_sort_model =
        gtk::SortListModel::new(Some(track_store.clone()), None::<gtk::Sorter>);
    let track_selection = gtk::MultiSelection::new(Some(track_sort_model.clone()));
    let track_view = gtk::ColumnView::new(Some(track_selection.clone()));
    track_view.set_focusable(true);
    track_view.set_single_click_activate(false);
    track_view.set_hexpand(true);
    track_view.set_vexpand(true);
    track_view.add_css_class("track-list");
    let track_sorter = track_view.sorter();
    track_sort_model.set_sorter(track_sorter.as_ref());
    let track_scroller = gtk::ScrolledWindow::new();
    track_scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    track_scroller.set_vexpand(true);
    track_scroller.set_child(Some(&track_view));

    let view_stack = gtk::Stack::new();
    view_stack.set_vexpand(true);
    view_stack.add_named(&track_scroller, Some("tracks"));
    view_stack.add_named(&playlist_scroller, Some("playlists"));
    view_stack.set_visible_child_name("tracks");

    let status = gtk::Label::new(Some("Connected to Sirius Audio"));
    status.add_css_class("status");
    status.set_xalign(0.0);

    let selection_label = gtk::Label::new(Some("Select with Ctrl/Shift-click"));
    selection_label.add_css_class("dim");
    selection_label.set_xalign(0.0);
    let playlist_drop = gtk::DropDown::from_strings(&["No playlists"]);
    let add_selected = gtk::Button::with_label("Add selected");
    let selection_bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    selection_bar.append(&selection_label);
    selection_bar.append(&playlist_drop);
    selection_bar.append(&add_selected);
    let right = gtk::Box::new(gtk::Orientation::Vertical, 10);
    right.add_css_class("queue-pane");
    right.set_hexpand(true);
    right.append(&queue_header);
    right.append(&selection_bar);
    right.append(&view_stack);
    right.append(&status);

    let main_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    main_row.set_hexpand(true);
    main_row.set_vexpand(true);
    main_row.append(&now_panel);
    main_row.append(&right);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.set_hexpand(true);
    root.set_vexpand(true);
    root.append(&main_row);
    root.append(&dock);

    let header = adw::HeaderBar::new();
    let title_widget = adw::WindowTitle::new("Rigel", "Sirius Audio");
    header.set_title_widget(Some(&title_widget));
    let library_button = gtk::Button::from_icon_name("folder-music-symbolic");
    library_button.set_tooltip_text(Some("Library"));
    let liked_button = gtk::Button::from_icon_name("starred-symbolic");
    liked_button.set_tooltip_text(Some("Liked Songs"));
    let settings_button = gtk::Button::from_icon_name("emblem-system-symbolic");
    settings_button.set_tooltip_text(Some("Settings"));
    header.pack_start(&library_button);
    header.pack_start(&liked_button);
    header.pack_end(&settings_button);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&root));
    window.set_content(Some(&toolbar));

    let responsive_queue = right.clone();
    let responsive_main_row = main_row.clone();
    let responsive_volume = volume_row.clone();
    let responsive_window = window.clone();
    glib::timeout_add_local(Duration::from_millis(200), move || {
        let width = responsive_window.width();
        if width <= 0 {
            return ControlFlow::Continue;
        }
        let compact = width < 840;
        responsive_queue.set_visible(!compact);
        responsive_main_row.set_hexpand(!compact);
        responsive_main_row.set_halign(if compact {
            gtk::Align::Center
        } else {
            gtk::Align::Fill
        });
        responsive_volume.set_visible(width >= 700);
        ControlFlow::Continue
    });

    let saved_size = Rc::new(RefCell::new(Some((window_width, window_height))));
    let size_window = window.clone();
    glib::timeout_add_local(Duration::from_millis(500), move || {
        if size_window.is_maximized() || size_window.is_fullscreen() {
            return ControlFlow::Continue;
        }
        let size = (size_window.width(), size_window.height());
        if size.0 >= 900 && size.1 >= 600 && *saved_size.borrow() != Some(size) {
            *saved_size.borrow_mut() = Some(size);
            save_window_size(size.0, size.1);
        }
        ControlFlow::Continue
    });

    let ui = Rc::new(Ui {
        window: window.clone(),
        art,
        title: title.clone(),
        artist: artist.clone(),
        album: album.clone(),
        elapsed: elapsed.clone(),
        remaining: remaining.clone(),
        progress: progress.clone(),
        play_button: play_button.clone(),
        playlist_list: playlist_list.clone(),
        track_view: track_view.clone(),
        track_selection: track_selection.clone(),
        track_sort_model: track_sort_model.clone(),
        track_store: track_store.clone(),
        view_stack: view_stack.clone(),
        track_model_updating: Cell::new(false),
        track_sort_view: Cell::new(None),
        library_sort: RefCell::new(None),
        list_header: list_header.clone(),
        status: status.clone(),
        volume: volume.clone(),
        queue_count: queue_count.clone(),
        queue_actions: queue_actions.clone(),
        queue_save: queue_save.clone(),
        queue_clear: queue_clear.clone(),
        queue_export: queue_export.clone(),
        selection_label: selection_label.clone(),
        playlist_drop: playlist_drop.clone(),
        search_entry: search_entry.clone(),
    });

    wire_controls(&ui, &state);
    wire_events(&ui, &state, window.clone());
    wire_queue_actions(&ui, &state, &queue_export_popover, &queue_library);
    install_track_columns(&ui, &state);
    refresh(&ui, &state);

    let liked_button_state = state.clone();
    let liked_button_ui = ui.clone();
    liked_button.connect_clicked(move |_| {
        open_liked_songs(&liked_button_ui, &liked_button_state);
    });

    let button_state = state.clone();
    let button_ui = ui.clone();
    library_button.connect_clicked(move |_| {
        let show_playlists = {
            let mut state = button_state.borrow_mut();
            if state.show_library {
                state.show_library = false;
                state.show_playlists = true;
            } else if state.show_playlists {
                state.show_playlists = false;
            } else {
                state.show_library = true;
                state.show_playlists = false;
            }
            state.show_liked = false;
            state.playlist_name = None;
            state.playlist_id = None;
            state.playlist_entries.clear();
            state.show_playlists
        };
        if show_playlists {
            refresh(&button_ui, &button_state);
        } else {
            render_list(&button_ui, &button_state);
        }
    });
    let target_state = state.clone();
    playlist_drop.connect_selected_notify(move |drop| {
        let index = drop.selected() as usize;
        let id = target_state
            .borrow()
            .playlists
            .get(index)
            .map(|playlist| playlist.id);
        target_state.borrow_mut().selection_target = id;
    });
    let add_state = state.clone();
    let add_ui = ui.clone();
    add_selected.connect_clicked(move |_| {
        let (target, track_ids) = {
            let state = add_state.borrow();
            let target = state
                .selection_target
                .or_else(|| state.playlists.first().map(|playlist| playlist.id));
            let ids: Vec<i64> = state
                .selection_order
                .iter()
                .copied()
                .filter(|id| state.selected.contains(id))
                .collect();
            (target, ids)
        };
        let Some(target) = target else {
            set_status(&add_ui, "Create a playlist first");
            return;
        };
        if track_ids.is_empty() {
            set_status(&add_ui, "Select tracks with Ctrl or Shift");
            return;
        }
        let client = add_state.borrow().client.clone();
        let result = client.call::<serde_json::Value>(
            "playlist.add",
            &PlaylistAddParams {
                id: target,
                track_ids: track_ids.clone(),
                position: None,
            },
        );
        if result.is_ok() {
            let mut state = add_state.borrow_mut();
            state.selected.clear();
            drop(state);
            set_status(
                &add_ui,
                &format!("Added {} track(s) to playlist", track_ids.len()),
            );
            refresh(&add_ui, &add_state);
        } else {
            set_status(&add_ui, "Could not add selected tracks");
        }
    });
    let settings_state = state.clone();
    let settings_window = window.clone();
    let settings_ui = ui.clone();
    settings_button
        .connect_clicked(move |_| open_settings(&settings_window, &settings_state, &settings_ui));
    let search_state = state.clone();
    let search_ui = ui.clone();
    let shuffle_state = state.clone();
    shuffle_button.connect_toggled(move |button| {
        let client = shuffle_state.borrow().client.clone();
        let _: Result<serde_json::Value, _> = client.call(
            "queue.set_shuffle",
            &QueueSetShuffleParams {
                enabled: button.is_active(),
            },
        );
    });
    search_entry.connect_search_changed(move |entry| {
        let query = entry.text().to_string();
        run_library_search(&search_ui, &search_state, &query);
    });
    window.present();
}

fn apply_theme_color_scheme() {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::Default);
}

fn install_css() {
    let css = r#"
    window { background-color: @window_bg_color; color: @window_fg_color; }
    .now-panel { padding: 12px 16px; }
    .album-art { border-radius: 12px; background-color: @card_bg_color; }
    .track-title { font-size: 22px; font-weight: 800; color: @window_fg_color; }
    .track-artist { font-size: 14px; color: alpha(@window_fg_color, 0.7); }
    .track-album { font-size: 13px; color: alpha(@window_fg_color, 0.55); }
    .time { font-size: 11px; color: alpha(@window_fg_color, 0.7); font-feature-settings: "tnum"; }
    .transport { background: transparent; border: none; box-shadow: none; min-width: 34px; min-height: 34px; }
    .play-button { min-width: 44px; min-height: 44px; border-radius: 22px; background-color: @accent_bg_color; color: @accent_fg_color; }
    .section-title { font-size: 12px; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; color: alpha(@window_fg_color, 0.65); }
    .dim { font-size: 11px; color: alpha(@window_fg_color, 0.55); }
    .status { font-size: 11px; color: alpha(@window_fg_color, 0.55); padding-top: 4px; }
    headerbar { background-color: @headerbar_bg_color; color: @headerbar_fg_color; border-bottom: 1px solid alpha(@window_fg_color, 0.15); box-shadow: none; }
    .queue-pane { background-color: transparent; border-left: 1px solid alpha(@window_fg_color, 0.15); padding: 18px 20px; }
    .dock { background-color: transparent; border-top: 1px solid alpha(@window_fg_color, 0.15); padding: 4px 16px; }
    .track-list { background: transparent; font-size: 11pt; }
    .track-row { padding: 8px 10px; border-radius: 8px; }
    .track-row:hover { background-color: alpha(@accent_bg_color, 0.08); }
    .track-row.selected { background-color: alpha(@accent_bg_color, 0.25); }
    .track-cell { font-size: 11pt; font-weight: 400; }
    .playlist-button { padding: 0; background: transparent; }
    .like-button { min-width: 24px; min-height: 24px; padding: 0; color: alpha(@window_fg_color, 0.45); }
    .like-button.liked { color: @accent_color; }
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
    if let Some(display) = gtk::gdk::Display::default() {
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

fn open_settings(parent: &adw::ApplicationWindow, state: &Rc<RefCell<State>>, ui: &Rc<Ui>) {
    let (window, content) = dialog_window(parent, "Rigel settings", 560, 620, false);
    content.set_spacing(12);
    content.set_margin_top(18);
    content.set_margin_bottom(18);
    content.set_margin_start(18);
    content.set_margin_end(18);

    let status = gtk::Label::new(Some(""));
    status.set_xalign(0.0);
    status.add_css_class("dim");

    let roots_title = gtk::Label::new(Some("Music folders"));
    roots_title.set_xalign(0.0);
    roots_title.add_css_class("section-title");
    content.append(&roots_title);

    let roots_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    if let Ok(result) = state
        .borrow()
        .client
        .call::<LibraryRootsResult>("library.roots", &EmptyParams {})
    {
        for root in result.roots {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let path = gtk::Label::new(Some(&root.path));
            path.set_xalign(0.0);
            path.set_hexpand(true);
            row.append(&path);
            let rescan = gtk::Button::with_label("Rescan");
            let rescan_path = root.path.clone();
            let rescan_client = state.borrow().client.clone();
            let rescan_status = status.clone();
            rescan.connect_clicked(move |_| {
                let _: Result<serde_json::Value, _> = rescan_client.call(
                    "library.scan",
                    &sirius_audio_protocol::methods::ScanParams {
                        path: Some(rescan_path.clone()),
                        full: None,
                    },
                );
                rescan_status.set_text("Scan started");
            });
            row.append(&rescan);
            let remove = gtk::Button::with_label("Remove");
            remove.add_css_class("destructive-action");
            let remove_path = root.path.clone();
            let remove_client = state.borrow().client.clone();
            let remove_status = status.clone();
            let remove_ui = ui.clone();
            let remove_state = state.clone();
            let remove_row = row.clone();
            let remove_box = roots_box.clone();
            remove.connect_clicked(move |_| {
                let result: Result<serde_json::Value, _> = remove_client.call(
                    "library.remove_root",
                    &RemoveRootParams {
                        path: remove_path.clone(),
                        purge: Some(true),
                    },
                );
                if result.is_ok() {
                    remove_box.remove(&remove_row);
                    remove_status.set_text("Removed folder and its tracks");
                } else {
                    remove_status.set_text("Could not remove folder");
                }
                refresh(&remove_ui, &remove_state);
            });
            row.append(&remove);
            roots_box.append(&row);
        }
    }
    content.append(&roots_box);

    let add_button = gtk::Button::with_label("Add music folder");
    let add_client = state.borrow().client.clone();
    let add_status = status.clone();
    let add_parent = window.clone();
    add_button.connect_clicked(move |_| {
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Add music folders");
        dialog.set_modal(true);
        let client = add_client.clone();
        let status = add_status.clone();
        let parent = add_parent.clone();
        dialog.select_multiple_folders(Some(&parent), gtk::gio::Cancellable::NONE, move |result| {
            let Ok(model) = result else { return };
            let mut paths = Vec::new();
            for index in 0..model.n_items() {
                if let Some(file) = model
                    .item(index)
                    .and_then(|item| item.downcast::<gtk::gio::File>().ok())
                {
                    if let Some(path) = file.path() {
                        paths.push(path.to_string_lossy().to_string());
                    }
                }
            }
            for path in &paths {
                let _: Result<serde_json::Value, _> =
                    client.call("library.add_root", &AddRootParams { path: path.clone() });
                let _: Result<serde_json::Value, _> = client.call(
                    "library.scan",
                    &sirius_audio_protocol::methods::ScanParams {
                        path: Some(path.clone()),
                        full: None,
                    },
                );
            }
            status.set_text(&format!("Scan started for {} folder(s)", paths.len()));
        });
    });
    content.append(&add_button);
    let missing_button = gtk::Button::with_label("Remove missing tracks");
    let missing_client = state.borrow().client.clone();
    let missing_status = status.clone();
    missing_button.connect_clicked(move |_| {
        if let Ok(result) = missing_client.call::<sirius_audio_protocol::library::CleanupResult>(
            "library.remove_missing",
            &EmptyParams {},
        ) {
            missing_status.set_text(&format!("Removed {} missing track(s)", result.removed));
        }
    });
    content.append(&missing_button);
    let reset_button = gtk::Button::with_label("Reset library");
    reset_button.add_css_class("destructive-action");
    let reset_client = state.borrow().client.clone();
    let reset_ui = ui.clone();
    let reset_state = state.clone();
    reset_button.connect_clicked(move |_| {
        let result: Result<sirius_audio_protocol::library::CleanupResult, _> =
            reset_client.call("library.reset", &EmptyParams {});
        if result.is_ok() {
            let mut state = reset_state.borrow_mut();
            state.library.clear();
            state.queue.clear();
            state.current = None;
            state.show_library = true;
            state.show_playlists = false;
            state.show_liked = false;
            state.playlist_name = None;
            state.playlist_id = None;
            state.playlist_entries.clear();
            state.selected.clear();
            drop(state);
            refresh(&reset_ui, &reset_state);
        }
    });
    content.append(&reset_button);

    let appearance_title = gtk::Label::new(Some("Appearance"));
    appearance_title.set_xalign(0.0);
    appearance_title.add_css_class("section-title");
    content.append(&appearance_title);
    let theme_note = gtk::Label::new(Some(
        "Rigel follows the system GTK theme and color scheme, including bundled Sweet and Space-dark overlays.",
    ));
    theme_note.set_xalign(0.0);
    theme_note.set_wrap(true);
    theme_note.add_css_class("dim");
    content.append(&theme_note);

    let window_title = gtk::Label::new(Some("Window size"));
    window_title.set_xalign(0.0);
    window_title.add_css_class("section-title");
    content.append(&window_title);
    let percent_names = ["80%", "90%", "100%", "110%", "120%"];
    let percent_drop = gtk::DropDown::from_strings(&percent_names);
    let initial_percent = load_window_percent()
        .or_else(|| nearest_window_percent(parent.width(), parent.height()))
        .unwrap_or(100);
    let initial_index = WINDOW_PERCENTAGES
        .iter()
        .position(|percent| *percent == initial_percent)
        .unwrap_or(2);
    percent_drop.set_selected(initial_index as u32);
    let percent_parent = parent.clone();
    let percent_status = status.clone();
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
        "Sizes Rigel as a percentage of the primary monitor and remembers it for the next launch.",
    ));
    window_note.set_xalign(0.0);
    window_note.set_wrap(true);
    window_note.add_css_class("dim");
    content.append(&window_note);

    let shuffle_check = gtk::CheckButton::with_label("Shuffle playback order");
    if let Ok(queue) = state
        .borrow()
        .client
        .call::<QueueGetResult>("queue.get", &EmptyParams {})
    {
        shuffle_check.set_active(queue.shuffle);
    }
    let shuffle_client = state.borrow().client.clone();
    shuffle_check.connect_toggled(move |check| {
        let _: Result<serde_json::Value, _> = shuffle_client.call(
            "queue.set_shuffle",
            &QueueSetShuffleParams {
                enabled: check.is_active(),
            },
        );
    });
    content.append(&shuffle_check);

    let playlist_title = gtk::Label::new(Some("New playlist"));
    playlist_title.set_xalign(0.0);
    playlist_title.add_css_class("section-title");
    content.append(&playlist_title);
    let playlist_box = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let playlist_entry = gtk::Entry::new();
    playlist_entry.set_placeholder_text(Some("Playlist name"));
    playlist_entry.set_hexpand(true);
    playlist_box.append(&playlist_entry);
    let playlist_button = gtk::Button::with_label("Create playlist");
    let playlist_client = state.borrow().client.clone();
    let playlist_status = status.clone();
    let playlist_ui = ui.clone();
    let playlist_state = state.clone();
    playlist_button.connect_clicked(move |_| {
        let name = playlist_entry.text().to_string();
        if name.trim().is_empty() {
            playlist_status.set_text("Enter a playlist name");
            return;
        }
        if let Ok(created) = playlist_client
            .call::<PlaylistCreateResult>("playlist.create", &PlaylistCreateParams { name })
        {
            playlist_status.set_text(&format!("Created {}", created.name));
            playlist_entry.set_text("");
            refresh(&playlist_ui, &playlist_state);
        }
    });
    playlist_box.append(&playlist_button);
    content.append(&playlist_box);
    if let Ok(result) = state
        .borrow()
        .client
        .call::<PlaylistListResult>("playlist.list", &EmptyParams {})
    {
        for playlist in result.playlists {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let name = gtk::Label::new(Some(&format!("{} ({})", playlist.name, playlist.count)));
            name.set_xalign(0.0);
            name.set_hexpand(true);
            row.append(&name);
            let show_button = gtk::Button::with_label("Show");
            let show_state = state.clone();
            let show_ui = ui.clone();
            let show_id = playlist.id;
            show_button.connect_clicked(move |_| {
                open_playlist(&show_ui, &show_state, show_id);
            });
            row.append(&show_button);
            let add_current = gtk::Button::with_label("Add current");
            let add_client = state.borrow().client.clone();
            let current_id = state.borrow().current.as_ref().map(|track| track.id);
            let add_status = status.clone();
            add_current.connect_clicked(move |_| {
                if let Some(track_id) = current_id {
                    let _: Result<serde_json::Value, _> = add_client.call(
                        "playlist.add",
                        &PlaylistAddParams {
                            id: playlist.id,
                            track_ids: vec![track_id],
                            position: None,
                        },
                    );
                    add_status.set_text("Added current track to playlist");
                } else {
                    add_status.set_text("Play a track first");
                }
            });
            row.append(&add_current);
            content.append(&row);
        }
    }
    let about_title = gtk::Label::new(Some("About"));
    about_title.set_xalign(0.0);
    about_title.add_css_class("section-title");
    content.append(&about_title);
    let about_button = gtk::Button::with_label("About Rigel");
    let about_parent = window.clone();
    about_button.connect_clicked(move |_| {
        show_about(&about_parent, "Rigel", "org.siriusos.Rigel", "Sirius OS audio player");
    });
    content.append(&about_button);
    content.append(&status);
    window.present();
}

fn window_config_path() -> PathBuf {
    if let Ok(config) = std::env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(config).join("sirius-audio/rigel-window.json");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config/sirius-audio/rigel-window.json");
    }
    PathBuf::from("rigel-window.json")
}

fn load_window_config() -> Option<serde_json::Value> {
    let content = std::fs::read_to_string(window_config_path()).ok()?;
    serde_json::from_str(&content).ok()
}

fn save_window_config(value: &serde_json::Value) {
    let path = window_config_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(
        path,
        serde_json::to_string_pretty(value).unwrap_or_default(),
    );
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
    Some((width.max(900), height.max(600)))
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
    let value = load_window_config()?;
    if let Some(percent) = load_window_percent() {
        if let Some(size) = window_size_for_percent(percent) {
            return Some(size);
        }
    }
    let width = value.get("width").and_then(serde_json::Value::as_i64)? as i32;
    let height = value.get("height").and_then(serde_json::Value::as_i64)? as i32;
    if width >= 900 && height >= 600 {
        Some((width, height))
    } else {
        None
    }
}

fn save_window_size(width: i32, height: i32) {
    let mut value = load_window_config().unwrap_or_else(|| serde_json::json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert("width".into(), serde_json::json!(width));
        object.insert("height".into(), serde_json::json!(height));
    }
    save_window_config(&value);
}

fn save_window_percent(percent: u32) {
    let mut value = load_window_config().unwrap_or_else(|| serde_json::json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert("size_percent".into(), serde_json::json!(percent));
        object.insert("window_scale".into(), serde_json::json!(2));
    }
    save_window_config(&value);
}

fn show_error(message: &str) {
    let label = gtk::Label::new(Some(message));
    label.set_wrap(true);
    label.set_margin_top(48);
    label.set_margin_bottom(48);
    label.set_margin_start(48);
    label.set_margin_end(48);
    let window = adw::ApplicationWindow::builder()
        .title("Rigel")
        .default_width(620)
        .default_height(360)
        .build();
    window.set_content(Some(&label));
    window.present();
}

fn wire_controls(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let s = state.clone();
    let u = ui.clone();
    ui.play_button.clone().connect_clicked(move |_| {
        let playing = s.borrow().playing;
        let result: Result<PlayerToggleResult, _> = if playing {
            s.borrow().client.call("player.pause", &EmptyParams {})
        } else {
            s.borrow()
                .client
                .call("player.play", &PlayerPlayParams { track_id: None })
        };
        match result {
            Ok(_) => refresh(&u, &s),
            Err(error) => set_status(&u, &format!("{error}")),
        }
    });

    let s = state.clone();
    let u = ui.clone();
    ui.volume.clone().connect_value_changed(move |scale| {
        let volume = scale.value();
        let _: Result<PlayerVolumeResult, _> = s
            .borrow()
            .client
            .call("player.volume", &PlayerVolumeParams { volume });
        let _ = &u;
    });

    let s = state.clone();
    let u = ui.clone();
    ui.progress
        .clone()
        .connect_change_value(move |_, _, value| {
            let duration = s.borrow().duration_ms;
            if duration > 0 {
                {
                    let mut state = s.borrow_mut();
                    state.seeking = true;
                    state.seek_grace = 5;
                }
                let _: Result<serde_json::Value, _> = s.borrow().client.call_value(
                    "player.seek",
                    serde_json::json!({ "position_ms": value as i64 }),
                );
            }
            let _ = &u;
            glib::Propagation::Proceed
        });
}

fn wire_queue_actions(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    popover: &gtk::Popover,
    open_library: &gtk::Button,
) {
    let u = ui.clone();
    let s = state.clone();
    ui.queue_save
        .connect_clicked(move |_| prompt_save_queue(&u, &s));
    let u = ui.clone();
    let s = state.clone();
    ui.queue_clear.connect_clicked(move |_| {
        let client = s.borrow().client.clone();
        let _: Result<serde_json::Value, _> =
            client.call("queue.clear", &QueueClearParams {});
        let _: Result<serde_json::Value, _> = client.call("player.stop", &EmptyParams {});
        set_status(&u, "Queue cleared");
        refresh(&u, &s);
    });
    let u = ui.clone();
    let s = state.clone();
    let close_popover = popover.clone();
    ui.queue_export.connect_clicked(move |_| {
        close_popover.popdown();
        export_queue(&u, &s);
    });
    let u = ui.clone();
    let s = state.clone();
    let close_popover = popover.clone();
    open_library.connect_clicked(move |_| {
        close_popover.popdown();
        {
            let mut state = s.borrow_mut();
            state.show_library = true;
            state.show_playlists = false;
            state.show_liked = false;
            state.playlist_name = None;
            state.playlist_id = None;
            state.playlist_entries.clear();
        }
        render_list(&u, &s);
    });
}

fn prompt_save_queue(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    if state.borrow().queue.is_empty() {
        set_status(ui, "Queue is empty");
        return;
    }
    let dialog = adw::MessageDialog::new(
        Some(&ui.window),
        Some("Save queue as playlist"),
        Some("Enter a name for the new playlist."),
    );
    dialog.set_modal(true);
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some("Playlist name"));
    entry.set_activates_default(true);
    dialog.set_extra_child(Some(&entry));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("save", "Save");
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog.set_response_enabled("save", false);
    let changed_dialog = dialog.clone();
    let changed_entry = entry.clone();
    entry.connect_changed(move |_| {
        changed_dialog.set_response_enabled(
            "save",
            !changed_entry.text().trim().is_empty(),
        );
    });
    let save_ui = ui.clone();
    let save_state = state.clone();
    let save_entry = entry.clone();
    dialog.connect_response(None, move |_, response| {
        if response != "save" {
            return;
        }
        let name = save_entry.text().trim().to_string();
        if name.is_empty() {
            set_status(&save_ui, "Enter a playlist name");
            return;
        }
        let client = save_state.borrow().client.clone();
        match client.call::<PlaylistGetResult>(
            "playlist.create_from_queue",
            &PlaylistCreateFromQueueParams { name },
        ) {
            Ok(playlist) => {
                set_status(
                    &save_ui,
                    &format!(
                        "Saved playlist “{}” ({} track(s))",
                        playlist.name,
                        playlist.entries.len()
                    ),
                );
                refresh(&save_ui, &save_state);
            }
            Err(error) => set_status(&save_ui, &format!("Save playlist failed: {error}")),
        }
    });
    dialog.present();
}

fn export_queue(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    if state.borrow().queue.is_empty() {
        set_status(ui, "Queue is empty");
        return;
    }
    let dialog = gtk::FileDialog::new();
    dialog.set_title("Export queue as M3U8");
    dialog.set_initial_name(Some("playlist.m3u8"));
    let ui = ui.clone();
    let state = state.clone();
    let dialog_parent = ui.window.clone();
    dialog.save(Some(&dialog_parent), gtk::gio::Cancellable::NONE, move |result| {
        let Ok(file) = result else { return };
        let Some(path) = file.path() else { return };
        let client = state.borrow().client.clone();
        match client.call::<PlaylistExportResult>(
            "playlist.export_queue",
            &PlaylistExportQueueParams {
                path: path.to_string_lossy().to_string(),
                format: Some("m3u8".into()),
                relative: Some(true),
                force: Some(true),
                missing: Some("skip".into()),
            },
        ) {
            Ok(result) if result.missing.is_empty() => set_status(
                &ui,
                &format!("Exported {} track(s)", result.count),
            ),
            Ok(result) => set_status(
                &ui,
                &format!(
                    "Exported {} track(s); {} missing",
                    result.count,
                    result.missing.len()
                ),
            ),
            Err(error) => set_status(&ui, &format!("Export failed: {error}")),
        }
    });
}

fn wire_events(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, window: adw::ApplicationWindow) {
    let (sender, receiver) = async_channel::unbounded::<Event>();
    let client = state.borrow().client.clone();
    let events = client.subscribe();
    std::thread::spawn(move || {
        while let Ok(event) = events.recv() {
            if sender.send_blocking(event).is_err() {
                break;
            }
        }
    });

    let u = ui.clone();
    let s = state.clone();
    glib::timeout_add_local(Duration::from_millis(50), move || {
        while let Ok(event) = receiver.try_recv() {
            match event.method.as_str() {
                "player.position" => {
                    let duration = s.borrow().duration_ms;
                    if let Some(position) = event
                        .params
                        .get("position_ms")
                        .and_then(serde_json::Value::as_i64)
                    {
                        let mut state = s.borrow_mut();
                        if state.seeking {
                            if state.seek_grace > 0 {
                                state.seek_grace -= 1;
                            }
                            if state.seek_grace == 0 {
                                state.seeking = false;
                            }
                        }
                        let seeking = state.seeking;
                        drop(state);
                        if !seeking {
                            update_position(&u, position, duration);
                        }
                    }
                }
                "player.state" => {
                    if let Ok(player) =
                        serde_json::from_value::<PlayerStateResult>(event.params.clone())
                    {
                        apply_player_state(&u, &s, player);
                    }
                }
                "scan" => {
                    let state_text = event
                        .params
                        .get("state")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("scanning");
                    set_status(&u, &format!("Library {state_text}"));
                    if state_text == "complete" || state_text == "failed" {
                        s.borrow_mut().show_library = true;
                        s.borrow_mut().show_liked = false;
                        refresh(&u, &s);
                    }
                }
                _ => {}
            }
        }
        if !s.borrow().client.is_connected() {
            set_status(&u, "Daemon connection lost");
        }
        let _ = &window;
        ControlFlow::Continue
    });
}

fn refresh(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    if let Ok(liked) = load_liked(&client) {
        state.borrow_mut().liked = liked;
    }
    let result: Result<QueueGetResult, _> = client.call("queue.get", &EmptyParams {});
    let player: Result<PlayerStateResult, _> = client.call("player.state", &PlayerStateParams {});
    if let Ok(player) = player {
        apply_player_state(ui, state, player);
    }
    let playlists = client.call::<PlaylistListResult>("playlist.list", &EmptyParams {});
    if let Ok(playlists) = playlists {
        state.borrow_mut().playlists = playlists.playlists;
        let names: Vec<String> = state
            .borrow()
            .playlists
            .iter()
            .map(|playlist| playlist.name.clone())
            .collect();
        let model: Vec<&str> = if names.is_empty() {
            vec!["No playlists"]
        } else {
            names.iter().map(String::as_str).collect()
        };
        let list = gtk::StringList::new(&model);
        ui.playlist_drop.set_model(Some(&list));
        if state.borrow().selection_target.is_none() {
            let first = state.borrow().playlists.first().map(|playlist| playlist.id);
            state.borrow_mut().selection_target = first;
        }
    }
    if let Ok(queue) = result {
        state.borrow_mut().queue = queue.items;
        reload_view_tracks(ui, state);
        render_list(ui, state);
    } else if let Err(error) = result {
        set_status(ui, &format!("{error}"));
    }
    if let Err(error) = client.call::<serde_json::Value>("system.status", &EmptyParams {}) {
        set_status(ui, &format!("{error}"));
    }
}

fn load_liked(client: &Client) -> Result<HashSet<i64>, String> {
    let result = client
        .call::<LikedResult>("library.liked", &LikedParams {})
        .map_err(|error| error.to_string())?;
    Ok(result.track_ids.into_iter().collect())
}

fn load_liked_tracks(client: &Client, liked: &HashSet<i64>) -> Result<Vec<Track>, String> {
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
        tracks.extend(
            result
                .tracks
                .into_iter()
                .filter(|track| liked.contains(&track.id)),
        );
        offset += 500;
        if received == 0 || offset >= total {
            break;
        }
    }
    Ok(tracks)
}

fn open_liked_songs(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    let liked = match load_liked(&client) {
        Ok(liked) => liked,
        Err(error) => {
            set_status(ui, &format!("Could not load Liked Songs: {error}"));
            return;
        }
    };
    let tracks = match load_liked_tracks(&client, &liked) {
        Ok(tracks) => tracks,
        Err(error) => {
            set_status(ui, &format!("Could not load Liked Songs: {error}"));
            return;
        }
    };
    {
        let mut st = state.borrow_mut();
        st.liked = liked;
        st.library = tracks;
        st.show_liked = true;
        st.show_library = true;
        st.show_playlists = false;
        st.playlist_name = Some("Liked Songs".into());
        st.playlist_id = None;
        st.playlist_entries.clear();
        st.selected.clear();
    }
    render_list(ui, state);
}

fn toggle_liked(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_id: i64, liked: bool) {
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
                if st.show_liked && !liked {
                    st.library.retain(|track| track.id != track_id);
                }
            }
            render_list(ui, state);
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

fn apply_player_state(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, player: PlayerStateResult) {
    let changed = {
        let mut current = state.borrow_mut();
        current.playing = player.state == "playing";
        current.duration_ms = player.duration_ms;
        let changed = current.current.as_ref().map(|track| track.id)
            != player.track.as_ref().map(|track| track.id);
        if let Some(track) = &player.track {
            current.current = Some(track.clone());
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
            "{} · {} · {}",
            track.album.as_deref().unwrap_or("Unknown album"),
            track.format.to_uppercase(),
            format_time(track.duration_ms)
        ));
    }
    update_position(ui, player.position_ms, player.duration_ms);
    if changed {
        load_art(ui, state, player.track.as_ref());
        render_list(ui, state);
    }
}

fn load_art(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track: Option<&Track>) {
    let Some(track) = track else { return };
    if state.borrow().art_id == track.art_id {
        return;
    }
    state.borrow_mut().art_id = track.art_id.clone();
    let result: Result<ArtResult, _> = state.borrow().client.call(
        "library.art",
        &ArtParams {
            track_id: Some(track.id),
            album_id: None,
            size: None,
        },
    );
    if let Ok(art) = result {
        if let Some(path) = art.path {
            let path = PathBuf::from(path);
            if let Some(pixbuf) = square_cover_pixbuf(&path) {
                let texture = gtk::gdk::Texture::for_pixbuf(&pixbuf);
                ui.art.set_paintable(Some(&texture));
            } else {
                ui.art.clear();
            }
        } else {
            ui.art.clear();
        }
    } else {
        ui.art.clear();
    }
}

fn square_cover_pixbuf(path: &Path) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    let pixbuf = gtk::gdk_pixbuf::Pixbuf::from_file(path).ok()?;
    let width = pixbuf.width();
    let height = pixbuf.height();
    if width <= 0 || height <= 0 {
        return None;
    }
    let side = width.min(height);
    if width == height {
        Some(pixbuf)
    } else {
        Some(pixbuf.new_subpixbuf(
            (width - side) / 2,
            (height - side) / 2,
            side,
            side,
        ))
    }
}

fn play_track(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_id: i64) {
    let client = state.borrow().client.clone();
    let already_queued = state
        .borrow()
        .queue
        .iter()
        .any(|item| item.track_id == track_id);
    if !already_queued {
        let _: Result<QueueAddResult, _> = client.call(
            "queue.add",
            &QueueAddParams {
                track_ids: vec![track_id],
                position: None,
            },
        );
    }
    let result: Result<PlayerPlayResult, _> = client.call(
        "player.play",
        &PlayerPlayParams {
            track_id: Some(track_id),
        },
    );
    if let Err(error) = result {
        set_status(ui, &format!("Playback failed: {error}"));
    }
    refresh(ui, state);
}

fn render_list(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let current_view = row_view(&state.borrow());
    let (queue_len, is_queue_view) = {
        let state = state.borrow();
        (
            state.queue.len(),
            !state.show_playlists && !(state.show_library || state.queue.is_empty()),
        )
    };
    ui.queue_actions.set_visible(is_queue_view);
    ui.queue_save.set_sensitive(queue_len > 0);
    ui.queue_clear.set_sensitive(queue_len > 0);
    ui.queue_export.set_sensitive(queue_len > 0);
    {
        let mut st = state.borrow_mut();
        if st.selection_row_view != Some(current_view) || st.show_playlists {
            st.selected.clear();
            st.selection_row_view = Some(current_view);
        }
    }
    let (tracks, title, is_playlist_list) = {
        let state = state.borrow();
        if state.show_playlists {
            (Vec::new(), "Playlists".to_string(), true)
        } else if state.show_liked {
            (state.library.clone(), "Liked Songs".to_string(), false)
        } else if state.show_library || state.queue.is_empty() {
            (
                state.library.clone(),
                state
                    .playlist_name
                    .clone()
                    .unwrap_or_else(|| "Library".into()),
                false,
            )
        } else {
            (
                state.queue.iter().map(|item| item.track.clone()).collect(),
                "Up next".to_string(),
                false,
            )
        }
    };
    ui.list_header.set_text(&title);
    if is_playlist_list {
        let playlists = state.borrow().playlists.clone();
        state.borrow_mut().selection_order.clear();
        ui.queue_count
            .set_text(&format!("{} playlists", playlists.len()));
        ui.view_stack.set_visible_child_name("playlists");
        while let Some(child) = ui.playlist_list.first_child() {
            ui.playlist_list.remove(&child);
        }
        let liked_count = state.borrow().liked.len();
        let liked_row = gtk::ListBoxRow::new();
        liked_row.add_css_class("track-row");
        let liked_content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        liked_content.append(&gtk::Image::from_icon_name("starred-symbolic"));
        let liked_label = gtk::Label::new(Some(&format!("Liked Songs ({liked_count})")));
        liked_label.set_xalign(0.0);
        liked_label.add_css_class("track-cell");
        liked_content.append(&liked_label);
        let liked_button = gtk::Button::new();
        liked_button.add_css_class("flat");
        liked_button.add_css_class("playlist-button");
        liked_button.set_hexpand(true);
        liked_button.set_halign(gtk::Align::Fill);
        liked_button.set_child(Some(&liked_content));
        liked_row.set_child(Some(&liked_button));
        let liked_state = state.clone();
        let liked_ui = ui.clone();
        liked_button.connect_clicked(move |_| {
            open_liked_songs(&liked_ui, &liked_state);
        });
        ui.playlist_list.append(&liked_row);
        for playlist in playlists {
            let row = gtk::ListBoxRow::new();
            row.add_css_class("track-row");
            let label = gtk::Label::new(Some(&format!(
                "{} ({} tracks)",
                playlist.name, playlist.count
            )));
            label.set_xalign(0.0);
            label.add_css_class("track-cell");
            row.set_child(Some(&label));
            let playlist_id = playlist.id;
            let playlist_name = playlist.name.clone();
            let s = state.clone();
            let u = ui.clone();
            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_PRIMARY);
            click.connect_released(move |_, _, _, _| {
                open_playlist(&u, &s, playlist_id);
            });
            row.add_controller(click);
            let secondary = gtk::GestureClick::new();
            secondary.set_button(gdk::BUTTON_SECONDARY);
            let s = state.clone();
            let u = ui.clone();
            let row_anchor = row.clone();
            secondary.connect_pressed(move |_, _, x, y| {
                show_playlist_row_menu(&u, &s, &row_anchor, x, y, playlist_id, &playlist_name);
            });
            row.add_controller(secondary);
            ui.playlist_list.append(&row);
        }
        return;
    }
    ui.view_stack.set_visible_child_name("tracks");
    ui.queue_count.set_text(&format!("{} tracks", tracks.len()));
    let selected_ids: HashSet<i64> = state.borrow().selected.clone();
    ui.track_model_updating.set(true);
    let previous_view = ui.track_sort_view.replace(Some(current_view));
    let previous_is_queue = previous_view == Some(RowView::Queue);
    let current_is_queue = current_view == RowView::Queue;
    if previous_is_queue != current_is_queue {
        if current_is_queue {
            if previous_view.is_some() {
                *ui.library_sort.borrow_mut() = current_track_sort(ui);
            }
            ui.track_view
                .sort_by_column(None, gtk::SortType::Ascending);
        } else if let Some((column, order)) = ui.library_sort.borrow().clone() {
            ui.track_view.sort_by_column(Some(&column), order);
        } else {
            ui.track_view
                .sort_by_column(None, gtk::SortType::Ascending);
        }
    }
    ui.track_store.remove_all();
    for track in tracks {
        ui.track_store.append(&glib::BoxedAnyObject::new(track));
    }
    ui.track_selection.unselect_all();
    for position in 0..ui.track_sort_model.n_items() {
        let Some(item) = ui.track_sort_model.item(position) else {
            continue;
        };
        let Some(track) = track_from_object(&item) else {
            continue;
        };
        if selected_ids.contains(&track.id) {
            ui.track_selection.select_item(position, false);
        }
    }
    ui.track_model_updating.set(false);
    sync_track_selection(ui, state);
    if current_view == RowView::Queue {
        reorder_queue_from_table(ui, state);
    }
}

fn track_from_object(object: &glib::Object) -> Option<Track> {
    let boxed = object.downcast_ref::<glib::BoxedAnyObject>()?;
    Some(boxed.borrow::<Track>().clone())
}

fn current_track_sort(ui: &Ui) -> Option<(gtk::ColumnViewColumn, gtk::SortType)> {
    let sorter = ui.track_view.sorter()?;
    let sorter = sorter.downcast_ref::<gtk::ColumnViewSorter>()?;
    sorter
        .primary_sort_column()
        .map(|column| (column, sorter.primary_sort_order()))
}

fn sync_track_selection(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    if ui.track_model_updating.get() {
        return;
    }
    let mut order = Vec::new();
    let mut selected = HashSet::new();
    for position in 0..ui.track_sort_model.n_items() {
        let Some(item) = ui.track_sort_model.item(position) else {
            continue;
        };
        let Some(track) = track_from_object(&item) else {
            continue;
        };
        order.push(track.id);
        if ui.track_selection.is_selected(position) {
            selected.insert(track.id);
        }
    }
    {
        let mut st = state.borrow_mut();
        st.selection_order = order;
        st.selected = selected;
    }
    update_selection_ui(ui, state);
}

fn reorder_queue_from_table(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    if row_view(&state.borrow()) != RowView::Queue {
        return;
    }
    let mut remaining = state.borrow().queue.clone();
    let mut entry_ids = Vec::new();
    for position in 0..ui.track_sort_model.n_items() {
        let Some(item) = ui.track_sort_model.item(position) else {
            continue;
        };
        let Some(track) = track_from_object(&item) else {
            continue;
        };
        if let Some(index) = remaining
            .iter()
            .position(|item| item.track_id == track.id)
        {
            let item = remaining.remove(index);
            entry_ids.push(item.entry_id);
        }
    }
    entry_ids.extend(remaining.iter().map(|item| item.entry_id));
    let current: Vec<i64> = state
        .borrow()
        .queue
        .iter()
        .map(|item| item.entry_id)
        .collect();
    if entry_ids == current {
        return;
    }
    let client = state.borrow().client.clone();
    match client.call::<QueueReorderResult>(
        "queue.reorder",
        &QueueReorderParams { entry_ids },
    ) {
        Ok(result) => state.borrow_mut().queue = result.items,
        Err(error) => set_status(ui, &format!("Could not reorder queue: {error}")),
    }
}

fn select_track_for_context(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_id: i64) {
    if state.borrow().selected.contains(&track_id) {
        return;
    }
    let position = (0..ui.track_sort_model.n_items()).find(|position| {
        ui.track_sort_model
            .item(*position)
            .and_then(|item| track_from_object(&item))
            .is_some_and(|track| track.id == track_id)
    });
    if let Some(position) = position {
        ui.track_selection.select_item(position, true);
        sync_track_selection(ui, state);
    }
}

fn install_track_columns(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    for column in [
        make_track_column(
            ui,
            state,
            "Title",
            track_title_value,
            track_sort_title,
            true,
            0,
        ),
        make_track_column(
            ui,
            state,
            "Genre",
            track_genre_value,
            track_sort_genre,
            false,
            110,
        ),
        make_track_column(
            ui,
            state,
            "Artist",
            track_artist_value,
            track_sort_artist,
            false,
            150,
        ),
        make_track_column(
            ui,
            state,
            "Album",
            track_album_value,
            track_sort_album,
            true,
            0,
        ),
        make_track_column(
            ui,
            state,
            "Time",
            track_time_value,
            track_sort_time,
            false,
            64,
        ),
        make_like_column(ui, state),
    ] {
        ui.track_view.append_column(&column);
    }

    let activate_selection = ui.track_selection.clone();
    let activate_ui = ui.clone();
    let activate_state = state.clone();
    ui.track_view.connect_activate(move |_, position| {
        let Some(item) = activate_selection.item(position) else {
            return;
        };
        let Some(track) = track_from_object(&item) else {
            return;
        };
        play_track(&activate_ui, &activate_state, track.id);
    });

    let sync_ui = ui.clone();
    let sync_state = state.clone();
    ui.track_selection
        .connect_selection_changed(move |_, _, _| {
            sync_track_selection(&sync_ui, &sync_state);
        });
    let sort_ui = ui.clone();
    let sort_state = state.clone();
    ui.track_sort_model.connect_items_changed(move |_, _, _, _| {
        sync_track_selection(&sort_ui, &sort_state);
        if !sort_ui.track_model_updating.get() {
            reorder_queue_from_table(&sort_ui, &sort_state);
        }
    });
}

fn make_track_column(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    title: &str,
    value: fn(&Track) -> String,
    sort: fn(&Track, &Track) -> Ordering,
    expand: bool,
    fixed_width: i32,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    let setup_ui = ui.clone();
    let setup_state = state.clone();
    factory.connect_setup(move |_, object| {
        let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let label = gtk::Label::new(None);
        label.add_css_class("track-cell");
        label.set_xalign(0.0);
        label.set_halign(gtk::Align::Fill);
        label.set_hexpand(true);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let gesture = gtk::GestureClick::new();
        gesture.set_button(gdk::BUTTON_SECONDARY);
        let click_ui = setup_ui.clone();
        let click_state = setup_state.clone();
        gesture.connect_pressed(move |gesture, _, x, y| {
            let Some(widget) = gesture.widget() else {
                return;
            };
            let name = widget.widget_name();
            let Some(track_id) = name
                .strip_prefix("track:")
                .and_then(|value| value.parse::<i64>().ok())
            else {
                return;
            };
            select_track_for_context(&click_ui, &click_state, track_id);
            show_track_context_menu(
                &click_ui,
                &click_state,
                &widget,
                x,
                y,
                track_id,
            );
        });
        label.add_controller(gesture);
        list_item.set_child(Some(&label));
    });
    factory.connect_bind(move |_, object| {
        let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(item) = list_item.item() else {
            return;
        };
        let Some(track) = track_from_object(&item) else {
            return;
        };
        let Some(child) = list_item.child() else {
            return;
        };
        let Ok(label) = child.downcast::<gtk::Label>() else {
            return;
        };
        label.set_text(&value(&track));
        label.set_widget_name(&format!("track:{}", track.id));
    });
    let column = gtk::ColumnViewColumn::new(Some(title), Some(factory));
    column.set_resizable(true);
    column.set_expand(expand);
    if fixed_width > 0 {
        column.set_fixed_width(fixed_width);
    }
    let sorter = gtk::CustomSorter::new(move |a, b| {
        let Some(a) = track_from_object(a) else {
            return gtk::Ordering::Equal;
        };
        let Some(b) = track_from_object(b) else {
            return gtk::Ordering::Equal;
        };
        sort(&a, &b).into()
    });
    column.set_sorter(Some(&sorter));
    column
}

fn make_like_column(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
) -> gtk::ColumnViewColumn {
    let factory = gtk::SignalListItemFactory::new();
    let setup_ui = ui.clone();
    let setup_state = state.clone();
    factory.connect_setup(move |_, object| {
        let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("like-button");
        button.set_halign(gtk::Align::Center);
        button.set_valign(gtk::Align::Center);
        button.set_size_request(28, -1);
        let click_ui = setup_ui.clone();
        let click_state = setup_state.clone();
        button.connect_clicked(move |button| {
            let name = button.widget_name();
            let Some(track_id) = name
                .strip_prefix("track:")
                .and_then(|value| value.parse::<i64>().ok())
            else {
                return;
            };
            let liked = !click_state.borrow().liked.contains(&track_id);
            toggle_liked(&click_ui, &click_state, track_id, liked);
        });
        let secondary = gtk::GestureClick::new();
        secondary.set_button(gdk::BUTTON_SECONDARY);
        let menu_ui = setup_ui.clone();
        let menu_state = setup_state.clone();
        secondary.connect_pressed(move |gesture, _, x, y| {
            let Some(widget) = gesture.widget() else {
                return;
            };
            let name = widget.widget_name();
            let Some(track_id) = name
                .strip_prefix("track:")
                .and_then(|value| value.parse::<i64>().ok())
            else {
                return;
            };
            select_track_for_context(&menu_ui, &menu_state, track_id);
            show_track_context_menu(&menu_ui, &menu_state, &widget, x, y, track_id);
        });
        button.add_controller(secondary);
        list_item.set_child(Some(&button));
    });
    let bind_state = state.clone();
    factory.connect_bind(move |_, object| {
        let Some(list_item) = object.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(item) = list_item.item() else {
            return;
        };
        let Some(track) = track_from_object(&item) else {
            return;
        };
        let Some(child) = list_item.child() else {
            return;
        };
        let Ok(button) = child.downcast::<gtk::Button>() else {
            return;
        };
        let liked = bind_state.borrow().liked.contains(&track.id);
        button.set_widget_name(&format!("track:{}", track.id));
        button.set_icon_name(if liked {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        });
        button.set_tooltip_text(Some(if liked {
            "Remove from Liked Songs"
        } else {
            "Add to Liked Songs"
        }));
        if liked {
            button.add_css_class("liked");
        } else {
            button.remove_css_class("liked");
        }
    });
    let column = gtk::ColumnViewColumn::new(Some("Like"), Some(factory));
    column.set_resizable(false);
    column.set_fixed_width(52);
    column
}

fn display_text(value: Option<&str>, fallback: &str) -> String {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

fn sort_text(value: Option<&str>, fallback: &str) -> String {
    display_text(value, fallback).to_lowercase()
}

fn track_title_value(track: &Track) -> String {
    display_text(track.title.as_deref(), "Untitled")
}

fn track_genre_value(track: &Track) -> String {
    display_text(track.genre.as_deref(), "")
}

fn track_artist_value(track: &Track) -> String {
    display_text(track.artist.as_deref(), "Unknown artist")
}

fn track_album_value(track: &Track) -> String {
    display_text(track.album.as_deref(), "Unknown album")
}

fn track_time_value(track: &Track) -> String {
    format_time(track.duration_ms)
}

fn track_sort_title(a: &Track, b: &Track) -> Ordering {
    sort_text(a.title.as_deref(), "Untitled")
        .cmp(&sort_text(b.title.as_deref(), "Untitled"))
        .then_with(|| {
            sort_text(a.artist.as_deref(), "Unknown artist")
                .cmp(&sort_text(b.artist.as_deref(), "Unknown artist"))
        })
        .then_with(|| {
            sort_text(a.album.as_deref(), "Unknown album")
                .cmp(&sort_text(b.album.as_deref(), "Unknown album"))
        })
        .then_with(|| a.disc_no.unwrap_or(0).cmp(&b.disc_no.unwrap_or(0)))
        .then_with(|| a.track_no.unwrap_or(0).cmp(&b.track_no.unwrap_or(0)))
}

fn track_sort_genre(a: &Track, b: &Track) -> Ordering {
    sort_text(a.genre.as_deref(), "")
        .cmp(&sort_text(b.genre.as_deref(), ""))
        .then_with(|| {
            sort_text(a.artist.as_deref(), "Unknown artist")
                .cmp(&sort_text(b.artist.as_deref(), "Unknown artist"))
        })
        .then_with(|| {
            sort_text(a.album.as_deref(), "Unknown album")
                .cmp(&sort_text(b.album.as_deref(), "Unknown album"))
        })
        .then_with(|| a.disc_no.unwrap_or(0).cmp(&b.disc_no.unwrap_or(0)))
        .then_with(|| a.track_no.unwrap_or(0).cmp(&b.track_no.unwrap_or(0)))
        .then_with(|| {
            sort_text(a.title.as_deref(), "Untitled")
                .cmp(&sort_text(b.title.as_deref(), "Untitled"))
        })
}

fn track_sort_artist(a: &Track, b: &Track) -> Ordering {
    sort_text(a.artist.as_deref(), "Unknown artist")
        .cmp(&sort_text(b.artist.as_deref(), "Unknown artist"))
        .then_with(|| sort_text(a.album.as_deref(), "Unknown album").cmp(&sort_text(
            b.album.as_deref(),
            "Unknown album",
        )))
        .then_with(|| a.disc_no.unwrap_or(0).cmp(&b.disc_no.unwrap_or(0)))
        .then_with(|| a.track_no.unwrap_or(0).cmp(&b.track_no.unwrap_or(0)))
        .then_with(|| {
            sort_text(a.title.as_deref(), "Untitled")
                .cmp(&sort_text(b.title.as_deref(), "Untitled"))
        })
}

fn track_sort_album(a: &Track, b: &Track) -> Ordering {
    sort_text(a.album.as_deref(), "Unknown album")
        .cmp(&sort_text(b.album.as_deref(), "Unknown album"))
        .then_with(|| a.disc_no.unwrap_or(0).cmp(&b.disc_no.unwrap_or(0)))
        .then_with(|| a.track_no.unwrap_or(0).cmp(&b.track_no.unwrap_or(0)))
        .then_with(|| {
            sort_text(a.title.as_deref(), "Untitled")
                .cmp(&sort_text(b.title.as_deref(), "Untitled"))
        })
}

fn track_sort_time(a: &Track, b: &Track) -> Ordering {
    a.duration_ms
        .cmp(&b.duration_ms)
        .then_with(|| {
            sort_text(a.title.as_deref(), "Untitled")
                .cmp(&sort_text(b.title.as_deref(), "Untitled"))
        })
}

fn row_view(state: &State) -> RowView {
    if state.show_library {
        if state.show_liked {
            RowView::Liked
        } else if state.playlist_id.is_some() {
            RowView::Playlist
        } else {
            RowView::Library
        }
    } else if state.queue.is_empty() {
        RowView::Library
    } else {
        RowView::Queue
    }
}

fn visible_tracks(state: &State) -> Vec<Track> {
    match row_view(state) {
        RowView::Queue => state.queue.iter().map(|item| item.track.clone()).collect(),
        RowView::Library | RowView::Playlist | RowView::Liked => state.library.clone(),
    }
}

fn track_by_id(state: &State, track_id: i64) -> Option<Track> {
    visible_tracks(state)
        .into_iter()
        .find(|track| track.id == track_id)
        .or_else(|| {
            state
                .library
                .iter()
                .find(|track| track.id == track_id)
                .cloned()
        })
        .or_else(|| {
            state
                .queue
                .iter()
                .find(|item| item.track.id == track_id)
                .map(|item| item.track.clone())
        })
}

fn update_selection_ui(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let count = state.borrow().selected.len();
    ui.selection_label
        .set_text(&format!("Ctrl/Shift-click to select · {count} selected"));
}

fn context_track_ids(state: &Rc<RefCell<State>>, track_id: i64) -> Vec<i64> {
    let st = state.borrow();
    let ids: Vec<i64> = st
        .selection_order
        .iter()
        .copied()
        .filter(|id| st.selected.contains(id))
        .collect();
    if ids.is_empty() {
        vec![track_id]
    } else {
        ids
    }
}

fn reload_view_tracks(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let client = state.borrow().client.clone();
    let (show_library, show_liked, playlist_id, query) = {
        let st = state.borrow();
        (
            st.show_library,
            st.show_liked,
            st.playlist_id,
            st.search_query.clone(),
        )
    };
    if show_library {
        if show_liked {
            let liked = state.borrow().liked.clone();
            match load_liked_tracks(&client, &liked) {
                Ok(tracks) => {
                    let mut st = state.borrow_mut();
                    st.library = tracks;
                    st.playlist_name = Some("Liked Songs".into());
                    st.playlist_id = None;
                    st.playlist_entries.clear();
                    return;
                }
                Err(error) => {
                    set_status(ui, &format!("Could not load Liked Songs: {error}"));
                    return;
                }
            }
        }
        if let Some(playlist_id) = playlist_id {
            match client
                .call::<PlaylistGetResult>("playlist.get", &PlaylistGetParams { id: playlist_id })
            {
                Ok(playlist) => {
                    let tracks: Vec<Track> = playlist
                        .entries
                        .iter()
                        .map(|entry| entry.track.clone())
                        .collect();
                    let mut st = state.borrow_mut();
                    st.library = tracks;
                    st.playlist_entries = playlist.entries;
                    st.playlist_name = Some(playlist.name);
                    st.playlist_id = Some(playlist.id);
                    return;
                }
                Err(error) => {
                    set_status(ui, &format!("Could not load playlist: {error}"));
                }
            }
        }
    }
    match client.call::<SearchResult>(
        "library.search",
        &SearchParams {
            query,
            limit: Some(500),
            offset: Some(0),
        },
    ) {
        Ok(library) => {
            let mut st = state.borrow_mut();
            st.library = library.tracks;
            if st.show_library {
                st.playlist_entries.clear();
                st.playlist_name = None;
                st.playlist_id = None;
            }
        }
        Err(error) => set_status(ui, &format!("Could not load library: {error}")),
    }
}

fn run_library_search(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, query: &str) {
    let client = state.borrow().client.clone();
    match client.call::<SearchResult>(
        "library.search",
        &SearchParams {
            query: query.to_string(),
            limit: Some(500),
            offset: Some(0),
        },
    ) {
        Ok(result) => {
            {
                let mut st = state.borrow_mut();
                st.library = result.tracks;
                st.show_library = true;
                st.show_playlists = false;
                st.show_liked = false;
                st.playlist_name = None;
                st.playlist_id = None;
                st.playlist_entries.clear();
                st.search_query = query.to_string();
                st.selected.clear();
            }
            render_list(ui, state);
        }
        Err(error) => set_status(ui, &format!("Could not search library: {error}")),
    }
}

fn open_playlist(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, playlist_id: i64) {
    let client = state.borrow().client.clone();
    match client.call::<PlaylistGetResult>("playlist.get", &PlaylistGetParams { id: playlist_id }) {
        Ok(playlist) => {
            let tracks: Vec<Track> = playlist
                .entries
                .iter()
                .map(|entry| entry.track.clone())
                .collect();
            {
                let mut st = state.borrow_mut();
                st.library = tracks;
                st.playlist_entries = playlist.entries;
                st.playlist_name = Some(playlist.name);
                st.playlist_id = Some(playlist.id);
                st.show_library = true;
                st.show_playlists = false;
                st.show_liked = false;
                st.selected.clear();
            }
            render_list(ui, state);
        }
        Err(error) => set_status(ui, &format!("Could not load playlist: {error}")),
    }
}

fn show_context_menu(parent: &impl IsA<gtk::Widget>, x: f64, y: f64, groups: Vec<Vec<MenuAction>>) {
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

fn browse_menu_actions(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track: Option<&Track>,
) -> Vec<MenuAction> {
    let genre = track.and_then(|track| track.genre.clone());
    let artist = track.and_then(|track| track.artist.clone());
    let album = track.and_then(|track| track.album.clone());
    [
        ("Browse this Genre", genre),
        ("Browse the Artist", artist),
        ("Browse this Album", album),
    ]
    .into_iter()
    .map(|(label, value)| {
        let enabled = value
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        let value = value.unwrap_or_default();
        let u = ui.clone();
        let s = state.clone();
        (
            label.to_string(),
            enabled,
            Box::new(move || browse_library(&u, &s, &value)) as Box<dyn Fn()>,
        )
    })
    .collect()
}

fn browse_library(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        set_status(ui, "Nothing to browse for this track");
        return;
    }
    ui.search_entry.set_text(value);
    run_library_search(ui, state, value);
    set_status(ui, &format!("Browsing {value}"));
}

fn add_tracks_to_queue(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_ids: Vec<i64>) {
    if track_ids.is_empty() {
        return;
    }
    let count = track_ids.len();
    let client = state.borrow().client.clone();
    let result = client.call::<serde_json::Value>(
        "queue.add",
        &QueueAddParams {
            track_ids,
            position: None,
        },
    );
    if result.is_ok() {
        refresh(ui, state);
        set_status(ui, &format!("Added {count} track(s) to the queue"));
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
    let count = track_ids.len();
    let client = state.borrow().client.clone();
    let result = client.call::<serde_json::Value>(
        "playlist.add",
        &PlaylistAddParams {
            id: playlist_id,
            track_ids,
            position: None,
        },
    );
    if result.is_ok() {
        refresh(ui, state);
        set_status(ui, &format!("Added {count} track(s) to the playlist"));
    } else {
        set_status(ui, "Could not add tracks to the playlist");
    }
}

fn show_add_to_playlist_picker(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, track_ids: Vec<i64>) {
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

fn playlist_entry_ids_for_tracks(state: &State, track_ids: &[i64]) -> Vec<i64> {
    state
        .playlist_entries
        .iter()
        .filter(|entry| track_ids.contains(&entry.track_id))
        .map(|entry| entry.entry_id)
        .collect()
}

fn queue_entry_ids_for_tracks(state: &State, track_ids: &[i64]) -> Vec<i64> {
    state
        .queue
        .iter()
        .filter(|item| track_ids.contains(&item.track_id))
        .map(|item| item.entry_id)
        .collect()
}

fn copy_track_selection(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    track_ids: Vec<i64>,
    cut: bool,
    source_playlist: Option<i64>,
    source_queue: bool,
    source_entry_ids: Vec<i64>,
) {
    if track_ids.is_empty() {
        return;
    }
    let count = track_ids.len();
    let cut = cut && (source_playlist.is_some() || source_queue);
    state.borrow_mut().clipboard = Some(TrackClipboard {
        track_ids,
        cut,
        source_playlist,
        source_queue,
        source_entry_ids,
    });
    set_status(
        ui,
        &if cut {
            format!("Cut {count} track(s). Paste into a playlist or the queue.")
        } else {
            format!("Copied {count} track(s). Paste into a playlist or the queue.")
        },
    );
}

fn remove_clipboard_source(client: &Client, clipboard: &TrackClipboard) {
    if clipboard.source_entry_ids.is_empty() {
        return;
    }
    if let Some(source_playlist) = clipboard.source_playlist {
        let _: Result<serde_json::Value, _> = client.call(
            "playlist.remove",
            &PlaylistRemoveParams {
                id: source_playlist,
                entry_ids: clipboard.source_entry_ids.clone(),
            },
        );
    } else if clipboard.source_queue {
        let _: Result<serde_json::Value, _> = client.call(
            "queue.remove",
            &QueueRemoveParams {
                entry_ids: clipboard.source_entry_ids.clone(),
            },
        );
    }
}

fn paste_clipboard_into_playlist(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, playlist_id: i64) {
    let Some(clipboard) = state.borrow().clipboard.clone() else {
        set_status(
            ui,
            "Nothing to paste. Right-click a track and choose Cut or Copy.",
        );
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
        remove_clipboard_source(&client, &clipboard);
        state.borrow_mut().clipboard = None;
    }
    refresh(ui, state);
    set_status(ui, &format!("Pasted {count} track(s) into {playlist_name}"));
}

fn paste_clipboard_into_queue(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    let Some(clipboard) = state.borrow().clipboard.clone() else {
        set_status(
            ui,
            "Nothing to paste. Right-click a track and choose Cut or Copy.",
        );
        return;
    };
    let client = state.borrow().client.clone();
    let count = clipboard.track_ids.len();
    let result = client.call::<serde_json::Value>(
        "queue.add",
        &QueueAddParams {
            track_ids: clipboard.track_ids.clone(),
            position: None,
        },
    );
    if result.is_err() {
        set_status(ui, "Could not paste tracks into the queue");
        return;
    }
    if clipboard.cut {
        remove_clipboard_source(&client, &clipboard);
        state.borrow_mut().clipboard = None;
    }
    refresh(ui, state);
    set_status(ui, &format!("Pasted {count} track(s) into the queue"));
}

fn clear_track_selection(state: &Rc<RefCell<State>>) {
    let mut st = state.borrow_mut();
    st.selected.clear();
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
            clear_track_selection(state);
            refresh(ui, state);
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
        clear_track_selection(state);
        refresh(ui, state);
        set_status(ui, "Removed track(s) from the playlist");
    } else {
        set_status(ui, "Could not remove tracks from the playlist");
    }
}

fn remove_queue_entries(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, entry_ids: Vec<i64>) {
    if entry_ids.is_empty() {
        return;
    }
    let client = state.borrow().client.clone();
    let result = client.call::<serde_json::Value>("queue.remove", &QueueRemoveParams { entry_ids });
    if result.is_ok() {
        clear_track_selection(state);
        refresh(ui, state);
        set_status(ui, "Removed track(s) from the queue");
    } else {
        set_status(ui, "Could not remove tracks from the queue");
    }
}

fn show_track_context_menu(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    parent: &impl IsA<gtk::Widget>,
    x: f64,
    y: f64,
    track_id: i64,
) {
    let view = row_view(&state.borrow());
    let ids = context_track_ids(state, track_id);
    if ids.is_empty() {
        return;
    }
    let browse_track = track_by_id(&state.borrow(), track_id);
    let (can_add_playlist, can_paste, paste_target, playlist_id) = {
        let st = state.borrow();
        let paste_target = st
            .selection_target
            .filter(|id| st.playlists.iter().any(|playlist| playlist.id == *id))
            .or_else(|| st.playlists.first().map(|playlist| playlist.id));
        (
            !st.playlists.is_empty(),
            st.clipboard.is_some(),
            paste_target,
            st.playlist_id,
        )
    };
    let (source_playlist, source_queue, source_entry_ids) = match view {
        RowView::Playlist => (
            playlist_id,
            false,
            playlist_entry_ids_for_tracks(&state.borrow(), &ids),
        ),
        RowView::Queue => (
            None,
            true,
            queue_entry_ids_for_tracks(&state.borrow(), &ids),
        ),
        RowView::Library | RowView::Liked => (None, false, Vec::new()),
    };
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
        let entry_ids = source_entry_ids.clone();
        clipboard.push((
            "Cut".into(),
            true,
            Box::new(move || {
                copy_track_selection(
                    &u,
                    &s,
                    ids.clone(),
                    true,
                    source_playlist,
                    source_queue,
                    entry_ids.clone(),
                )
            }),
        ));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = ids.clone();
        let entry_ids = source_entry_ids.clone();
        clipboard.push((
            "Copy".into(),
            true,
            Box::new(move || {
                copy_track_selection(
                    &u,
                    &s,
                    ids.clone(),
                    false,
                    source_playlist,
                    source_queue,
                    entry_ids.clone(),
                )
            }),
        ));
    }
    {
        let paste_label = match view {
            RowView::Library | RowView::Liked => {
                let st = state.borrow();
                match paste_target.and_then(|id| {
                    st.playlists
                        .iter()
                        .find(|playlist| playlist.id == id)
                        .map(|playlist| playlist.name.clone())
                }) {
                    Some(name) => format!("Paste into {name}"),
                    None => "Paste into selected playlist".to_string(),
                }
            }
            RowView::Playlist => "Paste into this playlist".to_string(),
            RowView::Queue => "Paste into Queue".to_string(),
        };
        let enabled = can_paste
            && match view {
                RowView::Library | RowView::Liked => paste_target.is_some(),
                RowView::Playlist => playlist_id.is_some(),
                RowView::Queue => true,
            };
        let action: Box<dyn Fn()> = match view {
            RowView::Queue => {
                let u = ui.clone();
                let s = state.clone();
                Box::new(move || paste_clipboard_into_queue(&u, &s))
            }
            RowView::Library | RowView::Liked => {
                let u = ui.clone();
                let s = state.clone();
                Box::new(move || {
                    if let Some(target) = paste_target {
                        paste_clipboard_into_playlist(&u, &s, target);
                    }
                })
            }
            RowView::Playlist => {
                let u = ui.clone();
                let s = state.clone();
                Box::new(move || {
                    if let Some(target) = playlist_id {
                        paste_clipboard_into_playlist(&u, &s, target);
                    }
                })
            }
        };
        clipboard.push((paste_label, enabled, action));
    }
    groups.push(clipboard);
    let mut manage: Vec<MenuAction> = Vec::new();
    {
        let (label, enabled, action): (String, bool, Box<dyn Fn()>) = match view {
            RowView::Library | RowView::Liked => {
                let u = ui.clone();
                let s = state.clone();
                let ids = ids.clone();
                (
                    "Remove from library".into(),
                    true,
                    Box::new(move || remove_library_tracks(&u, &s, ids.clone())),
                )
            }
            RowView::Playlist => {
                let u = ui.clone();
                let s = state.clone();
                let entry_ids = source_entry_ids.clone();
                let enabled = playlist_id.is_some() && !entry_ids.is_empty();
                let target = playlist_id.unwrap_or_default();
                (
                    "Remove from playlist".into(),
                    enabled,
                    Box::new(move || remove_playlist_entries(&u, &s, target, entry_ids.clone())),
                )
            }
            RowView::Queue => {
                let u = ui.clone();
                let s = state.clone();
                let entry_ids = source_entry_ids.clone();
                let enabled = !entry_ids.is_empty();
                (
                    "Remove from queue".into(),
                    enabled,
                    Box::new(move || remove_queue_entries(&u, &s, entry_ids.clone())),
                )
            }
        };
        manage.push((label, enabled, action));
    }
    {
        let u = ui.clone();
        let s = state.clone();
        let ids = ids.clone();
        manage.push((
            "Properties".into(),
            true,
            Box::new(move || open_tag_editor_for_ids(&u, &s, ids.clone())),
        ));
    }
    groups.push(manage);
    show_context_menu(parent, x, y, groups);
}

fn show_playlist_row_menu(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    row: &gtk::ListBoxRow,
    x: f64,
    y: f64,
    playlist_id: i64,
    playlist_name: &str,
) {
    let (can_paste, current_id) = {
        let st = state.borrow();
        (
            st.clipboard.is_some(),
            st.current.as_ref().map(|track| track.id),
        )
    };
    let mut groups: Vec<Vec<MenuAction>> = Vec::new();
    {
        let u = ui.clone();
        let s = state.clone();
        let show = (
            "Show playlist".to_string(),
            true,
            Box::new(move || open_playlist(&u, &s, playlist_id)) as Box<dyn Fn()>,
        );
        let u = ui.clone();
        let s = state.clone();
        let add_current = (
            "Add current track".to_string(),
            current_id.is_some(),
            Box::new(move || {
                if let Some(track_id) = current_id {
                    add_tracks_to_playlist(&u, &s, vec![track_id], playlist_id);
                }
            }) as Box<dyn Fn()>,
        );
        groups.push(vec![show, add_current]);
    }
    {
        let u = ui.clone();
        let s = state.clone();
        groups.push(vec![(
            format!("Paste into {playlist_name}"),
            can_paste,
            Box::new(move || paste_clipboard_into_playlist(&u, &s, playlist_id)),
        )]);
    }
    show_context_menu(row, x, y, groups);
}

fn mixed_text(tracks: &[Track], get: impl Fn(&Track) -> Option<String>) -> (String, bool) {
    let values: HashSet<Option<String>> = tracks.iter().map(get).collect();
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
    let values: HashSet<Option<i64>> = tracks.iter().map(get).collect();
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

fn open_tag_editor_for_ids(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, ids: Vec<i64>) {
    if ids.is_empty() {
        return;
    }
    let id_set: HashSet<i64> = ids.iter().copied().collect();
    let tracks: Vec<Track> = {
        let st = state.borrow();
        visible_tracks(&st)
            .into_iter()
            .filter(|track| id_set.contains(&track.id))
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
        title,
        artist,
        album,
        album_artist,
        track_no,
        disc_no,
        year,
        genre,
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

    let (dialog, content) = dialog_window(&ui.window, "Edit tags", 560, 560, true);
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
    let d = dialog.clone();
    apply.connect_clicked(move |_| {
        let dirty = *dirty_apply.borrow();
        if !dirty.iter().any(|value| *value) {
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
            cover: None,
        };
        let client = s.borrow().client.clone();
        match client.call::<UpdateTagsResult>("library.update_tags", &params) {
            Ok(result) if result.failed.is_empty() => {
                {
                    let mut st = s.borrow_mut();
                    st.selected.clear();
                    st.art_id = None;
                }
                d.close();
                refresh(&u, &s);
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
                        format!(
                            "#{} {}: {}",
                            failure.track_id, failure.code, failure.message
                        )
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

fn update_position(ui: &Rc<Ui>, position_ms: i64, duration_ms: i64) {
    let duration = duration_ms.max(1);
    ui.progress.set_sensitive(true);
    ui.progress.set_range(0.0, duration as f64);
    ui.progress.set_value(position_ms as f64);
    ui.elapsed.set_text(&format_time(position_ms));
    ui.remaining.set_text(&format!(
        "-{}",
        format_time((duration_ms - position_ms).max(0))
    ));
}

fn set_status(ui: &Rc<Ui>, message: &str) {
    ui.status.set_text(message);
}

fn format_time(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod theme_overlay_tests {
    use super::{
        bundled_theme, find_theme_directory_overlay_in, square_cover_pixbuf, track_sort_album,
    };
    use gtk4::gdk_pixbuf;
    use sirius_audio_protocol::methods::Track;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rigel-{tag}-{}-{}",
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
    fn album_art_is_center_cropped_to_a_square() {
        let root = temp_dir("cover");
        let path = root.join("cover.png");
        let pixbuf = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 300, 200)
            .expect("create test pixbuf");
        pixbuf.savev(&path, "png", &[]).expect("save test cover");

        let square = square_cover_pixbuf(&path).expect("square cover");
        assert_eq!((square.width(), square.height()), (200, 200));

        std::fs::remove_dir_all(root).unwrap();
    }

    fn sort_track(
        id: i64,
        title: &str,
        album: &str,
        disc_no: i64,
        track_no: i64,
    ) -> Track {
        Track {
            id,
            path: format!("/music/{id}.flac"),
            title: Some(title.to_string()),
            artist: Some("Artist".to_string()),
            album: Some(album.to_string()),
            album_artist: None,
            track_no: Some(track_no),
            disc_no: Some(disc_no),
            year: Some(2024),
            genre: Some("Rock".to_string()),
            duration_ms: 1000,
            format: "flac".to_string(),
            sample_rate: 44_100,
            channels: 2,
            bitrate: 0,
            missing: false,
            art_id: None,
        }
    }

    #[test]
    fn album_sort_groups_by_disc_and_track_number() {
        let mut tracks = vec![
            sort_track(1, "Zed", "Zeta", 1, 1),
            sort_track(2, "Second", "Alpha", 1, 2),
            sort_track(3, "First", "Alpha", 1, 1),
            sort_track(4, "Disc two", "Alpha", 2, 1),
        ];
        tracks.sort_by(|a, b| track_sort_album(a, b));
        let ids: Vec<i64> = tracks.iter().map(|track| track.id).collect();
        assert_eq!(ids, vec![3, 2, 4, 1]);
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
