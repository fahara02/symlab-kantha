//! How a sidecar is supervised, and the backoff between restarts: after each failure in a row
//! the wait before the next start doubles, from `backoff_first` up to `backoff_max`; a sidecar
//! that stayed up for `stable_after` starts the count again.

use std::time::{Duration, Instant};

/// How a sidecar is supervised. `non_exhaustive`: start from [`Supervision::default`] and change
/// what you need.
///
/// ```
/// use std::time::Duration;
/// use kantha_client::Supervision;
///
/// let mut supervision = Supervision::default();
/// supervision.queue_max = 4;
/// supervision.health_every = Duration::from_secs(10);
/// assert_eq!(supervision.backoff_first, Duration::from_millis(200));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Supervision {
    /// Time a sidecar has from its start to ready: loading its backend.
    pub start_budget: Duration,
    /// The wait before the first restart after a failure.
    pub backoff_first: Duration,
    /// The longest wait between restarts.
    pub backoff_max: Duration,
    /// A sidecar up this long has its failures forgotten.
    pub stable_after: Duration,
    /// Calls waiting for the sidecar at most; past it a call is answered `Busy` at once.
    pub queue_max: usize,
    /// An idle sidecar is asked whether it is there this often.
    pub health_every: Duration,
    /// Time it has to answer; a sidecar that does not is replaced.
    pub health_budget: Duration,
    /// Time a sidecar asked to stop has before it is killed.
    pub stop_grace: Duration,
}

impl Default for Supervision {
    /// A start budget of 10 s, restarts after 200 ms doubling up to 30 s and forgotten after a
    /// minute up, 16 waiting calls, a health check every 5 s with 1 s to answer, and 200 ms for a
    /// polite stop.
    fn default() -> Supervision {
        Supervision {
            start_budget: Duration::from_secs(10),
            backoff_first: Duration::from_millis(200),
            backoff_max: Duration::from_secs(30),
            stable_after: Duration::from_secs(60),
            queue_max: 16,
            health_every: Duration::from_secs(5),
            health_budget: Duration::from_secs(1),
            stop_grace: Duration::from_millis(200),
        }
    }
}

/// The restart backoff.
#[derive(Clone, Debug)]
pub(crate) struct Backoff {
    first: Duration,
    max: Duration,
    stable_after: Duration,
    failures: u32,
    up_since: Option<Instant>,
    next_start: Option<Instant>,
}

impl Backoff {
    /// No failure yet: a start is allowed at once.
    pub(crate) const fn new(supervision: &Supervision) -> Backoff {
        Backoff {
            first: supervision.backoff_first,
            max: supervision.backoff_max,
            stable_after: supervision.stable_after,
            failures: 0,
            up_since: None,
            next_start: None,
        }
    }

    /// True when a start at `now` is allowed.
    pub(crate) fn may_start(&self, now: Instant) -> bool {
        self.next_start.is_none_or(|next| now >= next)
    }

    /// The sidecar became ready at `now`.
    pub(crate) const fn up(&mut self, now: Instant) {
        self.up_since = Some(now);
    }

    /// The sidecar failed (or its start did) at `now`; returns the moment the next start is
    /// allowed.
    pub(crate) fn failed(&mut self, now: Instant) -> Instant {
        let stable = self
            .up_since
            .is_some_and(|up| now.saturating_duration_since(up) >= self.stable_after);
        if stable {
            self.failures = 0;
        }
        let wait = self.wait_after(self.failures);
        self.failures = self.failures.saturating_add(1);
        self.up_since = None;
        let next = now.checked_add(wait).unwrap_or(now);
        self.next_start = Some(next);
        next
    }

    /// The wait after `failures` earlier failures in a row: `first` doubled that many times,
    /// at most `max`.
    fn wait_after(&self, failures: u32) -> Duration {
        let factor = 1_u32.checked_shl(failures.min(31)).unwrap_or(u32::MAX);
        self.first
            .checked_mul(factor)
            .map_or(self.max, |wait| wait.min(self.max))
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    unused_results
)]
mod tests {
    use super::*;

    // covers: REQ-KANTHA-036
    #[test]
    fn the_wait_doubles_up_to_its_limit_and_is_forgotten_after_a_stable_run() {
        let supervision = Supervision {
            backoff_first: Duration::from_millis(100),
            backoff_max: Duration::from_millis(500),
            stable_after: Duration::from_secs(10),
            ..Supervision::default()
        };
        let mut backoff = Backoff::new(&supervision);
        let now = Instant::now();
        assert!(backoff.may_start(now));
        let waits: Vec<Duration> = (0..5)
            .map(|_| backoff.failed(now).duration_since(now))
            .collect();
        let ms: Vec<u128> = waits.iter().map(Duration::as_millis).collect();
        assert_eq!(ms, vec![100, 200, 400, 500, 500]);
        assert!(!backoff.may_start(now));
        assert!(backoff.may_start(now + Duration::from_millis(500)));
        backoff.up(now);
        let later = now + Duration::from_secs(11);
        assert_eq!(backoff.failed(later).duration_since(later).as_millis(), 100);
    }
}
