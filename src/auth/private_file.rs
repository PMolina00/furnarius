//! Credential files readable only by the owner.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

/// Writes `contents` to `path`, creating parent directories, with permissions 0600 on Unix (applied before any
/// byte is written, also when the file already existed with wider permissions). On Windows the file inherits
/// the ACL of its directory.
///
/// Blocking: async callers run it inside `tokio::task::spawn_blocking`.
pub(crate) fn write_private_file(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;

    // `mode` only applies when the file is created; an existing world-readable file must be tightened
    // before the secret is written into it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }

    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::test_support::TestDir;

    #[cfg(unix)]
    fn mode_of(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn creates_missing_parent_directories_and_writes_exact_bytes() {
        let dir = TestDir::new();
        let path = dir.path().join("nested").join("deeper").join("creds.txt");
        assert!(!path.parent().unwrap().exists());

        write_private_file(&path, b"line one\nsecret: \x00\xff end").unwrap();

        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"line one\nsecret: \x00\xff end"
        );
    }

    #[test]
    fn overwrites_existing_file_without_leftover_bytes() {
        let dir = TestDir::new();
        let path = dir.path().join("creds.txt");
        std::fs::write(&path, "a much longer previous content that must disappear").unwrap();

        write_private_file(&path, b"short").unwrap();

        assert_eq!(std::fs::read(&path).unwrap(), b"short");
    }

    #[cfg(unix)]
    #[test]
    fn new_file_is_readable_only_by_the_owner() {
        let dir = TestDir::new();
        let path = dir.path().join("creds.txt");

        write_private_file(&path, b"secret").unwrap();

        assert_eq!(mode_of(&path), 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn existing_world_readable_file_is_tightened_to_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TestDir::new();
        let path = dir.path().join("creds.txt");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(mode_of(&path), 0o644);

        write_private_file(&path, b"secret").unwrap();

        assert_eq!(mode_of(&path), 0o600);
        assert_eq!(std::fs::read(&path).unwrap(), b"secret");
    }
}
