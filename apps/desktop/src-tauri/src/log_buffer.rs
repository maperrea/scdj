//! An in-memory log of recent warnings and errors for the app's Log view (PLAN.md P4.8).
//!
//! [`LogBufferLayer`] is a `tracing` layer: add it to the subscriber with
//! [`LogBuffer::layer`] and it keeps the last [`CAPACITY`] events of level WARN or ERROR
//! (`symphonia*` only ERROR), whatever the stderr filter is. Each new entry is also sent
//! to the UI as the `log-entry` event once [`LogBuffer::set_app_handle`] has been called;
//! earlier ones are only buffered.

use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::Context;
use ts_rs::TS;

/// How many entries are kept.
pub const CAPACITY: usize = 500;

/// One warning or error from the log.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogEntry {
    /// Increases with every entry (never reused, also after clearing).
    #[ts(type = "number")]
    pub id: u64,
    /// Unix ms.
    #[ts(type = "number")]
    pub time_ms: i64,
    /// `error` or `warning`.
    pub level: String,
    pub target: String,
    /// The event's message, followed by its other fields as `key=value`.
    pub message: String,
}

#[derive(Default)]
pub struct LogBuffer {
    entries: Mutex<VecDeque<LogEntry>>,
    next_id: AtomicU64,
    /// Feeds the thread that sends entries to the UI; set by `set_app_handle`.
    outbox: Mutex<Option<Sender<LogEntry>>>,
}

static BUFFER: OnceLock<Arc<LogBuffer>> = OnceLock::new();

thread_local! {
    /// Set while an event is being handled, so events logged by the handler itself
    /// (e.g. by `emit`) can't recurse.
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

impl LogBuffer {
    /// The buffer of this process (the layer and the commands share it).
    pub fn global() -> &'static Arc<LogBuffer> {
        BUFFER.get_or_init(Default::default)
    }

    /// The layer to add to the subscriber, with its own WARN/ERROR filter.
    pub fn layer<S>() -> impl Layer<S>
    where
        S: Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
    {
        LogBufferLayer {
            buffer: Self::global().clone(),
        }
        .with_filter(
            filter_fn(|meta: &tracing::Metadata<'_>| {
                if meta.target().starts_with("symphonia") {
                    *meta.level() <= Level::ERROR
                } else {
                    *meta.level() <= Level::WARN
                }
            })
            // Without the hint the filter would keep the global max level at TRACE.
            .with_max_level_hint(LevelFilter::WARN),
        )
    }

    /// From now on new entries are sent to the UI as `log-entry` events, from a thread of
    /// their own (never from inside the logging call).
    pub fn set_app_handle(&self, app: AppHandle) {
        let (tx, rx) = channel::<LogEntry>();
        std::thread::spawn(move || {
            while let Ok(entry) = rx.recv() {
                let _ = app.emit("log-entry", entry);
            }
        });
        *self.outbox.lock().unwrap_or_else(|p| p.into_inner()) = Some(tx);
    }

    /// The buffered entries, oldest first.
    pub fn recent(&self) -> Vec<LogEntry> {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    pub fn clear(&self) {
        self.entries
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
    }

    fn push(&self, level: &Level, target: &str, message: String) {
        let entry = LogEntry {
            id: self.next_id.fetch_add(1, Ordering::Relaxed) + 1,
            time_ms: scdj_core::hlc::wall_clock_ms() as i64,
            level: if *level == Level::ERROR {
                "error"
            } else {
                "warning"
            }
            .into(),
            target: target.to_string(),
            message,
        };
        {
            let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
            if entries.len() == CAPACITY {
                entries.pop_front();
            }
            entries.push_back(entry.clone());
        }
        if let Some(outbox) = &*self.outbox.lock().unwrap_or_else(|p| p.into_inner()) {
            let _ = outbox.send(entry);
        }
    }
}

pub struct LogBufferLayer {
    buffer: Arc<LogBuffer>,
}

/// Collects an event's message and fields into one line.
#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl Visit for Line {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        } else {
            let _ = write!(self.fields, " {}={value}", field.name());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        } else {
            let _ = write!(self.fields, " {}={value:?}", field.name());
        }
    }
}

impl<S: Subscriber> Layer<S> for LogBufferLayer {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        if BUSY.with(|b| b.replace(true)) {
            return;
        }
        // Reset even if something below panics.
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                BUSY.with(|b| b.set(false));
            }
        }
        let _reset = Reset;
        let mut line = Line::default();
        event.record(&mut line);
        let message = format!("{}{}", line.message, line.fields);
        let meta = event.metadata();
        self.buffer
            .push(meta.level(), meta.target(), message.trim().to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn keeps_warnings_and_errors_only_and_the_last_entries() {
        let buffer = LogBuffer::global();
        buffer.clear();
        let subscriber = tracing_subscriber::registry().with(LogBuffer::layer());
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("not kept");
            tracing::warn!(target: "scdj::import", count = 3, "something {}", "odd");
            tracing::error!(target: "symphonia_core", "kept");
            tracing::warn!(target: "symphonia_core", "too quiet");
            for i in 0..CAPACITY + 5 {
                tracing::error!("e{i}");
            }
        });
        let entries = buffer.recent();
        assert_eq!(entries.len(), CAPACITY);
        assert_eq!(entries[0].message, "e5");
        assert_eq!(
            entries.last().unwrap().message,
            format!("e{}", CAPACITY + 4)
        );
        assert!(entries.windows(2).all(|w| w[0].id < w[1].id));
        buffer.clear();
        tracing::subscriber::with_default(
            tracing_subscriber::registry().with(LogBuffer::layer()),
            || tracing::warn!(target: "scdj::import", count = 3, "something {}", "odd"),
        );
        let entries = buffer.recent();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, "warning");
        assert_eq!(entries[0].target, "scdj::import");
        assert_eq!(entries[0].message, "something odd count=3");
        buffer.clear();
    }
}
