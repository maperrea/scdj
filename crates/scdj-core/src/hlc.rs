//! A hybrid logical clock: timestamps that follow wall-clock time but never go
//! backwards and never repeat, even when the system clock jumps back. Change-log entries
//! from different devices can then be ordered consistently (needed for sync, Phase 9).
//!
//! Encoded as `"{millis:015}-{counter:05}-{device}"`, so string order is time order.

use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct Hlc {
    device_id: String,
    last_ms: u64,
    counter: u32,
}

impl Hlc {
    pub fn new(device_id: impl Into<String>) -> Self {
        Self {
            device_id: device_id.into(),
            last_ms: 0,
            counter: 0,
        }
    }

    /// Continues after `latest`, the highest timestamp already recorded (e.g. the last
    /// change-log entry), so timestamps stay increasing across restarts.
    pub fn resume_after(&mut self, latest: &str) {
        if let Some((ms, counter)) = parse(latest)
            && (ms, counter) > (self.last_ms, self.counter)
        {
            self.last_ms = ms;
            self.counter = counter;
        }
    }

    /// The next timestamp.
    pub fn now(&mut self) -> String {
        self.tick(wall_clock_ms())
    }

    fn tick(&mut self, wall_ms: u64) -> String {
        if wall_ms > self.last_ms {
            self.last_ms = wall_ms;
            self.counter = 0;
        } else {
            self.counter += 1;
        }
        format!(
            "{:015}-{:05}-{}",
            self.last_ms, self.counter, self.device_id
        )
    }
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
        let mut hlc = Hlc::new("dev");
        let a = hlc.tick(1_000);
        let b = hlc.tick(1_000);
        let c = hlc.tick(900); // clock jumped back
        let d = hlc.tick(2_000);
        assert!(a < b && b < c && c < d, "{a} {b} {c} {d}");
        assert_eq!(d, "000000000002000-00000-dev");
    }

    #[test]
    fn resumes_after_the_last_recorded_timestamp() {
        let mut first = Hlc::new("dev");
        let last = first.tick(5_000);
        let mut restarted = Hlc::new("dev");
        restarted.resume_after(&last);
        assert!(restarted.tick(4_000) > last); // clock is behind after the restart
    }
}
