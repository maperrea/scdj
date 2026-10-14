//! An in-memory buffer that a download fills while a decoder already reads from it.
//!
//! The reader side implements `Read + Seek` (and symphonia's `MediaSource`) and blocks
//! until the requested bytes have arrived. Nothing is written to disk.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};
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
    fn wait_until(
        &self,
        local: &AtomicBool,
        mut ready: impl FnMut(&State) -> bool,
    ) -> MutexGuard<'_, State> {
        let mut state = self.lock();
        while !(ready(&state)
            || state.finished
            || state.failed.is_some()
            || state.cancelled
            || local.load(Ordering::Relaxed))
        {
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
            start: 0,
            seekable: true,
            local: None,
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

    /// True once the download failed.
    pub fn is_failed(&self) -> bool {
        self.shared.lock().failed.is_some()
    }

    /// True once the download completed.
    pub fn is_finished(&self) -> bool {
        self.shared.lock().finished
    }
}

/// Cancels a stream from any thread, waking up a blocked reader.
#[derive(Clone)]
pub struct BufferCancel {
    shared: Arc<Shared>,
    /// Set for a forked reader: cancelling stops only that reader.
    local: Option<Arc<AtomicBool>>,
}

impl BufferCancel {
    pub fn cancel(&self) {
        match &self.local {
            Some(flag) => self.shared.update(|_| flag.store(true, Ordering::Relaxed)),
            None => self.shared.update(|s| s.cancelled = true),
        }
    }
}

/// The decoder side. Reads block until data is available.
pub struct BufferReader {
    shared: Arc<Shared>,
    pos: u64,
    /// Where the reader started (a fork's `pos` when it was made): its data begins there.
    start: u64,
    seekable: bool,
    /// Cancel flag of a forked reader (see [`BufferReader::fork_at`]).
    local: Option<Arc<AtomicBool>>,
}

impl BufferReader {
    /// Whether to report the source as seekable to symphonia. Demuxers seek to the end
    /// of seekable sources while probing (the MP4 demuxer does), which waits for the
    /// whole download, so streaming playback uses an unseekable reader.
    pub fn with_seekable(mut self, seekable: bool) -> Self {
        self.seekable = seekable;
        self
    }

    /// Cancels the whole stream, or only this reader if it is a fork.
    pub fn canceller(&self) -> BufferCancel {
        BufferCancel {
            shared: self.shared.clone(),
            local: self.local.clone(),
        }
    }

    /// Another reader over the same data, starting at `pos`. Cancelling the fork wakes
    /// and stops only the fork, so several decode runs can share one download.
    pub fn fork_at(&self, pos: u64) -> BufferReader {
        BufferReader {
            shared: self.shared.clone(),
            pos,
            start: pos,
            seekable: self.seekable,
            local: Some(Arc::new(AtomicBool::new(false))),
        }
    }

    fn local_flag(&self) -> &AtomicBool {
        static NEVER: AtomicBool = AtomicBool::new(false);
        self.local.as_deref().unwrap_or(&NEVER)
    }

    fn local_cancelled(&self) -> bool {
        self.local
            .as_ref()
            .is_some_and(|flag| flag.load(Ordering::Relaxed))
    }
}

impl Read for BufferReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let pos = usize::try_from(self.pos).unwrap_or(usize::MAX);
        let state = self
            .shared
            .wait_until(self.local_flag(), |s| s.data.len() > pos);
        if state.cancelled || self.local_cancelled() {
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
                let state = self.shared.wait_until(self.local_flag(), |_| false);
                if state.cancelled || self.local_cancelled() {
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
        state
            .finished
            .then_some((state.data.len() as u64).saturating_sub(self.start))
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
    fn forked_readers_share_data_and_cancel_alone() {
        let (writer, reader) = stream_buffer();
        writer.push(b"0123456789");
        let mut fork = reader.fork_at(6);
        let mut out = [0u8; 4];
        fork.read_exact(&mut out).unwrap();
        assert_eq!(&out, b"6789");

        let cancel = fork.canceller();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            cancel.cancel();
        });
        let err = fork.read(&mut [0u8; 4]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert!(!writer.is_cancelled());
        canceller.join().unwrap();
    }

    #[test]
    fn a_fork_reports_the_length_from_its_start() {
        let (writer, reader) = stream_buffer();
        writer.push(b"0123456789");
        let fork = reader.fork_at(4);
        assert_eq!(fork.byte_len(), None);
        writer.finish();
        assert_eq!(fork.byte_len(), Some(6));
        assert_eq!(reader.byte_len(), Some(10));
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
