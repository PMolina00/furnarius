//! Password policy, generated passwords and the dummy hash used to keep failed logins constant-time.

use rand_core::{OsRng, RngCore};
use tokio::sync::OnceCell;
use tracing::error;

use crate::auth::hash_password;
use crate::auth::secret::encode_hex;
use crate::error::AppError;

/// Minimum length (in characters) of any password Furnarius sets: user creation, password changes,
/// `ADMIN_PASSWORD` and `reset-password`.
pub const MIN_PASSWORD_CHARS: usize = 12;
/// Upper bound so a single login or password change cannot make Argon2 hash an arbitrarily large input.
pub const MAX_PASSWORD_CHARS: usize = 128;
/// Random bytes in a generated password (128 bits, hex-encoded to 32 characters).
const GENERATED_PASSWORD_BYTES: usize = 16;

static DUMMY_HASH: OnceCell<String> = OnceCell::const_new();

/// Checks a new password against the policy; the message names the bound but never echoes the password.
pub fn validate_new_password(password: &str) -> Result<(), AppError> {
    // Characters (code points), not bytes, so the server agrees with the length the UI shows.
    let length = password.chars().count();
    if length < MIN_PASSWORD_CHARS {
        return Err(AppError::BadRequest(format!(
            "Password must be at least {MIN_PASSWORD_CHARS} characters long"
        )));
    }
    if length > MAX_PASSWORD_CHARS {
        return Err(AppError::BadRequest(format!(
            "Password must be at most {MAX_PASSWORD_CHARS} characters long"
        )));
    }
    Ok(())
}

/// Whether a submitted login password is within the bounds worth verifying (longer inputs are rejected
/// without hashing; shorter legacy passwords must still be able to log in).
pub fn is_plausible_login_password(password: &str) -> bool {
    password.chars().count() <= MAX_PASSWORD_CHARS
}

/// 128-bit random password from the OS RNG.
pub fn generate_password() -> Result<String, AppError> {
    let mut bytes = [0u8; GENERATED_PASSWORD_BYTES];
    // `try_fill_bytes` instead of `fill_bytes`, which panics if the OS RNG fails.
    OsRng.try_fill_bytes(&mut bytes).map_err(|err| {
        error!(error = %err, "OS random number generator failed while generating a password");
        AppError::Internal("Cannot generate a password".into())
    })?;
    Ok(encode_hex(&bytes))
}

