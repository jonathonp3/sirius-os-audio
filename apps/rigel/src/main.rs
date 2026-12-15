use gtk4 as gtk;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use glib::ControlFlow;
use libadwaita as adw;
mod mpris;
use libadwaita::prelude::*;

use sirius_audio_client::Client;
use sirius_audio_protocol::library::{ArtParams, ArtResult};
use sirius_audio_protocol::methods::{SearchParams, SearchResult, Track};
use sirius_audio_protocol::player::{
    PlayerPlayParams, PlayerPlayResult, PlayerStateParams, PlayerStateResult, PlayerToggleResult,
    PlayerVolumeParams, PlayerVolumeResult,
};
use sirius_audio_protocol::queue::{QueueAddParams, QueueAddResult, QueueGetResult};
use sirius_audio_protocol::{EmptyParams, Event};

struct State {
    client: Client,
    current: Option<Track>,
    queue: Vec<Track>,
    library: Vec<Track>,
    playing: bool,
    duration_ms: i64,
    art_id: Option<String>,
}

struct Ui {
    art: gtk::Picture,
    title: gtk::Label,
    artist: gtk::Label,
    album: gtk::Label,
    elapsed: gtk::Label,
    remaining: gtk::Label,
    progress: gtk::Scale,
    play_button: gtk::Button,
    queue_list: gtk::ListBox,
    list_header: gtk::Label,
    status: gtk::Label,
    volume: gtk::Scale,
    queue_count: gtk::Label,
}

fn main() -> glib::ExitCode {
    if std::env::args().any(|arg| arg == "--version") {
        println!("rigel {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    let app = adw::Application::builder()
        .application_id("org.siriusos.Rigel")
        .build();
    app.connect_activate(build_ui);
    app.run()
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
        playing: false,
        duration_ms: 0,
        art_id: None,
    }));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Rigel")
        .default_width(1080)
        .default_height(760)
        .build();
    let close_client = client.clone();
    window.connect_close_request(move |_| {
        if sirius_audio_tray::owned_daemon() {
            let _: Result<serde_json::Value, _> =
                close_client.call_value("system.shutdown", serde_json::json!({}));
        }
        glib::Propagation::Proceed
    });
    let tray_window = window.clone();
    let tray_client = client.clone();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        while let Ok(action) = tray_receiver.try_recv() {
            match action {
                sirius_audio_tray::Action::Show => tray_window.present(),
                sirius_audio_tray::Action::Hide => tray_window.set_visible(false),
                sirius_audio_tray::Action::Quit => {
                    if sirius_audio_tray::owned_daemon() {
                        let _: Result<serde_json::Value, _> =
                            tray_client.call_value("system.shutdown", serde_json::json!({}));
                    }
                    std::process::exit(0);
                }
            }
        }
        ControlFlow::Continue
    });

    install_css();
    let art = gtk::Picture::new();
    art.set_size_request(300, 300);
    art.set_content_fit(gtk::ContentFit::Cover);
    art.set_can_shrink(false);
    art.add_css_class("album-art");
    art.set_vexpand(false);

    let title = gtk::Label::new(None);
    title.add_css_class("track-title");
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.set_max_width_chars(32);
    let artist = gtk::Label::new(None);
    artist.add_css_class("track-artist");
    artist.set_xalign(0.0);
    let album = gtk::Label::new(None);
    album.add_css_class("track-album");
    album.set_xalign(0.0);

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
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 18);
    controls.set_halign(gtk::Align::Center);
    controls.append(&prev);
    controls.append(&play_button);
    controls.append(&next);

    let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.01);
    volume.set_value(0.8);
    volume.set_draw_value(false);
    volume.set_size_request(140, -1);
    let volume_icon = gtk::Image::from_icon_name("audio-volume-medium-symbolic");
    let volume_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    volume_row.set_halign(gtk::Align::Center);
    volume_row.append(&volume_icon);
    volume_row.append(&volume);

    let now_panel = gtk::Box::new(gtk::Orientation::Vertical, 12);
    now_panel.add_css_class("now-panel");
    now_panel.set_width_request(360);
    now_panel.set_valign(gtk::Align::Start);
    now_panel.append(&art);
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
    let queue_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    queue_header.append(&list_header);
    queue_header.append(&queue_count);
    queue_header.set_hexpand(true);

    let queue_list = gtk::ListBox::new();
    queue_list.set_selection_mode(gtk::SelectionMode::None);
    queue_list.set_activate_on_single_click(true);
    queue_list.add_css_class("track-list");
    let scrolled = gtk::ScrolledWindow::new();
    scrolled.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scrolled.set_vexpand(true);
    scrolled.set_child(Some(&queue_list));

    let status = gtk::Label::new(Some("Connected to Sirius Audio"));
    status.add_css_class("status");
    status.set_xalign(0.0);

    let right = gtk::Box::new(gtk::Orientation::Vertical, 10);
    right.add_css_class("queue-pane");
    right.set_hexpand(true);
    right.append(&queue_header);
    right.append(&scrolled);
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
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&root));
    window.set_content(Some(&toolbar));

    let responsive_queue = right.clone();
    let responsive_window = window.clone();
    glib::timeout_add_local(Duration::from_millis(200), move || {
        let compact = responsive_window.width() > 0 && responsive_window.width() < 840;
        responsive_queue.set_visible(!compact);
        ControlFlow::Continue
    });

    let ui = Rc::new(Ui {
        art,
        title: title.clone(),
        artist: artist.clone(),
        album: album.clone(),
        elapsed: elapsed.clone(),
        remaining: remaining.clone(),
        progress: progress.clone(),
        play_button: play_button.clone(),
        queue_list: queue_list.clone(),
        list_header: list_header.clone(),
        status: status.clone(),
        volume: volume.clone(),
        queue_count: queue_count.clone(),
    });

    wire_controls(&ui, &state);
    wire_events(&ui, &state, window.clone());
    refresh(&ui, &state);
    window.present();
}

