//! An in-memory buffer that a download fills while a decoder already reads from it.
//!
//! The reader side implements `Read + Seek` (and symphonia's `MediaSource`) and blocks
//! until the requested bytes have arrived. Nothing is written to disk.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use symphonia::core::io::MediaSource;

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

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn update(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.lock());
        self.changed.notify_all();
    }

    /// Waits until `ready` is true or the stream ended, failed, or was cancelled.
    fn wait_until(&self, mut ready: impl FnMut(&State) -> bool) -> MutexGuard<'_, State> {
        let mut state = self.lock();
        while !(ready(&state) || state.finished || state.failed.is_some() || state.cancelled) {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        state
    }
}

/// Creates a connected writer (for the download) and reader (for the decoder).
pub fn stream_buffer() -> (BufferWriter, BufferReader) {
    let shared = Arc::new(Shared::default());
    (
        BufferWriter {
            shared: shared.clone(),
        },
        BufferReader {
            shared,
            pos: 0,
            seekable: true,
        },
    )
}

/// The download side.
#[derive(Clone)]
pub struct BufferWriter {
    shared: Arc<Shared>,
}

impl BufferWriter {
    pub fn push(&self, bytes: &[u8]) {
        self.shared.update(|s| s.data.extend_from_slice(bytes));
    }

    /// Marks the stream as complete.
    pub fn finish(&self) {
        self.shared.update(|s| s.finished = true);
    }

    /// Marks the stream as broken; readers waiting for more data get an error.
    pub fn fail(&self, message: String) {
        self.shared.update(|s| s.failed = Some(message));
    }

    /// True once the reader side gave up (playback stopped); the download should end.
    pub fn is_cancelled(&self) -> bool {
        self.shared.lock().cancelled
    }

    pub fn len(&self) -> usize {
        self.shared.lock().data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Cancels a stream from any thread, waking up a blocked reader.
#[derive(Clone)]
pub struct BufferCancel {
    shared: Arc<Shared>,
}

impl BufferCancel {
    pub fn cancel(&self) {
        self.shared.update(|s| s.cancelled = true);
    }
}

/// The decoder side. Reads block until data is available.
pub struct BufferReader {
    shared: Arc<Shared>,
    pos: u64,
    seekable: bool,
}

impl BufferReader {
    /// Whether to report the source as seekable to symphonia. Demuxers seek to the end
    /// of seekable sources while probing (the MP4 demuxer does), which waits for the
    /// whole download, so streaming playback uses an unseekable reader.
    pub fn with_seekable(mut self, seekable: bool) -> Self {
        self.seekable = seekable;
        self
    }

    pub fn canceller(&self) -> BufferCancel {
        BufferCancel {
            shared: self.shared.clone(),
        }
    }
}

impl Read for BufferReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let pos = usize::try_from(self.pos).unwrap_or(usize::MAX);
        let state = self.shared.wait_until(|s| s.data.len() > pos);
        if state.cancelled {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "playback stopped",
            ));
        }
        if pos < state.data.len() {
            let n = buf.len().min(state.data.len() - pos);
            buf[..n].copy_from_slice(&state.data[pos..pos + n]);
            drop(state);
            self.pos += n as u64;
            return Ok(n);
        }
        match &state.failed {
            Some(message) => Err(io::Error::other(message.clone())),
            None => Ok(0), // finished: end of stream
        }
    }
}

impl Seek for BufferReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
            SeekFrom::End(delta) => {
                // The length is only known once the download is complete.
                let state = self.shared.wait_until(|_| false);
                if state.cancelled {
                    return Err(io::Error::new(
                        io::ErrorKind::Interrupted,
                        "playback stopped",
                    ));
                }
                if let Some(message) = &state.failed {
                    return Err(io::Error::other(message.clone()));
                }
                (state.data.len() as u64).checked_add_signed(delta)
            }
        };
        let target = target.ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "seek to a negative position")
        })?;
        self.pos = target;
        Ok(target)
    }
}

impl MediaSource for BufferReader {
    fn is_seekable(&self) -> bool {
        self.seekable
    }

    fn byte_len(&self) -> Option<u64> {
        let state = self.shared.lock();
        state.finished.then_some(state.data.len() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn reader_waits_for_data_and_sees_the_end() {
        let (writer, mut reader) = stream_buffer();
        let producer = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            writer.push(b"hello ");
            thread::sleep(Duration::from_millis(20));
            writer.push(b"world");
            writer.finish();
        });
        let mut out = String::new();
        reader.read_to_string(&mut out).unwrap();
        assert_eq!(out, "hello world");
        assert_eq!(reader.byte_len(), Some(11));
        producer.join().unwrap();
    }

    #[test]
    fn seeking_works_within_and_beyond_downloaded_data() {
        let (writer, mut reader) = stream_buffer();
        writer.push(b"0123456789");
        assert_eq!(reader.byte_len(), None);
        reader.seek(SeekFrom::Start(4)).unwrap();
        let mut two = [0u8; 2];
        reader.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"45");
        reader.seek(SeekFrom::Current(-3)).unwrap();
        reader.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"34");

        // Seeking past the downloaded data waits for it.
        reader.seek(SeekFrom::Start(12)).unwrap();
        let late = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            writer.push(b"abcd");
            writer.finish();
        });
        reader.read_exact(&mut two).unwrap();
        assert_eq!(&two, b"cd");
        assert_eq!(reader.seek(SeekFrom::End(-1)).unwrap(), 13);
        late.join().unwrap();
    }

    #[test]
    fn failure_reaches_the_reader() {
        let (writer, mut reader) = stream_buffer();
        writer.push(b"ab");
        writer.fail("connection reset".into());
        let mut all = Vec::new();
        let err = reader.read_to_end(&mut all).unwrap_err();
        assert_eq!(all, b"ab");
        assert!(err.to_string().contains("connection reset"));
    }

    #[test]
    fn cancel_wakes_a_blocked_reader() {
        let (writer, mut reader) = stream_buffer();
        let cancel = reader.canceller();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            cancel.cancel();
        });
        let err = reader.read(&mut [0u8; 4]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert!(writer.is_cancelled());
        canceller.join().unwrap();
    }
}
