//! Bounded, in-memory limiter for login attempts. An attempt is counted when it starts (so concurrent
//! guesses cannot slip past the limit) and refunded when it succeeds.

use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use std::collections::HashMap;
use std::convert::Infallible;
use std::hash::Hash;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::error::AppError;

/// Length of the counting window; a locked client may try again when its window ends.
const WINDOW: Duration = Duration::from_secs(15 * 60);
/// Attempts per (client, username) within a window: stops guessing one account's password.
const MAX_ATTEMPTS_PER_ACCOUNT: u32 = 5;
/// Attempts per client within a window: stops spraying many usernames from one address.
const MAX_ATTEMPTS_PER_CLIENT: u32 = 20;
/// Entries kept per table; the oldest window is evicted when full, so memory stays bounded.
const MAX_TRACKED: usize = 4096;
/// Usernames longer than this share a key (login input is otherwise unbounded).
const MAX_KEY_USERNAME_CHARS: usize = 64;

/// Client address from the connection, when the server was started with connection info (tests and some
/// embeddings are not); never fails.
pub struct ClientIp(pub Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for ClientIp {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(ClientIp(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ConnectInfo(addr)| addr.ip()),
        ))
    }
}

#[derive(Clone, Default)]
pub struct LoginLimiter {
    tables: Arc<Mutex<Tables>>,
}

#[derive(Default)]
struct Tables {
    per_account: HashMap<(IpAddr, String), Window>,
    per_client: HashMap<IpAddr, Window>,
}

#[derive(Clone, Copy)]
struct Window {
    started: Instant,
    attempts: u32,
}

impl Window {
    fn fresh(now: Instant) -> Self {
        Window {
            started: now,
            attempts: 0,
        }
    }

    fn is_expired(self, now: Instant) -> bool {
        // An end that does not fit in `Instant` is treated as "not expired" (never reachable in practice).
        self.started
            .checked_add(WINDOW)
            .is_some_and(|end| now >= end)
    }
}

/// Keys of an attempt that was allowed; pass it to `succeeded` to refund it.
pub struct LoginAttempt {
    client: IpAddr,
    username: String,
}

impl LoginLimiter {
    /// Counts one attempt, or fails with 429 and the seconds until the client may retry.
    pub fn begin(&self, client: Option<IpAddr>, username: &str) -> Result<LoginAttempt, AppError> {
        self.begin_at(client, username, Instant::now())
    }

    /// Clears the account counter and refunds the client counter after a successful login.
    pub fn succeeded(&self, attempt: &LoginAttempt) {
        self.succeeded_at(attempt, Instant::now());
    }

    fn begin_at(
        &self,
        client: Option<IpAddr>,
        username: &str,
        now: Instant,
    ) -> Result<LoginAttempt, AppError> {
        let client = client_key(client);
        let username = username_key(username);
        let account_key = (client, username.clone());
        let mut tables = self.lock();

        let account = current_window(tables.per_account.get(&account_key).copied(), now);
        let per_client = current_window(tables.per_client.get(&client).copied(), now);

        // While locked nothing is counted and no password is hashed, so an attack costs the host almost nothing.
        let mut retry_after: Option<u64> = None;
        if account.attempts >= MAX_ATTEMPTS_PER_ACCOUNT {
            retry_after = retry_after.max(Some(retry_after_secs(account, now)));
        }
        if per_client.attempts >= MAX_ATTEMPTS_PER_CLIENT {
            retry_after = retry_after.max(Some(retry_after_secs(per_client, now)));
        }
        if retry_after.is_some() {
            return Err(AppError::TooManyRequests {
                message: "Too many login attempts; try again later".into(),
                retry_after_secs: retry_after,
            });
        }

        let account = insert_bounded(&mut tables.per_account, account_key, now);
        account.attempts = account.attempts.saturating_add(1);
        let per_client = insert_bounded(&mut tables.per_client, client, now);
        per_client.attempts = per_client.attempts.saturating_add(1);

        Ok(LoginAttempt { client, username })
    }