/// Argon2 hash of a random value, computed once and verified against when the username does not exist, so a
/// failed login takes the same time whether or not the account exists.
pub async fn dummy_password_hash() -> Result<&'static str, AppError> {
    // Same `hash_password` as real accounts, so the verification costs exactly the same Argon2 work.
    let hash = DUMMY_HASH
        .get_or_try_init(|| async { hash_password(generate_password()?).await })
        .await?;
    Ok(hash.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::verify_password;
    use crate::server::test_support::{run_test_in_child, send, test_state};
    use argon2::password_hash::PasswordHash;
    use axum::http::{Method, StatusCode};
    use serde_json::json;

    fn bad_request_message(result: Result<(), AppError>) -> String {
        match result {
            Err(AppError::BadRequest(message)) => message,
            other => panic!("expected BadRequest, got {other:?}"),
        }
    }

    #[test]
    fn new_password_must_have_between_12_and_128_characters() {
        let too_short = "p".repeat(11);
        let message = bad_request_message(validate_new_password(&too_short));
        assert!(message.contains("at least 12 characters"), "{message}");
        assert!(!message.contains(&too_short), "message echoes the password");

        assert!(validate_new_password(&"p".repeat(12)).is_ok());
        assert!(validate_new_password(&"p".repeat(128)).is_ok());

        let too_long = "q".repeat(129);
        let message = bad_request_message(validate_new_password(&too_long));
        assert!(message.contains("at most 128 characters"), "{message}");
        assert!(!message.contains(&too_long), "message echoes the password");
    }

    #[test]
    fn password_length_counts_characters_not_bytes() {
        let twelve = "ñ".repeat(12);
        assert_eq!(twelve.len(), 24);
        assert!(validate_new_password(&twelve).is_ok());

        let eleven = "ñ".repeat(11);
        assert_eq!(eleven.len(), 22, "22 bytes would pass a byte-length check");
        let message = bad_request_message(validate_new_password(&eleven));
        assert!(message.contains("at least 12 characters"), "{message}");
        assert!(!message.contains(&eleven));

        // 128 three-byte characters (384 bytes) are still within the bound.
        assert!(validate_new_password(&"€".repeat(128)).is_ok());
        assert!(validate_new_password(&"€".repeat(129)).is_err());
    }

    #[test]
    fn generated_password_is_32_lowercase_hex_chars_and_unique() {
        let first = generate_password().unwrap();
        let second = generate_password().unwrap();

        for password in [&first, &second] {
            assert_eq!(password.len(), 32, "{password}");
            assert!(
                password
                    .chars()
                    .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
                "{password}"
            );
            assert!(validate_new_password(password).is_ok());
        }
        assert_ne!(first, second);
    }

    #[test]
    fn generated_passwords_carry_128_random_bits() {
        // 64 passwords of 128 bits: every one of the 16 hex digits appears and no two passwords share a
        // 64-bit half, which a shorter (e.g. 48-bit, zero-padded) source would fail.
        let passwords: Vec<String> = (0..64).map(|_| generate_password().unwrap()).collect();
        let all: String = passwords.concat();
        for digit in "0123456789abcdef".chars() {
            assert!(all.contains(digit), "hex digit {digit} never generated");
        }
        let mut halves: Vec<&str> = passwords
            .iter()
            .flat_map(|p| [&p[..16], &p[16..]])
            .collect();
        halves.sort_unstable();
        halves.dedup();
        assert_eq!(halves.len(), 128, "repeated 64-bit halves: low entropy");
    }

    #[tokio::test]
    async fn dummy_hash_is_computed_once_with_the_real_argon2_parameters() {
        let first = dummy_password_hash().await.unwrap();
        let second = dummy_password_hash().await.unwrap();
        assert!(std::ptr::eq(first, second), "dummy hash computed twice");

        let real = hash_password("x-real-password-123".into()).await.unwrap();
        let dummy = PasswordHash::new(first).unwrap();
        let reference = PasswordHash::new(&real).unwrap();
        assert_eq!(dummy.algorithm.as_str(), "argon2id");
        assert_eq!(dummy.algorithm, reference.algorithm);
        assert_eq!(dummy.version, reference.version);
        assert_eq!(dummy.params.to_string(), reference.params.to_string());
        assert!(dummy.params.get_str("m").is_some());
        assert!(dummy.params.get_str("t").is_some());
        assert!(dummy.params.get_str("p").is_some());

        assert!(!verify_password("anything".into(), first.to_owned())
            .await
            .unwrap());
    }

    /// Set only in the child process started by `unknown_user_login_verifies_against_the_dummy_hash`.
    const DUMMY_PROBE_ENV: &str = "FURNARIUS_TEST_DUMMY_HASH_PROBE";

    /// Does work only inside the child process started by `unknown_user_login_verifies_against_the_dummy_hash`
    /// (a fresh process, where nothing has computed the dummy hash yet); otherwise it returns immediately.
    #[tokio::test]
    async fn dummy_probe_child_logs_in_as_unknown_user() {
        if std::env::var_os(DUMMY_PROBE_ENV).is_none() {
            return;
        }
        let (state, _dir) = test_state().await;
        assert!(
            !DUMMY_HASH.initialized(),
            "probe must start from a fresh process"
        );

        // An over-long password is refused before any Argon2 work, so the dummy hash is still not needed.
        let (status, body) = send(
            &state,
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "username": "nobody", "password": "p".repeat(129) })),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body:?}");
        assert!(
            !DUMMY_HASH.initialized(),
            "an over-long password must be refused without hashing"
        );

        let (status, body) = send(
            &state,
            Method::POST,
            "/api/auth/login",
            None,
            Some(json!({ "username": "nobody", "password": "some-password-1" })),
        )
        .await;

        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body:?}");
        assert!(
            DUMMY_HASH.initialized(),
            "an unknown username must still run an Argon2 verification"
        );
    }

    /// Timing equality is checked through the mechanism, not the clock: a failed login for a username that does
    /// not exist must go through the dummy Argon2 hash, like a wrong password for a real account, and an
    /// over-long password must not reach Argon2 at all.
    #[test]
    fn unknown_user_login_verifies_against_the_dummy_hash() {
        run_test_in_child(
            "auth::password::tests::dummy_probe_child_logs_in_as_unknown_user",
            DUMMY_PROBE_ENV,
            std::ffi::OsStr::new("1"),
        );
    }

    #[test]
    fn login_password_plausibility_only_bounds_the_maximum() {
        assert!(is_plausible_login_password(&"p".repeat(128)));
        assert!(!is_plausible_login_password(&"p".repeat(129)));
        // Accounts created before the 12-character policy can still log in.
        assert!(is_plausible_login_password("abcd"));
        assert!(is_plausible_login_password(&"ñ".repeat(128)));
    }
}
