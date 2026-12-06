use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use aether_diag::codes::WP_CELL_IO;

use super::{ChunkKey, ChunkSpec, Representation};
use crate::WorldError;

/// One owned job. An unload transfers ownership of the buffer to the adapter.
pub struct Request {
    spec: ChunkSpec,
    pub(super) token: Arc<()>,
    pub(super) payload: Option<Box<[u8]>>,
}

impl Request {
    pub(super) fn new(spec: ChunkSpec, payload: Option<Box<[u8]>>) -> Self {
        Self {
            spec,
            token: Arc::new(()),
            payload,
        }
    }

    pub fn key(&self) -> ChunkKey {
        self.spec.key
    }

    /// The load to perform, or `None` for an unload.
    pub fn load_spec(&self) -> Option<ChunkSpec> {
        self.payload.is_none().then_some(self.spec)
    }

    /// Resolve a load with the supplied function, or drop the owned unload buffer.
    pub fn complete(self, load: impl FnOnce(ChunkSpec) -> Result<Box<[u8]>, String>) -> Completion {
        let loaded = self.load_spec().map(load);
        drop(self.payload);
        Completion {
            key: self.spec.key,
            token: self.token,
            loaded,
        }
    }
}

/// A completion is bound to the original operation across partition resets.
pub struct Completion {
    pub(super) key: ChunkKey,
    pub(super) token: Arc<()>,
    pub(super) loaded: Option<Result<Box<[u8]>, String>>,
}

/// Nonblocking transport. Every accepted request must eventually return one completion.
pub trait StreamIo {
    /// Return the original request unmodified when the adapter cannot accept it.
    fn submit(&mut self, request: Request) -> Result<(), Request>;
    fn poll(&mut self) -> Option<Completion>;
}

/// Fixed worker pool for blocking I/O and buffer destruction outside the calling thread.
pub struct ThreadedIo {
    requests: Option<mpsc::SyncSender<Request>>,
    completions: Option<mpsc::Receiver<Completion>>,
    ready: Option<Completion>,
    workers: Vec<JoinHandle<()>>,
}

impl ThreadedIo {
    /// The loader must limit its output allocation to the advertised chunk size.
    /// The partition bounds accepted work and completion buffers for this transport.
    pub fn new(
        workers: usize,
        queue_depth: usize,
        load: impl Fn(ChunkSpec) -> Result<Box<[u8]>, String> + Send + Sync + 'static,
    ) -> Result<Self, WorldError> {
        if workers == 0 || queue_depth == 0 {
            return Err(WorldError::new(
                &WP_CELL_IO,
                "worker count and queue depth must be positive",
            ));
        }
        let (send_request, receive_request) = mpsc::sync_channel::<Request>(queue_depth);
        let (send_result, receive_result) = mpsc::channel();
        let requests = Arc::new(Mutex::new(receive_request));
        let load = Arc::new(load);
        let mut pool = Self {
            requests: Some(send_request),
            completions: Some(receive_result),
            ready: None,
            workers: Vec::new(),
        };
        for index in 0..workers {
            let requests = Arc::clone(&requests);
            let results = send_result.clone();
            let load = Arc::clone(&load);
            let worker = thread::Builder::new()
                .name(format!("aether-world-io-{index}"))
                .spawn(move || loop {
                    let request = requests.lock().expect("request receiver").recv();
                    let Ok(request) = request else { break };
                    let completion = request.complete(|spec| {
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load(spec)))
                            .unwrap_or_else(|_| Err("stream loader panicked".into()))
                    });
                    if results.send(completion).is_err() {
                        break;
                    }
                })
                .map_err(|err| {
                    WorldError::new(&WP_CELL_IO, format!("start streaming worker: {err}"))
                })?;
            pool.workers.push(worker);
        }
        Ok(pool)
    }

    /// Wait outside the frame loop when the partition has work in flight.
    /// The result remains queued for the next tick.
    pub fn wait_for_completion(&mut self) -> bool {
        if self.ready.is_none() {
            self.ready = self.completions.as_ref().and_then(|rx| rx.recv().ok());
        }
        self.ready.is_some()
    }
}

impl StreamIo for ThreadedIo {
    fn submit(&mut self, request: Request) -> Result<(), Request> {
        match self
            .requests
            .as_ref()
            .expect("live transport")
            .try_send(request)
        {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(request) | mpsc::TrySendError::Disconnected(request)) => {
                Err(request)
            }
        }
    }

    fn poll(&mut self) -> Option<Completion> {
        self.ready
            .take()
            .or_else(|| self.completions.as_ref()?.try_recv().ok())
    }
}

impl Drop for ThreadedIo {
    fn drop(&mut self) {
        self.completions.take();
        self.requests.take();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// File-backed chunk loader for a trusted, immutable cook directory.
pub struct ChunkFiles(PathBuf);

impl ChunkFiles {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self(root.into())
    }

    pub fn path(&self, key: ChunkKey) -> PathBuf {
        let layer = key.layer.map_or_else(|| "base".into(), |id| id.to_string());
        let lod = match key.representation {
            Representation::Detail => "detail",
            Representation::Proxy => "proxy",
        };
        self.0
            .join(layer)
            .join(format!("{}_{}.{lod}.bin", key.cell.x, key.cell.z))
    }

    /// Load exactly the advertised bytes, detecting truncation and trailing data.
    pub fn load(&self, spec: ChunkSpec) -> Result<Box<[u8]>, String> {
        let path = self.path(spec.key);
        read_exact_file(&path, spec.bytes).map_err(|err| format!("{}: {err}", path.display()))
    }
}

fn read_exact_file(path: &Path, bytes: usize) -> io::Result<Box<[u8]>> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() != bytes as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "expected a {bytes}-byte chunk file, found {} bytes",
                metadata.len()
            ),
        ));
    }
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(bytes).map_err(io::Error::other)?;
    buffer.resize(bytes, 0);
    file.read_exact(&mut buffer)?;
    match file.read_exact(&mut [0]) {
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(buffer.into_boxed_slice()),
        Err(err) => Err(err),
        Ok(()) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "chunk grew during load",
        )),
    }
}
