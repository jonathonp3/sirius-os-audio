#[cfg(test)]
mod tests {
    use crate::events::*;
    use crate::library::*;
    use crate::methods::*;
    use crate::player::*;
    use crate::playlist::*;
    use crate::queue::*;
    use crate::system::*;
    use crate::visualizer::*;
    use crate::*;

    #[test]
    fn test_request_roundtrip() {
        let req = Request {
            jsonrpc: "2.0".to_string(),
            id: 1,
            method: "system.hello".to_string(),
            params: Some(serde_json::json!({"client": "rigel", "version": "0.1.0"})),
        };

        let json = serde_json::to_string(&req).unwrap();
        let deserialized: Request = serde_json::from_str(&json).unwrap();

        assert_eq!(req.jsonrpc, deserialized.jsonrpc);
        assert_eq!(req.id, deserialized.id);
        assert_eq!(req.method, deserialized.method);
    }

    #[test]
    fn test_response_roundtrip() {
        let resp = Response {
            jsonrpc: "2.0".to_string(),
            id: 1,
            result: Some(serde_json::json!({"engine": "sirius-audio", "version": "0.1.0"})),
            error: None,
        };

        let json = serde_json::to_string(&resp).unwrap();
        let deserialized: Response = serde_json::from_str(&json).unwrap();

        assert_eq!(resp.jsonrpc, deserialized.jsonrpc);
        assert_eq!(resp.id, deserialized.id);
        assert!(deserialized.result.is_some());
        assert!(deserialized.error.is_none());
    }

    #[test]
    fn test_event_roundtrip() {
        let event = Event {
            jsonrpc: "2.0".to_string(),
            method: "library.changed".to_string(),
            params: serde_json::json!({"track_ids": [1, 2, 3]}),
        };

        let json = serde_json::to_string(&event).unwrap();
        let deserialized: Event = serde_json::from_str(&json).unwrap();

        assert_eq!(event.jsonrpc, deserialized.jsonrpc);
        assert_eq!(event.method, deserialized.method);
    }

    #[test]
    fn test_hello_params_roundtrip() {
        let params = HelloParams {
            client: "rigel".to_string(),
            version: "0.1.0".to_string(),
        };

        let json = serde_json::to_string(&params).unwrap();
        let deserialized: HelloParams = serde_json::from_str(&json).unwrap();

        assert_eq!(params.client, deserialized.client);
        assert_eq!(params.version, deserialized.version);
    }

    fn sample_track() -> Track {
        Track {
            id: 1,
            path: "/music/track.flac".to_string(),
            title: Some("Test Track".to_string()),
            artist: Some("Test Artist".to_string()),
            album: Some("Test Album".to_string()),
            album_artist: None,
            track_no: Some(1),
            disc_no: Some(1),
            year: None,
            genre: None,
            duration_ms: 180000,
            format: "flac".to_string(),
            sample_rate: 44100,
            channels: 2,
            bitrate: 1411,
            missing: false,
            art_id: Some("abc123".to_string()),
        }
    }

    #[test]
    fn test_track_roundtrip() {
        let track = Track {
            id: 1,
            path: "/music/track.flac".to_string(),
            title: Some("Test Track".to_string()),
            artist: Some("Test Artist".to_string()),
            album: Some("Test Album".to_string()),
            album_artist: None,
            track_no: Some(1),
            disc_no: Some(1),
            year: None,
            genre: None,
            duration_ms: 180000,
            format: "flac".to_string(),
            sample_rate: 44100,
            channels: 2,
            bitrate: 1411,
            missing: false,
            art_id: Some("abc123".to_string()),
        };

        let json = serde_json::to_string(&track).unwrap();
        let deserialized: Track = serde_json::from_str(&json).unwrap();

        assert_eq!(track.id, deserialized.id);
        assert_eq!(track.path, deserialized.path);
        assert_eq!(track.title, deserialized.title);
    }

    #[test]
    fn queue_item_carries_resolved_track() {
        let item = QueueItem {
            entry_id: 9,
            position: 0,
            track_id: 1,
            track: sample_track(),
        };
        let value = serde_json::to_value(&item).unwrap();
        assert_eq!(value["track"]["id"], 1);
        let decoded: QueueItem = serde_json::from_value(value).unwrap();
        assert_eq!(decoded.track.id, 1);
    }

    #[test]
    fn playlist_entries_and_export_shape() {
        let entry = PlaylistEntry {
            entry_id: 4,
            position: 0,
            track_id: 1,
            track: sample_track(),
        };
        let get = PlaylistGetResult {
            id: 2,
            name: "Mix".into(),
            entries: vec![entry],
        };
        let value = serde_json::to_value(&get).unwrap();
        assert_eq!(value["entries"][0]["track"]["id"], 1);

        let export = PlaylistExportParams {
            id: 2,
            path: "/tmp/mix.m3u8".into(),
            format: Some("m3u8".into()),
            relative: Some(true),
            force: Some(false),
            missing: Some("fail".into()),
        };
        assert_eq!(serde_json::to_value(export).unwrap()["missing"], "fail");
    }

    #[test]
    fn player_state_matches_documented_shape() {
        let state = PlayerStateResult {
            state: "playing".into(),
            track: Some(sample_track()),
            position_ms: 10,
            duration_ms: 180000,
            volume: 0.8,
            device: Some("default".into()),
        };
        let value = serde_json::to_value(&state).unwrap();
        assert_eq!(value["track"]["id"], 1);
        assert_eq!(value["duration_ms"], 180000);
        assert_eq!(value["device"], "default");
    }

    #[test]
    fn tag_fields_distinguish_omitted_from_explicit_null() {
        let omitted: UpdateTagsParams = serde_json::from_value(serde_json::json!({
            "track_ids": [1],
            "fields": {}
        }))
        .unwrap();
        assert!(
            omitted.fields.album.is_none(),
            "omitted field must mean keep"
        );

        let cleared: UpdateTagsParams = serde_json::from_value(serde_json::json!({
            "track_ids": [1],
            "fields": {"album": null}
        }))
        .unwrap();
        assert_eq!(
            cleared.fields.album,
            Some(None),
            "explicit null must mean clear"
        );
    }

    #[test]
    fn system_and_visualizer_shapes() {
        let status = SystemStatusResult {
            version: "0.1.0".into(),
            uptime_s: 3,
            clients: 1,
            scan: None,
        };
        assert_eq!(serde_json::to_value(status).unwrap()["uptime_s"], 3);
        let subscribe = VisualizerSubscribeResult {
            subscription_id: 1,
            bands: 64,
        };
        assert_eq!(serde_json::to_value(subscribe).unwrap()["bands"], 64);
        let event = VisualizerBandsEvent {
            subscription_id: 1,
            bands: vec![0.0, 0.5],
        };
        assert_eq!(serde_json::to_value(event).unwrap()["bands"][1], 0.5);
    }

    #[test]
    fn liked_shapes() {
        let _: LikedParams = serde_json::from_str("{}").unwrap();
        let params = SetLikedParams {
            track_ids: vec![3, 1],
            liked: true,
        };
        assert_eq!(
            serde_json::to_value(&params).unwrap(),
            serde_json::json!({"track_ids": [3, 1], "liked": true})
        );
        let result: SetLikedResult = serde_json::from_str(r#"{"track_ids":[1,3]}"#).unwrap();
        assert_eq!(result.track_ids, vec![1, 3]);
        let liked = LikedResult {
            track_ids: vec![1, 3],
        };
        assert_eq!(
            serde_json::to_value(liked).unwrap(),
            serde_json::json!({"track_ids": [1, 3]})
        );
    }
}
