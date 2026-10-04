//! Short-lived, single-use tickets that authenticate console WebSocket handshakes. Browsers cannot send an
//! `Authorization` header when opening a WebSocket, and the session token must not appear in URLs, so the client
//! exchanges its session for a ticket that is only good for one connection to one server for a few seconds.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};
use tracing::error;

use crate::auth::secret::encode_hex;
use crate::error::AppError;

/// How long a ticket can wait before it is redeemed; long enough for a slow handshake, short enough that a leaked
/// URL is useless.
pub const CONSOLE_TICKET_TTL: Duration = Duration::from_secs(30);
/// Upper bound of unredeemed tickets kept in memory (each entry is ~150 bytes).
const MAX_OUTSTANDING_TICKETS: usize = 1024;
/// A user who requests more than this many tickets without using them loses the oldest one, so one account
/// cannot fill the store on its own.
const MAX_TICKETS_PER_USER: usize = 8;
/// 256 bits from the OS RNG, hex-encoded (64 characters).
const TICKET_BYTES: usize = 32;
/// Same message for every failure so the response does not reveal whether a ticket existed.
const INVALID_TICKET_MSG: &str = "Invalid or expired console ticket";

struct PendingTicket {
    user_id: i64,
    server_uuid: String,
    expires_at: Instant,
}

/// In-memory ticket store shared by all requests (cheap to clone; clones share the same map).
#[derive(Clone, Default)]
pub struct ConsoleTickets {
    // A std mutex is enough: no critical section awaits, and each one is a short map operation.
    pending: Arc<Mutex<HashMap<String, PendingTicket>>>,
}

impl ConsoleTickets {
    /// Issues a ticket for `user_id` to open the console of `server_uuid`.
    pub fn issue(&self, user_id: i64, server_uuid: &str) -> Result<String, AppError> {
        self.issue_at(user_id, server_uuid, Instant::now())
    }

    /// Consumes `ticket` and returns the user it was issued to when it is unexpired and bound to `server_uuid`.
    pub fn redeem(&self, ticket: &str, server_uuid: &str) -> Result<i64, AppError> {
        self.redeem_at(ticket, server_uuid, Instant::now())
    }

    fn issue_at(&self, user_id: i64, server_uuid: &str, now: Instant) -> Result<String, AppError> {
        let expires_at = now
            .checked_add(CONSOLE_TICKET_TTL)
            .ok_or_else(|| AppError::Internal("Cannot compute the console ticket expiry".into()))?;
        // Generated before taking the lock so the OS RNG call never delays other requests.
        let ticket = new_ticket()?;

        let mut pending = self.lock();
        // Expired tickets are swept on every insert instead of by a timer task; the map is bounded, so this is cheap.
        pending.retain(|_, entry| entry.expires_at > now);

        let user_tickets = pending
            .values()
            .filter(|entry| entry.user_id == user_id)
            .count();
        if user_tickets >= MAX_TICKETS_PER_USER {
            let oldest = pending
                .iter()
                .filter(|(_, entry)| entry.user_id == user_id)
                .min_by_key(|(_, entry)| entry.expires_at)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                pending.remove(&oldest);
            }
        }

        if pending.len() >= MAX_OUTSTANDING_TICKETS {
            return Err(AppError::TooManyRequests {
                message:
                    "Too many console connections are being opened; try again in a few seconds"
                        .into(),
                retry_after_secs: None,
            });
        }

