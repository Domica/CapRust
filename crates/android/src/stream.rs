//! The phone's streaming preview socket.
//!
//! The control socket speaks newline-delimited JSON-RPC: one request, one
//! answer. Streaming 20-30 JPEG frames a second through it would mean a
//! base64 string in a JSON envelope for every frame, with the control
//! channel blocked the whole time. Instead the daemon opens a second,
//! binary loopback socket and pushes length-prefixed packets:
//!
//! ```text
//! [u8  type][u32 BE length][length bytes payload]
//!   type 1 = video JPEG frame
//!   type 2 = audio PCM chunk (s16le 48000 Hz stereo)
//!   type 3 = end of stream (empty payload)
//! ```
//!
//! The Kotlin editor connects once and keeps reading; play/pause/seek on
//! the control socket publishes a new `MobilePreview` into the bridge, and
//! the writer thread switches to it on the next generation bump. Killing
//! the old `MobilePreview` drops its ffmpeg process, so a seek never
//! leaves two renderers competing for CPU.

use anyhow::{Context, Result};
use caprust_media_io::mobile_preview::{MobilePacket, MobilePreview};
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const PACKET_VIDEO: u8 = 1;
pub const PACKET_AUDIO: u8 = 2;
pub const PACKET_END: u8 = 3;

struct ActiveStream {
    // Kept alive for its Drop: killing ffmpeg when the stream is replaced.
    _preview: MobilePreview,
    rx: Receiver<MobilePacket>,
    generation: u64,
}

/// Shared between the control thread (publishes streams) and the stream
/// writer threads (consume them).
pub struct StreamBridge {
    active: Mutex<Option<ActiveStream>>,
    changed: Condvar,
    generation: AtomicU64,
    /// The newest client connection wins. Every `StreamPreview` reconnect
    /// (play after pause, replay after the end) opens a new socket; the old
    /// writer thread must retire instead of competing for the same
    /// `Receiver` and stealing the new client's first frames.
    client_generation: AtomicU64,
}

impl StreamBridge {
    pub fn new() -> Self {
        Self {
            active: Mutex::new(None),
            changed: Condvar::new(),
            generation: AtomicU64::new(0),
            client_generation: AtomicU64::new(0),
        }
    }

    /// Bind the binary stream socket on an ephemeral loopback port and
    /// serve clients until the daemon exits. Returns the port so the
    /// startup line can hand it to the app.
    pub fn serve(self: &Arc<Self>) -> Result<(u16, std::thread::JoinHandle<()>)> {
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).context("bind the preview stream socket")?;
        let port = listener.local_addr()?.port();
        let bridge = Arc::clone(self);
        let handle = std::thread::spawn(move || {
            for client in listener.incoming() {
                match client {
                    Ok(sock) => {
                        let client_gen =
                            bridge.client_generation.fetch_add(1, Ordering::SeqCst) + 1;
                        // Wake any stale writer so it retires instead of
                        // draining the next stream through its dead socket.
                        bridge.changed.notify_all();
                        let b = Arc::clone(&bridge);
                        std::thread::spawn(move || b.serve_client(sock, client_gen));
                    }
                    Err(e) => tracing::warn!("stream accept failed: {e}"),
                }
            }
        });
        Ok((port, handle))
    }

    /// Replace the current stream with a new one. Drops the old
    /// `MobilePreview`, killing its ffmpeg process, and wakes writers.
    pub fn publish(&self, preview: MobilePreview, rx: Receiver<MobilePacket>) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *self.active.lock().unwrap() = Some(ActiveStream {
            _preview: preview,
            rx,
            generation: gen,
        });
        self.changed.notify_all();
    }

    /// Stop the current stream, if any.
    pub fn clear(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.active.lock().unwrap() = None;
        self.changed.notify_all();
    }

    /// True if a stream is currently published (used to avoid respawning
    /// on the same playhead).
    pub fn is_active(&self) -> bool {
        self.active.lock().unwrap().is_some()
    }

    fn serve_client(&self, mut sock: TcpStream, client_gen: u64) {
        let mut last_gen = 0u64;
        loop {
            // Wait until a stream newer than the last one we drained exists,
            // or a newer client has taken over our socket.
            let gen = {
                let mut guard = self.active.lock().unwrap();
                loop {
                    if client_gen != self.client_generation.load(Ordering::SeqCst) {
                        return;
                    }
                    if let Some(st) = guard.as_ref() {
                        if st.generation != last_gen {
                            break st.generation;
                        }
                    }
                    guard = self.changed.wait(guard).unwrap();
                }
            };
            last_gen = gen;

            // Drain that stream until it ends, is superseded, or the client
            // goes away. Polling try_recv under the lock keeps the lock hold
            // tiny and lets publish()/clear() take effect promptly.
            loop {
                if client_gen != self.client_generation.load(Ordering::SeqCst) {
                    return;
                }
                if self.generation.load(Ordering::SeqCst) != gen {
                    break;
                }
                let pkt = {
                    let mut guard = self.active.lock().unwrap();
                    match guard.as_mut() {
                        Some(st) if st.generation == gen => st.rx.try_recv(),
                        _ => break,
                    }
                };
                match pkt {
                    Ok(MobilePacket::Video(jpeg)) => {
                        if write_packet(&mut sock, PACKET_VIDEO, &jpeg).is_err() {
                            return;
                        }
                    }
                    Ok(MobilePacket::Audio(pcm)) => {
                        if write_packet(&mut sock, PACKET_AUDIO, &pcm).is_err() {
                            return;
                        }
                    }
                    Ok(MobilePacket::End) => {
                        let _ = write_packet(&mut sock, PACKET_END, &[]);
                        break;
                    }
                    Err(TryRecvError::Empty) => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(TryRecvError::Disconnected) => break,
                }
            }
        }
    }
}

impl Default for StreamBridge {
    fn default() -> Self {
        Self::new()
    }
}

fn write_packet(sock: &mut TcpStream, kind: u8, payload: &[u8]) -> std::io::Result<()> {
    let len = payload.len() as u32;
    sock.write_all(&[kind])?;
    sock.write_all(&len.to_be_bytes())?;
    sock.write_all(payload)?;
    Ok(())
}
