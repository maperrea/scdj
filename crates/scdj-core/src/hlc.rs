//! A hybrid logical clock: timestamps that follow wall-clock time but never go
//! backwards and never repeat, even when the system clock jumps back. Change-log entries
//! from different devices can then be ordered consistently (needed for sync, Phase 9).
//!
//! Encoded as `"{millis:015}-{counter:05}-{device}"`, so string order is time order.

use std::time::{SystemTime, UNIX_EPOCH};

/// The timestamp after `last` (the change log's newest one). Several processes can have
/// the library open under the same device id, so call it while holding the write lock.
pub(crate) fn next_timestamp(last: Option<&str>, wall_ms: u64, device_id: &str) -> String {
    let (ms, counter) = match last.and_then(parse) {
        Some((ms, counter)) if ms >= wall_ms => (ms, counter + 1),
        _ => (wall_ms, 0),
    };
    format!("{ms:015}-{counter:05}-{device_id}")
}

pub fn wall_clock_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or_default()
}

fn parse(timestamp: &str) -> Option<(u64, u32)> {
    let mut parts = timestamp.splitn(3, '-');
    let ms = parts.next()?.parse().ok()?;
    let counter = parts.next()?.parse().ok()?;
    Some((ms, counter))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn increases_even_when_the_clock_stands_still_or_goes_back() {
        let a = next_timestamp(None, 1_000, "dev");
        let b = next_timestamp(Some(&a), 1_000, "dev");
        let c = next_timestamp(Some(&b), 900, "dev"); // clock jumped back
        let d = next_timestamp(Some(&c), 2_000, "dev");
        assert!(a < b && b < c && c < d, "{a} {b} {c} {d}");
        assert_eq!(d, "000000000002000-00000-dev");
    }
}