fn install_css() {
    let css = r#"
    window { background-color: #1e282c; color: #c3c7d1; }
    .now-panel { padding: 18px 24px; }
    .album-art { border-radius: 12px; background-color: #273338; }
    .track-title { font-size: 22px; font-weight: 800; }
    .track-artist { font-size: 14px; color: #aeb5bd; }
    .track-album { font-size: 12px; color: #8b99a0; }
    .time { font-size: 11px; color: #8b99a0; font-feature-settings: "tnum"; }
    .transport { background: transparent; border: none; box-shadow: none; min-width: 42px; min-height: 42px; }
    .play-button { min-width: 56px; min-height: 56px; border-radius: 28px; background-color: #76a7a7; color: #0f1e20; }
    .section-title { font-size: 12px; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; color: #8b99a0; }
    .dim { font-size: 11px; color: #6f7d84; }
    .status { font-size: 11px; color: #6f7d84; padding-top: 4px; }
    headerbar { background-color: #1e282c; border-bottom: 1px solid #344248; box-shadow: none; }
    .queue-pane { background-color: transparent; border-left: 1px solid #344248; padding: 18px 20px; }
    .dock { background-color: transparent; border-top: 1px solid #344248; padding: 10px 20px; }
    .track-list { background: transparent; }
    .track-row { padding: 8px 10px; border-radius: 8px; }
    .track-row:hover { background-color: alpha(#76a7a7, 0.06); }
    .row-title { font-weight: 600; font-size: 13px; }
    .row-artist { font-size: 11px; color: #8b99a0; }
    .row-time { font-size: 11px; color: #6f7d84; }
    "#;
    let palette = sirius_audio_theme::current();
    let css = css
        .replace("#1e282c", &palette.bg)
        .replace("#222e32", &palette.base)
        .replace("#273338", &palette.panel)
        .replace("#344248", &palette.border)
        .replace("#c3c7d1", &palette.text)
        .replace("#aeb5bd", &palette.text_soft)
        .replace("#8b99a0", &palette.muted)
        .replace("#6f7d84", &palette.muted_dim)
        .replace("#76a7a7", &palette.accent)
        .replace("#0f1e20", &palette.accent_fg);
    let css = format!(
        "{css}\n.play-button {{ background-color: {}; color: {}; }}",
        palette.accent, palette.accent_fg
    );
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css);
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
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
                let _: Result<serde_json::Value, _> = s.borrow().client.call_value(
                    "player.seek",
                    serde_json::json!({ "position_ms": (value * duration as f64) as i64 }),
                );
            }
            let _ = &u;
            glib::Propagation::Proceed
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
                        update_position(&u, position, duration);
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
    let result: Result<QueueGetResult, _> =
        state.borrow().client.call("queue.get", &EmptyParams {});
    let player: Result<PlayerStateResult, _> = state
        .borrow()
        .client
        .call("player.state", &PlayerStateParams {});
    let library: Result<SearchResult, _> = state.borrow().client.call(
        "library.search",
        &SearchParams {
            query: String::new(),
            limit: Some(80),
            offset: Some(0),
        },
    );
    if let Ok(player) = player {
        apply_player_state(ui, state, player);
    }
    if let Ok(queue) = result {
        let tracks: Vec<Track> = queue.items.into_iter().map(|item| item.track).collect();
        state.borrow_mut().queue = tracks.clone();
        if tracks.is_empty() {
            if let Ok(library) = library {
                state.borrow_mut().library = library.tracks;
            }
        }
        render_list(ui, state);
    } else if let Err(error) = result {
        set_status(ui, &format!("{error}"));
    }
    if let Err(error) = state
        .borrow()
        .client
        .call::<serde_json::Value>("system.status", &EmptyParams {})
    {
        set_status(ui, &format!("{error}"));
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
            ui.art.set_filename(Some(&path));
        }
    }
}

fn render_list(ui: &Rc<Ui>, state: &Rc<RefCell<State>>) {
    while let Some(child) = ui.queue_list.first_child() {
        ui.queue_list.remove(&child);
    }
    let (tracks, library_mode) = {
        let state = state.borrow();
        if state.queue.is_empty() {
            (state.library.clone(), true)
        } else {
            (state.queue.clone(), false)
        }
    };
    ui.list_header
        .set_text(if library_mode { "Library" } else { "Up next" });
    ui.queue_count.set_text(&format!("{} tracks", tracks.len()));
    for track in tracks {
        let row = gtk::ListBoxRow::new();
        row.add_css_class("track-row");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 1);
        text.set_hexpand(true);
        let title = gtk::Label::new(Some(track.title.as_deref().unwrap_or("Untitled")));
        title.set_xalign(0.0);
        title.add_css_class("row-title");
        let artist = gtk::Label::new(Some(&format!(
            "{} · {}",
            track.artist.as_deref().unwrap_or("Unknown artist"),
            track.album.as_deref().unwrap_or("Unknown album")
        )));
        artist.set_xalign(0.0);
        artist.add_css_class("row-artist");
        text.append(&title);
        text.append(&artist);
        let time = gtk::Label::new(Some(&format_time(track.duration_ms)));
        time.add_css_class("row-time");
        line.append(&text);
        line.append(&time);
        row.set_child(Some(&line));
        let track_id = track.id;
        let s = state.clone();
        let u = ui.clone();
        row.connect_activate(move |_| {
            let client = s.borrow().client.clone();
            let _: Result<QueueAddResult, _> = client.call(
                "queue.add",
                &QueueAddParams {
                    track_ids: vec![track_id],
                    position: None,
                },
            );
            let _: Result<PlayerPlayResult, _> = client.call(
                "player.play",
                &PlayerPlayParams {
                    track_id: Some(track_id),
                },
            );
            refresh(&u, &s);
        });
        ui.queue_list.append(&row);
    }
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
