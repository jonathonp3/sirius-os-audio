use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use eframe::egui;
use egui::{Color32, CornerRadius, RichText, Vec2};
use sirius_audio_client::Client;
use sirius_audio_protocol::library::{ArtParams, ArtResult};
use sirius_audio_protocol::methods::{SearchParams, SearchResult, Track};
use sirius_audio_protocol::player::{
    PlayerPlayParams, PlayerStateParams, PlayerStateResult, PlayerVolumeParams,
};
use sirius_audio_protocol::queue::{QueueAddParams, QueueGetResult};
use sirius_audio_protocol::visualizer::{VisualizerSubscribeParams, VisualizerSubscribeResult};
use sirius_audio_protocol::{EmptyParams, Event};

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Library,
    Queue,
}

struct Bellatrix {
    client: Option<Client>,
    error: Option<String>,
    view: View,
    search: String,
    tracks: Vec<Track>,
    queue: Vec<Track>,
    current: Option<Track>,
    playing: bool,
    position_ms: i64,
    duration_ms: i64,
    volume: f64,
    palette: Vec<Color32>,
    art_path: Option<PathBuf>,
    art: Option<egui::TextureHandle>,
    art_id: Option<String>,
    bands: Vec<f32>,
    events: Option<Receiver<Event>>,
    status: String,
}