    fn succeeded_at(&self, attempt: &LoginAttempt, now: Instant) {
        let mut tables = self.lock();
        tables
            .per_account
            .remove(&(attempt.client, attempt.username.clone()));
        // Refunding (rather than leaving) the client counter keeps users behind one NAT or proxy who log in
        // successfully from accumulating towards the per-client limit.
        if let Some(window) = tables.per_client.get_mut(&attempt.client) {
            if !window.is_expired(now) {
                window.attempts = window.attempts.saturating_sub(1);
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Tables> {
        // Recovering from poisoning is safe: nothing that can panic runs while the lock is held, and the tables
        // are consistent after every completed update, so logins keep working instead of failing forever.
        self.tables.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The window that applies at `now`: the stored one, or a fresh one if it is missing or expired.
fn current_window(stored: Option<Window>, now: Instant) -> Window {
    stored
        .filter(|window| !window.is_expired(now))
        .unwrap_or_else(|| Window::fresh(now))
}

/// Groups addresses the way an attacker controls them: an IPv6 client usually owns a whole /64, and an
/// IPv4-mapped IPv6 address is the IPv4 client. Unknown clients (no connection info) share one key.
fn client_key(client: Option<IpAddr>) -> IpAddr {
    match client {
        None => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        Some(IpAddr::V4(v4)) => IpAddr::V4(v4),
        Some(IpAddr::V6(v6)) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let [a, b, c, d, ..] = v6.segments();
                IpAddr::V6(Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
            }
        },
    }
}

/// Case-insensitive and length-bounded, so neither case variants nor huge inputs create extra entries.
fn username_key(username: &str) -> String {
    username
        .chars()
        .take(MAX_KEY_USERNAME_CHARS)
        .collect::<String>()
        .to_lowercase()
}

/// Whole seconds (rounded up, at least 1) until `window` ends.
fn retry_after_secs(window: Window, now: Instant) -> u64 {
    let remaining = window
        .started
        .checked_add(WINDOW)
        .map_or(WINDOW, |end| end.saturating_duration_since(now));
    let rounded_up = remaining
        .as_secs()
        .saturating_add(u64::from(remaining.subsec_nanos() > 0));
    rounded_up.max(1)
}

/// Returns the live window for `key`, inserting a fresh one if needed. A full table first drops expired
/// windows and then the oldest one: evicting fails open for that key, whereas refusing new keys would let a
/// single attacker lock every user out.
fn insert_bounded<K: Eq + Hash + Clone>(
    table: &mut HashMap<K, Window>,
    key: K,
    now: Instant,
) -> &mut Window {
    if !table.contains_key(&key) && table.len() >= MAX_TRACKED {
        table.retain(|_, window| !window.is_expired(now));
        if table.len() >= MAX_TRACKED {
            let oldest = table
                .iter()
                .min_by_key(|(_, window)| window.started)
                .map(|(oldest_key, _)| oldest_key.clone());
            if let Some(oldest_key) = oldest {
                table.remove(&oldest_key);
            }
        }
    }

    let window = table.entry(key).or_insert_with(|| Window::fresh(now));
    if window.is_expired(now) {
        *window = Window::fresh(now);
    }
    window
}

#[cfg(test)]
impl LoginLimiter {
    /// (per-account entries, per-client entries)
    fn tracked(&self) -> (usize, usize) {
        let tables = self.lock();
        (tables.per_account.len(), tables.per_client.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv6Addr;

    const IP_A: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const IP_B: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// Returns the `retry_after_secs` of a 429, failing the test on anything else.
    fn locked(result: Result<LoginAttempt, AppError>) -> Option<u64> {
        match result {
            Err(AppError::TooManyRequests {
                message,
                retry_after_secs,
            }) => {
                assert!(!message.is_empty());
                retry_after_secs
            }
            Err(other) => panic!("expected TooManyRequests, got {other:?}"),
            Ok(_) => panic!("expected TooManyRequests, got an allowed attempt"),
        }
    }

    fn allow(limiter: &LoginLimiter, client: IpAddr, username: &str, now: Instant) -> LoginAttempt {
        limiter
            .begin_at(Some(client), username, now)
            .unwrap_or_else(|err| panic!("{username}@{client} refused: {err:?}"))
    }

    #[test]
    fn locks_an_account_after_five_attempts_until_the_window_ends() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..5 {
            allow(&limiter, IP_A, "alice", t0);
        }

        assert_eq!(locked(limiter.begin_at(Some(IP_A), "alice", t0)), Some(900));
        assert_eq!(
            locked(limiter.begin_at(Some(IP_A), "alice", t0 + secs(600))),
            Some(300)
        );
        // Rounded up: 0.5 s left is reported as 1 s, never 0.
        assert_eq!(
            locked(limiter.begin_at(
                Some(IP_A),
                "alice",
                t0 + secs(899) + Duration::from_millis(500)
            )),
            Some(1)
        );
        allow(&limiter, IP_A, "alice", t0 + secs(900));
    }

    #[test]
    fn locked_attempts_are_not_counted() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..5 {
            allow(&limiter, IP_A, "alice", t0);
        }
        for _ in 0..50 {
            locked(limiter.begin_at(Some(IP_A), "alice", t0));
        }
        // 5 counted for the client; 15 distinct usernames still fit under its limit of 20.
        for n in 0..15 {
            allow(&limiter, IP_A, &format!("user{n}"), t0);
        }
        locked(limiter.begin_at(Some(IP_A), "one-too-many", t0));
    }

    #[test]
    fn a_locked_account_does_not_affect_other_usernames_or_clients() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..5 {
            allow(&limiter, IP_A, "alice", t0);
        }
        locked(limiter.begin_at(Some(IP_A), "alice", t0));

        allow(&limiter, IP_A, "bob", t0);
        allow(&limiter, IP_B, "alice", t0);
    }

    #[test]
    fn locks_a_client_after_twenty_attempts_across_usernames() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for n in 0..20 {
            allow(&limiter, IP_A, &format!("user{n}"), t0 + secs(n));
        }

        // The client window started at t0, so the wait is counted from there.
        assert_eq!(
            locked(limiter.begin_at(Some(IP_A), "new-user", t0 + secs(100))),
            Some(800)
        );
        allow(&limiter, IP_B, "new-user", t0 + secs(100));
        allow(&limiter, IP_A, "new-user", t0 + secs(900));
    }

    #[test]
    fn success_clears_the_account_and_refunds_the_client() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        let mut last = None;
        for _ in 0..4 {
            last = Some(allow(&limiter, IP_A, "alice", t0));
        }
        limiter.succeeded_at(&last.unwrap(), t0);

        // Account counter cleared: five more attempts are allowed (client counter now 3 + 5 = 8).
        for _ in 0..5 {
            allow(&limiter, IP_A, "alice", t0);
        }
        locked(limiter.begin_at(Some(IP_A), "alice", t0));

        // Client counter is 8: twelve more distinct usernames reach 20, the next one is refused.
        for n in 0..12 {
            allow(&limiter, IP_A, &format!("user{n}"), t0);
        }
        locked(limiter.begin_at(Some(IP_A), "user-over", t0));
    }

    #[test]
    fn success_refunds_exactly_one_client_attempt() {
        // Four failures and then a successful fifth attempt: only the successful one is refunded.
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..4 {
            allow(&limiter, IP_A, "alice", t0);
        }
        let success = allow(&limiter, IP_A, "alice", t0);
        limiter.succeeded_at(&success, t0);

        // Client counter: 5 - 1 = 4, so 16 more distinct attempts are allowed and the 17th is refused.
        for n in 0..16 {
            allow(&limiter, IP_A, &format!("user{n}"), t0);
        }
        locked(limiter.begin_at(Some(IP_A), "user-over", t0));
    }

    #[test]
    fn attempts_are_counted_when_they_start() {
        // Five in-flight attempts that never report back (e.g. concurrent guesses still hashing) already
        // exhaust the account, so a sixth concurrent request cannot slip through.
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        let in_flight: Vec<LoginAttempt> =
            (0..5).map(|_| allow(&limiter, IP_A, "alice", t0)).collect();
        assert_eq!(in_flight.len(), 5);
        locked(limiter.begin_at(Some(IP_A), "alice", t0));
    }

    #[test]
    fn usernames_are_compared_case_insensitively_and_length_bounded() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for name in ["Alice", "alice", "ALICE", "aLiCe", "alice"] {
            allow(&limiter, IP_A, name, t0);
        }
        locked(limiter.begin_at(Some(IP_A), "Alice", t0));

        let prefix = "u".repeat(64);
        for n in 0..5 {
            allow(&limiter, IP_B, &format!("{prefix}{n}"), t0);
        }
        locked(limiter.begin_at(Some(IP_B), &format!("{prefix}-different-tail"), t0));
        assert_eq!(username_key(&format!("{prefix}xyz")), prefix);
    }

