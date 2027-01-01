use crate::document::Document;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub struct Session {
    outgoing: SyncSender<Document>,
    incoming: Receiver<Document>,
    connected: Arc<AtomicBool>,
    awaiting_initial: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    description: String,
}

impl Session {
    pub fn host(port: u16) -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", port)).map_err(|error| format!("Could not open sharing port {port}: {error}"))?;
        listener.set_nonblocking(true).map_err(|error| error.to_string())?;
        let (outgoing, outgoing_rx) = mpsc::sync_channel(1);
        let (incoming_tx, incoming) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(false));
        let awaiting_initial = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_connected = connected.clone();
        let worker_stop = stop.clone();
        let worker = thread::Builder::new().name("rustword-share-host".into()).spawn(move || {
            while !worker_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        worker_connected.store(true, Ordering::Relaxed);
                        bridge(stream, &outgoing_rx, &incoming_tx, &worker_stop);
                        worker_connected.store(false, Ordering::Relaxed);
                    }
                    Err(error) if error.kind() == ErrorKind::WouldBlock => thread::sleep(Duration::from_millis(40)),
                    Err(_) => break,
                }
            }
        }).map_err(|error| error.to_string())?;
        Ok(Self { outgoing, incoming, connected, awaiting_initial, stop, worker: Some(worker), description: format!("Hosting on port {port}; share this computer's LAN address and port.") })
    }

    pub fn join(address: &str) -> Result<Self, String> {
        let address = address.trim();
        let socket = address.to_socket_addrs().map_err(|error| format!("Invalid host address: {error}"))?
            .next().ok_or_else(|| "Enter a host address and port, for example 192.168.1.20:47831".to_owned())?;
        let stream = TcpStream::connect_timeout(&socket, Duration::from_secs(4)).map_err(|error| format!("Could not connect to {address}: {error}"))?;
        let (outgoing, outgoing_rx) = mpsc::sync_channel(1);
        let (incoming_tx, incoming) = mpsc::channel();
        let connected = Arc::new(AtomicBool::new(true));
        let awaiting_initial = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let worker_connected = connected.clone();
        let worker_stop = stop.clone();
        let worker = thread::Builder::new().name("rustword-share-peer".into()).spawn(move || {
            bridge(stream, &outgoing_rx, &incoming_tx, &worker_stop);
            worker_connected.store(false, Ordering::Relaxed);
        }).map_err(|error| error.to_string())?;
        Ok(Self { outgoing, incoming, connected, awaiting_initial, stop, worker: Some(worker), description: format!("Connected to {address}") })
    }

    pub fn send(&self, document: Document) -> bool {
        match self.outgoing.try_send(document) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => false,
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    pub fn receive_latest(&self) -> Option<Document> {
        let mut latest = None;
        loop {
            match self.incoming.try_recv() {
                Ok(document) => {
                    self.awaiting_initial.store(false, Ordering::Relaxed);
                    latest = Some(document);
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return latest,
            }
        }
    }

    pub fn connected(&self) -> bool { self.connected.load(Ordering::Relaxed) }
    pub fn awaiting_initial(&self) -> bool { self.awaiting_initial.load(Ordering::Relaxed) }
    pub fn description(&self) -> &str { &self.description }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn bridge(mut stream: TcpStream, outgoing: &Receiver<Document>, incoming: &mpsc::Sender<Document>, stop: &AtomicBool) {
    if stream.set_nonblocking(true).is_err() { return; }
    let mut pending = Vec::new();
    let mut write_at = 0usize;
    let mut read_buffer = [0u8; 8192];
    let mut received = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        if pending.is_empty() {
            if let Ok(document) = outgoing.try_recv() {
                if let Ok(json) = serde_json::to_vec(&document) {
                    pending.extend_from_slice(&json);
                    pending.push(b'\n');
                    write_at = 0;
                }
            }
        }
        if write_at < pending.len() {
            match stream.write(&pending[write_at..]) {
                Ok(0) => break,
                Ok(written) => {
                    write_at += written;
                    if write_at == pending.len() { pending.clear(); write_at = 0; }
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => break,
            }
        }
        match stream.read(&mut read_buffer) {
            Ok(0) => break,
            Ok(count) => {
                received.extend_from_slice(&read_buffer[..count]);
                while let Some(newline) = received.iter().position(|byte| *byte == b'\n') {
                    let line: Vec<u8> = received.drain(..=newline).collect();
                    if let Ok(document) = serde_json::from_slice::<Document>(&line[..line.len() - 1]) {
                        if incoming.send(document).is_err() { return; }
                    }
                }
                if received.len() > 64 * 1024 * 1024 { received.clear(); }
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(_) => break,
        }
        thread::sleep(Duration::from_millis(12));
    }
}