        pending.insert(
            ticket.clone(),
            PendingTicket {
                user_id,
                server_uuid: server_uuid.to_owned(),
                expires_at,
            },
        );
        Ok(ticket)
    }

    fn redeem_at(&self, ticket: &str, server_uuid: &str, now: Instant) -> Result<i64, AppError> {
        if !is_well_formed(ticket) {
            return Err(AppError::Auth(INVALID_TICKET_MSG.into()));
        }

        // Removed before any check so a ticket can be tried only once, whatever the outcome.
        let entry = self
            .lock()
            .remove(ticket)
            .ok_or_else(|| AppError::Auth(INVALID_TICKET_MSG.into()))?;

        if entry.expires_at <= now || entry.server_uuid != server_uuid {
            return Err(AppError::Auth(INVALID_TICKET_MSG.into()));
        }
        Ok(entry.user_id)
    }

    /// Number of unredeemed tickets currently stored.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, PendingTicket>> {
        // Recovering from poisoning is safe: nothing that can panic runs while the lock is held, and the map is
        // consistent after every completed insert or remove, so consoles keep working instead of failing forever.
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn new_ticket() -> Result<String, AppError> {
    let mut bytes = [0u8; TICKET_BYTES];
    // `try_fill_bytes` instead of `fill_bytes`, which panics if the OS RNG fails.
    OsRng.try_fill_bytes(&mut bytes).map_err(|err| {
        // The OS error stays in the logs; the client only learns that the ticket could not be issued.
        error!(error = %err, "OS random number generator failed while issuing a console ticket");
        AppError::Internal("Cannot generate a console ticket".into())
    })?;
    Ok(encode_hex(&bytes))
}

