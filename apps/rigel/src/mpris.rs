//! MPRIS integration for Rigel.

use mpris_server::{Metadata, PlaybackStatus, Player, Time};
use serde_json::json;
use sirius_audio_client::Client;
use sirius_audio_protocol::library::{ArtParams, ArtResult};
use sirius_audio_protocol::player::{PlayerStateParams, PlayerStateResult};
use sirius_audio_protocol::EmptyParams;

pub fn spawn(client: Client) {
    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(_) => return,
        };
        runtime.block_on(async move {
            let player = match Player::builder("org.siriusos.Rigel")
                .identity("Rigel")
                .desktop_entry("org.siriusos.Rigel")
                .can_quit(true)
                .can_control(true)
                .can_play(true)
                .can_pause(true)
                .can_go_next(true)
                .can_go_previous(true)
                .can_seek(true)
                .build()
                .await
            {
                Ok(player) => player,
                Err(_) => return,
            };

            for (method, signal) in [
                ("player.play", "play"),
                ("player.pause", "pause"),
                ("player.stop", "stop"),
                ("player.next", "next"),
                ("player.previous", "previous"),
            ] {
                let client = client.clone();
                let _ = signal;
                match method {
                    "player.play" => player.connect_play({
                        let client = client.clone();
                        move |_| {
                            let _: Result<serde_json::Value, _> =
                                client.call_value("player.play", json!({}));
                        }
                    }),
                    "player.pause" => player.connect_pause({
                        let client = client.clone();
                        move |_| {
                            let _: Result<serde_json::Value, _> =
                                client.call_value("player.pause", json!({}));
                        }
                    }),
                    "player.stop" => player.connect_stop({
                        let client = client.clone();
                        move |_| {
                            let _: Result<serde_json::Value, _> =
                                client.call_value("player.stop", json!({}));
                        }
                    }),
                    "player.next" => player.connect_next({
                        let client = client.clone();
                        move |_| {
                            let _: Result<serde_json::Value, _> =
                                client.call_value("player.next", json!({}));
                        }
                    }),
                    "player.previous" => player.connect_previous({
                        let client = client.clone();
                        move |_| {
                            let _: Result<serde_json::Value, _> =
                                client.call_value("player.previous", json!({}));
                        }
                    }),
                    _ => {}
                }
            }
            player.connect_play_pause({
                let client = client.clone();
                move |player| {
                    let method = if player.playback_status() == PlaybackStatus::Playing {
                        "player.pause"
                    } else {
                        "player.play"
                    };
                    let _: Result<serde_json::Value, _> = client.call_value(method, json!({}));
                }
            });
            player.connect_seek({
                let client = client.clone();
                move |_player, time| {
                    let _: Result<serde_json::Value, _> = client.call_value(
                        "player.seek",
                        json!({ "position_ms": time.as_micros() / 1000 }),
                    );
                }
            });
            player.connect_set_position({
                let client = client.clone();
                move |_player, _track, time| {
                    let _: Result<serde_json::Value, _> = client.call_value(
                        "player.seek",
                        json!({ "position_ms": time.as_micros() / 1000 }),
                    );
                }
            });
            player.connect_set_volume({
                let client = client.clone();
                move |_player, volume| {
                    let _: Result<serde_json::Value, _> =
                        client.call_value("player.volume", json!({ "volume": volume }));
                }
            });

            let update_player = &player;
            let update_client = client;
            let update = async move {
                let mut last_track: Option<i64> = None;
                loop {
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    let state: Result<PlayerStateResult, _> =
                        update_client.call("player.state", &PlayerStateParams {});
                    let Ok(state) = state else { continue };
                    let status = match state.state.as_str() {
                        "playing" => PlaybackStatus::Playing,
                        "paused" => PlaybackStatus::Paused,
                        _ => PlaybackStatus::Stopped,
                    };
                    let _ = update_player.set_playback_status(status).await;
                    if state.track.as_ref().map(|track| track.id) != last_track {
                        last_track = state.track.as_ref().map(|track| track.id);
                        let art = state.track.as_ref().and_then(|track| {
                            update_client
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
                        });
                        let metadata = state.track.as_ref().map(|track| {
                            let mut builder = Metadata::builder()
                                .title(track.title.clone().unwrap_or_else(|| "Untitled".into()))
                                .length(Time::from_millis(track.duration_ms));
                            if let Some(artist) = &track.artist {
                                builder = builder.artist([artist.clone()]);
                            }
                            if let Some(album) = &track.album {
                                builder = builder.album(album.clone());
                            }
                            if let Some(track_no) = track.track_no {
                                builder = builder.track_number(track_no as i32);
                            }
                            if let Some(path) = &art {
                                builder = builder.art_url(format!("file://{path}"));
                            }
                            builder.build()
                        });
                        let _ = update_player
                            .set_metadata(metadata.unwrap_or_default())
                            .await;
                    }
                    update_player.set_position(Time::from_millis(state.position_ms));
                    let _: Result<serde_json::Value, _> =
                        update_client.call("system.status", &EmptyParams {});
                }
            };
            tokio::join!(player.run(), update);
        });
    });
}
