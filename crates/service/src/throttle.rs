//! Slowing down password guessing.
//!
//! Every wrong password counts against the account name and against the address it came from.
//! After [`FREE_TRIES`] failures in a row the key is blocked, for a time that doubles with each
//! further failure up to [`LONGEST_BLOCK`]. A right password clears the count. Blocking the name
//! alone would let anyone lock a real user out, and blocking the address alone would not stop a
//! guesser who has many addresses, so both are counted and either one can block.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Wrong passwords allowed before blocking starts.
pub const FREE_TRIES: u32 = 5;
/// The longest block.
pub const LONGEST_BLOCK: Duration = Duration::from_secs(15 * 60);
/// How long an idle key is remembered.
const FORGET_AFTER: Duration = Duration::from_secs(60 * 60);

struct Entry {
    failures: u32,
    blocked_until: Option<Instant>,
    last_failure: Instant,
}

/// The failures seen so far, by key.
#[derive(Default)]
pub struct Throttle {
    entries: HashMap<String, Entry>,
}

impl Throttle {
    /// How long `key` must wait before it may try again, or `None` when it may try now.
    pub fn blocked_for(&mut self, key: &str, now: Instant) -> Option<Duration> {
        self.entries
            .retain(|_, entry| now.saturating_duration_since(entry.last_failure) < FORGET_AFTER);
        self.entries
            .get(key)
            .and_then(|entry| entry.blocked_until)
            .and_then(|until| until.checked_duration_since(now))
            .filter(|wait| !wait.is_zero())
    }

    /// Counts a wrong password against `key`.
    pub fn fail(&mut self, key: &str, now: Instant) {
        let entry = self.entries.entry(key.to_owned()).or_insert(Entry {
            failures: 0,
            blocked_until: None,
            last_failure: now,
        });
        entry.failures = entry.failures.saturating_add(1);
        entry.last_failure = now;
        if entry.failures > FREE_TRIES {
            // 1 s, 2 s, 4 s ... for the first, second, third failure past the free ones.
            let doublings = (entry.failures - FREE_TRIES - 1).min(20);
            let wait = Duration::from_secs(1_u64 << doublings).min(LONGEST_BLOCK);
            entry.blocked_until = Some(now + wait);
        }
    }

    /// Forgets the failures of `key` after a right password.
    pub fn clear(&mut self, key: &str) {
        self.entries.remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocking_starts_after_the_free_tries_and_doubles_up_to_the_limit() {
        let mut throttle = Throttle::default();
        let start = Instant::now();
        for _ in 0..FREE_TRIES {
            assert_eq!(throttle.blocked_for("a", start), None);
            throttle.fail("a", start);
        }
        // The first failure past the free ones blocks for a second, the next for two, and so on.
        assert_eq!(throttle.blocked_for("a", start), None, "still free");
        throttle.fail("a", start);
        assert_eq!(
            throttle.blocked_for("a", start),
            Some(Duration::from_secs(1))
        );
        throttle.fail("a", start);
        assert_eq!(
            throttle.blocked_for("a", start),
            Some(Duration::from_secs(2))
        );
        for _ in 0..40 {
            throttle.fail("a", start);
        }
        assert_eq!(throttle.blocked_for("a", start), Some(LONGEST_BLOCK));
        // The block ends with time, and other keys were never affected.
        assert_eq!(throttle.blocked_for("a", start + LONGEST_BLOCK), None);
        assert_eq!(throttle.blocked_for("b", start), None);
    }

    #[test]
    fn a_right_password_clears_the_count_and_idle_keys_are_forgotten() {
        let mut throttle = Throttle::default();
        let start = Instant::now();
        for _ in 0..=FREE_TRIES {
            throttle.fail("a", start);
        }
        assert!(throttle.blocked_for("a", start).is_some());
        throttle.clear("a");
        assert_eq!(throttle.blocked_for("a", start), None);
        throttle.fail("c", start);
        let later = start + FORGET_AFTER + Duration::from_secs(1);
        assert_eq!(throttle.blocked_for("c", later), None);
        assert!(throttle.entries.is_empty());
    }
}