impl Bellatrix {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self {
            client: None,
            error: None,
            view: View::Library,
            search: String::new(),
            tracks: Vec::new(),
            queue: Vec::new(),
            current: None,
            playing: false,
            position_ms: 0,
            duration_ms: 0,
            volume: 0.8,
            palette: Vec::new(),
            art_path: None,
            art: None,
            art_id: None,
            bands: Vec::new(),
            events: None,
            status: String::new(),
        };
        app.configure_style(&cc.egui_ctx);
        match Client::connect_default() {
            Ok(client) => {
                app.events = Some(client.subscribe());
                app.client = Some(client);
                app.refresh();
                app.subscribe_visualizer();
            }
            Err(error) => app.error = Some(format!("Cannot connect to the daemon: {error}")),
        }
        app
    }

    fn configure_style(&self, ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(18, 19, 22);
        visuals.window_fill = Color32::from_rgb(18, 19, 22);
        visuals.extreme_bg_color = Color32::from_rgb(14, 15, 18);
        visuals.faint_bg_color = Color32::from_rgb(27, 29, 33);
        visuals.selection.bg_fill = Color32::from_rgb(91, 140, 255);
        visuals.selection.stroke.color = Color32::WHITE;
        visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(220, 223, 228);
        ctx.set_visuals(visuals);
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(8.0, 7.0);
        style.spacing.button_padding = Vec2::new(10.0, 6.0);
        ctx.set_style(style);
    }

    fn refresh(&mut self) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let queue: Result<QueueGetResult, _> = client.call("queue.get", &EmptyParams {});
        if let Ok(queue) = queue {
            self.queue = queue.items.into_iter().map(|item| item.track).collect();
        }
        let player: Result<PlayerStateResult, _> =
            client.call("player.state", &PlayerStateParams {});
        if let Ok(player) = player {
            self.apply_player(player);
        }
        let search: Result<SearchResult, _> = client.call(
            "library.search",
            &SearchParams {
                query: self.search.clone(),
                limit: Some(200),
                offset: Some(0),
            },
        );
        if let Ok(search) = search {
            self.tracks = search.tracks;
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
        self.position_ms = player.position_ms;
        self.duration_ms = player.duration_ms;
        self.volume = player.volume;
        let changed = self.current.as_ref().map(|track| track.id)
            != player.track.as_ref().map(|track| track.id);
        if let Some(track) = player.track {
            self.current = Some(track);
        }
        if changed {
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
                        self.position_ms = position;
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
                    self.status = format!(
                        "Library {}",
                        event
                            .params
                            .get("state")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("scanning")
                    );
                }
                _ => {}
            }
        }
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        ui.label(RichText::new("Bellatrix").size(20.0).strong());
        ui.label(
            RichText::new("Sirius Audio library")
                .size(11.0)
                .color(Color32::from_rgb(150, 156, 166)),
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
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(125, 132, 142)),
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new("No playlists yet")
                .size(12.0)
                .color(Color32::from_rgb(130, 136, 146)),
        );
        if !self.status.is_empty() {
            ui.add_space(12.0);
            ui.label(
                RichText::new(&self.status)
                    .size(10.0)
                    .color(Color32::from_rgb(120, 126, 136)),
            );
        }
    }

    fn center_panel(&mut self, ui: &mut egui::Ui) {
        let (title, subtitle) = if self.view == View::Library {
            ("Library", format!("{} tracks", self.tracks.len()))
        } else {
            ("Queue", format!("{} tracks", self.queue.len()))
        };
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.heading(title);
            ui.label(
                RichText::new(subtitle)
                    .size(12.0)
                    .color(Color32::from_rgb(145, 151, 162)),
            );
        });
        if self.view == View::Library {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search)
                        .hint_text("Search title, artist, album…")
                        .desired_width(320.0),
                );
                if ui.button("Search").clicked() {
                    self.refresh();
                }
            });
        }
        ui.separator();
        let tracks = if self.view == View::Library {
            self.tracks.clone()
        } else {
            self.queue.clone()
        };
        let mut action = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for track in tracks {
                    let selected = self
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
                            .size(13.0)
                            .color(if selected {
                                Color32::from_rgb(180, 205, 255)
                            } else {
                                Color32::from_rgb(225, 228, 233)
                            }),
                        )
                        .fill(if selected {
                            Color32::from_rgb(32, 40, 55)
                        } else {
                            Color32::TRANSPARENT
                        })
                        .min_size(Vec2::new(ui.available_width(), 42.0)),
                    );
                    if response.clicked() {
                        action = Some(track.id);
                    }
                }
            });
        if let Some(track_id) = action {
            self.play(track_id);
        }
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        ui.add_space(10.0);
        let art_size = 280.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(art_size), egui::Sense::hover());
        let fallback = self
            .palette
            .first()
            .copied()
            .unwrap_or(Color32::from_rgb(42, 46, 54));
        ui.painter()
            .rect_filled(rect, CornerRadius::same(12), fallback);
        if let Some(texture) = &self.art {
            ui.put(
                rect,
                egui::Image::new(texture).fit_to_exact_size(Vec2::splat(art_size)),
            );
        }
        ui.add_space(14.0);
        if let Some(track) = &self.current {
            ui.label(
                RichText::new(track.title.as_deref().unwrap_or("Untitled"))
                    .size(20.0)
                    .strong(),
            );
            ui.label(
                RichText::new(track.artist.as_deref().unwrap_or("Unknown artist"))
                    .size(13.0)
                    .color(Color32::from_rgb(175, 181, 191)),
            );
            ui.label(
                RichText::new(track.album.as_deref().unwrap_or("Unknown album"))
                    .size(11.0)
                    .color(Color32::from_rgb(135, 142, 152)),
            );
        } else {
            ui.label(RichText::new("Nothing playing").size(18.0).strong());
            ui.label(
                RichText::new("Choose a track from the library")
                    .size(12.0)
                    .color(Color32::from_rgb(140, 146, 156)),
            );
        }
        ui.add_space(10.0);
        let progress = if self.duration_ms > 0 {
            self.position_ms as f32 / self.duration_ms as f32
        } else {
            0.0
        };
        ui.add(
            egui::ProgressBar::new(progress)
                .show_percentage()
                .desired_height(5.0),
        );
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format_time(self.position_ms))
                    .size(10.0)
                    .color(Color32::from_rgb(135, 142, 152)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format_time(self.duration_ms))
                        .size(10.0)
                        .color(Color32::from_rgb(135, 142, 152)),
                );
            });
        });
        ui.horizontal(|ui| {
            if ui.button("⏮").clicked() {
                self.transport("player.previous");
            }
            if ui
                .button(RichText::new(if self.playing { "⏸" } else { "▶" }).size(22.0))
                .clicked()
            {
                self.transport(if self.playing {
                    "player.pause"
                } else {
                    "player.play"
                });
            }
            if ui.button("⏭").clicked() {
                self.transport("player.next");
            }
        });
        let mut volume = self.volume;
        if ui
            .add(egui::Slider::new(&mut volume, 0.0..=1.0).show_value(false))
            .changed()
        {
            self.volume = volume;
            if let Some(client) = self.client.as_ref() {
                let _: Result<serde_json::Value, _> =
                    client.call("player.volume", &PlayerVolumeParams { volume });
            }
        }
        ui.add_space(10.0);
        ui.separator();
        ui.label(
            RichText::new("SPECTRUM")
                .size(10.0)
                .strong()
                .color(Color32::from_rgb(125, 132, 142)),
        );
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 110.0), egui::Sense::hover());
        self.paint_bands(ui, rect);
    }

    fn paint_bands(&self, ui: &egui::Ui, rect: egui::Rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(8), Color32::from_rgb(22, 24, 28));
        if self.bands.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Play a track to see the spectrum",
                egui::FontId::proportional(10.0),
                Color32::from_rgb(100, 106, 116),
            );
            return;
        }
        let count = self.bands.len().max(1);
        let gap = 2.0;
        let width = (rect.width() - gap * (count as f32 + 1.0)) / count as f32;
        let accent = self
            .palette
            .get(1)
            .copied()
            .unwrap_or(Color32::from_rgb(91, 140, 255));
        for (index, value) in self.bands.iter().enumerate() {
            let height = (rect.height() - 8.0) * value.clamp(0.0, 1.0);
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
        ctx.request_repaint_after(Duration::from_millis(50));
        self.ensure_texture(ctx);
        self.drain_events();
        if let Some(error) = &self.error {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.centered_and_justified(|ui| ui.label(RichText::new(error).size(16.0)));
            });
            return;
        }
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Bellatrix").size(14.0).strong());
                ui.separator();
                ui.label(
                    RichText::new(if self.playing { "Playing" } else { "Stopped" })
                        .size(11.0)
                        .color(Color32::from_rgb(140, 146, 156)),
                );
            });
        });
        egui::SidePanel::left("navigation")
            .resizable(true)
            .default_width(180.0)
            .show(ctx, |ui| self.left_panel(ui));
        egui::SidePanel::right("now-playing")
            .resizable(true)
            .default_width(320.0)
            .show(ctx, |ui| self.right_panel(ui));
        egui::CentralPanel::default().show(ctx, |ui| self.center_panel(ui));
    }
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

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1280.0, 820.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Bellatrix",
        options,
        Box::new(|cc| Ok(Box::new(Bellatrix::new(cc)))),
    )
}
