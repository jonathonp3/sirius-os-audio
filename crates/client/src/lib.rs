//! Typed JSON-RPC client for the Sirius Audio daemon.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::Value;

use sirius_audio_protocol::system::{HelloParams, HelloResult};
use sirius_audio_protocol::Event;
use sirius_audio_protocol::Request;

#[derive(Debug, Clone, thiserror::Error)]
pub enum ClientError {
    #[error("socket: {0}")]
    Io(String),
    #[error("protocol: {0}")]
    Protocol(String),
    #[error("rpc {code}: {message}")]
    Rpc { code: i64, message: String },
    #[error("request timed out")]
    Timeout,
    #[error("daemon disconnected")]
    Closed,
}

type Pending = Arc<Mutex<HashMap<i64, Sender<std::result::Result<Value, ClientError>>>>>;

struct Inner {
    writer: Mutex<UnixStream>,
    pending: Pending,
    subscribers: Mutex<Vec<Sender<Event>>>,
    next_id: AtomicI64,
    closed: AtomicBool,
}

#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

impl Client {
    pub fn connect(path: &Path) -> std::result::Result<Self, ClientError> {
        let stream = UnixStream::connect(path)
            .map_err(|error| ClientError::Io(format!("{}: {error}", path.display())))?;
        let reader = BufReader::new(
            stream
                .try_clone()
                .map_err(|error| ClientError::Io(error.to_string()))?,
        );
        let pending: Pending = Arc::new(Mutex::new(HashMap::new()));
        let inner = Arc::new(Inner {
            writer: Mutex::new(stream),
            pending: pending.clone(),
            subscribers: Mutex::new(Vec::new()),
            next_id: AtomicI64::new(1),
            closed: AtomicBool::new(false),
        });
        let reader_inner = inner.clone();
        std::thread::spawn(move || read_loop(reader, reader_inner));
        let client = Self { inner };
        let hello: HelloResult = client.call(
            "system.hello",
            &HelloParams {
                client: "sirius-audio-client".into(),
                version: env!("CARGO_PKG_VERSION").into(),
            },
        )?;
        let _ = hello;
        Ok(client)
    }

    pub fn connect_default() -> std::result::Result<Self, ClientError> {
        Self::connect(&default_socket())
    }

    pub fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        params: &impl serde::Serialize,
    ) -> std::result::Result<T, ClientError> {
        let value = self.call_value(
            method,
            serde_json::to_value(params)
                .map_err(|error| ClientError::Protocol(error.to_string()))?,
        )?;
        serde_json::from_value(value).map_err(|error| ClientError::Protocol(error.to_string()))
    }

    pub fn call_value(
        &self,
        method: &str,
        params: Value,
    ) -> std::result::Result<Value, ClientError> {
        if self.inner.closed.load(Ordering::SeqCst) {
            return Err(ClientError::Closed);
        }
        let id = self.inner.next_id.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = mpsc::channel();
        self.inner.pending.lock().unwrap().insert(id, sender);
        let request = Request {
            jsonrpc: "2.0".into(),
            id,
            method: method.into(),
            params: Some(params),
        };
        let line = serde_json::to_string(&request)
            .map_err(|error| ClientError::Protocol(error.to_string()))?;
        {
            let mut writer = self.inner.writer.lock().unwrap();
            writeln!(writer, "{line}").map_err(|error| ClientError::Io(error.to_string()))?;
            writer
                .flush()
                .map_err(|error| ClientError::Io(error.to_string()))?;
        }
        match receiver.recv_timeout(Duration::from_secs(30)) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.inner.pending.lock().unwrap().remove(&id);
                Err(ClientError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(ClientError::Closed),
        }
    }

    pub fn subscribe(&self) -> Receiver<Event> {
        let (sender, receiver) = mpsc::channel();
        self.inner.subscribers.lock().unwrap().push(sender);
        receiver
    }

    pub fn is_connected(&self) -> bool {
        !self.inner.closed.load(Ordering::SeqCst)
    }
}

fn read_loop(reader: BufReader<UnixStream>, inner: Arc<Inner>) {
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(&line) {
            Ok(value) => value,
            Err(_) => continue,
        };
        if let Some(id) = value.get("id").and_then(Value::as_i64) {
            if let Some(sender) = inner.pending.lock().unwrap().remove(&id) {
                let result = if let Some(error) = value.get("error") {
                    Err(ClientError::Rpc {
                        code: error.get("code").and_then(Value::as_i64).unwrap_or(-1),
                        message: error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .into(),
                    })
                } else {
                    Ok(value.get("result").cloned().unwrap_or(Value::Null))
                };
                let _ = sender.send(result);
            }
        } else if let Some(method) = value.get("method").and_then(Value::as_str) {
            let event = Event {
                jsonrpc: "2.0".into(),
                method: method.into(),
                params: value.get("params").cloned().unwrap_or(Value::Null),
            };
            let mut subscribers = inner.subscribers.lock().unwrap();
            subscribers.retain(|sender| sender.send(event.clone()).is_ok());
        }
    }
    inner.closed.store(true, Ordering::SeqCst);
    let mut pending = inner.pending.lock().unwrap();
    for (_, sender) in pending.drain() {
        let _ = sender.send(Err(ClientError::Closed));
    }
}

pub fn default_socket() -> PathBuf {
    if let Ok(path) = std::env::var("SIRIUS_AUDIO_SOCKET") {
        return PathBuf::from(path);
    }
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        return PathBuf::from(runtime).join("sirius-audio.sock");
    }
    PathBuf::from("/tmp/sirius-audio.sock")
}