/// Rejects anything that cannot be a ticket (wrong length, non-hex, uppercase) without touching the store.
fn is_well_formed(ticket: &str) -> bool {
    ticket.len() == 2 * TICKET_BYTES
        && ticket
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRV_A: &str = "srv-a";
    const SRV_B: &str = "srv-b";

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn assert_invalid(result: Result<i64, AppError>) {
        match result {
            Err(AppError::Auth(message)) => {
                assert_eq!(message, "Invalid or expired console ticket")
            }
            other => panic!("expected the generic invalid-ticket error, got {other:?}"),
        }
    }

    #[test]
    fn issued_tickets_are_64_lowercase_hex_characters_and_unique() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        let first = tickets.issue_at(1, SRV_A, t0).unwrap();
        let second = tickets.issue_at(1, SRV_A, t0).unwrap();

        for ticket in [&first, &second] {
            assert_eq!(ticket.len(), 64, "{ticket}");
            assert!(
                ticket
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "{ticket} must be lowercase hex"
            );
        }
        assert_ne!(first, second);
    }

    #[test]
    fn a_ticket_redeems_to_its_user_before_it_expires() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        let ticket = tickets.issue_at(7, SRV_A, t0).unwrap();

        assert_eq!(tickets.redeem_at(&ticket, SRV_A, t0 + secs(29)).unwrap(), 7);
    }

    #[test]
    fn a_ticket_expires_exactly_at_its_ttl() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();

        let at_boundary = tickets.issue_at(7, SRV_A, t0).unwrap();
        assert_invalid(tickets.redeem_at(&at_boundary, SRV_A, t0 + secs(30)));

        let after_boundary = tickets.issue_at(7, SRV_A, t0).unwrap();
        assert_invalid(tickets.redeem_at(&after_boundary, SRV_A, t0 + secs(31)));
    }

    #[test]
    fn a_ticket_can_be_redeemed_only_once() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        let ticket = tickets.issue_at(7, SRV_A, t0).unwrap();

        assert_eq!(tickets.redeem_at(&ticket, SRV_A, t0 + secs(1)).unwrap(), 7);
        assert_invalid(tickets.redeem_at(&ticket, SRV_A, t0 + secs(2)));
        assert_eq!(tickets.len(), 0);
    }

    #[test]
    fn unknown_and_malformed_tickets_are_rejected_without_touching_the_store() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        let issued = tickets.issue_at(7, SRV_A, t0).unwrap();

        let never_issued = "0".repeat(64);
        let with_non_hex = format!("{}g", "a".repeat(63));
        let malformed = [
            String::new(),
            "a".repeat(63),
            "a".repeat(65),
            with_non_hex,
            issued.to_uppercase(),
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOjEsImV4cCI6OTk5OTk5OTk5OX0.c2lnbmF0dXJl"
                .into(),
        ];

        assert_invalid(tickets.redeem_at(&never_issued, SRV_A, t0));
        for candidate in &malformed {
            assert_invalid(tickets.redeem_at(candidate, SRV_A, t0));
            assert_eq!(tickets.len(), 1, "{candidate:?} must not change the store");
        }

        // The genuine ticket was not consumed by any of the rejected attempts.
        assert_eq!(tickets.redeem_at(&issued, SRV_A, t0 + secs(1)).unwrap(), 7);
    }

    #[test]
    fn a_ticket_only_opens_the_server_it_was_issued_for_and_is_consumed_by_a_wrong_attempt() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        let ticket = tickets.issue_at(7, SRV_A, t0).unwrap();

        assert_invalid(tickets.redeem_at(&ticket, SRV_B, t0 + secs(1)));
        assert_invalid(tickets.redeem_at(&ticket, SRV_A, t0 + secs(2)));
    }

    #[test]
    fn expired_tickets_are_swept_when_a_new_one_is_issued() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        for user in 1..=3 {
            tickets.issue_at(user, SRV_A, t0).unwrap();
        }
        assert_eq!(tickets.len(), 3);

        tickets.issue_at(4, SRV_A, t0 + secs(31)).unwrap();
        assert_eq!(tickets.len(), 1);
    }

    #[test]
    fn a_user_keeps_at_most_eight_tickets_and_loses_the_oldest() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        let other_user = tickets.issue_at(2, SRV_A, t0).unwrap();

        let issued: Vec<String> = (0..9u64)
            .map(|n| {
                tickets
                    .issue_at(1, SRV_A, t0 + Duration::from_millis(n))
                    .unwrap()
            })
            .collect();
        assert_eq!(tickets.len(), 8 + 1, "user 1 keeps 8, user 2 keeps its own");

        let redeem_at = t0 + secs(1);
        let (oldest, kept) = issued.split_first().unwrap();
        assert_invalid(tickets.redeem_at(oldest, SRV_A, redeem_at));
        for ticket in kept {
            assert_eq!(tickets.redeem_at(ticket, SRV_A, redeem_at).unwrap(), 1);
        }
        assert_eq!(tickets.redeem_at(&other_user, SRV_A, redeem_at).unwrap(), 2);
    }

    #[test]
    fn the_store_refuses_new_tickets_when_full_until_old_ones_expire() {
        let tickets = ConsoleTickets::default();
        let t0 = Instant::now();
        let first = tickets.issue_at(1, SRV_A, t0).unwrap();
        for user in 2..=1024 {
            tickets.issue_at(user, SRV_A, t0).unwrap();
        }
        assert_eq!(tickets.len(), 1024);

        let result = tickets.issue_at(2000, SRV_A, t0);
        assert!(
            matches!(result, Err(AppError::TooManyRequests { .. })),
            "{result:?}"
        );
        // Other users' tickets are never evicted to make room.
        assert_eq!(tickets.len(), 1024);
        assert_eq!(tickets.redeem_at(&first, SRV_A, t0 + secs(1)).unwrap(), 1);

        let later = tickets.issue_at(2000, SRV_A, t0 + secs(31)).unwrap();
        assert_eq!(tickets.len(), 1);
        assert_eq!(
            tickets.redeem_at(&later, SRV_A, t0 + secs(32)).unwrap(),
            2000
        );
    }

    #[test]
    fn clones_share_the_same_store() {
        let tickets = ConsoleTickets::default();
        let clone = tickets.clone();

        let ticket = tickets.issue(7, SRV_A).unwrap();
        assert_eq!(clone.len(), 1);
        assert_eq!(clone.redeem(&ticket, SRV_A).unwrap(), 7);
        assert_eq!(tickets.len(), 0);
    }
}
