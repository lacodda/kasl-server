//! What a password is worth against somebody guessing it.
//!
//! Two things, both about cost (ADR 0042).
//!
//! **A guess waits.** Ten wrong passwords for one address are free: people do
//! forget which one it was. After them an attempt is taken every half a minute,
//! and the rest are refused unread, until the address has been left alone for a
//! quarter of an hour. Not a lock: a lock would hand anybody who knows a
//! colleague's address the means to shut them out for good, and nobody already
//! signed in is touched by it.
//!
//! **A hash is taken in turn.** Argon2 spends nineteen megabytes and tens of
//! milliseconds on purpose. Spent on the threads that answer requests, a crowd
//! at the login form is the whole server standing still; spent without a limit,
//! it is the machine out of memory. So it is done aside, a few at once, and the
//! rest wait.
//!
//! Counted in memory. A restart forgets it, and a restart is not something a
//! guesser can ask for.

use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use tokio::sync::Semaphore;

use crate::session;

/// Wrong passwords in a row that nobody is made to wait for.
const FREE: u32 = 10;

/// How long an attempt waits after them.
const WAIT: Duration = Duration::from_secs(30);

/// How long an address has to be left alone to be as good as new.
const FORGOTTEN_AFTER: Duration = Duration::from_secs(15 * 60);

/// Addresses remembered at once. A guesser may invent as many as they like, and
/// the memory they are kept in is not theirs to fill.
const REMEMBERED: usize = 10_000;

/// Hashes taken at once: about eighty megabytes at the most.
const AT_ONCE: usize = 4;

static TURN: Semaphore = Semaphore::const_new(AT_ONCE);

/// The attempts on one address since it was last left alone, or signed in to.
#[derive(Debug, Clone, Copy)]
struct Attempts {
    count: u32,
    last: Instant,
}

/// What an attempt is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Go on.
    Taken,
    /// Go on, and it is the last that does not wait: the one to write down.
    LastFree,
    /// Not now: in so many seconds.
    Wait(u64),
}

/// The attempts on every address, as this process has seen them.
#[derive(Debug, Default)]
pub struct Guesses {
    seen: Mutex<HashMap<String, Attempts>>,
}

impl Guesses {
    /// Counts an attempt to sign in to an address, before its password is looked
    /// at: a thousand sent together are a thousand, not one.
    pub fn attempt(&self, address: &str) -> Verdict {
        self.attempt_at(address, Instant::now())
    }

    fn attempt_at(&self, address: &str, now: Instant) -> Verdict {
        let mut seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let address = key(address);
        let left_alone = |attempts: &Attempts| now.saturating_duration_since(attempts.last) >= FORGOTTEN_AFTER;

        if !seen.contains_key(&address) && seen.len() >= REMEMBERED {
            seen.retain(|_, attempts| !left_alone(attempts));
            if seen.len() >= REMEMBERED
                && let Some(oldest) = seen.iter().min_by_key(|(_, attempts)| attempts.last).map(|(address, _)| address.clone())
            {
                seen.remove(&oldest);
            }
        }

        let attempts = seen.entry(address).or_insert(Attempts { count: 0, last: now });
        if left_alone(attempts) {
            attempts.count = 0;
        }
        if attempts.count >= FREE {
            let waited = now.saturating_duration_since(attempts.last);
            if waited < WAIT {
                // Rounded up: told "0 seconds", a person tries again at once.
                return Verdict::Wait((WAIT - waited).as_secs_f64().ceil() as u64);
            }
        }
        attempts.count += 1;
        attempts.last = now;
        if attempts.count == FREE { Verdict::LastFree } else { Verdict::Taken }
    }

    /// The password was right: whoever is there is not guessing.
    pub fn forget(&self, address: &str) {
        self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&key(address));
    }
}