    #[test]
    fn client_keys_group_addresses_an_attacker_controls() {
        let mapped: IpAddr = "::ffff:192.0.2.1".parse().unwrap();
        assert_eq!(client_key(Some(mapped)), client_key(Some(IP_A)));
        assert_eq!(client_key(Some(mapped)), IP_A);

        let host_1: IpAddr = "2001:db8::1".parse().unwrap();
        let host_2: IpAddr = "2001:db8::ffff".parse().unwrap();
        let host_3: IpAddr = "2001:db8::abcd:1234:5678:9abc".parse().unwrap();
        let other_64: IpAddr = "2001:db8:0:1::1".parse().unwrap();
        assert_eq!(client_key(Some(host_1)), client_key(Some(host_2)));
        assert_eq!(client_key(Some(host_1)), client_key(Some(host_3)));
        assert_ne!(client_key(Some(host_1)), client_key(Some(other_64)));

        assert_eq!(client_key(None), client_key(None));
        assert_ne!(client_key(None), client_key(Some(IP_A)));
        assert_ne!(
            client_key(Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)))),
            client_key(Some(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2))))
        );
        assert_eq!(
            client_key(Some(IpAddr::V6(Ipv6Addr::LOCALHOST))),
            client_key(Some(IpAddr::V6(Ipv6Addr::UNSPECIFIED)))
        );
    }

    #[test]
    fn ipv6_clients_in_one_slash_64_share_the_limit() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for host in 1..=5u16 {
            let address = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, host));
            allow(&limiter, address, "alice", t0);
        }
        let rotated = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0xffff, 1, 2, 3));
        locked(limiter.begin_at(Some(rotated), "alice", t0));
        let next_64 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 1, 0, 0, 0, 1));
        allow(&limiter, next_64, "alice", t0);
    }

    #[test]
    fn unknown_clients_share_one_bucket() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for _ in 0..5 {
            limiter.begin_at(None, "alice", t0).unwrap();
        }
        locked(limiter.begin_at(None, "alice", t0));
        allow(&limiter, IP_A, "alice", t0);
    }

    #[test]
    fn tables_stay_bounded_and_evict_the_oldest_window() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        // One account per client so both tables fill up; each client starts one second later.
        for n in 0..MAX_TRACKED {
            let client = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, n as u16, 0, 0, 0, 1));
            allow(
                &limiter,
                client,
                "alice",
                t0 + Duration::from_millis(n as u64),
            );
        }
        assert_eq!(limiter.tracked(), (MAX_TRACKED, MAX_TRACKED));

        let newcomer = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb9, 0, 0, 0, 0, 0, 1));
        allow(&limiter, newcomer, "alice", t0 + secs(10));
        assert_eq!(limiter.tracked(), (MAX_TRACKED, MAX_TRACKED));

        // The newcomer is tracked: four more attempts lock it.
        for _ in 0..4 {
            allow(&limiter, newcomer, "alice", t0 + secs(10));
        }
        locked(limiter.begin_at(Some(newcomer), "alice", t0 + secs(10)));
        assert_eq!(limiter.tracked(), (MAX_TRACKED, MAX_TRACKED));
    }

    #[test]
    fn eviction_removes_the_oldest_window_first() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        let oldest = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0xffff, 0, 0, 0, 0, 1));
        let newest = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0xfffe, 0, 0, 0, 0, 1));
        // Lock both the oldest and the most recent client before filling the table.
        for _ in 0..5 {
            allow(&limiter, oldest, "alice", t0);
        }
        for n in 1..(MAX_TRACKED - 1) {
            let client = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, n as u16, 0, 0, 0, 1));
            allow(&limiter, client, "alice", t0 + secs(1));
        }
        for _ in 0..5 {
            allow(&limiter, newest, "alice", t0 + secs(2));
        }
        assert_eq!(limiter.tracked(), (MAX_TRACKED, MAX_TRACKED));

        let newcomer = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb9, 0, 0, 0, 0, 0, 1));
        allow(&limiter, newcomer, "alice", t0 + secs(3));

        // The oldest window was evicted (its lock is gone); the most recent lock survives.
        allow(&limiter, oldest, "alice", t0 + secs(4));
        locked(limiter.begin_at(Some(newest), "alice", t0 + secs(4)));
    }

    #[test]
    fn a_full_table_of_expired_windows_is_swept_before_inserting() {
        let limiter = LoginLimiter::default();
        let t0 = Instant::now();
        for n in 0..MAX_TRACKED {
            let client = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, n as u16, 0, 0, 0, 1));
            allow(&limiter, client, "alice", t0);
        }
        assert_eq!(limiter.tracked(), (MAX_TRACKED, MAX_TRACKED));

        allow(&limiter, IP_A, "alice", t0 + WINDOW);

        assert_eq!(limiter.tracked(), (1, 1));
    }

    #[test]
    fn retry_after_is_rounded_up_and_at_least_one_second() {
        let t0 = Instant::now();
        let window = Window {
            started: t0,
            attempts: MAX_ATTEMPTS_PER_ACCOUNT,
        };
        assert_eq!(retry_after_secs(window, t0), 900);
        assert_eq!(retry_after_secs(window, t0 + Duration::from_millis(1)), 900);
        assert_eq!(retry_after_secs(window, t0 + secs(900)), 1);
        assert_eq!(retry_after_secs(window, t0 + secs(5000)), 1);
    }
}
