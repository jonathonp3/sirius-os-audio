#[cfg(test)]
mod tests {
    use crate::*;
    use crate::methods::*;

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
}