/// An address as it is looked up: `Boss@Example.com` is one account, and one
/// row of attempts.
fn key(address: &str) -> String {
    // Cut, because it is a stranger's text of any length: past this no address
    // is one (RFC 5321).
    address.trim().chars().take(254).collect::<String>().to_lowercase()
}

/// Checks a password against a stored hash, in its turn and off the threads
/// that answer requests.
pub async fn verify(password: String, stored: String) -> Result<bool> {
    let _turn = TURN.acquire().await.context("no more passwords are taken")?;
    tokio::task::spawn_blocking(move || session::verify_password(&password, &stored))
        .await
        .context("the check of a password broke off")
}

/// Hashes a new password, in its turn too.
pub async fn hash(password: String) -> Result<String> {
    let _turn = TURN.acquire().await.context("no more passwords are taken")?;
    tokio::task::spawn_blocking(move || session::hash_password(&password))
        .await
        .context("the hash of a password broke off")?
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHO: &str = "ivan@example.com";

    fn after_the_free_ones(guesses: &Guesses, start: Instant) {
        for attempt in 1..FREE {
            assert_eq!(guesses.attempt_at(WHO, start), Verdict::Taken, "{attempt}");
        }
        assert_eq!(guesses.attempt_at(WHO, start), Verdict::LastFree);
    }

    #[test]
    fn ten_are_free_and_then_one_in_half_a_minute() {
        let (guesses, start) = (Guesses::default(), Instant::now());
        after_the_free_ones(&guesses, start);
        assert_eq!(guesses.attempt_at(WHO, start), Verdict::Wait(30));
        assert_eq!(guesses.attempt_at(WHO, start + Duration::from_millis(29_500)), Verdict::Wait(1), "never zero");
        // A refused one does not push the wait further: it would be a lock.
        assert_eq!(guesses.attempt_at(WHO, start + WAIT), Verdict::Taken);
        assert_eq!(guesses.attempt_at(WHO, start + WAIT), Verdict::Wait(30));
    }

    #[test]
    fn an_address_is_one_whatever_its_case_and_another_is_not_touched() {
        let (guesses, start) = (Guesses::default(), Instant::now());
        after_the_free_ones(&guesses, start);
        assert_eq!(guesses.attempt_at(" Ivan@Example.COM ", start), Verdict::Wait(30));
        assert_eq!(guesses.attempt_at("anna@example.com", start), Verdict::Taken);
    }

    #[test]
    fn the_right_password_and_a_quiet_quarter_of_an_hour_both_clear_it() {
        let (guesses, start) = (Guesses::default(), Instant::now());
        after_the_free_ones(&guesses, start);
        guesses.forget("IVAN@example.com");
        after_the_free_ones(&guesses, start);
        assert_eq!(guesses.attempt_at(WHO, start + FORGOTTEN_AFTER), Verdict::Taken);
        assert_eq!(guesses.attempt_at(WHO, start + FORGOTTEN_AFTER), Verdict::Taken, "and it counts from the start");
    }

    #[test]
    fn invented_addresses_do_not_fill_the_memory() {
        let (guesses, start) = (Guesses::default(), Instant::now());
        for address in 0..REMEMBERED + 50 {
            guesses.attempt_at(&format!("{address}@example.com"), start + Duration::from_millis(address as u64));
        }
        let seen = guesses.seen.lock().unwrap();
        assert_eq!(seen.len(), REMEMBERED);
        assert!(!seen.contains_key("0@example.com"), "the one left alone the longest goes first");
        assert!(seen.contains_key(&format!("{}@example.com", REMEMBERED + 49)));
        assert_eq!(key(&"a".repeat(100_000)).len(), 254);
    }

    #[tokio::test]
    async fn a_password_is_hashed_and_checked_aside() {
        let stored = hash("a fixture password".to_string()).await.unwrap();
        assert!(verify("a fixture password".to_string(), stored.clone()).await.unwrap());
        assert!(!verify("another".to_string(), stored).await.unwrap());
    }
}
