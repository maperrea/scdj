//! An in-memory buffer that a download fills while a decoder already reads from it.
//!
//! The readers implement `Read` (and symphonia's `MediaSource`) and block until the
//! requested bytes have arrived. Nothing is written to disk.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use symphonia::core::io::MediaSource;

use crate::lock;

#[derive(Default)]
struct State {
    data: Vec<u8>,
    finished: bool,
    failed: Option<String>,
    cancelled: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

/// The download side; clones share the data.
#[derive(Clone, Default)]
pub(crate) struct Buffer(Arc<Shared>);

impl Buffer {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.0.state)
    }

    fn update(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state());
        self.0.changed.notify_all();
    }

    pub fn push(&self, bytes: &[u8]) {
        self.update(|s| s.data.extend_from_slice(bytes));
    }

    /// Marks the stream as complete.
    pub fn finish(&self) {
        self.update(|s| s.finished = true);
    }

    /// Marks the stream as broken; readers waiting for more data get an error.
    pub fn fail(&self, message: String) {
        self.update(|s| s.failed = Some(message));
    }

    /// Nobody wants the data any more.
    pub fn cancel(&self) {
        self.update(|s| s.cancelled = true);
    }

    /// Makes blocked readers look at their `stop` flag.
    pub fn wake(&self) {
        self.update(|_| ());
    }

    pub fn is_cancelled(&self) -> bool {
        self.state().cancelled
    }

    pub fn is_failed(&self) -> bool {
        self.state().failed.is_some()
    }

    pub fn len(&self) -> usize {
        self.state().data.len()
    }

    /// A reader over the data from `pos` on. It ends once `stop` is set (see
    /// [`wake`](Self::wake)).
    pub fn reader(&self, pos: usize, stop: Arc<AtomicBool>) -> BufferReader {
        BufferReader {
            buffer: self.clone(),
            pos,
            stop,
        }
    }
}

/// The decoder side. Reads block until data is available.
pub(crate) struct BufferReader {
    buffer: Buffer,
    pos: usize,
    stop: Arc<AtomicBool>,
}

impl Read for BufferReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut state = self.buffer.state();
        loop {
            if self.stop.load(Ordering::Relaxed) || state.cancelled {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "playback stopped",
                ));
            }
            if let Some(available) = state.data.get(self.pos..).filter(|d| !d.is_empty()) {
                let n = buf.len().min(available.len());
                buf[..n].copy_from_slice(&available[..n]);
                self.pos += n;
                return Ok(n);
            }
            if let Some(message) = &state.failed {
                return Err(io::Error::other(message.clone()));
            }
            if state.finished {
                return Ok(0);
            }
            state = self
                .buffer
                .0
                .changed
                .wait(state)
                .unwrap_or_else(|p| p.into_inner());
        }
    }
}

impl Seek for BufferReader {
    fn seek(&mut self, _: SeekFrom) -> io::Result<u64> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// Not seekable: demuxers seek to the end of a seekable source while probing (the MP4
/// demuxer does), which would wait for the whole download.
impl MediaSource for BufferReader {
    fn is_seekable(&self) -> bool {
        false
    }

    fn byte_len(&self) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    fn later(f: impl FnOnce() + Send + 'static) {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            f();
        });
    }

    #[test]
    fn a_reader_waits_for_data_and_sees_the_end() {
        let buffer = Buffer::default();
        let mut reader = buffer.reader(2, Arc::default());
        later(move || {
            buffer.push(b"hello ");
            thread::sleep(Duration::from_millis(20));
            buffer.push(b"world");
            buffer.finish();
        });
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        assert_eq!(out, "llo world");
    }

    #[test]
    fn failure_reaches_the_reader_after_the_data() {
        let buffer = Buffer::default();
        buffer.push(b"ab");
        buffer.fail("connection reset".into());
        let mut all = Vec::new();
        let err = buffer
            .reader(0, Arc::default())
            .read_to_end(&mut all)
            .unwrap_err();
        assert_eq!(all, b"ab");
        assert!(err.to_string().contains("connection reset"));
    }

    #[test]
    fn stopping_wakes_one_blocked_reader_only() {
        let buffer = Buffer::default();
        let stop = Arc::new(AtomicBool::new(false));
        let mut stopped = buffer.reader(0, stop.clone());
        let mut other = buffer.reader(0, Arc::default());
        later(move || {
            stop.store(true, Ordering::Relaxed);
            buffer.wake();
            thread::sleep(Duration::from_millis(20));
            buffer.push(b"x");
        });
        let err = stopped.read(&mut [0u8; 4]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert_eq!(other.read(&mut [0u8; 4]).unwrap(), 1);
    }
}
