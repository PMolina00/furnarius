//! JWT signing secret resolution.
//!
//! The secret is mandatory and never falls back to a known constant (rules.md §3.1): a public default would
//! let anyone forge an admin session, which is equivalent to root on the host through the Docker API.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::Path;

use jsonwebtoken::{DecodingKey, EncodingKey};
use rand_core::{OsRng, RngCore};
use tracing::{info, warn};

use crate::error::AppError;

/// Minimum accepted secret length in bytes (HS256 key should be >= its 256-bit output).
pub const MIN_SECRET_BYTES: usize = 32;
/// Length of an auto-generated secret in bytes.
pub const GENERATED_SECRET_BYTES: usize = 64;
/// Default location of the persisted secret, relative to the working directory (like the rest of `data/`).
pub const DEFAULT_SECRET_FILE: &str = "data/jwt_secret";

pub(crate) const TOO_SHORT_MSG: &str = "JWT_SECRET is set but too short: it must be at least 32 bytes (for example `openssl rand -hex 32`). Unset it to let Furnarius generate and store one in data/jwt_secret.";

/// Precomputed HMAC keys for signing and verifying session tokens.
/// Intentionally not `Debug`, so the key material can never end up in logs.
#[derive(Clone)]
pub struct JwtKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

impl JwtKeys {
    pub fn from_secret(secret: &[u8]) -> Result<Self, AppError> {
        Ok(Self {
            encoding: EncodingKey::from_secret(secret)
                .map_err(|e| AppError::Config(format!("invalid JWT signing key: {e}")))?,
            decoding: DecodingKey::from_secret(secret)
                .map_err(|e| AppError::Config(format!("invalid JWT verification key: {e}")))?,
        })
    }

    pub fn encoding_key(&self) -> &EncodingKey {
        &self.encoding
    }

    pub fn decoding_key(&self) -> &DecodingKey {
        &self.decoding
    }
}

/// Reads `JWT_SECRET` from the process environment.
/// Ok(None) if unset; Err(Config) if set but not valid UTF-8.
pub fn jwt_secret_from_env() -> Result<Option<String>, AppError> {
    match std::env::var("JWT_SECRET") {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        // Fail closed: silently switching to the file would hide a misconfigured deployment.
        Err(std::env::VarError::NotUnicode(_)) => Err(AppError::Config(
            "JWT_SECRET is set but is not valid UTF-8".to_string(),
        )),
    }
}

/// Resolves the JWT secret (env value first, then the secret file, generating it if missing) and builds the keys.
pub fn load_or_create_jwt_keys(
    env_secret: Option<String>,
    secret_file: &Path,
) -> Result<JwtKeys, AppError> {
    if let Some(value) = env_secret {
        if value.len() < MIN_SECRET_BYTES {
            return Err(AppError::Config(TOO_SHORT_MSG.to_string()));
        }
        info!("Using JWT secret from the JWT_SECRET environment variable");
        // Raw bytes (not hex-decoded) so existing deployments keep their sessions valid.
        return JwtKeys::from_secret(value.as_bytes());
    }

    let secret = match read_secret_file(secret_file)? {
        Some(secret) => secret,
        None => match create_secret_file(secret_file)? {
            Some(secret) => secret,
            // Another process created the file between our read and our create: use its secret.
            None => read_secret_file(secret_file)?
                .ok_or_else(|| AppError::Config(invalid_file_msg(secret_file)))?,
        },
    };

    JwtKeys::from_secret(&secret)
}

fn invalid_file_msg(secret_file: &Path) -> String {
    format!(
        "JWT secret file '{}' is empty or invalid (expected at least 64 hexadecimal characters). Delete it to generate a new secret (this signs out every session) or set JWT_SECRET.",
        secret_file.display()
    )
}

