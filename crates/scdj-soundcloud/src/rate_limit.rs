//! Client-side rate limiting, so long imports stay below SoundCloud's limit.
//!
//! SoundCloud allows roughly 600 API requests per 10 minutes (the figure yt-dlp
//! reports to its users); going over gives HTTP 429 and can trigger the bot protection.

use std::time::{Duration, Instant};

/// A token bucket: up to `burst` requests at once, then `per_second` on average.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RateLimit {
    pub burst: u32,
    pub per_second: f64,
}

impl RateLimit {
    /// 30 at once, then 0.8/s: at most 510 requests per 10 minutes, a margin below ~600.
    pub const SOUNDCLOUD: RateLimit = RateLimit {
        burst: 30,
        per_second: 0.8,
    };
}

pub(crate) struct TokenBucket {
    limit: RateLimit,
    tokens: f64,
    last: Instant,
}

impl TokenBucket {
    pub(crate) fn new(limit: RateLimit, now: Instant) -> Self {
        Self {
            limit,
            tokens: f64::from(limit.burst),
            last: now,
        }
    }

    /// Takes a token and returns how long the caller must wait before sending.
    /// Tokens can go negative, so concurrent callers queue up in order.
    pub(crate) fn reserve(&mut self, now: Instant) -> Duration {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens =
            (self.tokens + elapsed * self.limit.per_second).min(f64::from(self.limit.burst));
        self.tokens -= 1.0;
        if self.tokens >= 0.0 {
            Duration::ZERO
        } else {
            Duration::from_secs_f64(-self.tokens / self.limit.per_second)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: RateLimit = RateLimit {
        burst: 3,
        per_second: 2.0,
    };

    #[test]
    fn soundclouds_limit_stays_under_600_requests_per_10_minutes() {
        let RateLimit { burst, per_second } = RateLimit::SOUNDCLOUD;
        assert!(f64::from(burst) + 600.0 * per_second < 600.0);
    }

    #[test]
    fn allows_a_burst_then_spaces_requests() {
        let start = Instant::now();
        let mut bucket = TokenBucket::new(LIMIT, start);
        for _ in 0..3 {
            assert_eq!(bucket.reserve(start), Duration::ZERO);
        }
        // Out of tokens: the next ones queue at 0.5 s intervals.
        assert_eq!(bucket.reserve(start), Duration::from_millis(500));
        assert_eq!(bucket.reserve(start), Duration::from_millis(1000));
    }

    #[test]
    fn refills_over_time_up_to_the_burst() {
        let start = Instant::now();
        let mut bucket = TokenBucket::new(LIMIT, start);
        for _ in 0..3 {
            bucket.reserve(start);
        }
        // One second later two tokens are back.
        let later = start + Duration::from_secs(1);
        assert_eq!(bucket.reserve(later), Duration::ZERO);
        assert_eq!(bucket.reserve(later), Duration::ZERO);
        assert_eq!(bucket.reserve(later), Duration::from_millis(500));
        // After a long pause, never more than the burst.
        let much_later = later + Duration::from_secs(60);
        for _ in 0..3 {
            assert_eq!(bucket.reserve(much_later), Duration::ZERO);
        }
        assert!(bucket.reserve(much_later) > Duration::ZERO);
    }
}