/// Returns Ok(None) only when the file does not exist. An invalid file is an error and is never overwritten,
/// because replacing it would silently sign out every session and hide operator mistakes.
fn read_secret_file(secret_file: &Path) -> Result<Option<Vec<u8>>, AppError> {
    let content = match std::fs::read_to_string(secret_file) {
        Ok(content) => content,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(AppError::Config(format!(
                "Cannot read JWT secret file '{}': {err}",
                secret_file.display()
            )))
        }
    };

    let secret = decode_hex(content.trim())
        .filter(|bytes| bytes.len() >= MIN_SECRET_BYTES)
        .ok_or_else(|| AppError::Config(invalid_file_msg(secret_file)))?;

    #[cfg(unix)]
    warn_if_permissions_too_open(secret_file);

    info!(path = %secret_file.display(), "Loaded JWT secret from file");
    Ok(Some(secret))
}

/// Warns instead of failing or fixing the mode itself: the operator may have a reason (e.g. a shared group),
/// and changing permissions behind their back would be surprising.
#[cfg(unix)]
fn warn_if_permissions_too_open(secret_file: &Path) {
    use std::os::unix::fs::PermissionsExt;

    if let Ok(metadata) = std::fs::metadata(secret_file) {
        if metadata.permissions().mode() & 0o077 != 0 {
            warn!(
                path = %secret_file.display(),
                "JWT secret file is readable by other users; restrict it with `chmod 600 {}`",
                secret_file.display()
            );
        }
    }
}

/// Returns Ok(None) only when the file already exists (another process won the creation race).
fn create_secret_file(secret_file: &Path) -> Result<Option<Vec<u8>>, AppError> {
    if let Some(dir) = secret_file.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir).map_err(|err| {
                AppError::Config(format!(
                    "Cannot create directory '{}' for the JWT secret file: {err}",
                    dir.display()
                ))
            })?;
        }
    }

    let mut secret = vec![0u8; GENERATED_SECRET_BYTES];
    // `try_fill_bytes` instead of `fill_bytes`, which panics if the OS RNG fails (rules.md §2.1).
    OsRng
        .try_fill_bytes(&mut secret)
        .map_err(|err| AppError::Config(format!("Cannot generate a random JWT secret: {err}")))?;

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = match options.open(secret_file) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::AlreadyExists => return Ok(None),
        Err(err) => {
            return Err(AppError::Config(format!(
                "Cannot create JWT secret file '{}': {err}",
                secret_file.display()
            )))
        }
    };

    let write_result = file
        .write_all(encode_hex(&secret).as_bytes())
        .and_then(|()| file.sync_all());
    if let Err(err) = write_result {
        // A partial file would make every later start fail with "empty or invalid".
        if let Err(rm_err) = std::fs::remove_file(secret_file) {
            warn!(
                path = %secret_file.display(),
                error = %rm_err,
                "Could not remove incomplete JWT secret file"
            );
        }
        return Err(AppError::Config(format!(
            "Cannot write JWT secret file '{}': {err}",
            secret_file.display()
        )));
    }

    info!(path = %secret_file.display(), "Generated a new random JWT secret and stored it");
    Ok(Some(secret))
}

pub(crate) fn encode_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `N` bytes from the OS RNG as lowercase hex. Uses `try_fill_bytes` because `fill_bytes` panics if the OS RNG
/// fails (rules.md §2.1); callers decide how the failure surfaces.
pub(crate) fn random_hex<const N: usize>() -> Result<String, rand_core::Error> {
    let mut bytes = [0u8; N];
    OsRng.try_fill_bytes(&mut bytes)?;
    Ok(encode_hex(&bytes))
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    // Checked up front because `u8::from_str_radix` accepts a leading `+` ("+f" would otherwise decode).
    if text.is_empty()
        || !text.len().is_multiple_of(2)
        || !text.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }

    let (pairs, _) = text.as_bytes().as_chunks::<2>();
    pairs
        .iter()
        .map(|pair| {
            let pair = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(pair, 16).ok()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use jsonwebtoken::{encode, EncodingKey, Header};

    use super::*;
    use crate::auth::{generate_jwt, verify_jwt, Claims};

    const LEGACY_CONSTANT: &[u8] = b"gameserver_secret_key_change_in_production";

    /// Unique temporary directory, removed on drop so cleanup also happens when an assertion fails.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("furnarius-jwt-test-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn secret_path(&self) -> PathBuf {
            self.0.join("jwt_secret")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Signs a token with a key built independently of `JwtKeys`, so verification is checked end to end.
    fn token_signed_with(secret: &[u8]) -> String {
        let claims = Claims {
            sub: 1,
            exp: (chrono::Utc::now().timestamp() + 3600) as usize,
        };
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(secret).unwrap(),
        )
        .unwrap()
    }

    fn write_file(path: &Path, content: &str) {
        std::fs::write(path, content).unwrap();
    }

    fn read_file(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn env_secret_of_32_bytes_is_accepted_and_file_untouched() {
        let dir = TestDir::new();
        let path = dir.secret_path();
        let secret = "a".repeat(32);

        let keys = load_or_create_jwt_keys(Some(secret.clone()), &path).unwrap();

        assert!(verify_jwt(&token_signed_with(secret.as_bytes()), &keys).is_ok());
        assert!(!path.exists());
    }

    #[test]
    fn env_secret_shorter_than_32_bytes_is_rejected() {
        let dir = TestDir::new();
        let path = dir.secret_path();

        let result = load_or_create_jwt_keys(Some("x".repeat(31)), &path);

        match result {
            Err(AppError::Config(msg)) => assert!(!msg.contains("xxxxxxxxxx")),
            Err(other) => panic!("expected AppError::Config, got {other:?}"),
            Ok(_) => panic!("a 31-byte JWT_SECRET must be rejected"),
        }
        assert!(!path.exists());
    }

    #[test]
    fn empty_env_secret_is_rejected() {
        let dir = TestDir::new();
        let path = dir.secret_path();

        let result = load_or_create_jwt_keys(Some(String::new()), &path);

        assert!(matches!(result, Err(AppError::Config(_))));
        assert!(!path.exists());
    }

    #[test]
    fn missing_file_generates_and_persists_hex_secret() {
        let dir = TestDir::new();
        let path = dir.0.join("nested").join("jwt_secret");

        let keys = load_or_create_jwt_keys(None, &path).unwrap();

        assert!(path.exists());
        let content = read_file(&path);
        assert_eq!(content.len(), 128);
        assert!(content.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
        let persisted = decode_hex(&content).unwrap();
        assert!(verify_jwt(&token_signed_with(&persisted), &keys).is_ok());
    }

    #[test]
    fn existing_file_is_reused_across_restarts() {
        let dir = TestDir::new();
        let path = dir.secret_path();

        let keys1 = load_or_create_jwt_keys(None, &path).unwrap();
        let content_after_first = read_file(&path);
        let keys2 = load_or_create_jwt_keys(None, &path).unwrap();
        let content_after_second = read_file(&path);

        assert_eq!(content_after_first, content_after_second);
        let token = generate_jwt(1, &keys1).unwrap();
        assert!(verify_jwt(&token, &keys2).is_ok());
    }

    #[test]
    fn valid_file_with_trailing_newline_is_loaded() {
        let dir = TestDir::new();
        let path = dir.secret_path();
        let content = encode_hex(&[7u8; 64]) + "\n";
        write_file(&path, &content);

        let keys = load_or_create_jwt_keys(None, &path).unwrap();

        assert!(verify_jwt(&token_signed_with(&[7u8; 64]), &keys).is_ok());
        assert_eq!(read_file(&path), content);
    }

    #[test]
    fn empty_file_is_rejected_and_not_overwritten() {
        let dir = TestDir::new();
        let path = dir.secret_path();
        write_file(&path, "");

        let result = load_or_create_jwt_keys(None, &path);

        assert!(matches!(result, Err(AppError::Config(_))));
        assert!(path.exists());
        assert_eq!(read_file(&path), "");
    }

    #[test]
    fn non_hex_file_is_rejected_and_not_overwritten() {
        let dir = TestDir::new();
        let path = dir.secret_path();
        let content = "zz".repeat(64);
        write_file(&path, &content);

        let result = load_or_create_jwt_keys(None, &path);

        assert!(matches!(result, Err(AppError::Config(_))));
        assert_eq!(read_file(&path), content);
    }

    #[test]
    fn odd_length_hex_file_is_rejected() {
        let dir = TestDir::new();
        let path = dir.secret_path();
        write_file(&path, &"a".repeat(129));

        let result = load_or_create_jwt_keys(None, &path);

        assert!(matches!(result, Err(AppError::Config(_))));
    }

    #[test]
    fn file_secret_shorter_than_32_bytes_is_rejected() {
        let dir = TestDir::new();
        let path = dir.secret_path();
        let content = encode_hex(&[1u8; 31]);
        write_file(&path, &content);

        let result = load_or_create_jwt_keys(None, &path);

        assert!(matches!(result, Err(AppError::Config(_))));
        assert_eq!(read_file(&path), content);
    }

    #[test]
    fn env_secret_takes_precedence_over_file() {
        let dir = TestDir::new();
        let path = dir.secret_path();
        write_file(&path, &encode_hex(&[9u8; 64]));
        let env_secret = "b".repeat(40);

        let keys = load_or_create_jwt_keys(Some(env_secret.clone()), &path).unwrap();

        assert!(verify_jwt(&token_signed_with(env_secret.as_bytes()), &keys).is_ok());
        assert!(verify_jwt(&token_signed_with(&[9u8; 64]), &keys).is_err());
    }

    /// Regression: the old code fell back to a public constant, so tokens forged with it were
    /// accepted by any deployment without `JWT_SECRET`.
    #[test]
    fn regression_legacy_constant_token_is_rejected() {
        let forged = token_signed_with(LEGACY_CONSTANT);

        let generated_dir = TestDir::new();
        let generated_keys = load_or_create_jwt_keys(None, &generated_dir.secret_path()).unwrap();
        assert!(verify_jwt(&forged, &generated_keys).is_err());

        let file_dir = TestDir::new();
        let file_path = file_dir.secret_path();
        write_file(&file_path, &encode_hex(&[3u8; 64]));
        let file_keys = load_or_create_jwt_keys(None, &file_path).unwrap();
        assert!(verify_jwt(&forged, &file_keys).is_err());

        let env_dir = TestDir::new();
        let env_keys =
            load_or_create_jwt_keys(Some("c".repeat(48)), &env_dir.secret_path()).unwrap();
        assert!(verify_jwt(&forged, &env_keys).is_err());
    }

    #[test]
    fn generated_secrets_are_unique() {
        let dir_a = TestDir::new();
        let dir_b = TestDir::new();

        load_or_create_jwt_keys(None, &dir_a.secret_path()).unwrap();
        load_or_create_jwt_keys(None, &dir_b.secret_path()).unwrap();

        assert_ne!(
            read_file(&dir_a.secret_path()),
            read_file(&dir_b.secret_path())
        );
    }

    #[test]
    fn hex_roundtrip_and_rejections() {
        assert_eq!(
            decode_hex(&encode_hex(&[0, 1, 0xab, 0xff])),
            Some(vec![0, 1, 0xab, 0xff])
        );
        assert_eq!(encode_hex(&[0xab]), "ab");
        for invalid in ["", "0", "+f", "g0", "0x"] {
            assert_eq!(decode_hex(invalid), None, "input {invalid:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn generated_file_has_0600_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TestDir::new();
        let path = dir.secret_path();

        load_or_create_jwt_keys(None, &path).unwrap();

        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    /// Human decision 1: a world-readable file only triggers a warning; startup continues and the mode is
    /// not changed automatically.
    #[cfg(unix)]
    #[test]
    fn existing_file_with_0644_permissions_still_loads() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TestDir::new();
        let path = dir.secret_path();
        write_file(&path, &encode_hex(&[5u8; 64]));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        let keys = load_or_create_jwt_keys(None, &path).unwrap();

        assert!(verify_jwt(&token_signed_with(&[5u8; 64]), &keys).is_ok());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o644);
    }
}
